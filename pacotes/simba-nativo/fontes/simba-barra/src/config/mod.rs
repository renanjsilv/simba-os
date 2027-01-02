//! Configurações nativas: `simba-barra configuracoes [página]`. Uma janela comum (com moldura própria),
//! barra lateral com os grupos, abas quando o grupo tem várias páginas e a página rolando no meio.
//! Um só por sessão: chamar de novo só troca a página (soquete `simba-configuracoes.sock`).

mod agente_bt;
mod busca;
pub mod icones;
pub mod kit;
pub mod paginas;
mod pico;

use crate::{dados::{self, t}, tela::*};
use kit::*;
use paginas::{Pagina, GRUPOS, PAGINAS};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_dispatch2, delegate_registry,
    output::{OutputHandler, OutputState},
    reexports::{
        calloop::{channel, ping, timer::{TimeoutAction, Timer}, EventLoop, LoopHandle, RegistrationToken},
        calloop_wayland_source::WaylandSource,
        client::{globals::registry_queue_init, protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface}, Connection, QueueHandle},
        protocols::xdg::shell::client::xdg_toplevel::ResizeEdge,
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers}, pointer::{PointerEvent, PointerEventKind, PointerHandler}, Capability, SeatHandler, SeatState},
    shell::{xdg::{window::{Window, WindowConfigure, WindowDecorations, WindowHandler}, XdgShell}, WaylandSurface},
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use std::{io::{BufRead, BufReader, Write}, os::unix::net::{UnixListener, UnixStream}, path::PathBuf, time::{Duration, Instant}};

/// "CTRL+SHIFT+a" (como os apps pedem) → os nomes que aparecem nas teclas desenhadas.
pub fn nomes_das_teclas(s: &str) -> Vec<String> {
    let (m, k) = s.rsplit_once('+').unwrap_or(("", s));
    paginas::atalhos::teclas(&format!("{} + {}", m.replace('+', " ").replace("LOGO", "SUPER"), if k.chars().count() == 1 { k.to_uppercase() } else { k.into() }))
}

/// Cada janela (a de Configurações e a do Draco) tem o seu soquete.
fn soquete(draco: bool) -> PathBuf { PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or("/tmp".into())).join(if draco { "simba-draco-ajustes.sock" } else { "simba-configuracoes.sock" }) }

const LATERAL: f32 = 280.0;
const FAIXA: f32 = 40.0;
const ESQ: u32 = 0x110;
const DIR: u32 = 0x111;

/// `simba-barra configuracoes [página [chave]|buscar <chave>|fechar|estado]` (a chave é a de uma linha, em `busca.rs`): fala com a janela aberta ou abre uma.
pub fn rodar(args: &[String]) -> i32 {
    // buscar chave = página da chave + chave
    let args = &match args { [b, c, ..] if b == "buscar" => vec![busca::item(c).map_or("inicio", |i| i.0).to_string(), c.clone()], [a, r @ ..] if a == "abrir" => r.to_vec(), a => a.to_vec() };
    // o Draco tem janela própria: `configuracoes draco [ia|avancado|…|estado|fechar]`
    let draco = args.first().is_some_and(|a| a == "draco");
    let args = if draco && args.get(1).is_some_and(|a| a == "estado" || a == "fechar") { &args[1..] } else { &args[..] };
    let destino = args.iter().take(2).cloned().collect::<Vec<_>>().join(" ");
    let pedido = match args.first().map(String::as_str) { None | Some("") => "abrir inicio".to_string(), Some("fechar") => "fechar".into(), Some("estado") => "estado".into(), Some(_) => format!("abrir {destino}") };
    if let Ok(mut s) = UnixStream::connect(soquete(draco)) {
        let _ = s.write_all(format!("{pedido}\n").as_bytes());
        let _ = s.shutdown(std::net::Shutdown::Write);
        let mut r = String::new();
        let _ = std::io::Read::read_to_string(&mut s, &mut r);
        if !r.is_empty() { print!("{r}") }
        return 0;
    }
    if pedido == "fechar" { return 0 }
    if pedido == "estado" { println!("{{\"janela\":false}}"); return 0 }
    match janela(&destino, draco) { Ok(()) => 0, Err(e) => { eprintln!("simba-barra configuracoes: {e}"); 1 } }
}

enum Msg { Abrir(String), Fechar, Estado(UnixStream) }

struct Cfg {
    registro: RegistryState, assentos: SeatState, saidas: OutputState, shm: Shm, _comp: CompositorState, _xdg: XdgShell,
    qh: QueueHandle<Cfg>, laco: LoopHandle<'static, Cfg>,
    janela: Window, assento: Option<wl_seat::WlSeat>, teclado: Option<wl_keyboard::WlKeyboard>, ponteiro: Option<wl_pointer::WlPointer>, mods: Modifiers,
    /// a janela é a do Draco: sem barra lateral, abas nem moldura própria
    draco: bool,
    vista: crate::escala::Vista, w: u32, h: u32, esc: f32, pool: Option<SlotPool>, pronta: bool, sujo: bool, esperando: bool, maximizada: bool, fim: bool,
    letras: &'static Letras, imagens: Imagens, tema: Tema,
    pagina_id: String, pagina: Box<dyn Pagina>, rolo: f32, total: f32, entrada: Entrada, mem: Memoria, serie: u32, busca: String,
    lateral_rolo: f32, perfil: (String, String), timer: Option<(RegistrationToken, Instant)>,
    /// pedaços que se mexem sozinhos sobre o último quadro inteiro, guardado só enquanto existe algum
    vivos: Vec<Vivo>, base: Option<tiny_skia::Pixmap>, vivo_sujo: bool, vivo_timer: bool,
    /// quando o último quadro foi mandado; a página é avisada se o compositor parar de mostrá-la
    enviado: Instant, pausada: bool, troca: Instant, fonte: String, lateral_antes: f32,
}
/// Quem é a fonte do sistema agora (para saber se mudou).
fn fonte_atual() -> String { dados::saida(&["fc-match", "-f", "%{file}%{index}", "monospace"]) }
enum Mudou { Tema, Tudo, Foto }

fn janela(pagina: &str, draco: bool) -> Result<(), Box<dyn std::error::Error>> {
    let con = Connection::connect_to_env()?;
    let (globais, fila) = registry_queue_init::<Cfg>(&con)?;
    let qh = fila.handle();
    let mut laco: EventLoop<'static, Cfg> = EventLoop::try_new()?;
    let lh = laco.handle();
    WaylandSource::new(con, fila).insert(lh.clone())?;
    let comp = CompositorState::bind(&globais, &qh)?;
    let xdg = XdgShell::bind(&globais, &qh)?;
    let sup = comp.create_surface(&qh);
    let janela = xdg.create_window(sup, WindowDecorations::RequestClient, &qh);
    // o config.py do Draco acha a janela por este título para voltar a ela depois do login
    janela.set_title(if draco { t("Draco") } else { t("Configurações") });
    janela.set_app_id(if draco { "com.simba.Draco" } else { "com.simba.Configuracoes" });
    janela.set_min_size(Some((560, if draco { 440 } else { 420 })));
    if draco { janela.set_maximized() }
    let vista = crate::escala::Fina::nova(&globais, &qh).vista(janela.wl_surface(), &qh);
    janela.commit();
    // acordar(): resultado de tarefa em segundo plano pede um quadro
    let (pg, fonte) = ping::make_ping()?;
    lh.insert_source(fonte, |_, _, c: &mut Cfg| c.sujo = true)?;
    kit::ao_acordar(move || pg.ping());
    let (pg, fonte) = ping::make_ping()?;
    lh.insert_source(fonte, |_, _, c: &mut Cfg| c.vivo_sujo = true)?;
    kit::ao_mexer(move || pg.ping());
    let (tx, rx) = channel::channel::<Msg>();
    lh.insert_source(rx, |e, _, c: &mut Cfg| if let channel::Event::Msg(m) = e { c.receber(m) })?;
    let _ = std::fs::remove_file(soquete(draco));
    let l = UnixListener::bind(soquete(draco))?;
    std::thread::spawn(move || for s in l.incoming().flatten() {
        let mut linha = String::new();
        let _ = BufReader::new(&s).read_line(&mut linha);
        let mut p = linha.trim().splitn(2, ' ');
        let m = match (p.next(), p.next()) { (Some("abrir"), Some(x)) => Msg::Abrir(x.into()), (Some("fechar"), _) => Msg::Fechar, _ => Msg::Estado(s) };
        let _ = tx.send(m);
    });
    let letras: &'static Letras = Box::leak(Box::new(Letras::abrir("monospace")));
    let perfil = perfil();
    let mut c = Cfg {
        registro: RegistryState::new(&globais), assentos: SeatState::new(&globais, &qh), saidas: OutputState::new(&globais, &qh), shm: Shm::bind(&globais, &qh)?, _comp: comp, _xdg: xdg,
        qh, laco: lh, janela, assento: None, teclado: None, ponteiro: None, mods: Modifiers::default(),
        draco, vista, w: if draco { 1180 } else { 1120 }, h: 760, esc: 1.0, pool: None, pronta: false, sujo: true, esperando: false, maximizada: false, fim: false,
        letras, imagens: Imagens::default(), tema: Tema::ler(), pagina_id: String::new(), pagina: if draco { paginas::draco::nova() } else { paginas::nova("inicio") }, rolo: 0.0, total: 0.0,
        entrada: Entrada::default(), mem: Memoria::default(), serie: 0, busca: String::new(), lateral_rolo: 0.0, perfil, timer: None,
        vivos: vec![], base: None, vivo_sujo: false, vivo_timer: false, enviado: Instant::now(), pausada: false, troca: Instant::now() - Duration::from_secs(9), fonte: fonte_atual(), lateral_antes: 0.0,
    };
    c.abrir(pagina);
    // tema, fonte, cantos, animações e foto mudam com o resto do sistema
    let (tx2, rx2) = channel::channel::<Mudou>();
    c.laco.insert_source(rx2, |e, _, c: &mut Cfg| if let channel::Event::Msg(m) = e { c.mudou(m) })?;
    let tx3 = tx2.clone();
    kit::ao_mudar_tema(move || { let _ = tx3.send(Mudou::Tudo); });
    // o compositor releu a configuração (cantos e animações podem ter mudado por fora)
    let tx3 = tx2.clone();
    std::thread::spawn(move || crate::compositor::ouvir_linhas(|l| if l.starts_with("configreloaded") { let _ = tx3.send(Mudou::Tema); }));
    dados::vigiar(vec![dados::estado().join("simba/current"), dados::config().join("fontconfig"), dados::config(), dados::casa()], move |i, n| {
        let m = match (i, n.as_str()) { (0, "theme.name" | "theme") => Mudou::Tema, (1, _) | (2, "fontconfig") => Mudou::Tudo, (3, ".face") => Mudou::Foto, _ => return };
        let _ = tx2.send(m);
    });
    while !c.fim {
        laco.dispatch(None, &mut c)?;
        c.pintar();
    }
    let _ = std::fs::remove_file(soquete(draco));
    Ok(())
}

/// (nome completo, linha sob o nome)
fn perfil() -> (String, String) {
    let u = std::env::var("USER").unwrap_or_default();
    let nome = dados::saida(&["getent", "passwd", &u]).split(':').nth(4).and_then(|g| g.split(',').next()).map(str::trim).filter(|g| !g.is_empty()).map(String::from)
        .unwrap_or_else(|| { let mut c = u.chars(); c.next().map(|p| p.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() });
    let versao = dados::saida(&["simba-version"]).lines().next().unwrap_or("").trim().to_string();
    let versao = versao.rsplit_once('-').filter(|(_, n)| n.chars().all(|c| c.is_ascii_digit())).map_or(versao.clone(), |(v, _)| v.to_string());
    let tema = std::fs::read_to_string(dados::estado().join("simba/current/theme.name")).unwrap_or_default();
    let tema = match tema.trim() { "white" => dados::t("Claro"), "black" => dados::t("Escuro"), o => o.to_string() };
    (nome, format!("Simba OS {versao} · {tema}"))
}

impl Cfg {
    fn receber(&mut self, m: Msg) {
        match m {
            Msg::Abrir(p) => {
                self.abrir(&p);
                let draco = self.draco;
                std::thread::spawn(move || crate::compositor::despachar(if draco { "simba.dsp.focus({ window = \"class:com.simba.Draco\" })" } else { "simba.dsp.focus({ window = \"class:com.simba.Configuracoes\" })" }));
            }
            Msg::Fechar => self.fim = true,
            Msg::Estado(mut s) => { let _ = s.write_all(format!("{{\"janela\":true,\"pagina\":\"{}\",\"rolagem\":{},\"altura\":{},\"destaque\":{}}}\n", self.pagina_id, self.rolo, self.total, self.mem.destaque.as_ref().is_some_and(|d| d.achado.is_some())).as_bytes()); }
        }
    }
    fn ir(&mut self, id: &str) {
        let id = paginas::info(id).id;
        if id != self.pagina_id {
            if !self.pagina_id.is_empty() { self.troca = Instant::now() }
            self.pagina = paginas::nova(id);
            self.pagina_id = id.into();
            self.rolo = 0.0;
            // as peças da moldura (abas, lateral) seguem animando
            let mut anims = std::mem::take(&mut self.mem.anims);
            anims.retain(|k, _| k.0 & 0x8000 == 0);
            self.mem = Memoria { anims, ..Default::default() };
        }
        self.busca.clear();
        self.sujo = true;
    }
    /// "página [chave]": abre a página e, com a chave, rola até a linha e a destaca.
    fn abrir(&mut self, destino: &str) {
        let mut p = destino.split_whitespace();
        if self.draco { self.pagina_id = "draco".into(); self.pagina.abrir_em(p.nth(1).unwrap_or("")); self.sujo = true; return }
        // achado pela busca: abre a janela do Draco naquela parte
        if destino.starts_with("draco") { let mut c = vec!["configuracoes"]; c.extend(p); return dados::soltar(&c) }
        self.ir(p.next().unwrap_or("inicio"));
        self.mem.destaque = p.next().map(|c| {
            let alvo = busca::item(c).map_or("", |i| i.5);
            let alvo = match alvo.strip_prefix('#') { Some(a) => format!("#{}", t(a)), None if alvo.is_empty() => String::new(), None => t(alvo) };
            Destaque { chave: c.into(), alvo, desde: Instant::now(), achado: None, rolado: None }
        });
    }
    fn mudou(&mut self, m: Mudou) {
        if let Mudou::Foto = m { self.imagens.esquecer_de(&dados::casa().join(".face").to_string_lossy()); self.perfil = perfil() }
        else { self.tema = Tema::ler() }
        if let Mudou::Tema = m { self.perfil = perfil() }
        if let Mudou::Tudo = m {
            let f = fonte_atual();
            // a anterior fica na memória (só as páginas usadas do arquivo): trocar de fonte é raro
            if !f.is_empty() && f != self.fonte { self.fonte = f; self.letras = Box::leak(Box::new(Letras::abrir("monospace"))) }
        }
        self.sujo = true;
    }
    fn tecla(&mut self, e: KeyEvent) {
        let ctrl = self.mods.ctrl;
        if !self.draco && ctrl && matches!(e.keysym, Keysym::Page_Up | Keysym::Page_Down) {
            let i = PAGINAS.iter().position(|p| p.id == self.pagina_id).unwrap_or(0) + PAGINAS.len();
            let n = (if e.keysym == Keysym::Page_Up { i - 1 } else { i + 1 }) % PAGINAS.len();
            return self.ir(PAGINAS[n].id);
        }
        if !self.draco && ctrl && matches!(e.keysym, Keysym::f | Keysym::F | Keysym::k | Keysym::K) { self.mem.foco = Some("busca".into()); self.sujo = true; return }
        if ctrl && matches!(e.keysym, Keysym::w | Keysym::W | Keysym::q | Keysym::Q) { self.fim = true; return }
        if self.mem.foco.is_none() && self.mem.aberta.is_none() {
            let passo = match e.keysym { Keysym::Down => 48.0, Keysym::Up => -48.0, Keysym::Page_Down => self.h as f32 * 0.8, Keysym::Page_Up => -(self.h as f32) * 0.8, Keysym::Home => -1e5, Keysym::End => 1e5, _ => 0.0 };
            if passo != 0.0 { self.mem.rolar = None; self.rolo += passo; self.sujo = true; return }
        }
        self.entrada.teclas.push(Tecla { sym: e.keysym, texto: e.utf8, ctrl, shift: self.mods.shift });
        self.sujo = true;
    }

    // ── desenho ─────────────────────────────────────────────────────────────
    fn pintar(&mut self) {
        if !self.pronta || self.w == 0 { return }
        if self.esperando {
            // minimizada ou noutra área de trabalho: o compositor não pede quadros e a página descansa
            if !self.pausada && (self.sujo || self.vivo_sujo) && self.enviado.elapsed() > Duration::from_secs(1) { self.pausada = true; self.pagina.pausar() }
            return;
        }
        if self.pausada { self.pausada = false; self.sujo = true }
        if !self.sujo { if self.vivo_sujo { self.mexer() } return }
        for _ in 0..4 {
            let (de_novo, em, anima) = self.quadro();
            // o que foi tocado já foi entregue
            (self.entrada.desceu, self.entrada.soltou, self.entrada.direito) = (None, None, None);
            self.entrada.teclas.clear();
            if let Some(d) = em { self.agendar(d) }
            // em movimento: outro quadro assim que o compositor mostrar este
            if anima { self.sujo = true }
            if !de_novo { break }
        }
        if !self.vivos.is_empty() { self.agendar_vivos() }
    }
    fn agendar(&mut self, d: Duration) {
        let quando = Instant::now() + d;
        if self.timer.as_ref().is_some_and(|t| t.1 <= quando) { return }
        if let Some((t, _)) = self.timer.take() { self.laco.remove(t) }
        self.timer = self.laco.insert_source(Timer::from_duration(d), |_, _, c: &mut Cfg| { c.timer = None; c.sujo = true; TimeoutAction::Drop }).ok().map(|t| (t, quando));
    }
    fn agendar_vivos(&mut self) {
        if self.vivo_timer { return }
        self.vivo_timer = self.laco.insert_source(Timer::from_duration(Duration::from_millis(50)), |_, _, c: &mut Cfg| { c.vivo_timer = false; c.vivo_sujo = true; TimeoutAction::Drop }).is_ok();
    }
    /// Só os pedaços vivos, por cima do último quadro.
    fn mexer(&mut self) {
        self.vivo_sujo = false;
        if self.vivos.is_empty() { return }
        // com lista ou aviso por cima, o quadro inteiro cuida da ordem
        if self.mem.aberta.is_some() || self.mem.aviso.is_some() { self.sujo = true; return self.pintar() }
        let (Some(pm), Some(pool)) = (self.base.take(), &mut self.pool) else { return };
        let (w, h, e) = (pm.width() as i32, pm.height() as i32, self.esc);
        let mut tela = Tela { pm, esc: e, letras: self.letras, imagens: &mut self.imagens, corte: None };
        let mut muda = false;
        for v in &self.vivos { muda |= v.pintar(&mut tela, self.tema.animacoes) }
        let pm = tela.pm;
        if let Ok((b, buf)) = pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) {
            copiar(buf, pm.data());
            let ws = self.janela.wl_surface();
            for v in &self.vivos { let r = v.r.dentro(-2.0); ws.damage_buffer((r.x * e) as i32, (r.y * e) as i32, (r.w * e).ceil() as i32 + 1, (r.h * e).ceil() as i32 + 1) }
            ws.frame(&self.qh, smithay_client_toolkit::compositor::FrameCallbackData(ws.clone()));
            if b.attach_to(ws).is_ok() { self.janela.commit(); self.esperando = true; self.enviado = Instant::now() }
        }
        self.base = Some(pm);
        if muda { self.agendar_vivos() }
    }
    /// Desenha a janela inteira; devolve (precisa de outro quadro já, pedir quadro depois de).
    fn quadro(&mut self) -> (bool, Option<Duration>, bool) {
        let (w, h, e) = (crate::escala::px(self.w, self.esc), crate::escala::px(self.h, self.esc), self.esc);
        if self.pool.as_ref().is_some_and(|p| p.len() < (w * h * 4) as usize) { self.pool = None }
        if self.pool.is_none() { self.pool = SlotPool::new((w * h * 4) as usize, &self.shm).ok() }
        let Some(pool) = &mut self.pool else { return (false, None, false) };
        let Ok((b, buf)) = pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return (false, None, false) };
        let Some(pm) = tiny_skia::Pixmap::new(w as u32, h as u32) else { return (false, None, false) };
        self.vivos.clear();
        self.vivo_sujo = false;
        let mut tela = Tela { pm, esc: e, letras: self.letras, imagens: &mut self.imagens, corte: None };
        let (lw, lh) = (self.w as f32, self.h as f32);
        let c = self.tema;
        let raio = if self.maximizada { 0.0 } else { c.raio_grande.min(12.0) };
        tela.caixa(ret(0.0, 0.0, lw, lh), raio, c.fundo);
        let compacta = lw < 880.0;
        let lat = if self.draco { self.pagina.lateral(lw) } else if compacta { 68.0 } else { LATERAL };
        let mut k = Kit { t: &mut tela, c, e: &self.entrada, m: &mut self.mem, x: 0.0, w: lat, y: 0.0, vista: ret(0.0, 0.0, lw, lh), de_novo: false, em: None, anima: false, vivos: &mut self.vivos, rolo: None, cartao: None };
        // ── barra lateral ──
        let mut ir: Option<String> = None;
        let mut enter = false;
        if self.draco && lat > 0.0 {
            k.t.caixa(ret(0.0, 0.0, lat, lh), raio, c.lateral);
            k.t.caixa(ret(lat - 1.0, 0.0, 1.0, lh), 0.0, c.linha);
            self.pagina.menu(&mut k, ret(0.0, 0.0, lat, lh));
        }
        if !self.draco {
            k.t.caixa(ret(0.0, 0.0, lat, lh), 0.0, c.lateral);
            k.t.caixa(ret(lat - 1.0, 0.0, 1.0, lh), 0.0, c.linha);
            let (nome, linha) = &self.perfil;
            let a = ret(if compacta { 14.0 } else { 16.0 }, 18.0, if compacta { 40.0 } else { 48.0 }, if compacta { 40.0 } else { 48.0 });
            let face = dados::casa().join(".face");
            if !(face.exists() && k.t.redonda(&face.to_string_lossy(), a)) {
                k.t.caixa(a, a.w / 2.0, c.superficie_max);
                let ini: String = nome.chars().next().map(|x| x.to_uppercase().collect()).unwrap_or_default();
                k.t.texto(&ini, 20.0, true, c.texto, a, Al::Meio);
            }
            if !compacta {
                k.t.texto(nome, T_SUBTITULO + 1.0, true, c.texto, ret(76.0, 22.0, lat - 90.0, 20.0), Al::Esq);
                k.t.texto(linha, T_LEGENDA, false, c.texto3, ret(76.0, 44.0, lat - 90.0, 16.0), Al::Esq);
                let b = ret(14.0, 80.0, lat - 28.0, 34.0);
                let mut s = std::mem::take(&mut self.busca);
                enter = k.campo_com("busca", b, &mut s, &t("Localizar configuração"), false, icones::MAGNIFY);
                if s.is_empty() && k.m.foco.as_deref() != Some("busca") { k.t.texto(&t("Ctrl F"), T_LEGENDA - 1.0, false, c.texto3, ret(b.dir() - 60.0, b.y, 50.0, b.h), Al::Dir); }
                if !s.is_empty() && k.m.foco.as_deref() != Some("busca") && s.trim().is_empty() { s.clear() }
                self.busca = s;
            }
            // grupos
            let topo = if compacta { 74.0 } else { 128.0 };
            k.t.corte = Some(ret(0.0, topo, lat, lh - topo));
            let atual = paginas::info(&self.pagina_id).grupo;
            // a seleção estica: a ponta da frente chega antes da de trás
            let na = GRUPOS.iter().position(|g| g.0 == atual).unwrap_or(0) as f32 * 35.0;
            let lugar = ret(-7.0, topo, 0.0, 0.0);
            let desce = k.m.anims.contains_key(&(20, -7, topo as i32)) && na > self.lateral_antes;
            let ponta = k.animar(20, lugar, na, if desce { LENTO } else { MEDIO }, Curva::Quart);
            let cauda = k.animar(21, lugar, na + 34.0, if desce { MEDIO } else { LENTO }, Curva::Quart);
            if !k.anima { self.lateral_antes = na }
            let rs = ret(if compacta { 10.0 } else { 14.0 }, topo + ponta - self.lateral_rolo, lat - if compacta { 20.0 } else { 28.0 }, (cauda - ponta).max(0.0));
            k.t.caixa(rs, c.raio, c.superficie_max);
            k.t.caixa(ret(rs.x, rs.y + (rs.h - 16.0) / 2.0, 3.0, 16.0f32.min(rs.h)), 1.5, c.realce);
            for (i, (gid, titulo, g)) in GRUPOS.iter().enumerate() {
                let r = ret(if compacta { 10.0 } else { 14.0 }, topo + i as f32 * 35.0 - self.lateral_rolo, lat - if compacta { 20.0 } else { 28.0 }, 34.0);
                let sel = *gid == atual;
                let em = k.acender(r);
                if !sel && em > 0.0 { k.t.caixa(r, c.raio, entre(Cor(0, 0, 0, 0), c.hover, em)) }
                let cor = if sel { c.texto } else { c.texto2 };
                if compacta { k.t.simbolo(*g, 17.0, cor, r) } else {
                    k.t.simbolo(*g, 17.0, cor, ret(r.x + 12.0, r.y, 22.0, r.h));
                    k.t.texto(&t(titulo), T_CORPO, sel, cor, ret(r.x + 46.0, r.y, r.w - 52.0, r.h), Al::Esq);
                }
                if k.clicou(r) { ir = PAGINAS.iter().find(|p| p.grupo == *gid).map(|p| p.id.to_string()) }
            }
            k.t.corte = None;
        }
        // ── faixa de título: arrastar move; botões à direita ──
        let area = ret(lat, 0.0, lw - lat, lh);
        let info = paginas::info(&self.pagina_id);
        let grupo = GRUPOS.iter().find(|g| g.0 == info.grupo);
        let no_grupo = PAGINAS.iter().filter(|p| p.grupo == info.grupo).count();
        let migalha = if !self.busca.trim().is_empty() { format!("{}  ›  {}", t("Configurações"), t("Busca")) }
            else if no_grupo > 1 { format!("{}  ›  {}  ›  {}", t("Configurações"), t(grupo.map_or("", |g| g.1)), t(info.titulo)) } else { format!("{}  ›  {}", t("Configurações"), t(info.titulo)) };
        let mut acao_janela = None;
        // ── abas do grupo ──
        let col_w = (area.w - 64.0).min(940.0);
        let col_x = (area.x + (area.w - col_w) / 2.0).round();
        let buscando = !self.busca.trim().is_empty();
        let (alto, baixo) = if self.draco { self.pagina.molduras() } else { (FAIXA, 0.0) };
        let mut topo = alto;
        let com_abas = no_grupo > 1 && !buscando && !self.draco;
        if com_abas { topo += 48.0 }
        // ── a página ──
        let vista = ret(area.x, topo, area.w, lh - topo - baixo);
        k.vista = vista;
        k.t.corte = Some(vista);
        (k.x, k.w) = (col_x, col_w);
        // página nova: sobe 14 px enquanto aparece
        let entra = if c.animacoes && !buscando { let x = (self.troca.elapsed().as_secs_f32() * 5.0).min(1.0); 1.0 - (1.0 - x).powi(3) } else { 1.0 };
        let desce = (14.0 * (1.0 - entra)).round();
        k.rolo = Some(self.rolo - desce);
        k.y = topo + 6.0 - self.rolo + desce;
        if self.draco { self.pagina.desenhar(&mut k) } else if buscando {
            k.texto(&t("Resultados"), T_TITULAO, true, c.texto, ret(col_x, k.y, col_w, 36.0), Al::Esq);
            k.espaco(50.0);
            let achadas = busca::buscar(&self.busca);
            if achadas.is_empty() { k.paragrafo(&format!("{} “{}”.", t("Nada encontrado para"), self.busca.trim()), T_CORPO, c.texto3) }
            else {
                k.cartao("busca", |k| for p in &achadas { if k.linha(p.glifo, &p.titulo, &p.caminho, Controle::Seta) == Resposta::Clicou { ir = Some(format!("{} {}", p.pagina, p.chave)) } });
                if enter { ir = Some(format!("{} {}", achadas[0].pagina, achadas[0].chave)) }
            }
        } else {
            let titulo = Some(self.pagina.titulo()).filter(|s| !s.is_empty()).unwrap_or_else(|| t(info.titulo));
            k.texto(&titulo, T_TITULAO, true, c.texto, ret(col_x, k.y, col_w, 36.0), Al::Esq);
            k.espaco(38.0);
            let sub = self.pagina.subtitulo();
            if !sub.is_empty() { k.paragrafo(&sub, T_CORPO, c.texto3) }
            k.espaco(14.0);
            self.pagina.desenhar(&mut k);
        }
        let fim = k.y + self.rolo - desce;
        k.rolo = None;
        if entra < 1.0 { k.t.caixa(vista, 0.0, c.fundo.alfa(1.0 - entra)); k.anima = true }
        k.t.corte = None;
        k.vista = ret(0.0, 0.0, lw, lh);
        if self.draco && baixo > 0.0 {
            // cabeçalho e rodapé ficam parados, com o conteúdo passando por trás
            let (a, b) = (ret(0.0, 0.0, lw, topo), ret(0.0, lh - baixo, lw, baixo));
            k.t.caixa(a, 0.0, c.fundo);
            k.t.caixa(b, 0.0, c.fundo);
            if self.rolo > 2.0 { k.t.caixa(ret(0.0, topo - 1.0, lw, 1.0), 0.0, c.linha) }
            self.pagina.cabecalho(&mut k, a, col_x, col_w);
            self.pagina.rodape(&mut k, b, col_x, col_w);
        }
        {
        // título e abas por cima da página: o que rolou para lá some atrás deles
        if !self.draco || baixo == 0.0 { k.t.caixa(ret(col_x - 6.0, 1.0, col_w + 12.0, topo - 1.0), 0.0, c.fundo) }
        if !self.draco { k.t.texto(&migalha, T_LEGENDA + 1.0, false, c.texto3, ret(area.x + 20.0, 0.0, area.w - 180.0, FAIXA), Al::Esq); }
        for (i, (a, g)) in [("min", icones::MINUS), ("max", if self.maximizada { icones::WINDOW_RESTORE } else { icones::WINDOW_MAXIMIZE }), ("fechar", icones::CLOSE)].into_iter().enumerate() {
            let r = ret(lw - (3 - i) as f32 * 46.0, 0.0, 46.0, 32.0);
            let fecha = a == "fechar";
            let (em, ap) = (k.sobre(r), k.apertando(r));
            if em || ap { k.t.caixa(r, 0.0, if fecha { if ap { Cor(0xb3, 0x26, 0x1a, 255) } else { Cor(0xc4, 0x2b, 0x1c, 255) } } else if ap { c.pressionado } else { c.hover }) }
            k.t.simbolo(g, 14.0, if fecha && em { Cor(255, 255, 255, 255) } else { c.texto2 }, r);
            if k.clicou(r) { acao_janela = Some(a) }
        }
        }
        if com_abas {
            let abas: Vec<&paginas::Info> = PAGINAS.iter().filter(|p| p.grupo == info.grupo).collect();
            let mut nomes: Vec<String> = abas.iter().map(|p| com_icone(p.glifo, &t(if p.aba.is_empty() { p.titulo } else { p.aba }))).collect();
            // janela estreita: sem os ícones cabe mais
            if k.largura_segmentado(&nomes.iter().map(String::as_str).collect::<Vec<_>>()) > col_w { for n in &mut nomes { *n = n[4..].trim_start().to_string() } }
            let refs: Vec<&str> = nomes.iter().map(String::as_str).collect();
            let largura = k.largura_segmentado(&refs);
            let atual = abas.iter().position(|p| p.id == info.id).unwrap_or(0);
            if let Some(n) = k.segmentado_em(ret(col_x + 2.0, FAIXA + 8.0, largura.min(col_w), 36.0), &refs, atual) { ir = Some(abas[n].id.into()) }
        }
        // barra de rolagem
        let total = fim - topo + if self.draco { 20.0 } else { 40.0 };
        let max = (total - vista.h).max(0.0);
        if total > vista.h {
            let a = (vista.h * vista.h / total).max(30.0);
            k.t.caixa(ret(lw - 7.0, vista.y + (vista.h - a) * (self.rolo / max).clamp(0.0, 1.0), 4.0, a), 2.0, c.texto3.alfa(0.4));
        }
        k.vista = ret(0.0, 0.0, lw, lh);
        k.desenhar_lista(ret(0.0, 0.0, lw, lh));
        // aviso no rodapé (Navegacao.confirmar)
        if let Some((s, g, quando)) = k.m.aviso.clone() {
            let idade = quando.elapsed().as_millis() as f32;
            if idade > 2600.0 { k.m.aviso = None } else {
                let a = (idade / 150.0).min(1.0).min((2600.0 - idade) / 300.0).clamp(0.0, 1.0);
                let tw = k.largura(&s, T_CORPO, false) + 60.0;
                let r = ret(area.x + (area.w - tw) / 2.0, lh - 64.0 + (1.0 - a) * 12.0, tw, 40.0);
                k.t.caixa(r, c.raio_grande, c.superficie_max.alfa(a));
                k.t.borda(r, c.raio_grande, c.linha_forte.alfa(a));
                k.t.simbolo(g, 16.0, c.realce.alfa(a), ret(r.x + 12.0, r.y, 22.0, r.h));
                k.t.texto(&s, T_CORPO, false, c.texto.alfa(a), ret(r.x + 42.0, r.y, r.w - 50.0, r.h), Al::Esq);
                k.atualizar_em(30);
            }
        }
        if !self.maximizada { k.t.borda(ret(0.0, 0.0, lw, lh), raio, c.linha_forte) }
        // destaque da busca: rola até a linha (e corrige se a página ainda estava chegando); depois esquece
        let mut rolar = None;
        if let Some(d) = &mut k.m.destaque {
            let idade = d.achado.map(|a| a.2.elapsed().as_millis());
            if let (Some((y, faixa, _)), Some(260..=1500)) = (d.achado, idade) {
                let alvo = (y - topo - if faixa { 90.0 } else { vista.h / 3.0 }).clamp(0.0, (fim - topo + 40.0 - vista.h).max(0.0)).round();
                if d.rolado.is_none_or(|r| (r - self.rolo).abs() < 1.0) && (alvo - self.rolo).abs() >= 1.0 { rolar = Some(alvo) }
                d.rolado = Some(rolar.unwrap_or(self.rolo));
            }
            if idade.unwrap_or(0) > 2500 || (idade.is_none() && d.desde.elapsed().as_secs() >= 5) { k.m.destaque = None } else { k.atualizar_em(60) }
        }
        // rolagem pedida pela página: um pedaço por quadro (a pessoa rolar cancela)
        if let Some(r) = k.m.rolar {
            let alvo = r.min(max);
            let falta = alvo - self.rolo;
            if !c.animacoes || falta.abs() < 1.0 { if !k.anima { k.m.rolar = None } rolar = Some(alvo) } else { rolar = Some(self.rolo + falta * 0.28); k.anima = true }
        }
        if std::mem::take(&mut k.m.fechar) { self.fim = true }
        if std::mem::take(&mut k.m.topo) { rolar = Some(0.0); k.m.rolar = None }
        let anda = k.m.rolar.is_some();
        let (de_novo, em, anima) = (k.de_novo || (rolar.is_some() && !anda), k.em, k.anima || anda);
        let pm = tela.pm;
        copiar(buf, pm.data());
        let ws = self.janela.wl_surface();
        self.vista.aplicar(ws, self.w, self.h, e);
        ws.damage_buffer(0, 0, w, h);
        ws.frame(&self.qh, smithay_client_toolkit::compositor::FrameCallbackData(ws.clone()));
        if b.attach_to(ws).is_ok() { self.janela.commit() }
        (self.sujo, self.esperando, self.enviado) = (false, true, Instant::now());
        self.base = (!self.vivos.is_empty()).then_some(pm);
        self.total = total;
        if let Some(r) = rolar { self.rolo = r }
        let novo = self.rolo.clamp(0.0, max);
        let mut de_novo = de_novo;
        if (novo - self.rolo).abs() > 0.5 { self.rolo = novo; de_novo = true }
        if let Some(p) = ir { self.abrir(&p); de_novo = true }
        if let Some(a) = acao_janela {
            match a { "min" => self.janela.set_minimized(), "max" => if self.maximizada { self.janela.unset_maximized() } else { self.janela.set_maximized() }, _ => self.fim = true }
        }
        if de_novo { self.esperando = false; self.sujo = true }
        (de_novo, em, anima)
    }

    fn mouse(&mut self, e: &PointerEvent) {
        let p = (e.position.0 as f32, e.position.1 as f32);
        self.entrada.mouse = Some(p);
        match e.kind {
            PointerEventKind::Leave { .. } => { self.entrada.mouse = None; self.entrada.apertado = false }
            PointerEventKind::Press { button, serial, .. } => {
                self.serie = serial;
                // borda: redimensionar; faixa de título vazia: mover
                if button == ESQ && !self.maximizada {
                    if let Some(b) = self.borda(p) { if let Some(s) = &self.assento { self.janela.resize(s, serial, b) } return }
                }
                if button == ESQ && p.1 < FAIXA && p.0 > self.lateral() && p.0 < self.w as f32 - 140.0 && self.mem.aberta.is_none() {
                    if let Some(s) = &self.assento { self.janela.move_(s, serial) }
                    return;
                }
                if button == ESQ { self.entrada.apertado = true; self.entrada.desceu = Some(p); self.mem.inicio_aperto = Some(p) }
                if button == DIR { self.entrada.direito = Some(p) }
            }
            PointerEventKind::Release { button, .. } => if button == ESQ { self.entrada.apertado = false; self.entrada.soltou = Some(p) },
            PointerEventKind::Axis { vertical, .. } => {
                let v = if vertical.absolute != 0.0 { vertical.absolute as f32 } else { vertical.discrete as f32 * 48.0 };
                if let Some(l) = &mut self.mem.aberta { l.rolo += v }
                else if let Some(i) = self.mem.interna.as_mut().filter(|i| i.2 > 0.0 && i.0.tem(p)) { i.1 = (i.1 + v).clamp(0.0, i.2) }
                else if p.0 < self.lateral() && !self.draco { self.lateral_rolo = (self.lateral_rolo + v).clamp(0.0, (GRUPOS.len() as f32 * 35.0 + 140.0 - self.h as f32).max(0.0)) } else { self.mem.rolar = None; self.rolo += v }
            }
            _ => {}
        }
        self.sujo = true;
    }
    fn lateral(&self) -> f32 { if self.draco { self.pagina.lateral(self.w as f32) } else if (self.w as f32) < 880.0 { 68.0 } else { LATERAL } }
    fn borda(&self, (x, y): (f32, f32)) -> Option<ResizeEdge> {
        let (w, h, m) = (self.w as f32, self.h as f32, 6.0);
        let (l, r, t, b) = (x < m, x > w - m, y < m, y > h - m);
        Some(match (l, r, t, b) {
            (true, _, true, _) => ResizeEdge::TopLeft, (_, true, true, _) => ResizeEdge::TopRight, (true, _, _, true) => ResizeEdge::BottomLeft, (_, true, _, true) => ResizeEdge::BottomRight,
            (true, ..) => ResizeEdge::Left, (_, true, ..) => ResizeEdge::Right, (_, _, true, _) => ResizeEdge::Top, (.., true) => ResizeEdge::Bottom, _ => return None,
        })
    }
}
impl WindowHandler for Cfg {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) { self.fim = true }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window, c: WindowConfigure, _: u32) {
        let n = (c.new_size.0.map_or(self.w, |x| x.get()), c.new_size.1.map_or(self.h, |x| x.get()));
        if n != (self.w, self.h) { (self.w, self.h) = n; self.pool = None }
        self.maximizada = c.is_maximized();
        (self.pronta, self.sujo, self.esperando) = (true, true, false);
    }
}
impl crate::escala::ComEscala for Cfg {
    fn escala(&mut self, _: &wl_surface::WlSurface, n: f32) { if self.esc != n { self.esc = n; self.pool = None; self.sujo = true } }
}
impl CompositorHandler for Cfg {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, n: i32) { if !self.vista.fina() && self.esc != n as f32 { self.esc = n.max(1) as f32; self.pool = None; self.sujo = true } }
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) { self.esperando = false }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}
impl OutputHandler for Cfg {
    fn output_state(&mut self) -> &mut OutputState { &mut self.saidas }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}
impl SeatHandler for Cfg {
    fn seat_state(&mut self) -> &mut SeatState { &mut self.assentos }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, s: wl_seat::WlSeat) { self.assento.get_or_insert(s); }
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, s: wl_seat::WlSeat, c: Capability) {
        self.assento.get_or_insert(s.clone());
        if c == Capability::Keyboard && self.teclado.is_none() { self.teclado = self.assentos.get_keyboard(qh, &s, None).ok() }
        if c == Capability::Pointer && self.ponteiro.is_none() { self.ponteiro = self.assentos.get_pointer(qh, &s).ok() }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, c: Capability) {
        if c == Capability::Keyboard { if let Some(k) = self.teclado.take() { k.release() } }
        if c == Capability::Pointer { if let Some(p) = self.ponteiro.take() { p.release() } }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}
impl KeyboardHandler for Cfg {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32, _: &[u32], _: &[Keysym]) {}
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32) {}
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, e: KeyEvent) { self.tecla(e) }
    fn repeat_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, e: KeyEvent) { self.tecla(e) }
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, m: Modifiers, _: RawModifiers, _: u32) { self.mods = m }
}
impl PointerHandler for Cfg {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, ev: &[PointerEvent]) { for e in ev { self.mouse(e) } }
}
impl ShmHandler for Cfg { fn shm_state(&mut self) -> &mut Shm { &mut self.shm } }
impl ProvidesRegistryState for Cfg { fn registry(&mut self) -> &mut RegistryState { &mut self.registro } registry_handlers![OutputState, SeatState]; }
delegate_registry!(Cfg);
delegate_dispatch2!(Cfg);
