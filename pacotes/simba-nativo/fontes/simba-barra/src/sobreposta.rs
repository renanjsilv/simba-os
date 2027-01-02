//! Base das telas passageiras (projetar, lembrete, seletor de imagens, cortina…): cada uma é um processo
//! curto que abre por cima de tudo e some ao terminar, então não custa memória quando não está em uso.
//! Uma só de cada por sessão: chamar de novo manda o pedido para a que já está aberta.

use crate::{gpu::{Gpu, Quadro}, dados, compositor, janela::*, tela::*, ui::*};
use smithay_client_toolkit::{
    compositor::{FrameCallbackData, Region},
    dispatch2::Dispatch2,
    reexports::{
        calloop::{channel, EventLoop},
        calloop_wayland_source::WaylandSource,
        client::{globals::registry_queue_init, protocol::{wl_buffer::{self, WlBuffer}, wl_output, wl_surface}, Connection, QueueHandle},
        protocols::wp::{cursor_shape::v1::client::wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1}, linux_dmabuf::zv1::client::{zwp_linux_buffer_params_v1::{Flags, ZwpLinuxBufferParamsV1 as Params}, zwp_linux_dmabuf_v1::{self as dmabuf, ZwpLinuxDmabufV1 as Dmabuf}}},
    },
    seat::{keyboard::{KeyEvent, Modifiers}, pointer::{cursor_shape::CursorShapeManager, PointerEvent, PointerEventKind}},
    shell::{wlr_layer::{Anchor, KeyboardInteractivity, Layer}, WaylandSurface},
};
use std::{io::{Read, Write}, collections::HashSet, sync::{atomic::{AtomicBool, Ordering::Relaxed}, Arc, Mutex}, os::{fd::{AsFd, AsRawFd}, unix::net::{UnixListener, UnixStream}}, path::PathBuf, time::{Duration, Instant}};

/// Tela que está sendo desenhada.
pub struct Onde<'a> { pub w: f32, pub h: f32, pub nome: &'a str }
pub trait Cena {
    fn desenhar(&mut self, ui: &mut Ui, o: &Onde);
    fn tecla(&mut self, _e: &KeyEvent, _m: &Modifiers) {}
    /// Clique solto na mesma área em que foi apertado; `None` é fora de tudo.
    fn clique(&mut self, _a: Option<Acao>) {}
    /// Todo movimento e botão do mouse, no lugar da tela `nome` (botão e se desceu).
    fn ponteiro(&mut self, _nome: &str, _p: (f32, f32), _botao: Option<(u32, bool)>) {}
    /// O mouse entrou noutra área.
    fn sobre(&mut self, _a: &Acao) {}
    fn roda(&mut self, _v: f32) {}
    /// Redesenha a cada movimento do mouse, não só ao trocar de área.
    fn segue_o_mouse(&self) -> bool { false }
    /// Cursor em cruz, para mirar.
    fn cruz(&self) -> bool { false }
    /// Cursor de mão: tudo o que pega clique é um botão.
    fn mao(&self) -> bool { false }
    /// Pedido de outro `simba-barra <mesma tela>`.
    fn pedido(&mut self, _p: &str) {}
    /// Chamado a cada volta: muda o que depende do tempo e diz quando quer ser chamado de novo (`ZERO` = já, animando).
    fn passo(&mut self) -> Option<Duration> { None }
    /// Nas telas que deixam o clique passar (`mouse: false`), o pedaço que ainda pega clique.
    fn tocavel(&self) -> Option<Ret> { None }
    /// Quem desenha na placa de vídeo recebe a tela já mirada nela, e o quadro vai ao compositor sem cópia.
    fn gpu(&self) -> Option<&'static Gpu> { None }
    /// Diz o código de saída quando acabou.
    fn fim(&self) -> Option<i32>;
}
pub struct Opcoes { pub espaco: &'static str, pub todas: bool, pub teclado: bool, pub mouse: bool, pub camada: Layer, pub surgir: bool,
    /// Canto de baixo à esquerda com este tamanho, em vez da tela inteira.
    pub canto: Option<(u32, u32)>,
    /// Em qual tela; vazio é a que tem o foco.
    pub monitor: String }
impl Opcoes {
    pub fn cheia(espaco: &'static str) -> Opcoes { Opcoes { espaco, todas: false, teclado: true, mouse: true, camada: Layer::Overlay, surgir: true, canto: None, monitor: String::new() } }
}

fn runtime() -> PathBuf { PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or("/tmp".into())) }
/// Auxiliares das Configurações (`tela`, `luz-agenda`…); os testes põem os seus no lugar.
pub fn aux(n: &str) -> String { format!("{}/{n}", std::env::var("SIMBA_AUX").unwrap_or("/usr/share/simba-apps/configuracoes".into())) }

/// Vira o dono desta tela, ou entrega `p` a quem já é. O dono recebe o soquete.
pub fn unica(nome: &str, p: &str) -> Option<UnixListener> {
    let (trava, soq) = (runtime().join(format!("simba-{nome}.trava")), runtime().join(format!("simba-{nome}.sock")));
    let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(trava).ok()?;
    for _ in 0..40 {
        // Seguro: descritor aberto acima; a trava vale até o processo sair
        if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            std::mem::forget(f);
            let _ = std::fs::remove_file(&soq);
            return UnixListener::bind(&soq).ok();
        }
        if UnixStream::connect(&soq).and_then(|mut s| s.write_all(p.as_bytes())).is_ok() { return None }
        std::thread::sleep(Duration::from_millis(25));
    }
    None
}
/// Entrega o pedido só se a tela estiver aberta.
pub fn mandar(nome: &str, p: &str) -> bool { UnixStream::connect(runtime().join(format!("simba-{nome}.sock"))).and_then(|mut s| s.write_all(p.as_bytes())).is_ok() }

/// Quadros da placa de vídeo entregues ao compositor sem passar pela memória comum.
struct Ponte { d: Dmabuf, aceitos: Aceitos, telas: Vec<(Quadro, WlBuffer, Arc<AtomicBool>)>, pm: Option<tiny_skia::Pixmap> }
type Aceitos = Arc<Mutex<HashSet<(u32, u64)>>>;
struct Formatos(Aceitos);
struct Usado(Arc<AtomicBool>);
struct Calado;
impl Dispatch2<Dmabuf, Janela> for Formatos {
    fn event(&self, _: &mut Janela, _: &Dmabuf, e: dmabuf::Event, _: &Connection, _: &QueueHandle<Janela>) {
        if let dmabuf::Event::Modifier { format, modifier_hi, modifier_lo } = e { self.0.lock().unwrap().insert((format, (modifier_hi as u64) << 32 | modifier_lo as u64)); }
    }
}
impl Dispatch2<Params, Janela> for Calado { fn event(&self, _: &mut Janela, _: &Params, _: <Params as smithay_client_toolkit::reexports::client::Proxy>::Event, _: &Connection, _: &QueueHandle<Janela>) {} }
impl Dispatch2<WlBuffer, Janela> for Usado { fn event(&self, _: &mut Janela, _: &WlBuffer, e: wl_buffer::Event, _: &Connection, _: &QueueHandle<Janela>) { if let wl_buffer::Event::Release = e { self.0.store(false, Relaxed) } } }
/// O compositor já recusou um quadro da placa neste processo: daqui em diante, só memória comum.
pub static SEM_PONTE: AtomicBool = AtomicBool::new(false);
impl Ponte {
    /// Uma tela livre deste tamanho. `Err` = não dá para usar a ponte; `Ok(None)` = as três ainda estão com o compositor.
    fn livre(&mut self, g: &Gpu, qh: &QueueHandle<Janela>, w: i32, h: i32) -> Result<Option<usize>, ()> {
        let mut i = 0;
        while i < self.telas.len() { if (self.telas[i].0.w, self.telas[i].0.h) == (w, h) { i += 1 } else { let (q, b, _) = self.telas.remove(i); b.destroy(); g.soltar(q) } }
        if let Some(i) = self.telas.iter().position(|t| !t.2.load(Relaxed)) { return Ok(Some(i)) }
        if self.telas.len() >= 3 { return Ok(None) }
        let q = g.quadro(w, h).ok_or(())?;
        if !self.aceitos.lock().unwrap().contains(&(q.formato, q.modo)) { g.soltar(q); return Err(()) }
        let p = self.d.create_params(qh, Calado);
        for (i, (fd, ini, passo)) in q.planos.iter().enumerate() { p.add(fd.as_fd(), i as u32, *ini, *passo, (q.modo >> 32) as u32, q.modo as u32) }
        let uso = Arc::new(AtomicBool::new(false));
        let b = p.create_immed(w, h, q.formato, Flags::empty(), qh, Usado(uso.clone()));
        p.destroy();
        self.telas.push((q, b, uso));
        Ok(Some(self.telas.len() - 1))
    }
}

struct Janela {
    ponte: Option<Ponte>,
    formas: Option<CursorShapeManager>, forma: Option<WpCursorShapeDeviceV1>,
    b: Base<Janela>, sups: Vec<(wl_output::WlOutput, String, Sup)>, letras: &'static Letras, imagens: Imagens, tema: dados::Tema,
    cena: Box<dyn Cena>, op: Opcoes, foco: String, nasceu: Option<Instant>, mouse: Option<(wl_surface::WlSurface, (f32, f32))>, aperto: Option<Option<Acao>>, caiu: bool, tocavel: Option<Ret>,
    /// Já houve um quadro com a entrada completa (com a máquina ocupada, ele pode vir depois do tempo da animação).
    surgiu: bool,
}

pub fn rodar(cena: Box<dyn Cena>, op: Opcoes, ouvido: Option<UnixListener>) -> i32 {
    match abrir(cena, op, ouvido) { Ok(c) => c, Err(e) => { eprintln!("simba-barra: {e}"); 2 } }
}
fn abrir(cena: Box<dyn Cena>, op: Opcoes, ouvido: Option<UnixListener>) -> Result<i32, Box<dyn std::error::Error>> {
    let con = Connection::connect_to_env()?;
    let (globais, fila) = registry_queue_init::<Janela>(&con)?;
    let qh = fila.handle();
    let mut laco: EventLoop<'static, Janela> = EventLoop::try_new()?;
    WaylandSource::new(con.clone(), fila).insert(laco.handle())?;
    let (tx, rx) = channel::channel::<String>();
    laco.handle().insert_source(rx, |e, _, j: &mut Janela| if let channel::Event::Msg(p) = e { j.cena.pedido(&p); j.sujar() })?;
    if let Some(l) = ouvido {
        std::thread::spawn(move || for s in l.incoming().flatten() {
            let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
            let mut p = String::new();
            let _ = s.take(1 << 20).read_to_string(&mut p);
            if tx.send(p.trim().into()).is_err() { return }
        });
    }
    let foco = if op.monitor.is_empty() { compositor::Mundo::ler().focado().unwrap_or("").to_string() } else { op.monitor.clone() };
    let ponte = if cena.gpu().is_none() || SEM_PONTE.load(Relaxed) { None } else {
        let a = Aceitos::default();
        globais.bind(&qh, 3..=3, Formatos(a.clone())).ok().map(|d| Ponte { d, aceitos: a, telas: vec![], pm: None })
    };
    let mut j = Janela {
        ponte,
        formas: CursorShapeManager::bind(&globais, &qh).ok(), forma: None,
        b: crate::base!(&globais, &qh), sups: vec![], letras: Box::leak(Box::new(Letras::abrir("monospace"))), imagens: Imagens::default(), tema: dados::Config::ler().tema,
        cena, op, foco, nasceu: None, mouse: None, aperto: None, caiu: false, tocavel: None, surgiu: false,
    };
    let mut relogio = Instant::now();
    loop {
        let espera = j.cena.passo();
        if let Some(c) = j.cena.fim() { j.sups.clear(); let _ = con.flush(); return Ok(c) }
        if j.caiu { return Ok(1) }
        let anima = espera == Some(Duration::ZERO) || j.nasceu.is_some() && !j.surgiu;
        if anima { j.sujar() }
        j.pintar();
        // animando, quem marca o ritmo é o compositor: a volta acorda com o aviso de quadro
        // com espera, só ela redesenha: o aviso de quadro também acorda a volta, e sem a conta tudo correria a 60 por segundo
        let falta = espera.map(|e| e.saturating_sub(relogio.elapsed()));
        laco.dispatch(if anima { Some(Duration::from_millis(50)) } else { falta }, &mut j)?;
        if anima { relogio = Instant::now() } else if espera.is_some_and(|e| relogio.elapsed() >= e) { relogio = Instant::now(); j.sujar() }
    }
}
const SURGE: Duration = Duration::from_millis(160);

impl Janela {
    fn sujar(&mut self) { for (_, _, s) in &mut self.sups { s.sujo = true } }
    fn pintar(&mut self) {
        let t = self.cena.tocavel();
        if !self.op.mouse && t != self.tocavel && !self.sups.is_empty() {
            self.tocavel = t;
            for (_, _, s) in &self.sups { if let Ok(r) = Region::new(&self.b.comp) {
                if let Some(t) = t { r.add(t.x as i32, t.y as i32, t.w as i32, t.h as i32) }
                s.camada.wl_surface().set_input_region(Some(r.wl_region()));
            } }
        }
        for i in 0..self.sups.len() {
            let (_, nome, s) = &mut self.sups[i];
            let o = Onde { w: s.w as f32, h: s.h as f32, nome };
            let m = self.mouse.as_ref().filter(|m| s.e(&m.0)).map(|m| m.1);
            if let (Some(p), Some(g)) = (&mut self.ponte, self.cena.gpu()) {
                if !s.pronta || !s.sujo || s.esperando { continue }
                let (w, h) = (crate::escala::px(s.w, s.esc), crate::escala::px(s.h, s.esc));
                match p.livre(g, &self.b.qh, w, h) {
                    Ok(None) => continue,
                    Ok(Some(k)) => {
                        let Some(pm) = p.pm.take().filter(|q| (q.width() as i32, q.height() as i32) == (w, h)).or_else(|| tiny_skia::Pixmap::new(w as u32, h as u32)) else { continue };
                        let mut t = Tela { pm, esc: s.esc, letras: self.letras, imagens: &mut self.imagens, corte: None };
                        s.zonas.clear();
                        g.mirar(&p.telas[k].0);
                        self.cena.desenhar(&mut Ui { t: &mut t, zonas: &mut s.zonas, mouse: m, apertado: self.aperto.is_some(), c: &self.tema }, &o);
                        g.entregar();
                        p.pm = Some(t.pm);
                        let ws = s.camada.wl_surface();
                        s.vista.aplicar(ws, s.w, s.h, s.esc);
                        ws.damage_buffer(0, 0, w, h);
                        ws.frame(&self.b.qh, FrameCallbackData(ws.clone()));
                        p.telas[k].2.store(true, Relaxed);
                        ws.attach(Some(&p.telas[k].1), 0, 0);
                        s.camada.commit();
                        (s.sujo, s.esperando) = (false, true);
                        continue;
                    }
                    Err(()) => self.ponte = None,
                }
            }
            let (cena, surgiu, surge) = (&mut self.cena, &mut self.surgiu, if self.op.surgir { self.nasceu.map_or(0.0, |q| q.elapsed().as_secs_f32() / SURGE.as_secs_f32()) } else { 1.0 });
            quadro(s, &self.b.shm, &self.b.qh, self.letras, &mut self.imagens, &self.tema, m, self.aperto.is_some(), |ui| {
                cena.desenhar(ui, &o);
                *surgiu = surge >= 1.0;
                if surge < 1.0 { let k = (256.0 * (1.0 - (1.0 - surge).powi(3))) as u16; for p in ui.t.pm.data_mut() { *p = (*p as u16 * k >> 8) as u8 } }
            });
        }
    }
    fn em(&self, s: &wl_surface::WlSurface, p: (f32, f32)) -> Option<Acao> { self.sups.iter().find(|x| x.2.e(s))?.2.em(p).map(|z| z.1.clone()) }
}
impl Cliente for Janela {
    fn base(&mut self) -> &mut Base<Self> { &mut self.b }
    fn sup(&mut self, s: &wl_surface::WlSurface) -> Option<&mut Sup> { self.sups.iter_mut().map(|x| &mut x.2).find(|x| x.e(s)) }
    fn nova_saida(&mut self, o: wl_output::WlOutput) {
        let i = self.b.saidas.info(&o);
        let nome = i.as_ref().and_then(|i| i.name.clone()).unwrap_or_default();
        let esc = i.as_ref().map_or(1, |i| i.scale_factor).max(1) as f32;
        let principal = nome == self.foco || self.foco.is_empty() && self.sups.is_empty();
        if !self.op.todas && !principal { return }
        let c = self.b.camadas.create_layer_surface(&self.b.qh, self.b.comp.create_surface(&self.b.qh), self.op.camada, Some(self.op.espaco), Some(&o));
        match self.op.canto {
            Some((w, h)) => { c.set_anchor(Anchor::BOTTOM | Anchor::LEFT); c.set_margin(0, 0, 40, 40); c.set_size(w, h) }
            None => c.set_anchor(Anchor::all()),
        }
        c.set_exclusive_zone(-1);
        c.set_keyboard_interactivity(if self.op.teclado && principal { KeyboardInteractivity::Exclusive } else { KeyboardInteractivity::None });
        if !self.op.mouse { if let Ok(r) = Region::new(&self.b.comp) { c.wl_surface().set_input_region(Some(r.wl_region())) } }
        c.commit();
        let v = self.b.fina.vista(c.wl_surface(), &self.b.qh);
        self.sups.push((o, nome, Sup::nova(c, v, esc)));
    }
    fn saida_foi(&mut self, o: wl_output::WlOutput) { self.sups.retain(|s| s.0 != o); if self.sups.is_empty() { self.caiu = true } }
    fn fechada(&mut self, s: &wl_surface::WlSurface) { self.sups.retain(|x| !x.2.e(s)); if self.sups.is_empty() { self.caiu = true } }
    fn configurada(&mut self, _: &wl_surface::WlSurface) { self.nasceu.get_or_insert_with(Instant::now); }
    fn tecla(&mut self, e: KeyEvent, _: bool) { let m = self.b.mods; self.cena.tecla(&e, &m); self.sujar() }
    fn mouse(&mut self, e: &PointerEvent) {
        let p = (e.position.0 as f32, e.position.1 as f32);
        if let Some((_, nome, _)) = self.sups.iter().find(|s| s.2.e(&e.surface)) {
            match e.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => self.cena.ponteiro(nome, p, None),
                PointerEventKind::Press { button, .. } => self.cena.ponteiro(nome, p, Some((button, true))),
                PointerEventKind::Release { button, .. } => self.cena.ponteiro(nome, p, Some((button, false))),
                _ => {}
            }
        }
        if let PointerEventKind::Enter { serial } = e.kind {
            if let (None, Some(g), Some(p)) = (&self.forma, &self.formas, &self.b.ponteiro) { self.forma = Some(g.get_shape_device(p, &self.b.qh)) }
            if let Some(f) = &self.forma { f.set_shape(serial, if self.cena.cruz() { Shape::Crosshair } else if self.cena.mao() { Shape::Pointer } else { Shape::Default }) }
        }
        match e.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                let antes = self.mouse.take().and_then(|m| self.em(&m.0, m.1));
                self.mouse = Some((e.surface.clone(), p));
                let a = self.em(&e.surface, p);
                if a != antes { if let Some(a) = &a { self.cena.sobre(a) } self.sujar() } else if self.cena.segue_o_mouse() { self.sujar() }
            }
            PointerEventKind::Leave { .. } => { self.mouse = None; self.sujar() }
            PointerEventKind::Press { button: 0x110, .. } => { self.aperto = Some(self.em(&e.surface, p)); self.sujar() }
            PointerEventKind::Release { button: 0x110, .. } => {
                let a = self.em(&e.surface, p);
                if self.aperto.take() == Some(a.clone()) && a != Some(Acao::Nada) { self.cena.clique(a) }
                self.sujar()
            }
            PointerEventKind::Axis { vertical, .. } => {
                let v = if vertical.value120 != 0 { vertical.value120 as f32 / 120.0 } else if vertical.discrete != 0 { vertical.discrete as f32 } else { vertical.absolute as f32 / 15.0 };
                self.cena.roda(v);
                self.sujar()
            }
            _ => {}
        }
    }
}
crate::cliente!(Janela);
