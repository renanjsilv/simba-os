//! Barra de tarefas e Menu Iniciar do Simba OS.
//! `simba-barra` roda a barra; `simba-barra menu-iniciar|central|wifi|bluetooth|calendario|silencio|colar|emojis|
//! aviso-fechar|avisos-fechar|aviso-abrir|fechar|sair` fala com ela.

mod apps; mod area; mod avisos; #[macro_use] mod janela; mod senha;
mod config;
mod itens;
mod captura;
mod capturar;
mod digitar;
mod marcar;
mod escolher; mod pedir_atalhos; mod estilos;
mod escala;
mod servicos;
mod sobreposta; mod projetar; mod luz; mod midia; mod lembretes; mod imagens; mod cortina; mod casca; mod encaixe; mod draco; mod abrindo; mod gpu; mod roda;
mod sistema; mod bandeja; mod barra; mod bloqueio; mod colar; mod dados; mod digital; mod compositor; mod iniciar; mod ligacoes; mod nuvem; mod paineis; mod tela; mod ui;

use barra::Modelo;
use colar::Colar;
use dados::{soltar, t, Lado};
use estilos::Estilo;
use iniciar::{Achado, Iniciar, Vidro};
use paineis::{Central, Item, Menu};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData, Region},
    delegate_dispatch2, delegate_registry,
    output::{OutputHandler, OutputState},
    reexports::{
        calloop::{channel, timer::{TimeoutAction, Timer}, EventLoop, LoopHandle},
        calloop_wayland_source::WaylandSource,
        client::{globals::registry_queue_init, protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface}, Connection, QueueHandle},
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers}, pointer::{PointerEvent, PointerEventKind, PointerHandler}, Capability, SeatHandler, SeatState},
    shell::{wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure}, WaylandSurface},
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use std::{io::{BufRead, Read, Write}, os::unix::net::{UnixListener, UnixStream}, path::PathBuf, sync::mpsc, time::{Duration, Instant}};
use tela::*;
use ui::*;

pub enum Msg {
    Mundo(compositor::Mundo), Bandeja(Vec<bandeja::Icone>), Arquivo(usize, String), Central(serde_json::Value), Guardado(iniciar::Guardado),
    Fora(String, Vec<Achado>), Menu(String, f32, Option<Vec<bandeja::Opcao>>, usize), Pedido(String), Acabou, Nivel(Nivel),
    Item(&'static str, serde_json::Value), Nuvem(serde_json::Value),
    Aviso(avisos::Pedido), Rede(String, Result<(), String>), Mini(u64, String, tiny_skia::Pixmap), Imagem((String, u32), Option<tiny_skia::Pixmap>),
}
enum Tipo { Iniciar(Box<Iniciar>), Menu(Menu, f32), Ocultos(f32), Central(Box<Central>), Calendario(i32, f32), Colar(Box<Colar>), Sistema(Box<sistema::Sistema>), Nuvem(Box<nuvem::Nuvem>) }
/// Aviso rápido no meio da tela: volume, brilho, música.
#[derive(Clone, Default)]
pub struct Nivel { icone: String, texto: String, valor: Option<f32>, ms: u64 }
impl Nivel {
    fn ler(l: &str) -> Option<Nivel> {
        let v: serde_json::Value = serde_json::from_str(l).ok()?;
        let s = |k: &str| v[k].as_str().map(str::to_string).or_else(|| v[k].as_f64().map(|n| n.to_string())).unwrap_or_default();
        let max = s("max").parse::<f32>().unwrap_or(100.0).max(1.0);
        let valor = s("value").parse::<f32>().ok().filter(|_| s("message").is_empty()).map(|x| (x / max).clamp(0.0, 1.0));
        let texto = match valor { Some(x) => { let p = s("progressText"); if p.is_empty() { format!("{:.0}%", x * 100.0) } else { p } } None => s("message") };
        Some(Nivel { icone: s("icon"), texto, valor, ms: s("duration").parse().unwrap_or(1200) })
    }
    fn glifo(&self) -> Option<char> {
        let v = self.valor.unwrap_or(1.0);
        let som = |v: f32| if v <= 0.0 { '\u{F0581}' } else if v <= 0.33 { '\u{F057F}' } else if v <= 0.66 { '\u{F0580}' } else { '\u{F057E}' };
        Some(match self.icone.to_lowercase().as_str() {
            "volume-muted" | "volume-mute" | "muted" | "mute" => '\u{F0581}',
            "volume-low" => '\u{F057F}', "volume-medium" => '\u{F0580}', "volume-high" => '\u{F057E}', "volume" | "" => som(v),
            "microphone-muted" | "microphone-off" | "mic-muted" | "mic-off" => '\u{F036D}', "microphone" | "mic" => '\u{F036C}',
            "keyboard" => '\u{F030C}', "brightness" => '\u{F00E0}', "display" => '\u{F0379}', "touchpad" => '\u{F07F8}', "touch" | "touchscreen" => '\u{F0741}',
            "reboot" | "restart" => '\u{F0709}', "shutdown" | "power" | "poweroff" => '\u{F0425}', "logout" | "sign-out" | "leave" => '\u{F0343}',
            "media" | "player" | "media-source" | "player-source" => '\u{F075A}', "media-play" | "player-play" => '\u{F040A}', "media-pause" | "player-pause" => '\u{F03E4}',
            "media-next" | "player-next" => '\u{F04AD}', "media-previous" | "player-previous" => '\u{F04AE}',
            _ => return self.icone.chars().next().filter(|_| self.icone.chars().count() == 1),
        })
    }
}
/// Miniaturas do app sob o mouse.
struct Previa { sup: Sup, id: String, tela: String, janelas: Vec<compositor::Janela>, fotos: std::collections::HashMap<String, tiny_skia::Pixmap>, vez: u64 }

/// Uma superfície na tela: pede redesenho por `sujo`, só desenha quando o compositor chama.
struct Sup { vista: escala::Vista, camada: LayerSurface, w: u32, h: u32, esc: f32, pool: Option<SlotPool>, zonas: Vec<(Ret, Acao)>, pronta: bool, sujo: bool, esperando: bool, entrou: Option<Instant> }
impl Sup {
    fn e(&self, s: &wl_surface::WlSurface) -> bool { self.camada.wl_surface() == s }
    fn em(&self, p: (f32, f32)) -> Option<&(Ret, Acao)> { self.zonas.iter().rev().find(|z| z.0.tem(p)) }
    fn tam(&self) -> (f32, f32) { (self.w as f32, self.h as f32) }
}
struct Faixa { saida: wl_output::WlOutput, nome: String, sup: Sup }
struct Painel { chave: String, tela: String, saida: wl_output::WlOutput, tipo: Tipo, sup: Sup }

struct Barra {
    foto: captura::Fotografo, vidros: u64,
    fina: escala::Fina, tx_itens: mpsc::Sender<itens::Quero>,
    registro: RegistryState, assentos: SeatState, saidas: OutputState, shm: Shm, comp: CompositorState, camadas: LayerShell,
    qh: QueueHandle<Barra>, laco: LoopHandle<'static, Barra>, tx: channel::Sender<Msg>,
    teclado: Option<wl_keyboard::WlKeyboard>, ponteiro: Option<wl_pointer::WlPointer>, mods: Modifiers,
    m: Modelo, faixas: Vec<Faixa>, painel: Option<Painel>, dica: Option<(Sup, String)>, dica_n: u64,
    mouse: Option<(wl_surface::WlSurface, (f32, f32))>, aperto: Option<(u32, Acao, (f32, f32))>, roda: f64,
    bus: Option<zbus::blocking::Connection>, reler: bool, sempre: bool, fim: bool,
    tx_busca: mpsc::Sender<String>, tx_central: mpsc::Sender<Vigia>, tx_nivel: mpsc::Sender<(&'static str, i64)>, toque: Option<Instant>,
    previa: Option<Previa>, avisos: Vec<avisos::Aviso>, sup_avisos: Option<Sup>, contando: bool, bus_avisos: Option<zbus::blocking::Connection>, nuvem: serde_json::Value, silencio: bool,
    nivel_osd: Option<(Sup, Nivel, u64)>, niveis: u64,
    historico: Vec<serde_json::Value>, fontes: &'static avisos::Fontes, medida: avisos::Medida,
}
/// O que a leitura de estado deve buscar: None = só o básico, de vez em quando.
type Vigia = Option<Folha>;

fn soquete() -> PathBuf { PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or("/tmp".into())).join("simba-barra.sock") }

fn main() {
    // chamado pelos nomes antigos (atalhos simbólicos na pasta da sessão)
    match std::env::args().next().as_deref().and_then(|a| a.rsplit('/').next()) {
        Some("simba-pipeta") => std::process::exit(escolher::gotas(&std::env::args().skip(1).collect::<Vec<_>>())),
        Some("simba-capturar") => std::process::exit(capturar::rodar(&std::env::args().skip(1).collect::<Vec<_>>())),
        Some("simba-marcar") => std::process::exit(marcar::rodar(&std::env::args().skip(1).collect::<Vec<_>>())),
        Some("simba-digitar") => std::process::exit(digitar::rodar(&std::env::args().skip(1).collect::<Vec<_>>())),
        Some("simba-escolher-tela") => std::process::exit(escolher::rodar()),
        _ => {}
    }
    if let Some(c) = std::env::args().nth(1) {
        match c.as_str() {
            "bloquear" => { println!("{}", bloqueio::bloquear()); return }
            "bloqueio-estado" => { println!("{}", bloqueio::estado()); return }
            "bloqueio-vigia" => return bloqueio::vigia(),
            "bloqueio-digital" => std::process::exit(digital::filho()),
            "bloqueio" => std::process::exit(bloqueio::rodar()),
            "entrada" => std::process::exit(bloqueio::entrada()),
            "area" => std::process::exit(area::rodar()),
            "senha-janela" => std::process::exit(senha::janela()),
            "servicos" => std::process::exit(servicos::rodar()),
            "configuracoes" => std::process::exit(config::rodar(&std::env::args().skip(2).collect::<Vec<_>>())),
            "mostrar-area" => { compositor::pedir("dispatch janelas.mostrar_area()"); return }
            "projetar" => std::process::exit(projetar::rodar(&std::env::args().skip(2).collect::<Vec<_>>())),
            "confirmar-tela" => std::process::exit(projetar::confirmar(&std::env::args().skip(2).collect::<Vec<_>>())),
            "luz" => std::process::exit(luz::pedido(&std::env::args().skip(2).collect::<Vec<_>>().join(" "))),
            "midia" => std::process::exit(midia::pedido(&std::env::args().skip(2).collect::<Vec<_>>().join(" "))),
            "lembrete" => std::process::exit(lembretes::rodar(&std::env::args().skip(2).collect::<Vec<_>>().join(" "))),
            "atalhos-globais" => std::process::exit(pedir_atalhos::rodar()),
            "escolher-tela" => std::process::exit(escolher::rodar()),
            "conta-gotas" => std::process::exit(escolher::gotas(&std::env::args().skip(2).collect::<Vec<_>>())),
            "imagens" => std::process::exit(imagens::rodar()),
            "cortina" => std::process::exit(cortina::rodar(&std::env::args().skip(2).collect::<Vec<_>>().join(" "))),
            "shell" => std::process::exit(casca::rodar(&std::env::args().skip(2).collect::<Vec<_>>())),
            "draco" => std::process::exit(draco::rodar()),
            "abrindo" => std::process::exit(abrindo::rodar(&std::env::args().skip(2).collect::<Vec<_>>())),
            "layouts" => std::process::exit(encaixe::rodar(&std::env::args().skip(2).collect::<Vec<_>>())),
            "roda" => std::process::exit(roda::rodar(&std::env::args().skip(2).collect::<Vec<_>>())),
            "roda-escolher" => std::process::exit(roda::escolher_arquivos()),
            "roda-trabalho" => std::process::exit(roda::trabalhar(&std::env::args().skip(2).collect::<Vec<_>>())),
            "roda-fazer" => std::process::exit(roda::fazer(&std::env::args().skip(2).collect::<Vec<_>>())),
            "identificar" => std::process::exit(projetar::identificar()),
            a if a.starts_with("area-") => {
                // area-estado, area-roda 1, area-acao novaPasta…: fala com a área de trabalho e mostra a resposta
                let p = std::iter::once(a[5..].to_string()).chain(std::env::args().skip(2)).collect::<Vec<_>>().join(" ");
                let r = UnixStream::connect(area::soquete()).and_then(|mut s| { s.write_all(format!("{p}\n").as_bytes())?; let mut r = String::new(); s.read_to_string(&mut r)?; Ok(r) });
                match r { Ok(r) => { println!("{r}"); return } Err(e) => { eprintln!("simba-barra: a área de trabalho não está rodando ({e})"); std::process::exit(1) } }
            }
            _ => {}
        }
        let c = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
        let r = UnixStream::connect(soquete()).and_then(|mut s| s.write_all(c.as_bytes()));
        if let Err(e) = r { eprintln!("simba-barra: a barra não está rodando ({e})"); std::process::exit(1) }
        return;
    }
    if UnixStream::connect(soquete()).is_ok() { eprintln!("simba-barra: já está rodando"); std::process::exit(1) }
    if let Err(e) = rodar() { eprintln!("simba-barra: {e}"); std::process::exit(1) }
}

fn rodar() -> Result<(), Box<dyn std::error::Error>> {
    // a área de trabalho sai na frente: é o papel de parede que falta para a tela de entrada dar lugar à sessão
    let cuida = std::env::var_os("SIMBA_BARRA_SO").is_none() && compositor::pedir("j/version").contains("simba-compositor");
    if cuida { manter("area") }
    let con = Connection::connect_to_env()?;
    let (globais, fila) = registry_queue_init::<Barra>(&con)?;
    let qh = fila.handle();
    let mut laco: EventLoop<'static, Barra> = EventLoop::try_new()?;
    let lh = laco.handle();
    WaylandSource::new(con, fila).insert(lh.clone())?;
    let (tx, rx) = channel::channel();
    lh.insert_source(rx, |e, _, b: &mut Barra| if let channel::Event::Msg(m) = e { b.receber(m) })?;
    let tx_itens = itens::vigiar(tx.clone());
    let (tx_busca, tx_central, tx_nivel) = ajudantes(&tx, tx_itens.clone());
    let cfg = dados::Config::ler();
    let bus = { let tx = tx.clone(); bandeja::iniciar(move |l| { let _ = tx.send(Msg::Bandeja(l)); }) };
    let bus_avisos = { let tx = tx.clone(); avisos::iniciar(move |p| { let _ = tx.send(Msg::Aviso(p)); }) };
    let mut b = Barra {
        tx_itens,
        fina: escala::Fina::nova(&globais, &qh), foto: captura::Fotografo::novo(&globais, &qh), vidros: 0,
        registro: RegistryState::new(&globais), assentos: SeatState::new(&globais, &qh), saidas: OutputState::new(&globais, &qh),
        shm: Shm::bind(&globais, &qh)?, comp: CompositorState::bind(&globais, &qh)?, camadas: LayerShell::bind(&globais, &qh)?,
        qh, laco: lh.clone(), tx, teclado: None, ponteiro: None, mods: Modifiers::default(),
        m: Modelo { cfg, apps: apps::Apps::ler(dados::idioma()), letras: Box::leak(Box::new(Letras::abrir("monospace"))),   // a fonte escolhida em Configurações
            imagens: Imagens::default(), mundo: compositor::Mundo::ler(),
            icones: vec![], central: serde_json::json!({}), atualizacoes: atualizacoes(), guardado: Default::default(), ordem: vec![], arrasto: None, extras: Default::default(), cor_vidro: None, livre: 0.0, revela: false, zona_revela: Ret::default(),
            miniaturas: compositor::pedir("j/version").contains("simba-compositor"), anima: anima(), abrindo: vec![] },
        faixas: vec![], painel: None, dica: None, dica_n: 0, mouse: None, aperto: None, roda: 0.0, bus, reler: false,
        sempre: std::env::var_os("SIMBA_BARRA_SEMPRE").is_some(), fim: false, tx_busca, tx_central, tx_nivel, toque: None,
        nivel_osd: None, niveis: 0, previa: None, avisos: vec![], sup_avisos: None, contando: false, bus_avisos, nuvem: serde_json::Value::Null, silencio: avisos::silencio(), historico: vec![],
        fontes: Box::leak(Box::new(avisos::Fontes { pixel: Letras::abrir("Simba Pixel"), texto: Letras::abrir("Adwaita Sans") })), medida: avisos::medida(),
    };
    lh.insert_source(Timer::from_duration(ate_mudar(b.m.segundos())), |_, _, b: &mut Barra| { b.sujar(); TimeoutAction::ToDuration(ate_mudar(b.m.segundos())) })?;
    b.guardar();
    b.pedir_itens();
    if b.m.miniaturas {
        ouvir_niveis(b.tx.clone());
        // a barra também cuida do pedido de senha e mantém a área de trabalho de pé
        if cuida { senha::agente(); manter("servicos") }
    }
    while !b.fim { laco.dispatch(None, &mut b)?; b.pintar() }
    for s in [soquete(), soquete().with_file_name(OSD)] { let _ = std::fs::remove_file(s); }
    Ok(())
}
/// Abre um processo filho (área de trabalho, serviços) e reabre se cair (até 5 vezes seguidas).
fn manter(qual: &'static str) {
    let Ok(eu) = std::env::current_exe() else { return };
    std::thread::spawn(move || for _ in 0..5 {
        let t = Instant::now();
        use std::os::unix::process::CommandExt;
        let mut c = std::process::Command::new(&eu);
        // Seguro: só uma chamada simples do sistema entre fork e exec. A área morre junto com a barra.
        unsafe { c.arg(qual).pre_exec(|| { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM); Ok(()) }); }
        match c.status().map(|s| s.code()) { Ok(Some(0 | 3)) | Err(_) => return, _ => {} }
        if t.elapsed() < Duration::from_secs(30) { std::thread::sleep(Duration::from_secs(1)) }
    });
}
const OSD: &str = "simba-osd.sock";
/// Os atalhos de volume e brilho escrevem uma linha JSON aqui.
fn ouvir_niveis(tx: channel::Sender<Msg>) {
    use std::os::unix::fs::MetadataExt;
    let p = soquete().with_file_name(OSD);
    let abrir = move || {
        let _ = std::fs::remove_file(&p);
        let Ok(l) = UnixListener::bind(&p) else { return 0 };
        let tx = tx.clone();
        std::thread::spawn(move || for s in l.incoming().flatten() {
            let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
            for l in std::io::BufReader::new(s.take(4096)).lines().map_while(Result::ok) { if let Some(n) = Nivel::ler(&l) { if tx.send(Msg::Nivel(n)).is_err() { return } } }
        });
        std::fs::metadata(&p).map_or(0, |m| m.ino())
    };
    let nosso = std::sync::atomic::AtomicU64::new(abrir());
    let p = soquete().with_file_name(OSD);
    dados::vigiar(vec![p.parent().unwrap().into()], move |_, n| {
        if n != OSD { return }
        let ino = std::fs::metadata(&p).map_or(0, |m| m.ino());
        if ino != 0 && ino != nosso.load(std::sync::atomic::Ordering::Relaxed) { nosso.store(abrir(), std::sync::atomic::Ordering::Relaxed) }
    });
}
fn ate_mudar(seg: bool) -> Duration {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let ms = n.as_millis() as u64;
    let p = if seg { 1000 } else { 60_000 };
    Duration::from_millis(p - ms % p + 5)
}
/// Miniatura pela porta de comandos do compositor do Simba (o mesmo soquete do simbactl).
fn miniatura(tx: &channel::Sender<Msg>, vez: u64, j: String, max: (u32, u32)) {
    let f = soquete().with_file_name(format!("simba-barra-{}-{j}.mini", std::process::id()));
    let ok = compositor::pedir(&format!("miniatura {j} {} {} {}", max.0, max.1, f.display())) == "ok";
    let b = std::fs::read(&f).unwrap_or_default();
    let _ = std::fs::remove_file(&f);
    if !ok || b.len() < 8 { return }
    let n = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
    let Some(t) = tiny_skia::IntSize::from_wh(n(0), n(4)) else { return };
    if let Some(p) = tiny_skia::Pixmap::from_vec(b[8..].to_vec(), t) { let _ = tx.send(Msg::Mini(vez, j, p)); }
}
fn anima() -> bool { let r = compositor::pedir("j/getoption animations:enabled"); !(r.contains("\"bool\": false") || r.contains("\"bool\":false") || r.contains("\"int\": 0") && !r.contains("\"set\":false")) }
pub fn cache() -> PathBuf { std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or(dados::casa().join(".cache")).join("simba") }
fn atualizacoes() -> i64 { dados::json(cache().join("atualizacoes.json"))["total"].as_i64().unwrap_or(0) }

/// Tudo que pode demorar fica fora da linha que desenha.
fn ajudantes(tx: &channel::Sender<Msg>, t2: mpsc::Sender<itens::Quero>) -> (mpsc::Sender<String>, mpsc::Sender<Vigia>, mpsc::Sender<(&'static str, i64)>) {
    let (a, eventos) = mpsc::channel::<bool>();
    let t1 = tx.clone();
    std::thread::spawn(move || {
        compositor::ouvir(|e| {
            let titulo = e.starts_with("windowtitle");
            if e.starts_with("activelayout") || e == "configreloaded" { let _ = t2.send(itens::atualizacao_de_layout()); }
            if titulo || ["openwindow", "closewindow", "movewindow", "movewindowv2", "activewindow", "activewindowv2", "workspace", "workspacev2", "focusedmon", "monitoradded", "monitorremoved", "configreloaded"].contains(&e) { let _ = a.send(titulo); }
        });
        let _ = t1.send(Msg::Acabou);
    });
    let t1 = tx.clone();
    std::thread::spawn(move || {
        let mut antes = compositor::Mundo::default();
        while let Ok(titulo) = eventos.recv() {
            // rajada vira uma leitura só; título animado de terminal não merece pressa
            let fim = Instant::now() + Duration::from_millis(if titulo { 400 } else { 30 });
            while let Ok(so_titulo) = eventos.recv_timeout(fim.saturating_duration_since(Instant::now())) { if titulo && !so_titulo { std::thread::sleep(Duration::from_millis(30)); break } }
            while eventos.try_recv().is_ok() {}
            let m = compositor::Mundo::ler();
            if m != antes { antes = compositor::Mundo { janelas: m.janelas.clone(), ativa: m.ativa.clone(), monitores: m.monitores.clone() }; let _ = t1.send(Msg::Mundo(m)); }
        }
    });
    let (tx_busca, rx) = mpsc::channel::<String>();
    let t1 = tx.clone();
    std::thread::spawn(move || while let Ok(mut q) = rx.recv() {
        while let Ok(n) = rx.recv_timeout(Duration::from_millis(250)) { q = n }
        if q.trim().chars().count() >= 2 { let v = iniciar::procurar_fora(q.trim()); let _ = t1.send(Msg::Fora(q, v)); }
    });
    let (tx_central, rx) = mpsc::channel::<Vigia>();
    let t1 = tx.clone();
    std::thread::spawn(move || {
        let (mut antes, mut aberta): (_, Vigia) = (serde_json::Value::Null, None);
        let mut bus = None;
        loop {
            let s = dados::saida(&["/usr/lib/simba-residente/simba-residente", "central-estado"]);
            if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&s) {
                if let Some(f) = aberta {
                    if bus.is_none() { bus = zbus::blocking::Connection::session().ok() }
                    if let Some(c) = &bus { v["midia"] = ligacoes::midia(c) }
                    v["chamada"] = serde_json::from_str(&dados::saida(&["simba-central", "chamada"])).unwrap_or_default();
                    match f { Folha::Wifi => v["redes"] = ligacoes::redes(), Folha::Bt => v["aparelhos"] = ligacoes::aparelhos(), _ => {} }
                } else { bus = None }
                if v != antes { antes = v.clone(); if t1.send(Msg::Central(v)).is_err() { return } } }
            match rx.recv_timeout(Duration::from_millis(if aberta.is_some() { 1500 } else { 6000 })) {
                Ok(a) => {
                    if a == Some(Folha::Wifi) && aberta != a { std::thread::spawn(|| dados::saida(&["nmcli", "device", "wifi", "rescan"])); }
                    aberta = a; antes = serde_json::Value::Null; std::thread::sleep(Duration::from_millis(150)) }
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                _ => {}
            }
        }
    });
    let (tx_nivel, rx) = mpsc::channel::<(&'static str, i64)>();
    std::thread::spawn(move || while let Ok(n) = rx.recv() {
        // arrastando, só o valor mais novo de cada um interessa
        let mut l = vec![n];
        while let Ok(n) = rx.try_recv() { l.retain(|x| x.0 != n.0); l.push(n) }
        for (k, v) in l { dados::saida(&["simba-central", k, &v.to_string()]); }
    });
    let mut pastas = vec![dados::config().join("simba"), dados::estado().join("simba/current"), dados::estado().join("simba/toggles"), dados::config().join("configuracoes"), cache()];
    pastas.extend(apps::pastas_dados().into_iter().map(|p| p.join("applications")));
    let t1 = tx.clone();
    dados::vigiar(pastas, move |i, n| { let _ = t1.send(Msg::Arquivo(i, n)); });
    let _ = std::fs::remove_file(soquete());
    if let Ok(l) = UnixListener::bind(soquete()) {
        let t1 = tx.clone();
        std::thread::spawn(move || for s in l.incoming().flatten() {
            let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
            let mut p = String::new();
            let _ = s.take(1 << 20).read_to_string(&mut p);
            if !p.is_empty() { let _ = t1.send(Msg::Pedido(p.trim().into())); }
        });
    }
    (tx_busca, tx_central, tx_nivel)
}

impl Barra {
    fn sujar(&mut self) { for f in &mut self.faixas { f.sup.sujo = true } if let Some(p) = &mut self.painel { p.sup.sujo = true } }
    fn depois(&self, ms: u64, f: impl FnOnce(&mut Barra) + 'static) {
        let mut f = Some(f);
        let _ = self.laco.insert_source(Timer::from_duration(Duration::from_millis(ms)), move |_, _, b: &mut Barra| { if let Some(f) = f.take() { f(b) } TimeoutAction::Drop });
    }
    /// Atualiza em segundo plano o que o Menu Iniciar mostra; ele abre na hora com o que já tinha.
    /// Deixa os ícones do Menu Iniciar decodificados antes da primeira abertura, sem travar a barra.
    fn aquecer(&mut self) {
        let e = self.faixas.first().map_or(1.0, |f| f.sup.esc);
        let px = |l: f32| (l * e).round() as u32;
        let a = &mut self.m.apps;
        let mut l: Vec<(String, u32)> = vec![(dados::casa().join(".face").to_string_lossy().into_owned(), px(32.0))];
        let (quantos, tam) = Estilo::de(&self.m.cfg.iniciar).fixados();
        for id in iniciar::fixados(&self.m.cfg.iniciar, a).iter().take(quantos) {
            let Some(i) = a.app(id).map(|x| x.icone.clone()) else { continue };
            l.extend(a.icone(&i).map(|q| (q, px(tam))));
        }
        for x in self.m.guardado.recentes.iter().take(6) {
            let i = x["icone"].as_str().unwrap_or("");
            if a.tem_icone(i) { l.extend(a.icone(i).map(|q| (q, px(iniciar::ICONE_LINHA)))) }
        }
        l.retain(|k| !self.m.imagens.tem(k));
        if l.is_empty() { return }
        let tx = self.tx.clone();
        std::thread::spawn(move || for k in l { let p = tela::carregar(&k.0, k.1); if tx.send(Msg::Imagem(k, p)).is_err() { return } });
    }
    fn guardar(&self) {
        let (tx, barra, quer) = (self.tx.clone(), self.m.fixados(), self.m.cfg.iniciar["recentes"] != false);
        std::thread::spawn(move || {
            let r = |a: &[&str]| { let mut c = vec!["/usr/share/simba-apps/configuracoes/iniciar"]; c.extend(a); serde_json::from_str::<serde_json::Value>(&dados::saida(&c)).unwrap_or_default() };
            let recentes = if quer { r(&["recentes", "20"]).as_array().cloned().unwrap_or_default() } else { vec![] };
            let nome = dados::json(dados::config().join("conta/config.json"))["nome"].as_str().unwrap_or("").to_string();
            let _ = tx.send(Msg::Guardado(iniciar::Guardado { recentes, uso: r(&["uso"]), nome, barra, outros: iniciar::outros() }));
        });
    }
    fn receber(&mut self, m: Msg) {
        match m {
            Msg::Mundo(m) => { self.m.mundo = m; self.acertar_previa(); self.sujar() }
            Msg::Item(k, v) => self.receber_item(k, v),
            Msg::Aviso(avisos::Pedido::Novo(a)) => self.novo_aviso(*a),
            Msg::Aviso(avisos::Pedido::Fechar(id)) => self.tirar_aviso(id, 3),
            Msg::Mini(v, e, p) => if let Some(q) = self.previa.as_mut().filter(|q| q.vez == v) { q.fotos.insert(e, p); q.sup.sujo = true },
            Msg::Rede(n, r) => {
                if let Some(Painel { tipo: Tipo::Central(c), sup, .. }) = &mut self.painel {
                    if c.tentando == n { c.tentando.clear() }
                    if let Err(e) = r { c.aviso = Some((n, e, true)) }
                    sup.sujo = true;
                }
                self.reler();
            }
            Msg::Bandeja(l) => { self.m.icones = l; self.sujar() }
            Msg::Central(mut v) => { if self.toque.is_none_or(|q| q.elapsed() > Duration::from_millis(900)) {
                // a lista da página não some enquanto a leitura seguinte não chega
                for k in ["redes", "aparelhos"] { if v[k].is_null() && self.painel.is_some() { v[k] = self.m.central[k].take() } }
                self.m.central = v; self.sujar() } }
            Msg::Imagem(k, p) => self.m.imagens.guardar(k, p),
            Msg::Guardado(g) => { self.m.guardado = g; self.aquecer(); self.procurar(None); self.sujar() }
            Msg::Nuvem(v) => if let Some(Painel { tipo: Tipo::Nuvem(n), sup, .. }) = &mut self.painel { n.receber(v); self.nuvem = n.v.clone(); sup.sujo = true },
            Msg::Fora(q, v) => self.procurar(Some((q, v))),
            Msg::Menu(chave, x, l, i) => if let (Some(l), Some(ic)) = (l, self.m.icones.get(i)) {
                let m = paineis::da_bandeja(i, &ic.titulo, &l);
                self.abrir(chave, Tipo::Menu(m, x), None);
            },
            Msg::Arquivo(4, n) => if n == "atualizacoes.json" { self.m.atualizacoes = atualizacoes(); self.sujar() },
            Msg::Arquivo(i, n) => {
                if (i >= 5 && !n.ends_with(".desktop")) || self.reler { return }
                self.reler = true;
                self.depois(300, move |b| { b.reler = false; b.reconfigurar(i >= 5) });
            }
            Msg::Pedido(p) => {
                let nome = self.m.mundo.focado().unwrap_or("").to_string();
                let s = self.faixas.iter().find(|f| f.nome == nome).or(self.faixas.first()).map(|f| f.saida.clone());
                if let Some(r) = p.strip_prefix("sistema-linhas\t") {
                    if let (Some((menu, o)), Some(Painel { tipo: Tipo::Sistema(m), sup, .. })) = (r.split_once('\t'), &mut self.painel) { m.juntar(menu, o); sup.sujo = true }
                    return;
                }
                if p == "sistema-guardas" { if let Some(Painel { tipo: Tipo::Sistema(m), sup, .. }) = &mut self.painel { m.refazer(); sup.sujo = true } return }
                if let Some(r) = p.strip_prefix("sistema-menu") { return self.menu_sistema(r.trim(), s) }
                if let Some(r) = p.strip_prefix("aviso-tirar ") { while let Some(i) = self.avisos.iter().find(|a| a.titulo.contains(r)).map(|a| a.id) { self.tirar_aviso(i, 2) } return }
                match p.as_str() {
                    "menu-iniciar" => self.abrir("iniciar".into(), Tipo::Iniciar(Box::new(Iniciar::novo())), s),
                    "central" => self.abrir("central".into(), Tipo::Central(Box::new(Central::nova(Folha::Geral))), s),
                    "wifi" => self.abrir("central".into(), Tipo::Central(Box::new(Central::nova(Folha::Wifi))), s),
                    "bluetooth" => self.abrir("central".into(), Tipo::Central(Box::new(Central::nova(Folha::Bt))), s),
                    "calendario" => self.abrir("relogio".into(), Tipo::Calendario(0, 0.0), s),
                    "nuvem" => self.abrir_nuvem(paineis::FIM, s),
                    "silencio" => self.alternar_silencio(),
                    "aviso-fechar" => if let Some(a) = self.avisos.first() { let i = a.id; self.tirar_aviso(i, 2) },
                    "avisos-fechar" => while let Some(a) = self.avisos.first() { let i = a.id; self.tirar_aviso(i, 2) },
                    "aviso-abrir" => if let Some(a) = self.avisos.first() { let i = a.id; self.agir(Acao::Aviso(i), Ret::default(), ESQ) },
                    "fechar" => self.fechar(),
                    "colar" => self.abrir("colar".into(), Tipo::Colar(Box::new(Colar::novo(false))), s),
                    "emojis" => self.abrir("emojis".into(), Tipo::Colar(Box::new(Colar::novo(true))), s),
                    "sair" => self.fim = true,
                    // só nos testes: onde está cada área tocável
                    "zonas" if std::env::var_os("SIMBA_BARRA_TEMPO").is_some() => {
                        let l = self.faixas.iter().map(|f| ("barra", &f.sup)).chain(self.painel.as_ref().map(|p| ("painel", &p.sup))).chain(self.previa.as_ref().map(|p| ("previa", &p.sup)));
                        for (n, s) in l { for (r, a) in &s.zonas { eprintln!("ZONA\t{n}\t{}\t{}\t{}\t{}\t{a:?}", r.x, r.y, r.w, r.h) } }
                        eprintln!("ZONA\tfim");
                    }
                    _ => eprintln!("simba-barra: pedido desconhecido: {p}"),
                }
            }
            Msg::Nivel(n) => self.mostrar_nivel(n),
            Msg::Acabou => self.fim = true,
        }
    }
    fn reconfigurar(&mut self, apps: bool) {
        let n = dados::Config::ler();
        let geo = |c: &dados::Config| (c.altura as u32, c.lado, c.oculta);
        let mudou = geo(&n) != geo(&self.m.cfg);
        let recentes = n.iniciar["recentes"] != self.m.cfg.iniciar["recentes"];
        self.m.cfg = n;
        if recentes { self.guardar() }
        self.m.anima = anima();
        self.medida = avisos::medida();
        if apps { self.m.apps = apps::Apps::ler(dados::idioma()); self.m.imagens.esquecer(); self.aquecer() }
        self.m.guardado.barra = self.m.fixados();
        if mudou {
            let l: Vec<_> = self.faixas.drain(..).map(|f| f.saida).collect();
            let l = if l.is_empty() { self.saidas.outputs().collect() } else { l };
            for o in l { self.faixa(o) }
        }
        self.pedir_itens();
        self.sujar();
    }

    // ── superfícies ─────────────────────────────────────────────────────────
    fn criar(&self, camada: Layer, nome: &str, o: Option<&wl_output::WlOutput>, w: u32, h: u32) -> Sup {
        let s = self.comp.create_surface(&self.qh);
        let c = self.camadas.create_layer_surface(&self.qh, s, camada, Some(nome.to_string()), o);
        c.set_size(w, h);
        let esc = o.and_then(|o| self.saidas.info(o)).map_or(1, |i| i.scale_factor).max(1) as f32;
        let vista = self.fina.vista(c.wl_surface(), &self.qh);
        Sup { vista, camada: c, w, h, esc, pool: None, zonas: vec![], pronta: false, sujo: true, esperando: false, entrou: None }
    }
    fn faixa(&mut self, o: wl_output::WlOutput) {
        if (self.m.cfg.oculta && !self.sempre) || self.faixas.iter().any(|f| f.saida == o) { return }
        let h = self.m.cfg.altura as u32;
        let lado = self.m.cfg.lado;
        let (w, alt) = if lado.vertical() { (h, 0) } else { (0, h) };
        let sup = self.criar(Layer::Top, "simba-barra", Some(&o), w, alt);
        let (deitada, em_pe) = (Anchor::LEFT | Anchor::RIGHT, Anchor::TOP | Anchor::BOTTOM);
        sup.camada.set_anchor(match lado { Lado::Baixo => deitada | Anchor::BOTTOM, Lado::Cima => deitada | Anchor::TOP, Lado::Esq => em_pe | Anchor::LEFT, Lado::Dir => em_pe | Anchor::RIGHT });
        sup.camada.set_exclusive_zone(h as i32);
        sup.camada.set_keyboard_interactivity(KeyboardInteractivity::None);
        sup.camada.commit();
        let nome = self.saidas.info(&o).and_then(|i| i.name).unwrap_or_default();
        self.faixas.push(Faixa { saida: o, nome, sup });
    }
    /// Abre (ou fecha, se já for o mesmo) o painel na tela pedida.
    fn abrir(&mut self, chave: String, tipo: Tipo, saida: Option<wl_output::WlOutput>) {
        let mesmo = self.painel.as_ref().is_some_and(|p| p.chave == chave);
        let saida = saida.or(self.painel.as_ref().map(|p| p.saida.clone())).or(self.faixa_do_mouse().map(|f| f.saida.clone())).or(self.saidas.outputs().next());
        self.fechar();
        let Some(o) = saida else { return };
        if mesmo { return }
        let mut sup = self.criar(Layer::Overlay, "simba-painel", Some(&o), 0, 0);
        sup.entrou = self.m.anima.then(Instant::now);
        sup.camada.set_anchor(Anchor::all());
        sup.camada.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        sup.camada.commit();
        let tela = self.saidas.info(&o).and_then(|i| i.name).unwrap_or_default();
        if let Tipo::Central(c) = &tipo { let _ = self.tx_central.send(Some(c.folha)); }
        if let Tipo::Calendario(..) = tipo { self.historico = avisos::historico(); self.silencio = avisos::silencio() }
        let mut tipo = tipo;
        if let Tipo::Iniciar(i) = &mut tipo { self.guardar(); i.vidro = self.pedir_vidro(&o) }
        self.painel = Some(Painel { chave, tela, saida: o, tipo, sup });
    }
    fn abrir_nuvem(&mut self, x: f32, saida: Option<wl_output::WlOutput>) {
        let tx = self.tx.clone();
        let n = nuvem::Nuvem::nova(self.nuvem.clone(), x, move |v| tx.send(Msg::Nuvem(v)).is_ok());
        self.abrir("nuvem".into(), Tipo::Nuvem(Box::new(n)), saida);
    }
    /// Material acrílico: fotografa o que está atrás do menu antes de ele aparecer. O menu espera a foto (no máximo 150 ms).
    fn pedir_vidro(&mut self, o: &wl_output::WlOutput) -> Vidro {
        let p = &self.m.cfg.iniciar;
        let Some((w, h)) = self.saidas.info(o).and_then(|i| i.logical_size).filter(|_| p["material"] == "acrilico") else { return Vidro::Nao };
        let b = self.faixas.iter().find(|f| f.saida == *o).map_or(0, |f| f.sup.w.min(f.sup.h)) as i32;
        let lado = self.m.cfg.lado;
        let (dx, dy) = (if lado == Lado::Esq { b } else { 0 }, if lado == Lado::Cima { b } else { 0 });
        let r = iniciar::cartao(if lado.vertical() { ((w - b) as f32, h as f32) } else { (w as f32, (h - b) as f32) }, lado, p);
        // pouco desfoque pede uma foto maior; muito, uma pequenina basta
        let f = iniciar::reducao(p);
        self.vidros += 1;
        let vez = self.vidros;
        if !self.foto.pedaco(&self.qh, vez, o, (r.x as i32 + dx, r.y as i32 + dy, r.w as i32, r.h as i32), ((r.w / f).ceil().max(1.0) as u32, (r.h / f).ceil().max(1.0) as u32)) { return Vidro::Nao }
        self.depois(150, move |b| b.por_vidro(vez, None));
        Vidro::Esperando(vez)
    }
    fn por_vidro(&mut self, vez: u64, foto: Option<tiny_skia::Pixmap>) {
        let Some(Painel { tipo: Tipo::Iniciar(i), sup, .. }) = &mut self.painel else { return };
        if !matches!(i.vidro, Vidro::Esperando(v) if v == vez) { return }
        let (p, e) = (&self.m.cfg.iniciar, sup.esc);
        let r = iniciar::cartao(sup.tam(), self.m.cfg.lado, p);
        i.vidro = foto.and_then(|mut q| {
            captura::desfocar(&mut q, (iniciar::desfoque(p) / iniciar::reducao(p)).round() as usize);
            tela::esticar(&q, (r.w * e).round() as u32, (r.h * e).round() as u32, iniciar::cantos(p) * e)
        }).map_or(Vidro::Nao, Vidro::Pronto);
        sup.sujo = true;
    }
    /// `toggle|summon|fechar [json]`, o mesmo pedido que o `simba-shell shell … simba.menu` recebia.
    fn menu_sistema(&mut self, r: &str, saida: Option<wl_output::WlOutput>) {
        let (verbo, carga) = r.split_once(' ').unwrap_or((r, ""));
        let v: serde_json::Value = serde_json::from_str(carga).unwrap_or_default();
        let aberto = matches!(self.painel, Some(Painel { tipo: Tipo::Sistema(_), .. }));
        if aberto { self.fechar() }
        if verbo == "fechar" || verbo == "hide" || (verbo == "toggle" && aberto) { return }
        let m = if v["mode"] == "select" || v["mode"] == "input" { sistema::Sistema::escolha(&v) } else {
            let mut m = sistema::Sistema::ler(&self.m.apps, self.tx.clone());
            // rota que é uma ação (um apelido): roda direto, sem abrir
            if let Some(a) = m.ir(v["menu"].as_str().unwrap_or("root")) { return soltar(&["bash", "-lc", &a]) }
            m
        };
        self.abrir("sistema".into(), Tipo::Sistema(Box::new(m)), saida);
    }
    fn fazer(&mut self, f: sistema::Fazer) {
        match f {
            sistema::Fazer::Nada => if let Some(p) = &mut self.painel { p.sup.sujo = true },
            sistema::Fazer::Fechar => self.fechar(),
            sistema::Fazer::Rodar(a) => { self.fechar(); soltar(&["bash", "-lc", &a]) }
            sistema::Fazer::App(id) => { self.fechar(); self.abrir_app(&id) }
        }
    }
    fn fechar(&mut self) {
        self.tirar_dica();
        let Some(p) = self.painel.take() else { return };
        if let Tipo::Central(_) = p.tipo { let _ = self.tx_central.send(None); }
        if let Tipo::Colar(_) = p.tipo { self.m.imagens.esquecer_grupo("emoji:"); self.m.imagens.esquecer_grupo(&dados::estado().join("simba/clipboard-images").to_string_lossy()) }
        drop(p);
        // devolve ao sistema a tela inteira que o painel usou
        unsafe { libc::malloc_trim(0); }
        for f in &mut self.faixas { f.sup.sujo = true }
    }
    fn faixa_do_mouse(&self) -> Option<&Faixa> { let (s, _) = self.mouse.as_ref()?; self.faixas.iter().find(|f| f.sup.e(s)) }
    fn reler(&self) { if let Some(Painel { tipo: Tipo::Central(c), .. }) = &self.painel { let _ = self.tx_central.send(Some(c.folha)); } }

    // ── notificações ────────────────────────────────────────────────────────
    fn novo_aviso(&mut self, mut a: avisos::Aviso) {
        if self.silencio && !a.fura_silencio() { if !a.descartavel() { avisos::gravar(&mut a); self.ler_historico() } return }
        let velho = self.avisos.iter().position(|x| x.id == a.id);
        // atualização do mesmo aviso: mesma ficha no histórico, contagem do zero, sem reanimar
        if let Some(i) = velho { (a.quando, a.nasceu) = (self.avisos[i].quando, self.avisos[i].nasceu) }
        avisos::gravar(&mut a);
        self.m.imagens.esquecer_de(&a.imagem);
        match velho { Some(i) => self.avisos[i] = a, None => { self.avisos.insert(0, a); while self.avisos.len() > 5 { let i = self.avisos.pop().unwrap().id; self.dizer_fechado(i, 1) } } }
        self.ler_historico();
        self.arrumar_avisos();
        if !self.contando { self.contando = true; self.contar() }
    }
    fn contar(&mut self) {
        self.depois(200, |b| {
            let em = b.sup_avisos.as_ref().and_then(|s| b.mouse.as_ref().filter(|m| s.e(&m.0)).and_then(|m| s.em(m.1))).map(|z| z.1.clone());
            for a in &mut b.avisos { if !matches!(em, Some(Acao::Aviso(i) | Acao::FecharAviso(i)) if i == a.id) { a.resta -= 200 } }
            while let Some(i) = b.avisos.iter().find(|a| a.resta <= 0).map(|a| a.id) { b.tirar_aviso(i, 1) }
            if b.avisos.is_empty() { b.contando = false } else { b.contar() }
        });
    }
    fn dizer_fechado(&self, id: u32, por: u32) { if let Some(c) = &self.bus_avisos { avisos::fechado(c, id, por) } }
    fn tirar_aviso(&mut self, id: u32, por: u32) {
        let n = self.avisos.len();
        self.avisos.retain(|a| a.id != id);
        if self.avisos.len() != n { self.dizer_fechado(id, por); self.arrumar_avisos() }
    }
    fn arrumar_avisos(&mut self) {
        if self.avisos.is_empty() { self.sup_avisos = None; return }
        let h = self.avisos.iter().map(|a| self.medida.altura(a, self.fontes) + 8.0).sum::<f32>().ceil() as u32 + 4;
        let w = self.medida.largura as u32 + 44;
        if self.sup_avisos.is_none() {
            let nome = self.m.mundo.focado().unwrap_or("").to_string();
            let Some(o) = self.faixas.iter().find(|f| f.nome == nome).or(self.faixas.first()).map(|f| f.saida.clone()).or(self.saidas.outputs().next()) else { return };
            let s = self.criar(Layer::Overlay, "simba-avisos", Some(&o), w, h);
            s.camada.set_anchor(Anchor::RIGHT | Anchor::BOTTOM);
            s.camada.set_margin(0, 0, 2, 0);
            s.camada.set_keyboard_interactivity(KeyboardInteractivity::None);
            s.camada.commit();
            self.sup_avisos = Some(s);
            return;
        }
        let s = self.sup_avisos.as_mut().unwrap();
        s.sujo = true;
        if (s.w, s.h) != (w, h) { s.pronta = false; s.camada.set_size(w, h); s.camada.commit() }
    }
    fn ler_historico(&mut self) { if let Some(Painel { tipo: Tipo::Calendario(..), sup, .. }) = &mut self.painel { self.historico = avisos::historico(); sup.sujo = true } }
    fn alternar_silencio(&mut self) {
        self.silencio = !avisos::silencio();
        avisos::silenciar(self.silencio);
        self.m.central["naoperturbe"] = self.silencio.into();
        self.toque = Some(Instant::now());
        self.sujar();
    }

    // ── volume e brilho ─────────────────────────────────────────────────────
    fn mostrar_nivel(&mut self, n: Nivel) {
        self.niveis += 1;
        let vez = self.niveis;
        let ms = n.ms;
        let w = if n.valor.is_some() { 300.0 } else { (self.m.letras.largura(&n.texto, 14.0, true) + 74.0).min(420.0) }.ceil() as u32;
        match &mut self.nivel_osd {
            Some((s, v, k)) if s.w == w => { (*v, *k) = (n, vez); s.sujo = true }
            _ => {
                let nome = self.m.mundo.focado().unwrap_or("").to_string();
                let Some(o) = self.faixas.iter().find(|f| f.nome == nome).or(self.faixas.first()).map(|f| f.saida.clone()).or(self.saidas.outputs().next()) else { return };
                let mut s = self.criar(Layer::Overlay, "simba-nivel", Some(&o), w, 52);
                s.entrou = (self.m.anima && self.nivel_osd.is_none()).then(Instant::now);
                s.camada.set_anchor(Anchor::BOTTOM);
                s.camada.set_margin(0, 0, 36, 0);
                // só para ver: o clique passa para o que está embaixo
                if let Ok(r) = Region::new(&self.comp) { s.camada.wl_surface().set_input_region(Some(r.wl_region())) }
                s.camada.commit();
                self.nivel_osd = Some((s, n, vez));
            }
        }
        if ms > 0 { self.depois(ms, move |b| if b.nivel_osd.as_ref().is_some_and(|x| x.2 == vez) { b.nivel_osd = None }) }
    }

    // ── prévia das janelas ──────────────────────────────────────────────────
    fn abrir_previa(&mut self, i: usize) {
        let Some(f) = self.faixa_do_mouse() else { return };
        let (tela, o, v) = (f.nome.clone(), f.saida.clone(), self.m.cfg.lado.vertical());
        // na barra de lado, a prévia pode usar quase a tela toda
        let tw = if v { self.saidas.info(&o).and_then(|i| i.logical_size).map_or(1000.0, |s| s.0 as f32 - f.sup.w as f32) } else { f.sup.w as f32 };
        let Some(meio) = f.sup.zonas.iter().find(|z| z.1 == Acao::Tarefa(i)).map(|z| self.ao_longo(z.0)) else { return };
        let Some(g) = self.m.grupos(&tela).get(i).cloned().filter(|g| !g.janelas.is_empty()) else { return };
        if self.previa.as_ref().is_some_and(|p| p.id == g.id) { return }
        self.tirar_dica();
        let (w, h) = paineis::tamanho_previa(g.janelas.len(), tw);
        let mut sup = self.criar(Layer::Overlay, "simba-previa", Some(&o), w as u32, h as u32);
        sup.entrou = (self.m.anima && self.previa.is_none()).then(Instant::now);
        self.encostar(&sup, meio, w, h, 4);
        sup.camada.commit();
        self.dica_n += 1;
        self.previa = Some(Previa { sup, id: g.id, tela, janelas: g.janelas, fotos: Default::default(), vez: self.dica_n });
        self.fotografar(self.dica_n);
    }
    /// Miniaturas novas a cada segundo, só enquanto a prévia está aberta.
    fn fotografar(&self, vez: u64) {
        let Some(p) = self.previa.as_ref().filter(|p| p.vez == vez) else { return };
        let (l, tx) = (p.janelas.iter().map(|j| j.endereco.clone()).collect::<Vec<_>>(), self.tx.clone());
        let e = p.sup.esc;
        let max = (((paineis::PREVIA.0 - 16.0) * e) as u32, (118.0 * e) as u32);
        if self.m.miniaturas { std::thread::spawn(move || for j in l { miniatura(&tx, vez, j, max) }); }
        self.depois(1000, move |b| b.fotografar(vez));
    }
    /// Dá para ver miniaturas? Senão a barra mostra só o título.
    fn previas(&self) -> bool { self.m.miniaturas && std::env::var_os("SIMBA_BARRA_SEM_PREVIA").is_none() }
    fn acertar_previa(&mut self) {
        let Some(p) = &self.previa else { return };
        let l = self.m.grupos(&p.tela).into_iter().find(|g| g.id == p.id).map(|g| g.janelas).unwrap_or_default();
        if l.is_empty() { self.previa = None; return }
        let p = self.previa.as_mut().unwrap();
        if l.len() != p.janelas.len() {
            let (w, h) = paineis::tamanho_previa(l.len(), 4000.0);
            p.sup.pronta = false;
            p.sup.camada.set_size(w as u32, h as u32);
            p.sup.camada.commit();
        }
        p.janelas = l;
        p.sup.sujo = true;
    }
    /// Fecha a prévia se o mouse já não está nela nem no ícone dela.
    fn soltar_previa(&mut self) {
        if self.previa.is_none() { return }
        self.depois(300, |b| {
            let Some(p) = &b.previa else { return };
            let nela = b.mouse.as_ref().is_some_and(|m| p.sup.e(&m.0));
            let no_icone = b.faixa_do_mouse().and_then(|f| { let i = match f.sup.em(b.mouse.as_ref()?.1)?.1 { Acao::Tarefa(i) => i, _ => return None }; b.m.grupos(&f.nome).get(i).map(|g| g.id == p.id) }).unwrap_or(false);
            if !nela && !no_icone { b.previa = None }
        });
    }
    /// Meio de uma área, medido ao longo da barra.
    fn ao_longo(&self, r: Ret) -> f32 { if self.m.cfg.lado.vertical() { r.y + r.h / 2.0 } else { r.x + r.w / 2.0 } }
    /// Põe uma superfície de `w`×`h` ao lado da barra, centrada em `meio` e sem sair da tela.
    fn encostar(&self, s: &Sup, meio: f32, w: f32, h: f32, folga: i32) {
        let l = self.m.cfg.lado;
        let (tam, max) = (if l.vertical() { h } else { w }, self.faixa_do_mouse().or(self.faixas.first()).map_or(1000.0, |f| f.sup.w.max(f.sup.h) as f32));
        let p = (meio - tam / 2.0).clamp(6.0, (max - tam - 6.0).max(6.0)) as i32;
        s.camada.set_anchor(match l { Lado::Baixo => Anchor::LEFT | Anchor::BOTTOM, Lado::Cima | Lado::Esq => Anchor::LEFT | Anchor::TOP, Lado::Dir => Anchor::RIGHT | Anchor::TOP });
        if l.vertical() { s.camada.set_margin(p, folga, 0, folga) } else { s.camada.set_margin(folga, 0, folga, p) }
    }
    fn tirar_dica(&mut self) { self.dica = None; self.dica_n += 1 }
    fn pedir_dica(&mut self) {
        self.tirar_dica();
        let n = self.dica_n;
        let aqui = self.faixa_do_mouse().and_then(|f| f.sup.em(self.mouse.as_ref()?.1)).map(|z| z.1.clone());
        if let (Some(Acao::Tarefa(i)), true, None) = (aqui, self.previas(), &self.painel) {
            // com uma prévia já aberta, deslizar pelos ícones troca na hora
            if self.previa.is_some() { self.abrir_previa(i) } else { self.depois(400, move |b| if b.dica_n == n && b.painel.is_none() && b.m.arrasto.is_none() { b.abrir_previa(i) }) }
        }
        self.soltar_previa();
        self.depois(550, move |b| {
            if b.dica_n != n || b.previa.is_some() || b.painel.is_some() || b.m.arrasto.is_some() { return }
            let Some(f) = b.faixa_do_mouse() else { return };
            let Some((r, a)) = b.mouse.as_ref().and_then(|m| f.sup.em(m.1)) else { return };
            let (meio, o) = (b.ao_longo(*r), f.saida.clone());
            let s = b.m.letras.cortar(&barra::dica(&b.m, a, &f.nome), 11.0, false, 360.0);
            if s.is_empty() { return }
            let w = (b.m.letras.largura(&s, 11.0, false) + 20.0).ceil();
            let sup = b.criar(Layer::Overlay, "simba-dica", Some(&o), w as u32, 26);
            b.encostar(&sup, meio, w, 26.0, 6);
            if let Ok(r) = Region::new(&b.comp) { sup.camada.wl_surface().set_input_region(Some(r.wl_region())) }
            sup.camada.commit();
            b.dica = Some((sup, s));
        });
    }

    // ── desenho ─────────────────────────────────────────────────────────────
    fn pintar(&mut self) {
        let c = self.m.cfg.tema.clone();
        let lado = self.m.cfg.lado;
        let (mouse, apertado) = (self.mouse.clone(), self.aperto.is_some());
        let em = |s: &Sup| mouse.as_ref().filter(|m| s.e(&m.0)).map(|m| m.1);
        if !self.m.abrindo.is_empty() && self.m.abriram() { for f in &mut self.faixas { f.sup.sujo = true } }
        for f in &mut self.faixas {
            let (nome, (w, h), p) = (f.nome.clone(), f.sup.tam(), em(&f.sup));
            quadro(&mut f.sup, &mut self.m, &self.shm, &self.qh, &c, p, apertado, |ui, m| barra::desenhar(ui, m, w, h, &nome));
            if !self.m.abrindo.is_empty() { f.sup.sujo = true }
        }
        let (hist, sil) = (&self.historico, self.silencio);
        if let Some(Painel { tipo, sup, .. }) = &mut self.painel {
            let (tela, p) = (sup.tam(), em(sup));
            let espera = matches!(tipo, Tipo::Iniciar(i) if matches!(i.vidro, Vidro::Esperando(_)));
            if !espera { quadro(sup, &mut self.m, &self.shm, &self.qh, &c, p, apertado, |ui, m| match tipo {
                Tipo::Iniciar(i) => { let pref = m.cfg.iniciar.clone(); iniciar::desenhar(ui, i, &mut m.apps, &m.guardado, &pref, tela, lado) }
                Tipo::Menu(l, x) => { let x = *x; paineis::desenhar_menu(ui, l, |w, h| paineis::lugar(tela, lado, x, w, h)) }
                Tipo::Colar(e) => colar::desenhar(ui, e, tela),
                Tipo::Nuvem(e) => nuvem::desenhar(ui, e, tela, lado),
                Tipo::Sistema(e) => sistema::desenhar(ui, e, &mut m.apps, tela),
                Tipo::Central(e) => paineis::desenhar_central(ui, e, &m.central, tela, lado),
                Tipo::Calendario(n, rolo) => { paineis::desenhar_calendario(ui, *n, tela, lado); paineis::desenhar_historico(ui, hist, sil, rolo, &mut m.apps, tela, lado) }
                Tipo::Ocultos(x) => {
                    let l: Vec<_> = m.bandeja().1.into_iter().map(|i| { let ic = m.icones[i].clone(); let a = m.icone_da_bandeja(&ic); (i, ic, a) }).collect();
                    let l: Vec<_> = l.iter().map(|(i, ic, a)| (*i, ic, a.clone())).collect();
                    paineis::desenhar_ocultos(ui, &l, &m.guardados(), tela, lado, *x)
                }
            }) }
        }
        if let Some(q) = &mut self.previa {
            let (tam, p, l, f) = (q.sup.tam(), em(&q.sup), &q.janelas, &q.fotos);
            quadro(&mut q.sup, &mut self.m, &self.shm, &self.qh, &c, p, apertado, |ui, m| paineis::desenhar_previa(ui, l, f, &m.mundo.ativa, tam));
        }
        if let Some((s, n, _)) = &mut self.nivel_osd {
            let r = ret(0.0, 0.0, s.w as f32, s.h as f32);
            quadro(s, &mut self.m, &self.shm, &self.qh, &c, None, false, |ui, _| {
                let c = ui.c;
                ui.t.caixa(r, 12.0, c.cartao().alfa(0.97));
                ui.t.borda(r, 12.0, c.texto.alfa(0.16));
                if let Some(g) = n.glifo() { ui.t.simbolo(g, 22.0, c.texto, ret(16.0, 0.0, 26.0, r.h)) }
                match n.valor {
                    Some(v) => {
                        let b = ret(56.0, r.h / 2.0 - 3.0, 176.0, 6.0);
                        ui.t.caixa(b, 3.0, c.texto.alfa(0.22));
                        if v > 0.0 { ui.t.caixa(ret(b.x, b.y, (b.w * v).max(6.0), b.h), 3.0, c.realce()) }
                        ui.t.texto(&n.texto, 14.0, true, c.texto, ret(b.dir(), 0.0, r.w - b.dir() - 16.0, r.h), Al::Dir);
                    }
                    None => { ui.t.texto(&n.texto, 14.0, true, c.texto, ret(54.0, 0.0, r.w - 68.0, r.h), Al::Esq); }
                }
            });
        }
        if let Some(s) = &mut self.sup_avisos {
            let (p, l, f, md, mut mexe) = (em(s), &self.avisos, self.fontes, self.medida, false);
            quadro(s, &mut self.m, &self.shm, &self.qh, &c, p, apertado, |ui, m| { let a = m.anima; mexe = avisos::desenhar(ui, l, &mut m.apps, f, md, a) });
            if mexe { s.sujo = true }
        }
        if let Some((sup, s)) = &mut self.dica {
            let r = ret(0.0, 0.0, sup.w as f32, sup.h as f32);
            quadro(sup, &mut self.m, &self.shm, &self.qh, &c, None, false, |ui, _| {
                ui.t.caixa(r, 6.0, ui.c.cartao());
                ui.t.borda(r, 6.0, ui.c.texto.alfa(0.16));
                ui.t.texto(s, 11.0, false, ui.c.texto, r, Al::Meio);
            });
        }
    }

    // ── ações ───────────────────────────────────────────────────────────────
    fn procurar(&mut self, fora: Option<(String, Vec<Achado>)>) {
        let Some(Painel { tipo: Tipo::Iniciar(i), sup, .. }) = &mut self.painel else { return };
        match fora { Some((q, v)) => { if q != i.texto { return } i.fora = v } None => { let _ = self.tx_busca.send(i.texto.clone()); } }
        i.achados = iniciar::procurar(&i.texto, &self.m.apps, &self.m.guardado, &i.fora);
        sup.sujo = true;
    }
    fn abrir_app(&mut self, id: &str) {
        self.m.comecou(id);
        self.sujar();
        soltar(&["simba-app", "--", "gtk-launch", &format!("{id}.desktop")]);
        soltar(&["/usr/share/simba-apps/configuracoes/iniciar", "usar", id]);
    }
    fn nivel(&mut self, k: &'static str, v: i64) {
        if self.m.central[k] == v { return }
        self.m.central[k] = v.into();
        self.toque = Some(Instant::now());
        let _ = self.tx_nivel.send((k, v));
        self.sujar();
    }
    /// Clique: `r` é a área tocada, para o menu nascer em cima dela.
    fn agir(&mut self, a: Acao, r: Ret, botao: u32) {
        let x = self.ao_longo(r);
        let (esq, dir) = (botao == ESQ, botao == DIR);
        let (tela, saida) = self.faixa_do_mouse().map(|f| (f.nome.clone(), Some(f.saida.clone()))).unwrap_or_else(|| (self.painel.as_ref().map(|p| p.tela.clone()).unwrap_or_default(), None));
        // clicar na barra dispensa a prévia, menos num app com várias janelas: ali ela é a escolha
        if matches!(a, Acao::Tarefa(_) | Acao::Iniciar | Acao::Icone(_) | Acao::Seta | Acao::Central | Acao::Relogio | Acao::Area(_) | Acao::Atualizar | Acao::Item(_) | Acao::Ind(_)) {
            if let (Acao::Tarefa(i), true, true) = (&a, esq, self.previas()) {
                if self.m.grupos(&tela).get(*i).is_some_and(|g| g.janelas.len() > 1) { self.fechar(); return self.abrir_previa(*i) }
            }
            self.previa = None;
        }
        if let Some(Painel { tipo: Tipo::Sistema(m), sup, .. }) = &mut self.painel {
            match a {
                Acao::Resultado(n) if esq => { let f = m.ativar(n); return self.fazer(f) }
                Acao::FecharSub => { m.voltar(); sup.sujo = true; return }
                Acao::Resultado(_) => return,
                _ => {}
            }
        }
        match a {
            Acao::Nada | Acao::Volume | Acao::Brilho | Acao::Revela => {}
            Acao::Item("simba.menu") if dir => soltar(&["xdg-terminal-exec"]),
            Acao::Item("simba.menu") => self.menu_sistema(r#"toggle {"menu":"root"}"#, saida),
            Acao::Item("simba.active-window") => if let Some(j) = self.m.janela_ativa().cloned() { if esq { self.focar(&j, &tela) } else { compositor::fechar(&j) } },
            Acao::Item(id) => self.agir_item(id, botao, saida),
            Acao::Ind(i) => self.agir_indicador(i),
            Acao::Fechar => self.fechar(),
            Acao::Iniciar if dir => self.menu_sistema(r#"toggle {"menu":"root"}"#, saida),
            Acao::Iniciar => self.abrir("iniciar".into(), Tipo::Iniciar(Box::new(Iniciar::novo())), saida),
            Acao::Tarefa(i) => {
                let Some(g) = self.m.grupos(&tela).get(i).cloned() else { return };
                let chave = format!("tarefa:{}:{botao}", g.id);
                if dir { let m = self.menu_da_tarefa(&g); return self.abrir(chave, Tipo::Menu(m, x), saida) }
                let atalho = !g.id.starts_with("classe:");
                if botao == MEIO { self.fechar(); if atalho { self.abrir_app(&g.id) } return }
                match &g.janelas[..] {
                    // já abrindo: o segundo clique impaciente não abre duas vezes
                    [] => { self.fechar(); if self.m.abrindo_ha(&g.id).is_none_or(|t| t > 4.0) { self.abrir_app(&g.id) } }
                    [j] => {
                        self.fechar();
                        if j.endereco == self.m.mundo.ativa && !j.minimizada() { if self.m.opcoes("tarefas")["cliqueMinimiza"] != false { compositor::minimizar(j) } } else { self.focar(j, &tela) }
                    }
                    l => {
                        let m = Menu { titulo: self.m.nome(&g), itens: l.iter().map(|j| Item::novo(j.titulo.clone(), if j.minimizada() { '\u{F05B0}' } else { '\u{F05AF}' }, Acao::Focar(j.clone()))).collect() };
                        self.abrir(chave, Tipo::Menu(m, x), saida)
                    }
                }
            }
            Acao::Focar(j) => { let tela = self.previa.as_ref().map(|p| p.tela.clone()).unwrap_or(tela); self.previa = None; self.fechar(); self.focar(&j, &tela) }
            Acao::FecharJanelas(l) => { self.fechar(); for j in &l { compositor::fechar(j) } }
            Acao::Novo(id) => { self.fechar(); self.abrir_app(&id) }
            Acao::FixarBarra(id, sim) => {
                soltar(&["barra-tarefas", if sim { "fixar" } else { "desafixar" }, &id]);
                match &mut self.painel { Some(Painel { tipo: Tipo::Iniciar(i), sup, .. }) => { i.fechar_sub(); sup.sujo = true } _ => self.fechar() }
            }
            Acao::Icone(i) => {
                let (Some(ic), Some(bus)) = (self.m.icones.get(i).cloned(), self.bus.clone()) else { return };
                // o ícone da sincronização é nosso: o painel dele mora aqui na barra
                if ic.id == nuvem::ICONE && botao == ESQ { return self.abrir_nuvem(x, saida) }
                let (tx, chave) = (self.tx.clone(), format!("icone:{}:{}", ic.dono, ic.caminho));
                if self.painel.as_ref().is_some_and(|p| p.chave == chave) { return self.fechar() }
                // programa travado não pode travar a barra
                std::thread::spawn(move || {
                    if !dir && !ic.so_menu && bandeja::clicar(&bus, &ic, botao == MEIO) { let _ = tx.send(Msg::Pedido("fechar".into())); return }
                    let l = bandeja::menu(&bus, &ic);
                    let _ = tx.send(Msg::Menu(chave, x, l, i));
                });
            }
            Acao::Opcao(i, id) => {
                if let (Some(ic), Some(bus)) = (self.m.icones.get(i).cloned(), self.bus.clone()) { std::thread::spawn(move || bandeja::escolher(&bus, &ic, id)); }
                self.fechar()
            }
            Acao::Sub(i, tit, l) => if let Some(Painel { tipo: Tipo::Menu(m, _), sup, .. }) = &mut self.painel { *m = paineis::da_bandeja(i, &tit, &l); sup.sujo = true },
            Acao::Nuvem(q) => {
                soltar(nuvem::comando(q));
                // mostra a mudança na hora; a próxima leitura confirma
                if let Some(Painel { tipo: Tipo::Nuvem(n), sup, .. }) = &mut self.painel {
                    match q { "sincronizar" => n.v["rodando"] = true.into(), _ => n.v["pausado"] = (q == "pausar").into() }
                    sup.sujo = true;
                }
            }
            Acao::Seta => self.abrir("seta".into(), Tipo::Ocultos(x), saida),
            Acao::Atualizar if dir => soltar(&["configuracoes", "sistema"]),
            Acao::Atualizar => soltar(&["simba-atualizar", "aplicar"]),
            Acao::Aviso(id) => {
                let Some(q) = self.avisos.iter().find(|q| q.id == id) else { return };
                if !dir {
                    if let Some(c) = avisos::comando(&q.exec) { soltar(&c) }
                    else if let (true, Some(c)) = (q.padrao, &self.bus_avisos) { avisos::acionado(c, id) }
                    else if !q.app.is_empty() { soltar(&avisos::destino(&q.app, &q.titulo)) }
                }
                self.tirar_aviso(id, 2)
            }
            Acao::Colar(n) => if let Some(Painel { tipo: Tipo::Colar(c), .. }) = &self.painel { if let Some(l) = c.comando(n, false) { self.fechar(); self.soltar_ja(l) } },
            Acao::SoCopiar(n) => if let Some(Painel { tipo: Tipo::Colar(c), .. }) = &self.painel { if let Some(l) = c.comando(n, true) { self.fechar(); soltar(&l) } },
            Acao::TirarCopia(n) => if let Some(Painel { tipo: Tipo::Colar(c), sup, .. }) = &mut self.painel { c.tirar(n); sup.sujo = true },
            Acao::LimparCopias | Acao::NaoLimpar => if let Some(Painel { tipo: Tipo::Colar(c), sup, .. }) = &mut self.painel { c.limpar = a == Acao::LimparCopias; sup.sujo = true },
            Acao::EsvaziarCopias => if let Some(Painel { tipo: Tipo::Colar(c), sup, .. }) = &mut self.painel { c.esvaziar(); sup.sujo = true },
            Acao::FecharAviso(id) => self.tirar_aviso(id, 2),
            Acao::Hist(i) => {
                let Some(q) = self.historico.get(i).cloned() else { return };
                let s = |k: &str| q[k].as_str().unwrap_or("");
                let c = avisos::comando(s("execArgv")).or_else(|| (!s("app").is_empty()).then(|| avisos::destino(s("app"), s("summary"))));
                if dir || c.is_none() { avisos::tirar(s("arquivo")); return self.ler_historico() }
                avisos::tirar(s("arquivo"));
                self.fechar();
                soltar(&c.unwrap());
            }
            Acao::TirarHist(i) => { if let Some(q) = self.historico.get(i) { avisos::tirar(q["arquivo"].as_str().unwrap_or("")) } self.ler_historico() }
            Acao::LimparHist => { avisos::limpar_tudo(); self.ler_historico() }
            Acao::Silencio => self.alternar_silencio(),
            Acao::FecharJanela(j) => compositor::fechar(&j),
            Acao::Pag(f) => if let Some(Painel { tipo: Tipo::Central(c), sup, .. }) = &mut self.painel { **c = Central::nova(f); sup.sujo = true; self.reler() },
            Acao::Midia(n, k) => {
                if k == "PlayPause" { self.m.central["midia"]["toca"] = (self.m.central["midia"]["toca"] != true).into() }
                std::thread::spawn(move || if let Ok(c) = zbus::blocking::Connection::session() { ligacoes::mandar(&c, &n, k) });
                self.toque = Some(Instant::now());
                self.sujar();
                self.depois(1000, |b| b.reler());
            }
            Acao::Som(k, id, n) => {
                let campo = if k == "saida-audio" { "saidas_audio" } else { "entradas_audio" };
                for x in self.m.central[campo].as_array_mut().into_iter().flatten() { x["padrao"] = (x["nome"] == n.as_str()).into() }
                self.toque = Some(Instant::now());
                soltar(&["simba-central", k, &id, &n]);
                self.sujar();
            }
            Acao::Rede { nome, salva, usa, senha } => if let Some(Painel { tipo: Tipo::Central(c), sup, .. }) = &mut self.painel {
                sup.sujo = true;
                c.senha.clear();
                c.aviso = None;
                if usa || (senha && !salva) { c.aberta = if c.aberta == nome { String::new() } else { nome } } else { self.conectar(nome, salva, None) }
            },
            Acao::Conectar(n) => if let Some(Painel { tipo: Tipo::Central(c), .. }) = &mut self.painel { let s = std::mem::take(&mut c.senha); if !s.is_empty() { self.conectar(n, false, Some(s)) } },
            Acao::Desligar(n) => {
                if let Some(Painel { tipo: Tipo::Central(c), .. }) = &mut self.painel { c.aberta.clear() }
                let tx = self.tx.clone();
                std::thread::spawn(move || { dados::saida(&["nmcli", "connection", "down", "id", &n]); let _ = tx.send(Msg::Rede(n, Ok(()))); });
            }
            Acao::Aparelho(mac, usa) => {
                if let Some(Painel { tipo: Tipo::Central(c), sup, .. }) = &mut self.painel { c.tentando = mac.clone(); sup.sujo = true }
                let tx = self.tx.clone();
                std::thread::spawn(move || { dados::saida(&["timeout", "20", "bluetoothctl", if usa { "disconnect" } else { "connect" }, &mac]); let _ = tx.send(Msg::Rede(mac, Ok(()))); });
            }
            Acao::Central if botao == MEIO => self.mudo(),
            Acao::Id("mostrar-area") => { compositor::pedir("dispatch janelas.mostrar_area()"); }
            Acao::Central if dir => soltar(&["configuracoes", "inicio"]),
            Acao::Central => self.abrir("central".into(), Tipo::Central(Box::new(Central::nova(Folha::Geral))), saida),
            Acao::Relogio => self.abrir("relogio".into(), Tipo::Calendario(0, 0.0), saida),
            Acao::Mes(p) => if let Some(Painel { tipo: Tipo::Calendario(n, _), sup, .. }) = &mut self.painel { *n += p; sup.sujo = true },
            Acao::Area(n) => compositor::despachar(&format!("simba.dsp.focus({{ workspace = \"{n}\" }})")),
            Acao::Cmd(c) => { self.fechar(); soltar(&c) }
            Acao::Mudo => self.mudo(),
            Acao::Ligar("naoperturbe") => self.alternar_silencio(),
            Acao::Ligar("chamada-mudo") => {
                self.m.central["chamada"]["mudo"] = (self.m.central["chamada"]["mudo"] != true).into();
                self.toque = Some(Instant::now());
                soltar(&["simba-central", "chamada-mudo"]);
                self.sujar();
            }
            Acao::Ligar(k) => {
                let campo = if k == "escuro" { "claro" } else { k };
                self.m.central[campo] = (self.m.central[campo] != true).into();
                self.toque = Some(Instant::now());
                soltar(&["simba-central", k]);
                self.sujar();
            }
            // ── dentro do Menu Iniciar ──
            a => {
                let Some(Painel { tipo: Tipo::Iniciar(i), sup, .. }) = &mut self.painel else { return };
                sup.sujo = true;
                let pos = self.mouse.as_ref().map_or((0.0, 0.0), |m| m.1);
                let id = match &a { Acao::App(id) => Some(id.clone()), Acao::Resultado(n) => match i.achados.get(*n).map(|x| &x.acao) { Some(Acao::App(id)) => Some(id.clone()), _ => None }, _ => None };
                if let (true, Some(id)) = (dir, id) { i.contexto = Some((id, pos.0, pos.1)); return }
                if !esq { return }
                match a {
                    Acao::FecharSub => i.fechar_sub(),
                    Acao::App(id) => { self.fechar(); self.abrir_app(&id) }
                    Acao::Resultado(n) => { if let Some(x) = i.achados.get(n).cloned() { self.agir(x.acao, r, ESQ) } }
                    Acao::Pagina(p) => { i.pagina = p; i.rolo = 0.0; i.foco = None }
                    Acao::Remover(id) => { i.fechar_sub(); i.remover = Some(id) }
                    Acao::Energia => { i.fechar_sub(); i.energia = true }
                    Acao::Ini("tudo-fix") => i.tudo_fix = !i.tudo_fix,
                    Acao::Ini("tudo-rec") => i.tudo_rec = !i.tudo_rec,
                    Acao::Ini("categorias") => { i.cat = None; i.foco = None }
                    Acao::Ini("conta") => i.conta = true,
                    Acao::Ini(v) => { (i.cat, i.foco) = (None, None); iniciar::gravar("visaoTodos", v.into()); self.m.cfg.iniciar["visaoTodos"] = v.into() }
                    Acao::Cat(n) => { (i.cat, i.foco) = (Some(n), None) }
                    Acao::Trocar(l) => { self.fechar(); soltar(&iniciar::trocar(&l)) }
                    Acao::Pedir(k) => { let (_, _, c, confirma) = iniciar::energia(k); i.fechar_sub(); if confirma { i.pedir = Some(k) } else { self.fechar(); soltar(&c) } }
                    Acao::FixarInicio(..) | Acao::Frente(_) => {
                        i.fechar_sub();
                        let mut l = iniciar::fixados(&self.m.cfg.iniciar, &self.m.apps);
                        match a {
                            Acao::Frente(id) => { l.retain(|x| *x != id); l.insert(0, id) }
                            Acao::FixarInicio(id, sim) => { l.retain(|x| *x != id); if sim { l.push(id) } }
                            _ => {}
                        }
                        iniciar::gravar_fixados(&l);
                        self.m.cfg.iniciar["fixados"] = serde_json::json!(l);
                    }
                    _ => {}
                }
            }
        }
    }
    /// Cola depois que o compositor devolveu o teclado ao app.
    fn soltar_ja(&self, l: Vec<String>) { self.depois(60, move |_| soltar(&l)) }
    fn conectar(&mut self, n: String, salva: bool, senha: Option<String>) {
        if let Some(Painel { tipo: Tipo::Central(c), sup, .. }) = &mut self.painel { c.aberta.clear(); c.tentando = n.clone(); c.aviso = None; sup.sujo = true }
        let tx = self.tx.clone();
        std::thread::spawn(move || { let r = ligacoes::conectar(&n, salva, senha.as_deref()); let _ = tx.send(Msg::Rede(n, r)); });
    }
    fn focar(&self, j: &compositor::Janela, tela: &str) { let a = self.m.mundo.area_do_monitor(tela); compositor::focar(j, j.minimizada().then_some(a.as_str())) }
    fn mudo(&mut self) {
        self.m.central["mudo"] = (self.m.central["mudo"] != true).into();
        self.toque = Some(Instant::now());
        soltar(&["simba-central", "mudo"]);
        self.sujar();
    }
    fn menu_da_tarefa(&self, g: &barra::Grupo) -> Menu {
        let mut v: Vec<Item> = g.janelas.iter().map(|j| Item::novo(j.titulo.clone(), if j.minimizada() { '\u{F05B0}' } else { '\u{F05AF}' }, Acao::Focar(j.clone()))).collect();
        if !v.is_empty() { v.push(Item::linha()) }
        if !g.id.starts_with("classe:") {
            v.push(Item::novo(t(if g.janelas.is_empty() { "Abrir" } else { "Nova janela" }), '\u{F03CC}', Acao::Novo(g.id.clone())));
            v.push(Item::novo(t(if g.fixado { "Desafixar da barra" } else { "Fixar na barra" }), if g.fixado { '\u{F0404}' } else { '\u{F0403}' }, Acao::FixarBarra(g.id.clone(), !g.fixado)));
        }
        if !g.janelas.is_empty() { v.push(Item::novo(t(if g.janelas.len() > 1 { "Fechar todas as janelas" } else { "Fechar janela" }), '\u{F0156}', Acao::FecharJanelas(g.janelas.clone()))) }
        v.push(Item::linha());
        v.push(Item::novo(t("Configurações da barra"), '\u{F0493}', Acao::Cmd(vec!["configuracoes".into(), "barra".into()])));
        Menu { titulo: self.m.nome(g), itens: v }
    }
    fn menu_da_barra(&self) -> Menu {
        let c = |l: &[&str]| Acao::Cmd(l.iter().map(|s| s.to_string()).collect());
        Menu { titulo: String::new(), itens: vec![
            Item::novo(t("Gerenciador de Tarefas"), '\u{F0128}', c(&["gerenciador-tarefas"])),
            Item::novo(t("Mostrar área de trabalho"), '\u{F01C4}', Acao::Id("mostrar-area")),
            Item::linha(),
            Item::novo(t("Configurações da barra"), '\u{F0493}', c(&["configuracoes", "barra"])),
        ] }
    }
    fn soltar_arrasto(&mut self) {
        let Some((de, dx)) = self.m.arrasto.take() else { return };
        self.sujar();
        let Some(tela) = self.faixa_do_mouse().map(|f| f.nome.clone()) else { return };
        let g = self.m.grupos(&tela);
        if de >= g.len() { return }
        let para = barra::alvo(&g, de, dx, &self.m.celulas(&g));
        if para == de { return }
        let fixos = g.iter().filter(|x| x.fixado).count();
        let mut l: Vec<String> = g.iter().map(|x| x.id.clone()).collect();
        let id = l.remove(de);
        l.insert(para, id);
        if g[de].fixado || para < fixos {
            l.truncate(fixos + (!g[de].fixado) as usize);
            // vale já; o arquivo gravado chega em seguida pelo vigia
            for o in self.m.cfg.esquerda.iter_mut().chain(&mut self.m.cfg.centro).chain(&mut self.m.cfg.direita) { if o["id"] == "tarefas" { o["fixados"] = serde_json::json!(l) } }
            let mut c = vec!["barra-tarefas".to_string(), "ordem".into()];
            c.extend(l);
            soltar(&c);
        } else {
            let ab: Vec<String> = l.split_off(fixos);
            self.m.ordem.retain(|x| !ab.contains(x));
            self.m.ordem.splice(0..0, ab);
        }
    }
    fn arrastar_nivel(&mut self, x: f32) {
        let Some((_, a, _)) = &self.aperto else { return };
        let (k, min) = match a { Acao::Volume => ("volume", 0), Acao::Brilho => ("brilho", 1), _ => return };
        let Some(z) = self.painel.as_ref().and_then(|p| p.sup.zonas.iter().find(|z| z.1 == *a)) else { return };
        let v = paineis::valor(x, z.0).max(min);
        self.nivel(k, v);
    }
    fn tecla(&mut self, e: KeyEvent) {
        let Some(Painel { tipo, sup, .. }) = &mut self.painel else { return };
        sup.sujo = true;
        if let Tipo::Sistema(m) = tipo {
            let texto = e.utf8.filter(|s| !s.is_empty() && !s.chars().any(char::is_control) && !self.mods.ctrl && !self.mods.alt && !self.mods.logo);
            let f = match e.keysym {
                Keysym::Escape if !m.texto.is_empty() && m.modo != sistema::Modo::Digitar => { m.texto.clear(); m.novo_texto(); sistema::Fazer::Nada }
                Keysym::Escape => sistema::Fazer::Fechar,
                Keysym::BackSpace | Keysym::Left if m.texto.is_empty() => { m.voltar(); sistema::Fazer::Nada }
                Keysym::BackSpace => { if self.mods.ctrl { m.texto.clear() } else { m.texto.pop(); } m.novo_texto(); sistema::Fazer::Nada }
                Keysym::Up => { m.andar(-1); sistema::Fazer::Nada }
                Keysym::Down | Keysym::Tab => { m.andar(1); sistema::Fazer::Nada }
                Keysym::Page_Up => { m.andar(-6); sistema::Fazer::Nada }
                Keysym::Page_Down => { m.andar(6); sistema::Fazer::Nada }
                Keysym::Return | Keysym::KP_Enter => { let n = m.sel; m.ativar(n) }
                Keysym::Right if m.texto.is_empty() || m.modo == sistema::Modo::Menu => { let n = m.sel; m.ativar(n) }
                _ => { if let Some(t) = texto { m.texto.push_str(&t); m.novo_texto() } sistema::Fazer::Nada }
            };
            return self.fazer(f);
        }
        if let Tipo::Colar(c) = tipo {
            let pagina = if c.emojis { 9 } else { 8 };
            match e.keysym {
                Keysym::Escape if c.limpar => c.limpar = false,
                Keysym::Return | Keysym::KP_Enter if c.limpar => c.esvaziar(),
                _ if c.limpar => {}
                Keysym::Escape if !c.texto.is_empty() => { c.texto.clear(); c.escrever() }
                Keysym::Escape => self.fechar(),
                Keysym::Return | Keysym::KP_Enter => { let a = if self.mods.shift { Acao::SoCopiar(c.sel) } else { Acao::Colar(c.sel) }; self.agir(a, Ret::default(), ESQ) }
                Keysym::Down => c.andar(0, 1), Keysym::Up => c.andar(0, -1), Keysym::Right => c.andar(1, 0), Keysym::Left => c.andar(-1, 0),
                Keysym::Page_Down => c.andar(0, pagina), Keysym::Page_Up => c.andar(0, -pagina),
                Keysym::Delete if !c.emojis => { let n = c.sel; c.tirar(n) }
                Keysym::BackSpace => { if self.mods.ctrl { c.texto.clear() } else { c.texto.pop(); } c.escrever() }
                _ => if let Some(s) = e.utf8.filter(|s| !s.is_empty() && !s.chars().any(char::is_control) && !self.mods.ctrl && !self.mods.alt && !self.mods.logo) { c.texto.push_str(&s); c.escrever() },
            }
            return;
        }
        let Tipo::Iniciar(i) = tipo else {
            match (e.keysym, tipo) {
                (Keysym::Escape, Tipo::Central(c)) if !c.aberta.is_empty() => { c.aberta.clear(); c.senha.clear() }
                (Keysym::Escape, Tipo::Central(c)) if c.folha != Folha::Geral => self.agir(Acao::Pag(Folha::Geral), Ret::default(), ESQ),
                (Keysym::Escape, _) => self.fechar(),
                (Keysym::Left, Tipo::Calendario(n, _)) => *n -= 1,
                (Keysym::Right, Tipo::Calendario(n, _)) => *n += 1,
                (Keysym::Return | Keysym::KP_Enter, Tipo::Central(c)) if !c.aberta.is_empty() => { let n = c.aberta.clone(); self.agir(Acao::Conectar(n), Ret::default(), ESQ) }
                (Keysym::BackSpace, Tipo::Central(c)) => { c.senha.pop(); }
                (_, Tipo::Central(c)) if !c.aberta.is_empty() => if let Some(s) = e.utf8.filter(|s| !s.chars().any(char::is_control)) { c.senha.push_str(&s) },
                _ => {}
            }
            return;
        };
        if i.sub() {
            let c = i.remover.as_ref().map(|id| iniciar::desinstalar(id)).or(i.pedir.map(|k| iniciar::energia(k).2));
            match (e.keysym, c) {
                (Keysym::Return | Keysym::KP_Enter, Some(c)) => { self.fechar(); soltar(&c) }
                (Keysym::Escape, _) => i.fechar_sub(),
                _ => {}
            }
            return;
        }
        let vazio = i.texto.trim().is_empty();
        let classico = Estilo::de(&self.m.cfg.iniciar) == Estilo::Classico;
        if vazio && !classico {
            match e.keysym {
                Keysym::Down => return i.ir(0.0, 1.0), Keysym::Up => return i.ir(0.0, -1.0), Keysym::Right => return i.ir(1.0, 0.0), Keysym::Left => return i.ir(-1.0, 0.0),
                Keysym::Return | Keysym::KP_Enter => {
                    let Some(id) = i.foco.and_then(|f| i.focos.get(f)).map(|f| f.1.clone()) else { return };
                    let a = match id.strip_prefix("cat:").and_then(|n| n.parse().ok()) { Some(n) => Acao::Cat(n), None => Acao::App(id) };
                    return self.agir(a, Ret::default(), ESQ)
                }
                Keysym::Escape if i.arrasto.is_some() => { (i.arrasto, i.ordem) = (None, None); self.aperto = None; return }
                Keysym::Escape if i.cat.is_some() => { (i.cat, i.foco) = (None, None); return }
                _ => {}
            }
        }
        if classico && vazio && i.pagina != Pagina::Recentes {
            let inicio = i.pagina == Pagina::Inicio;
            let l = if inicio { iniciar::fixados(&self.m.cfg.iniciar, &self.m.apps) } else { self.m.apps.lista.iter().map(|a| a.id.clone()).collect() };
            let passo = if inicio { 6 } else { 1 };
            match e.keysym {
                Keysym::Down => return i.andar(passo, l.len()),
                Keysym::Up => return i.andar(-passo, l.len()),
                Keysym::Right if inicio => return i.andar(1, l.len()),
                Keysym::Left if inicio => return i.andar(-1, l.len()),
                Keysym::Return | Keysym::KP_Enter => { if let Some(id) = i.foco.and_then(|f| l.get(f)).cloned() { self.agir(Acao::App(id), Ret::default(), ESQ) } return }
                _ => {}
            }
        }
        match e.keysym {
            Keysym::Escape => if !i.texto.is_empty() { i.texto.clear(); self.novo_texto() } else if i.pagina != Pagina::Inicio { i.pagina = Pagina::Inicio; i.rolo = 0.0 } else { self.fechar() },
            Keysym::Return | Keysym::KP_Enter => if !vazio { let n = i.sel; self.agir(Acao::Resultado(n), Ret::default(), ESQ) },
            Keysym::Down => if vazio { i.rolo += 42.0; i.linha += 1 } else { i.sel = (i.sel + 1).min(i.achados.len().saturating_sub(1)) },
            Keysym::Up => if vazio { i.rolo -= 42.0; i.linha = i.linha.saturating_sub(1) } else { i.sel = i.sel.saturating_sub(1) },
            Keysym::BackSpace => {
                if self.mods.ctrl { let s = i.texto.trim_end(); i.texto = s.rfind(' ').map_or(String::new(), |p| s[..=p].into()) } else { i.texto.pop(); }
                self.novo_texto();
            }
            _ => if let Some(s) = e.utf8.filter(|s| !s.is_empty() && !s.chars().any(char::is_control) && !self.mods.ctrl && !self.mods.alt && !self.mods.logo) { i.texto.push_str(&s); self.novo_texto() },
        }
    }
    fn novo_texto(&mut self) {
        if let Some(Painel { tipo: Tipo::Iniciar(i), .. }) = &mut self.painel { i.sel = 0; i.rolo = 0.0; i.foco = None; i.fora.clear() }
        self.procurar(None);
    }
}
const ESQ: u32 = 0x110;
const DIR: u32 = 0x111;
const MEIO: u32 = 0x112;

#[allow(clippy::too_many_arguments)]
fn quadro(s: &mut Sup, m: &mut Modelo, shm: &Shm, qh: &QueueHandle<Barra>, c: &dados::Tema, mouse: Option<(f32, f32)>, apertado: bool, f: impl FnOnce(&mut Ui, &mut Modelo)) {
    if s.entrou.is_some() { s.sujo = true }
    if !s.pronta || !s.sujo || s.esperando { return }
    let (w, h) = (escala::px(s.w, s.esc), escala::px(s.h, s.esc));
    let t0 = Instant::now();
    let Some(pm) = tiny_skia::Pixmap::new(w as u32, h as u32) else { return };
    let mut imagens = std::mem::take(&mut m.imagens);
    let mut t = Tela { pm, esc: s.esc, letras: m.letras, imagens: &mut imagens, corte: None };
    s.zonas.clear();
    f(&mut Ui { t: &mut t, zonas: &mut s.zonas, mouse, apertado, c }, m);
    let pm = t.pm;
    let t1 = t0.elapsed();
    m.imagens = imagens;
    if s.pool.is_none() { s.pool = SlotPool::new((w * h * 4) as usize, shm).ok() }
    let Some(p) = &mut s.pool else { return };
    let Ok((b, tela)) = p.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
    // entrada: aparece subindo um pouco, em 140 ms
    let k = s.entrou.map_or(1.0, |i| (i.elapsed().as_secs_f32() / 0.14).min(1.0));
    if k < 1.0 {
        let q = 1.0 - (1.0 - k).powi(3);
        let desce = ((1.0 - q) * 14.0 * s.esc) as usize * w as usize * 4 * (m.cfg.lado == Lado::Baixo) as usize;
        let a = (q * 256.0) as u16;
        tela[..desce].fill(0);
        for (d, o) in tela[desce..].chunks_exact_mut(4).zip(pm.data().chunks_exact(4)) { let f = |c: u8| (c as u16 * a >> 8) as u8; d.copy_from_slice(&[f(o[2]), f(o[1]), f(o[0]), f(o[3])]) }
    } else {
        s.entrou = None;
        copiar(tela, pm.data());
    }
    if std::env::var_os("SIMBA_BARRA_TEMPO").is_some() { eprintln!("quadro {w}x{h}: desenho {t1:?}, cópia {:?}", t0.elapsed() - t1) }
    let ws = s.camada.wl_surface();
    s.vista.aplicar(ws, s.w, s.h, s.esc);
    ws.damage_buffer(0, 0, w, h);
    ws.frame(qh, FrameCallbackData(ws.clone()));
    if b.attach_to(ws).is_err() { return }
    s.camada.commit();
    (s.sujo, s.esperando) = (false, true);
}

impl Barra {
    fn sup(&mut self, s: &wl_surface::WlSurface) -> Option<&mut Sup> {
        self.faixas.iter_mut().map(|f| &mut f.sup).chain(self.painel.as_mut().map(|p| &mut p.sup)).chain(self.dica.as_mut().map(|d| &mut d.0)).chain(self.previa.as_mut().map(|p| &mut p.sup)).chain(self.sup_avisos.as_mut()).chain(self.nivel_osd.as_mut().map(|n| &mut n.0)).find(|x| x.e(s))
    }
}
impl captura::ComCaptura for Barra {
    fn fotografada(&mut self, vez: u64, foto: Option<tiny_skia::Pixmap>) { self.por_vidro(vez, foto) }
}
impl escala::ComEscala for Barra {
    fn escala(&mut self, s: &wl_surface::WlSurface, n: f32) { if let Some(x) = self.sup(s) { if x.esc != n { x.esc = n; x.pool = None; x.sujo = true } } }
}
impl CompositorHandler for Barra {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, s: &wl_surface::WlSurface, n: i32) { if let Some(x) = self.sup(s) { if !x.vista.fina() && x.esc != n as f32 { x.esc = n.max(1) as f32; x.pool = None; x.sujo = true } } }
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, s: &wl_surface::WlSurface, _: u32) { if let Some(x) = self.sup(s) { x.esperando = false } }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}
impl OutputHandler for Barra {
    fn output_state(&mut self) -> &mut OutputState { &mut self.saidas }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, o: wl_output::WlOutput) { self.faixa(o) }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, o: wl_output::WlOutput) {
        self.faixas.retain(|f| f.saida != o);
        if self.painel.as_ref().is_some_and(|p| p.saida == o) { self.fechar() }
    }
}
impl LayerShellHandler for Barra {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, l: &LayerSurface) {
        let s = l.wl_surface();
        self.faixas.retain(|f| !f.sup.e(s));
        if self.painel.as_ref().is_some_and(|p| p.sup.e(s)) { self.fechar() }
        if self.dica.as_ref().is_some_and(|d| d.0.e(s)) { self.dica = None }
        if self.previa.as_ref().is_some_and(|d| d.sup.e(s)) { self.previa = None }
        if self.sup_avisos.as_ref().is_some_and(|d| d.e(s)) { self.sup_avisos = None }
        if self.nivel_osd.as_ref().is_some_and(|d| d.0.e(s)) { self.nivel_osd = None }
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, l: &LayerSurface, c: LayerSurfaceConfigure, _: u32) {
        let Some(x) = self.sup(l.wl_surface()) else { return };
        let n = (if c.new_size.0 > 0 { c.new_size.0 } else { x.w }, if c.new_size.1 > 0 { c.new_size.1 } else { x.h });
        if n != (x.w, x.h) { (x.w, x.h) = n; x.pool = None }
        (x.pronta, x.sujo, x.esperando) = (true, true, false);
    }
}
impl SeatHandler for Barra {
    fn seat_state(&mut self) -> &mut SeatState { &mut self.assentos }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, s: wl_seat::WlSeat, c: Capability) {
        if c == Capability::Keyboard && self.teclado.is_none() { self.teclado = self.assentos.get_keyboard(qh, &s, None).ok() }
        if c == Capability::Pointer && self.ponteiro.is_none() { self.ponteiro = self.assentos.get_pointer(qh, &s).ok() }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, c: Capability) {
        if c == Capability::Keyboard { if let Some(k) = self.teclado.take() { k.release() } }
        if c == Capability::Pointer { if let Some(p) = self.ponteiro.take() { p.release() } self.mouse = None }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}
impl KeyboardHandler for Barra {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32, _: &[u32], _: &[Keysym]) {}
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32) {}
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, e: KeyEvent) { self.tecla(e) }
    fn repeat_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, e: KeyEvent) { self.tecla(e) }
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, m: Modifiers, _: RawModifiers, _: u32) { self.mods = m }
}
impl PointerHandler for Barra {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, ev: &[PointerEvent]) {
        for e in ev {
            let p = (e.position.0 as f32, e.position.1 as f32);
            let na_barra = self.faixas.iter().any(|f| f.sup.e(&e.surface));
            match e.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    let antes = self.mouse.replace((e.surface.clone(), p)).filter(|m| m.0 == e.surface).map(|m| m.1);
                    if let Some((_, a, p0)) = &self.aperto {
                        let d = if self.m.cfg.lado.vertical() { p.1 - p0.1 } else { p.0 - p0.0 };
                        if let (Acao::Tarefa(i), true) = (a, na_barra) { if self.m.arrasto.is_some() || d.abs() > 6.0 { self.m.arrasto = Some((*i, d)); self.previa = None; self.sujar(); continue } }
                        if let (Some((ESQ, Acao::App(id), p0)), Some(Painel { tipo: Tipo::Iniciar(i), sup, .. })) = (&self.aperto, &mut self.painel) {
                            if sup.e(&e.surface) && !i.sub() && (i.arrasto.is_some() || ((p.0 - p0.0).hypot(p.1 - p0.1) > 10.0 && i.blocos.iter().any(|b| b.0.tem(*p0)))) {
                                i.arrastar(id, p, &self.m.cfg.iniciar, &self.m.apps);
                                sup.sujo = true;
                                continue;
                            }
                        }
                        self.arrastar_nivel(p.0);
                    }
                    let Some(s) = self.sup(&e.surface) else { continue };
                    // só redesenha quando o mouse troca de área
                    let z = |p| s.em(p).map(|z| (z.0.x, z.0.y));
                    if antes.is_none() || antes.and_then(z) != z(p) { s.sujo = true; if na_barra { self.pedir_dica() } }
                }
                PointerEventKind::Leave { .. } => { self.mouse = None; if self.m.arrasto.take().is_some() { self.aperto = None } if let Some(Painel { tipo: Tipo::Iniciar(i), .. }) = &mut self.painel { if i.arrasto.take().is_some() { i.ordem = None; self.aperto = None } } if let Some(s) = self.sup(&e.surface) { s.sujo = true } self.tirar_dica(); self.soltar_previa() }
                PointerEventKind::Press { button, .. } => {
                    self.tirar_dica();
                    self.mouse = Some((e.surface.clone(), p));
                    let Some(s) = self.sup(&e.surface) else { continue };
                    s.sujo = true;
                    let z = s.em(p).map(|z| z.1.clone()).filter(|a| *a != Acao::Revela);
                    match z {
                        Some(a) => { self.aperto = Some((button, a, p)); self.arrastar_nivel(p.0) }
                        None if !na_barra || self.painel.is_some() => if self.painel.as_ref().is_some_and(|p| p.sup.e(&e.surface)) || na_barra { self.fechar() },
                        None if button == DIR => {
                            let (m, o) = (self.menu_da_barra(), self.faixa_do_mouse().map(|f| f.saida.clone()));
                            self.abrir("barra".into(), Tipo::Menu(m, if self.m.cfg.lado.vertical() { p.1 } else { p.0 }), o)
                        }
                        None => {}
                    }
                }
                PointerEventKind::Release { button, .. } => {
                    let Some((b, a, _)) = self.aperto.take() else { continue };
                    if self.m.arrasto.is_some() { self.soltar_arrasto(); continue }
                    if let Some(Painel { tipo: Tipo::Iniciar(i), sup, .. }) = &mut self.painel {
                        if i.arrasto.take().is_some() {
                            sup.sujo = true;
                            if let Some(l) = i.ordem.take() { if l != iniciar::fixados(&self.m.cfg.iniciar, &self.m.apps) { iniciar::gravar_fixados(&l); self.m.cfg.iniciar["fixados"] = serde_json::json!(l) } }
                            continue;
                        }
                    }
                    if let (Acao::Icone(_) | Acao::Item(_), ESQ) = (&a, b) {
                        let onde = self.sup(&e.surface).and_then(|s| s.em(p)).map(|z| z.1.clone());
                        // sobre a setinha: guarda; do cartão dela para fora: devolve
                        if na_barra && onde == Some(Acao::Seta) { self.guardar_na_setinha(&a, true); continue }
                        if matches!(&self.painel, Some(Painel { tipo: Tipo::Ocultos(_), .. })) && !na_barra && onde.is_none() { self.guardar_na_setinha(&a, false); continue }
                    }
                    if a == Acao::Volume { soltar(&["simba-som-volume"]) }
                    let Some(s) = self.sup(&e.surface) else { continue };
                    s.sujo = true;
                    // apertar num lugar e soltar noutro não vale como clique
                    if let Some((r, z)) = s.em(p).cloned() { if b == button && z == a { self.agir(a, r, b) } }
                }
                PointerEventKind::Axis { vertical, .. } => {
                    let v = if vertical.value120 != 0 { vertical.value120 as f64 / 120.0 } else if vertical.discrete != 0 { vertical.discrete as f64 } else { vertical.absolute / 15.0 };
                    self.rolar(p, v, &e.surface);
                }
            }
        }
    }
}
impl Barra {
    fn rolar(&mut self, p: (f32, f32), v: f64, s: &wl_surface::WlSurface) {
        if let Some(Painel { tipo: Tipo::Iniciar(i), sup, .. }) = &mut self.painel {
            if sup.e(s) && !i.sub() {
                sup.sujo = true;
                if !i.texto.trim().is_empty() { let n = i.sel as i64 + if v > 0.0 { 1 } else { -1 }; i.sel = n.clamp(0, i.achados.len().max(1) as i64 - 1) as usize; return }
                let est = Estilo::de(&self.m.cfg.iniciar);
                if i.pagina != Pagina::Inicio || (est != Estilo::Classico && p.0 < i.divisa) { i.rolo += v as f32 * 60.0; return }
            }
        }
        if let Some(Painel { tipo, sup, .. }) = &mut self.painel {
            let na_lista = sup.em(p).is_some_and(|z| !matches!(z.1, Acao::Mes(_))) && p.1 < sup.h as f32 - 374.0;
            match tipo {
                Tipo::Central(c) if c.folha != Folha::Geral && sup.e(s) => { c.rolo += v as f32 * 48.0; sup.sujo = true; return }
                Tipo::Nuvem(c) if sup.e(s) => { c.rolo += v as f32 * 44.0; sup.sujo = true; return }
                Tipo::Colar(c) if sup.e(s) => { c.rolo += v as f32 * 88.0; sup.sujo = true; return }
                Tipo::Sistema(m) if sup.e(s) => { m.rolo += v as f32 * 53.0; sup.sujo = true; return }
                Tipo::Calendario(_, r) if sup.e(s) && na_lista => { *r += v as f32 * 60.0; sup.sujo = true; return }
                _ => {}
            }
        }
        self.roda += v;
        if self.roda.abs() < 1.0 { return }
        let n = self.roda.trunc();
        self.roda = 0.0;
        let a = self.sup(s).and_then(|x| x.em(p)).map(|z| z.1.clone());
        if let Some(Acao::Item(id)) = a { if self.rolar_item(id, n as i64) { return } }
        match (a, &mut self.painel) {
            (Some(Acao::Central | Acao::Volume | Acao::Mudo), _) => { let q = self.m.central["volume"].as_i64().unwrap_or(0); self.nivel("volume", (q - n as i64 * 5).clamp(0, 100)); soltar(&["simba-som-volume"]) }
            (Some(Acao::Brilho), _) => { let q = self.m.central["brilho"].as_i64().unwrap_or(0); self.nivel("brilho", (q - n as i64 * 5).clamp(1, 100)) }
            (Some(Acao::Area(_)), _) => {
                let tela = self.faixa_do_mouse().map(|f| f.nome.clone()).unwrap_or_default();
                let (l, atual) = self.m.areas(&Some(self.m.opcoes("areas")).filter(|o| !o.is_null()).unwrap_or_else(|| self.m.opcoes("simba.workspaces")), &tela);
                let i = l.iter().position(|x| *x == atual).unwrap_or(0) as i64 + n.signum() as i64;
                if let Some(x) = l.get(i.max(0) as usize) { if *x != atual { compositor::despachar(&format!("simba.dsp.focus({{ workspace = \"{x}\" }})")) } }
            }
            (_, Some(Painel { tipo: Tipo::Iniciar(i), .. })) => i.linha = (i.linha as i64 + n.signum() as i64).max(0) as usize,
            (_, Some(Painel { tipo: Tipo::Calendario(m, _), sup, .. })) => { *m += n.signum() as i32; sup.sujo = true }
            _ => {}
        }
    }
}
impl ShmHandler for Barra { fn shm_state(&mut self) -> &mut Shm { &mut self.shm } }
impl ProvidesRegistryState for Barra { fn registry(&mut self) -> &mut RegistryState { &mut self.registro } registry_handlers![OutputState, SeatState]; }
delegate_registry!(Barra);
delegate_dispatch2!(Barra);
