//! Papel de parede e área de trabalho, em processo próprio (`simba-barra area`): se cair, a
//! barra continua; a barra reabre. Mesmos arquivos de antes: a pasta da área de trabalho,
//! `preferencias.json` (seção "area") e o auxiliar `area` das Configurações para mexer nos arquivos.

use crate::{apps::simples, dados::{self, soltar, t}, janela::*, tela::*, ui::*};
use serde_json::{json, Value};
use smithay_client_toolkit::{
    compositor::Region,
    data_device_manager::{data_device::{DataDevice, DataDeviceHandler}, data_offer::{DataOfferHandler, DragOffer}, data_source::{DataSourceHandler, DragSource}, DataDeviceManagerState},
    reexports::{
        calloop::{channel, timer::{TimeoutAction, Timer}, EventLoop, LoopHandle},
        calloop_wayland_source::WaylandSource,
        client::{globals::registry_queue_init, protocol::{wl_data_device::WlDataDevice, wl_data_device_manager::DndAction, wl_data_source::WlDataSource, wl_output, wl_seat, wl_shm, wl_surface}, Connection, QueueHandle},
    },
    seat::{keyboard::{KeyEvent, Keysym}, pointer::{PointerEvent, PointerEventKind}},
    shell::{wlr_layer::{Anchor, KeyboardInteractivity, Layer}, WaylandSurface},
};
use std::{io::{BufRead, Read, Write}, os::unix::net::{UnixListener, UnixStream}, path::PathBuf, process::Child, time::{Duration, Instant}};

const AUX: &str = "/usr/share/simba-apps/configuracoes/area";
const RESIDENTE: &str = "/usr/lib/simba-residente/simba-residente";
const ESQ: u32 = 0x110;
const DIR: u32 = 0x111;
pub const CAMADA_FUNDO: &str = "simba-papel";

pub fn soquete() -> PathBuf { PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or("/tmp".into())).join("simba-area.sock") }
fn aux() -> String { std::env::var("SIMBA_AREA_AUX").unwrap_or(AUX.into()) }

// ── itens e preferências ────────────────────────────────────────────────────
#[derive(Clone, Default, Debug)]
struct Item { nome: String, caminho: String, rotulo: String, pasta: bool, link: bool, imagem: String, icone: String, atalho: bool, lixeira: bool, cheia: bool, sync: String, mime: String, tamanho: f64, mtime: f64 }
fn item(v: &Value) -> Option<Item> {
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let icone = Some(s("arquivoIcone")).filter(|x| !x.is_empty()).or_else(|| v["icones"].as_array()?.iter().filter_map(|i| i.as_str()).find(|i| i.starts_with('/')).map(String::from)).unwrap_or_default();
    Some(Item { nome: s("nome"), caminho: Some(s("caminho")).filter(|c| !c.is_empty())?, rotulo: Some(s("rotulo")).filter(|r| !r.is_empty()).unwrap_or(s("nome")), pasta: v["pasta"] == true, link: v["link"] == true,
        imagem: s("imagem"), icone, atalho: v["atalho"] == true, lixeira: v["especial"] == "lixeira", cheia: v["cheia"] == true,
        sync: v["statusSync"]["tipo"].as_str().unwrap_or("").into(), mime: s("mime"), tamanho: v["tamanho"].as_f64().unwrap_or(0.0), mtime: v["mtime"].as_f64().unwrap_or(0.0) })
}

#[derive(Clone, PartialEq)]
struct Prefs { mostrar: bool, tamanho: String, px: u32, ordenar: String, automatico: bool, grade: bool, ocultos: bool, pasta: String, tela: String, lixeira: bool, posicoes: Value }
fn arq_prefs() -> PathBuf { dados::config().join("configuracoes/preferencias.json") }
fn prefs() -> Prefs {
    let a = &dados::json(arq_prefs())["area"];
    let b = |k: &str, p: bool| a[k].as_bool().unwrap_or(p);
    let s = |k: &str, p: &str| a[k].as_str().unwrap_or(p).to_string();
    Prefs { mostrar: b("mostrarIcones", true), tamanho: s("tamanho", "medio"), px: a["iconePx"].as_u64().unwrap_or(0) as u32, ordenar: s("ordenar", "nome"), automatico: b("automatico", false),
        grade: b("grade", true), ocultos: b("ocultos", false), pasta: s("pasta", ""), tela: s("tela", ""), lixeira: b("lixeira", true), posicoes: if a["posicoes"].is_object() { a["posicoes"].clone() } else { json!({}) } }
}
/// Grava só a chave pedida, sem tocar no resto do arquivo. Null apaga.
fn gravar(k: &str, v: Value) {
    let p = arq_prefs();
    let mut o = dados::json(&p);
    if o.is_null() { if p.exists() { return } o = json!({}) }
    if !o["area"].is_object() { o["area"] = json!({}) }
    if v.is_null() { if let Some(m) = o["area"].as_object_mut() { m.remove(k); } } else { o["area"][k] = v }
    let _ = std::fs::create_dir_all(p.parent().unwrap());
    let novo = p.with_extension("json.simba-area");
    if std::fs::write(&novo, serde_json::to_string_pretty(&o).unwrap()).is_ok() { let _ = std::fs::rename(novo, p); }
}
impl Prefs {
    fn px(&self) -> u32 { if self.px > 0 { self.px } else { match self.tamanho.as_str() { "pequeno" => 32, "grande" => 64, _ => 48 } } }
    fn nome_tamanho(&self) -> &str { if self.px > 0 { "" } else { &self.tamanho } }
    /// (largura, altura) da célula de cada ícone.
    fn celula(&self) -> (f32, f32) {
        match self.px() { 64 => (118.0, 128.0), 32 => (82.0, 86.0), 48 => (98.0, 106.0), p => ((p as f32 * 1.125 + 46.0).round(), (p as f32 * 1.3 + 44.0).round()) }
    }
}
fn ordenar(v: &mut [Item], o: &str) {
    v.sort_by(|x, y| {
        y.lixeira.cmp(&x.lixeira).then(y.pasta.cmp(&x.pasta)).then_with(|| match o {
            "tamanho" => x.tamanho.total_cmp(&y.tamanho), "tipo" => x.mime.cmp(&y.mime), "data" => y.mtime.total_cmp(&x.mtime), _ => std::cmp::Ordering::Equal,
        }).then_with(|| simples(&x.rotulo).cmp(&simples(&y.rotulo)))
    });
}

/// Onde fica cada ícone (x, y da célula), na ordem de `itens`.
fn lugares(itens: &[Item], p: &Prefs, w: f32, h: f32) -> Vec<(f32, f32)> {
    let (cw, ch) = p.celula();
    let (x0, y0) = (10.0, 10.0);
    let lin = (((h - y0 - 10.0) / ch).floor() as i64).max(1);
    let col = (((w - x0 - 10.0) / cw).floor() as i64).max(1);
    let mut ocupado = std::collections::HashSet::new();
    let mut r = vec![None; itens.len()];
    let mut resto = vec![];
    for (i, it) in itens.iter().enumerate() {
        let q = if p.automatico { &Value::Null } else { &p.posicoes[&it.nome] };
        if let (Some(c), Some(l)) = (q["c"].as_i64(), q["r"].as_i64()) {
            // célula além da grade (ícones maiores, tela menor) encosta na borda
            let (c, l) = (c.min(col - 1).max(0), l.min(lin - 1).max(0));
            if ocupado.insert((c, l)) { r[i] = Some((x0 + c as f32 * cw, y0 + l as f32 * ch)); continue }
        } else if let (Some(x), Some(y), false) = (q["x"].as_f64(), q["y"].as_f64(), p.grade) {
            if (x as f32) < w - 20.0 && (y as f32) < h - 20.0 { r[i] = Some((x as f32, y as f32)); continue }
        }
        resto.push(i);
    }
    let mut k = 0i64;
    for i in resto {
        while ocupado.contains(&(k / lin, k % lin)) { k += 1 }
        ocupado.insert((k / lin, k % lin));
        r[i] = Some((x0 + (k / lin) as f32 * cw, y0 + (k % lin) as f32 * ch));
        k += 1;
    }
    r.into_iter().map(|x| x.unwrap_or((x0, y0))).collect()
}

// ── menu ────────────────────────────────────────────────────────────────────
#[derive(Clone, Default)]
struct Linha { id: &'static str, rotulo: String, glifo: char, tecla: String, sub: Vec<Linha>, marca: Option<bool>, radio: bool, forte: bool, ativo: bool, sep: bool }
fn l(id: &'static str, r: &str, g: char) -> Linha { Linha { id, rotulo: t(r), glifo: g, ativo: true, ..Default::default() } }
fn sep() -> Linha { Linha { sep: true, ..Default::default() } }
impl Linha {
    fn tecla(mut self, k: &str) -> Linha { self.tecla = t(k); self }
    fn marca(mut self, v: bool) -> Linha { self.marca = Some(v); self }
    fn radio(mut self, v: bool) -> Linha { self.radio = v; self.glifo = if v { '\u{F043E}' } else { ' ' }; self }
    fn sub(mut self, s: Vec<Linha>) -> Linha { self.sub = s; self }
    fn se(mut self, v: bool) -> Linha { self.ativo = v; self }
    fn alto(&self) -> f32 { if self.sep { 9.0 } else { 34.0 } }
}
struct Menu { x: f32, y: f32, icone: bool, linhas: Vec<Linha>, rapidas: Vec<Linha>, sel: Option<usize>, sub: Option<usize>, subsel: Option<usize>, sup: Sup }

/// Campo de texto de uma linha (renomear).
struct Campo { s: Vec<char>, cur: usize, anc: usize }
impl Campo {
    fn sel(&self) -> (usize, usize) { (self.cur.min(self.anc), self.cur.max(self.anc)) }
    fn tirar_sel(&mut self) -> bool { let (a, b) = self.sel(); if a == b { return false } self.s.drain(a..b); (self.cur, self.anc) = (a, a); true }
    fn texto(&self) -> String { self.s.iter().collect() }
    fn tecla(&mut self, e: &KeyEvent, ctrl: bool, shift: bool) {
        let n = self.s.len();
        let (a, b) = self.sel();
        let ir = match e.keysym {
            Keysym::Left => Some(if a != b && !shift { a } else { self.cur.saturating_sub(1) }),
            Keysym::Right => Some(if a != b && !shift { b } else { (self.cur + 1).min(n) }),
            Keysym::Home => Some(0), Keysym::End => Some(n), _ => None,
        };
        if let Some(c) = ir { self.cur = c; if !shift { self.anc = c } return }
        match e.keysym {
            Keysym::BackSpace => if !self.tirar_sel() && self.cur > 0 { self.cur -= 1; self.s.remove(self.cur); self.anc = self.cur },
            Keysym::Delete => if !self.tirar_sel() && self.cur < n { self.s.remove(self.cur); },
            Keysym::a | Keysym::A if ctrl => { self.anc = 0; self.cur = n }
            _ => if let Some(s) = e.utf8.as_ref().filter(|s| !s.is_empty() && !s.chars().any(char::is_control) && !ctrl) {
                self.tirar_sel();
                for c in s.chars().filter(|c| *c != '/') { self.s.insert(self.cur, c); self.cur += 1 }
                self.anc = self.cur;
            },
        }
    }
}
struct Renomear { item: Item, campo: Campo, tela: String, sup: Sup }
struct Props { info: Value, sup: Sup }

// ── estado ──────────────────────────────────────────────────────────────────
struct Tela { saida: wl_output::WlOutput, nome: String, x: i32, y: i32, papel: Sup, mesa: Sup, fundo: Option<tiny_skia::Pixmap>, antigo: Option<tiny_skia::Pixmap>, revela: Option<Instant>, oculto: bool }
struct Aperto { botao: u32, inicio: (f32, f32), atual: (f32, f32), tela: String, item: Option<String>, arrasto: bool, laco: bool, serial: u32 }
/// Ícones saindo daqui como um arrasto de verdade: qualquer janela pode recebê-los. Largar a fonte cancela.
struct Levado { _fonte: DragSource, icone: wl_surface::WlSurface, _mem: Option<smithay_client_toolkit::shm::slot::SlotPool>, uris: String, textos: String }
impl Drop for Levado { fn drop(&mut self) { self.icone.destroy() } }
const MIME_URI: &str = "text/uri-list";
const MIME_ICONE: &str = "application/x-simba-icone";
enum Msg { Lista(Vec<Item>), Papel(String, String, Option<tiny_skia::Pixmap>), Pedido(String, Option<UnixStream>), Feito(Value, bool), Info(Value), Arquivo(usize, String), Imagem((String, u32), Option<tiny_skia::Pixmap>), Soltou(String, Vec<String>) }

struct Area {
    b: Base<Area>, tx: channel::Sender<Msg>, laco: LoopHandle<'static, Area>,
    letras: &'static Letras, imagens: Imagens, pedidas: std::collections::HashSet<(String, u32)>, tema: dados::Tema,
    telas: Vec<Tela>, itens: Vec<Item>, sel: Vec<String>, p: Prefs, pasta: String, listar: std::sync::mpsc::Sender<(String, bool, bool)>,
    mouse: Option<(wl_surface::WlSurface, (f32, f32))>, aperto: Option<Aperto>, clique: Option<(String, Instant)>,
    menu: Option<Menu>, ren: Option<Renomear>, props: Option<Props>, pendente: String,
    papel: String, animado: Option<(Child, Instant)>, sem_capa: bool, anima: bool,
    /// Ícones entrando em cena: a vez de cada um e quando começou (só depois que a figura dele carregou).
    entrando: std::collections::HashMap<String, (u32, Option<Instant>)>,
    ddm: Option<DataDeviceManagerState>, dispositivo: Option<DataDevice>, levado: Option<Levado>, fim: bool,
    /// Pasta (ou Lixeira) debaixo do que está sendo arrastado: fica destacada e recebe os arquivos.
    alvo: Option<String>,
}

pub fn rodar() -> i32 {
    if UnixStream::connect(soquete()).is_ok() { eprintln!("simba-barra area: já está rodando"); return 3 }
    match abrir() { Ok(()) => 0, Err(e) => { eprintln!("simba-barra area: {e}"); 1 } }
}
fn abrir() -> Result<(), Box<dyn std::error::Error>> {
    let con = Connection::connect_to_env()?;
    let (globais, fila) = registry_queue_init::<Area>(&con)?;
    let qh = fila.handle();
    let mut laco: EventLoop<'static, Area> = EventLoop::try_new()?;
    let lh = laco.handle();
    WaylandSource::new(con, fila).insert(lh.clone())?;
    let (tx, rx) = channel::channel();
    lh.insert_source(rx, |e, _, a: &mut Area| if let channel::Event::Msg(m) = e { a.receber(m) })?;
    // lista os arquivos fora da linha que desenha; rajadas viram uma leitura só
    let (listar, pedidos) = std::sync::mpsc::channel::<(String, bool, bool)>();
    let t1 = tx.clone();
    std::thread::spawn(move || while let Ok(mut q) = pedidos.recv() {
        while let Ok(n) = pedidos.recv_timeout(Duration::from_millis(200)) { q = n }
        let mut c = vec![RESIDENTE.to_string(), "area-listar".into(), aux(), q.0.clone()];
        if q.1 { c.push("--ocultos".into()) }
        if q.2 { c.push("--lixeira".into()) }
        let s = if std::path::Path::new(RESIDENTE).exists() && std::env::var_os("SIMBA_AREA_AUX").is_none() { dados::saida(&c.iter().map(String::as_str).collect::<Vec<_>>()) }
            else { let mut c = c[2..].to_vec(); c.insert(1, "listar".into()); dados::saida(&c.iter().map(String::as_str).collect::<Vec<_>>()) };
        if let Ok(Value::Array(v)) = serde_json::from_str::<Value>(&s) { if t1.send(Msg::Lista(v.iter().filter_map(item).collect())).is_err() { return } }
    });
    let ddm = DataDeviceManagerState::bind(&globais, &qh).ok();
    let mut a = Area {
        b: crate::base!(&globais, &qh), tx: tx.clone(), laco: lh.clone(), letras: Box::leak(Box::new(Letras::abrir("monospace"))), imagens: Imagens::default(), pedidas: Default::default(),
        tema: dados::Config::ler().tema, telas: vec![], itens: vec![], sel: vec![], p: prefs(), pasta: String::new(), listar,
        mouse: None, alvo: None, aperto: None, clique: None, menu: None, ren: None, props: None, pendente: String::new(),
        papel: String::new(), animado: None, sem_capa: false, anima: !crate::compositor::pedir("j/getoption animations:enabled").contains("\"int\": 0"), ddm, dispositivo: None, levado: None, entrando: Default::default(), fim: false,
    };
    // o aviso de assento novo só vem para os que aparecem depois
    for s in a.b.assentos.seats().collect::<Vec<_>>() { a.novo_assento(&s) }
    a.pasta = a.p.pasta.clone();
    if a.pasta.is_empty() { a.pasta = dados::saida(&["xdg-user-dir", "DESKTOP"]).trim().to_string() }
    if a.pasta.is_empty() { a.pasta = dados::casa().to_string_lossy().into() }
    a.papel = papel_atual();
    if e_animado(&a.papel) { a.abrir_animado(); a.sem_capa = a.animado.is_some() }
    a.relistar();
    a.depois(6000, |_| crate::bloqueio::publicar_se_mudou());
    // pastas vigiadas: 0 área de trabalho, 1 lixeira, 2 preferências, 3 tema e fundo, 4 estado da conta
    let lixo = dados::casa().join(".local/share/Trash/files");
    let t1 = tx.clone();
    // conta nova: as pastas ainda não existem, e sem elas o papel de parede escolhido depois não apareceria
    for p in [dados::config().join("configuracoes"), dados::estado().join("simba/current")] { let _ = std::fs::create_dir_all(p); }
    dados::vigiar(vec![PathBuf::from(&a.pasta), lixo, dados::config().join("configuracoes"), dados::estado().join("simba/current"), dados::estado().join("conta")], move |i, n| { let _ = t1.send(Msg::Arquivo(i, n)); });
    lh.insert_source(Timer::from_duration(Duration::from_secs(15)), |_, _, a: &mut Area| { a.relistar(); TimeoutAction::ToDuration(Duration::from_secs(15)) })?;
    lh.insert_source(Timer::from_duration(Duration::from_secs(1)), |_, _, a: &mut Area| { a.vigiar_animado(); TimeoutAction::ToDuration(Duration::from_millis(500)) })?;
    let _ = std::fs::remove_file(soquete());
    let l = UnixListener::bind(soquete())?;
    std::thread::spawn(move || for mut s in l.incoming().flatten() {
        let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
        let mut p = String::new();
        let _ = std::io::BufReader::new((&mut s).take(4096)).read_line(&mut p);
        if tx.send(Msg::Pedido(p.trim().into(), Some(s))).is_err() { return }
    });
    while !a.fim { laco.dispatch(None, &mut a)?; a.pintar() }
    a.parar_animado();
    let _ = std::fs::remove_file(soquete());
    Ok(())
}
fn papel_atual() -> String { std::fs::canonicalize(dados::estado().join("simba/current/background")).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default() }
pub fn e_animado(p: &str) -> bool { let n = p.rsplit('/').next().unwrap_or(""); (n.starts_with("animado-") && n.ends_with(".png")) || n.ends_with(".video.png") }

/// A imagem cobrindo w×h (corta o que sobra), pela média de cada bloco: rápido e sem serrilhado.
fn cobrir(arq: &str, w: u32, h: u32) -> Option<tiny_skia::Pixmap> {
    let o = if arq.to_lowercase().ends_with(".png") { tiny_skia::Pixmap::load_png(arq).ok() } else { None };
    let Some(o) = o else { return foto(arq, w, h) };
    let (ow, oh) = (o.width() as f32, o.height() as f32);
    let k = (ow / w as f32).min(oh / h as f32);
    let (x0, y0) = ((ow - w as f32 * k) / 2.0, (oh - h as f32 * k) / 2.0);
    let mut p = tiny_skia::Pixmap::new(w, h)?;
    let (s, d, ow) = (o.data(), p.data_mut(), o.width() as usize);
    let faixa = |i: u32, z: f32, max: f32| { let a = (z + i as f32 * k).floor() as usize; (a, ((z + (i + 1) as f32 * k).floor() as usize).max(a + 1).min(max as usize)) };
    let cols: Vec<_> = (0..w).map(|x| faixa(x, x0, ow as f32)).collect();
    for y in 0..h {
        let (ya, yb) = faixa(y, y0, oh);
        for (x, &(xa, xb)) in cols.iter().enumerate() {
            let mut soma = [0u32; 4];
            for yy in ya..yb { for xx in xa..xb { let q = (yy * ow + xx) * 4; for c in 0..4 { soma[c] += s[q + c] as u32 } } }
            let n = ((yb - ya) * (xb - xa)) as u32;
            let q = (y as usize * w as usize + x) * 4;
            for c in 0..4 { d[q + c] = (soma[c] / n) as u8 }
        }
    }
    Some(p)
}
/// Ícone com a sombra embaixo (como no Windows): borra só a transparência.
fn com_sombra(p: &tiny_skia::Pixmap, escuro: bool) -> Option<tiny_skia::Pixmap> {
    let m = 6i32;
    let (w, h) = (p.width() as i32 + 2 * m, p.height() as i32 + 2 * m);
    let mut a = vec![0f32; (w * h) as usize];
    for (i, px) in p.data().chunks_exact(4).enumerate() {
        let (x, y) = (i as i32 % p.width() as i32 + m, i as i32 / p.width() as i32 + m + 2);
        if y < h { a[(y * w + x) as usize] = px[3] as f32 / 255.0 }
    }
    for _ in 0..2 { for (dx, dy) in [(1, 0), (0, 1)] {
        let o = a.clone();
        for y in 0..h { for x in 0..w {
            let s: f32 = (-2..=2).map(|d| { let (xx, yy) = (x + d * dx, y + d * dy); if xx < 0 || yy < 0 || xx >= w || yy >= h { 0.0 } else { o[(yy * w + xx) as usize] } }).sum();
            a[(y * w + x) as usize] = s / 5.0;
        } }
    } }
    let mut r = tiny_skia::Pixmap::new(w as u32, h as u32)?;
    let f = if escuro { 0.45 } else { 0.16 };
    for (d, v) in r.data_mut().chunks_exact_mut(4).zip(a) { d[3] = (v * f * 255.0) as u8 }
    r.draw_pixmap(m, m, p.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity(), None);
    Some(r)
}

impl Area {
    fn relistar(&self) { let _ = self.listar.send((self.pasta.clone(), self.p.ocultos, self.p.lixeira)); }
    fn sujar(&mut self) { for t in &mut self.telas { t.mesa.sujo = true } }
    fn depois(&self, ms: u64, f: impl FnOnce(&mut Area) + 'static) {
        let mut f = Some(f);
        let _ = self.laco.insert_source(Timer::from_duration(Duration::from_millis(ms)), move |_, _, a: &mut Area| { if let Some(f) = f.take() { f(a) } TimeoutAction::Drop });
    }
    /// A tela que mostra os ícones: a escolhida, senão a do canto 0,0, senão a primeira.
    fn tem_icones(&self, nome: &str) -> bool {
        if !self.p.mostrar { return false }
        if self.p.tela == "*" { return true }
        let alvo = if self.telas.iter().any(|t| t.nome == self.p.tela) { self.p.tela.clone() }
            else { self.telas.iter().find(|t| (t.x, t.y) == (0, 0)).or(self.telas.first()).map(|t| t.nome.clone()).unwrap_or_default() };
        alvo == nome
    }
    fn tela(&self, nome: &str) -> Option<&Tela> { self.telas.iter().find(|t| t.nome == nome) }
    fn lugares_em(&self, nome: &str) -> Vec<(f32, f32)> {
        let Some(t) = self.tela(nome).filter(|t| self.tem_icones(&t.nome)) else { return vec![] };
        lugares(&self.itens, &self.p, t.mesa.w as f32, t.mesa.h as f32)
    }
    fn item_em(&self, nome: &str, p: (f32, f32)) -> Option<usize> {
        let (cw, ch) = self.p.celula();
        self.lugares_em(nome).iter().enumerate().rev().find(|(_, l)| ret(l.0, l.1, cw - 4.0, ch - 4.0).tem(p)).map(|x| x.0)
    }
    fn achar(&self, caminho: &str) -> Option<&Item> { self.itens.iter().find(|i| i.caminho == caminho) }
    fn arquivos_sel(&self) -> Vec<String> { self.sel.iter().filter(|c| !c.starts_with("trash:")).cloned().collect() }

    // ── arquivos ──
    fn rodar_aux(&self, args: Vec<String>, ok: Option<String>, renomear: bool) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let mut c = vec![aux()];
            c.extend(args);
            let o = std::process::Command::new(&c[0]).args(&c[1..]).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output();
            let (s, bom) = o.map(|o| (String::from_utf8_lossy(&o.stdout).into_owned(), o.status.success())).unwrap_or_default();
            let v: Value = serde_json::from_str(&s).unwrap_or(Value::Null);
            if !bom || v.is_null() || !v["erro"].is_null() { soltar(&["notify-send", "-a", "Área de trabalho", v["erro"].as_str().map(String::from).unwrap_or(t("Não foi possível concluir")).as_str()]) }
            else if let Some(m) = ok { soltar(&["notify-send", "-a", "Área de trabalho", &m]) }
            let _ = tx.send(Msg::Feito(v, renomear));
        });
    }
    fn abrir_itens(&self) { for c in &self.sel { self.rodar_aux(vec!["abrir".into(), c.clone()], None, false) } }
    fn copiar(&self, cortar: bool) { let s = self.arquivos_sel(); if !s.is_empty() { let mut a = vec![if cortar { "recortar" } else { "copiar" }.to_string()]; a.extend(s); self.rodar_aux(a, None, false) } }
    fn colar(&self, atalho: bool) { self.rodar_aux(vec![if atalho { "colar-atalho" } else { "colar" }.into(), self.pasta.clone()], None, false) }
    fn excluir(&mut self) {
        let s = self.arquivos_sel();
        if s.is_empty() { return }
        let m = if s.len() == 1 { t("Movido para a lixeira") } else { format!("{}{}", s.len(), t(" itens movidos para a lixeira")) };
        let mut a = vec!["lixeira".to_string()];
        a.extend(s);
        self.rodar_aux(a, Some(m), false);
        self.sel.clear();
        self.sujar();
    }
    fn zoom(&mut self, passos: i64) {
        let novo = (self.p.px() as i64 + 8 * passos).clamp(24, 96) as u32;
        if novo == self.p.px() { return }
        match [("pequeno", 32), ("medio", 48), ("grande", 64)].iter().find(|x| x.1 == novo) {
            Some((n, _)) => { self.p.px = 0; self.p.tamanho = n.to_string(); gravar("iconePx", Value::Null); gravar("tamanho", json!(n)) }
            None => { self.p.px = novo; gravar("iconePx", json!(novo)) }
        }
        self.imagens.esquecer();
        self.pedidas.clear();
        self.sujar();
    }
    /// Pasta ou Lixeira nesse ponto que pode receber o arrasto (nunca um dos próprios ícones arrastados).
    fn recebe_em(&self, tela: &str, p: (f32, f32)) -> Option<&Item> {
        let i = &self.itens[self.item_em(tela, p)?];
        let lider = self.aperto.as_ref().and_then(|a| a.item.as_ref());
        ((i.pasta || i.lixeira) && !(lider.is_some() && (lider == Some(&i.caminho) || self.sel.contains(&i.caminho)))).then_some(i)
    }
    fn mirar(&mut self, s: &wl_surface::WlSurface, p: (f64, f64)) {
        let novo = self.tela_da(s).and_then(|t| self.recebe_em(&t, (p.0 as f32, p.1 as f32))).filter(|i| self.levado.is_some() || !i.lixeira).map(|i| i.caminho.clone());
        if novo != self.alvo { self.alvo = novo; self.sujar() }
    }
    /// Solta no ponto `p`: em cima de uma pasta move para dentro dela; na Lixeira, apaga; no vazio, muda de lugar.
    fn soltar_em(&mut self, tela: &str, a: Aperto, p: (f32, f32)) {
        self.alvo = None;
        let Some(c) = a.item.clone() else { return };
        self.aperto = Some(a);
        let destino = self.recebe_em(tela, p).cloned();
        let Some(a) = self.aperto.take() else { return };
        if let Some(d) = destino {
            let v = self.arquivos_sel();
            if v.is_empty() { return }
            if d.lixeira { return self.excluir() }
            let mut args = vec!["mover".to_string(), d.caminho];
            args.extend(v);
            self.rodar_aux(args, None, false);
            self.sel.clear();
            return self.sujar();
        }
        self.soltar_icone(tela, &c, (p.0 - a.inicio.0, p.1 - a.inicio.1))
    }
    /// Solta o ícone arrastado e os outros selecionados juntos, cada um na célula livre mais perto.
    fn soltar_icone(&mut self, tela: &str, caminho: &str, d: (f32, f32)) {
        let l = self.lugares_em(tela);
        let (cw, ch) = self.p.celula();
        let Some(i) = self.itens.iter().position(|x| x.caminho == caminho) else { return };
        let alvo = (l[i].0 + d.0, l[i].1 + d.1);
        if let Some(j) = self.itens.iter().position(|x| x.lixeira) {
            if !self.itens[i].lixeira && (alvo.0 - l[j].0).abs() < cw / 2.0 && (alvo.1 - l[j].1).abs() < ch / 2.0 { return self.excluir() }
        }
        if self.p.automatico { return }
        let Some(t) = self.tela(tela) else { return };
        let (col, lin) = ((((t.mesa.w as f32 - 20.0) / cw).floor() as i64).max(1), (((t.mesa.h as f32 - 20.0) / ch).floor() as i64).max(1));
        let grupo: Vec<usize> = if self.sel.contains(&caminho.to_string()) { let mut g: Vec<usize> = (0..self.itens.len()).filter(|k| self.sel.contains(&self.itens[*k].caminho)).collect(); g.sort_by_key(|k| *k != i); g } else { vec![i] };
        let mut pos = self.p.posicoes.clone();
        if !self.p.grade {
            for k in grupo { pos[&self.itens[k].nome] = json!({ "x": (l[k].0 + d.0).round(), "y": (l[k].1 + d.1).round() }) }
        } else {
            let cel = |x: f32, y: f32| (((x - 10.0) / cw).round() as i64, ((y - 10.0) / ch).round() as i64);
            let mut ocupadas: std::collections::HashSet<(i64, i64)> = (0..self.itens.len()).filter(|k| !grupo.contains(k)).map(|k| cel(l[k].0, l[k].1)).collect();
            for k in grupo {
                let (c, r) = cel(l[k].0 + d.0, l[k].1 + d.1);
                let (c, r) = (c.clamp(0, col - 1), r.clamp(0, lin - 1));
                let mut melhor: Option<(i64, i64, f32)> = None;
                for raio in 0..col.max(lin) {
                    for dc in -raio..=raio { for dr in -raio..=raio {
                        let (x, y) = (c + dc, r + dr);
                        if x < 0 || y < 0 || x >= col || y >= lin || ocupadas.contains(&(x, y)) { continue }
                        let dist = ((dc * dc + dr * dr) as f32).sqrt();
                        if melhor.is_none_or(|m| dist < m.2) { melhor = Some((x, y, dist)) }
                    } }
                    if melhor.is_some() { break }
                }
                let Some((x, y, _)) = melhor else { continue };
                ocupadas.insert((x, y));
                pos[&self.itens[k].nome] = json!({ "c": x, "r": y });
            }
        }
        self.p.posicoes = pos.clone();
        gravar("posicoes", pos);
        self.sujar();
    }

    // ── papel de parede ──
    fn carregar_papel(&mut self) {
        for t in &mut self.telas {
            if t.papel.w == 0 { continue }
            let (nome, arq, tx, w, h) = (t.nome.clone(), self.papel.clone(), self.tx.clone(), crate::escala::px(t.papel.w, t.papel.esc) as u32, crate::escala::px(t.papel.h, t.papel.esc) as u32);
            std::thread::spawn(move || { let p = cobrir(&arq, w, h); let _ = tx.send(Msg::Papel(nome, arq, p)); });
        }
    }
    fn parar_animado(&mut self) { if let Some((mut c, _)) = self.animado.take() { let _ = c.kill(); let _ = c.wait(); } }
    fn abrir_animado(&mut self) {
        if self.animado.is_some() { return }
        use std::os::unix::process::CommandExt;
        let mut c = std::process::Command::new("simba-fundo");
        c.args(["auto", &self.papel]).env("SIMBA_FUNDO_NATIVO", "1").stdin(std::process::Stdio::null());
        // Seguro: só uma chamada simples do sistema entre fork e exec
        unsafe { c.pre_exec(|| { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM); Ok(()) }); }
        if let Ok(c) = c.spawn() { self.animado = Some((c, Instant::now())) }
    }
    /// Fundo animado: a imagem é a capa; o `simba-fundo` anima por cima e, quando já desenhou, a capa sai.
    fn vigiar_animado(&mut self) {
        if let Some((c, desde)) = &mut self.animado {
            let caiu = c.try_wait().ok().flatten().is_some();
            // ao entrar o animado vem direto; a capa só cobre se ele demorar ou cair
            if self.sem_capa && (caiu || desde.elapsed() > Duration::from_millis(900)) { self.sem_capa = false; for t in &mut self.telas { t.papel.sujo = true } }
            if caiu {
                self.animado = None;
                if self.telas.iter().any(|t| t.oculto) { for t in &mut self.telas { t.oculto = false; t.papel.sujo = true } self.carregar_papel() }
            } else if desde.elapsed() > Duration::from_millis(1500) && self.telas.iter().any(|t| !t.oculto) {
                for t in &mut self.telas { t.oculto = true; t.fundo = None; t.antigo = None; t.papel.pool = None; t.papel.sujo = true }
                unsafe { libc::malloc_trim(0); }
            }
        }
    }
    fn trocar_papel(&mut self) {
        let novo = papel_atual();
        if novo == self.papel || novo.is_empty() { return }
        self.papel = novo;
        self.sem_capa = false;
        self.parar_animado();
        for t in &mut self.telas { if t.oculto { t.oculto = false; t.papel.sujo = true } }
        self.carregar_papel();
        self.depois(1500, |_| crate::bloqueio::publicar_se_mudou());
    }

    // ── mensagens ──
    fn receber(&mut self, m: Msg) {
        match m {
            Msg::Lista(mut v) => {
                ordenar(&mut v, &self.p.ordenar);
                if self.anima {
                    let velhos: std::collections::HashSet<&String> = self.itens.iter().map(|i| &i.caminho).collect();
                    let novos: Vec<String> = v.iter().filter(|i| !velhos.contains(&i.caminho)).map(|i| i.caminho.clone()).collect();
                    for (n, c) in novos.into_iter().enumerate() { self.entrando.insert(c, (n.min(16) as u32, None)); }
                    self.entrando.retain(|c, _| v.iter().any(|i| i.caminho == *c));
                }
                self.itens = v;
                self.sel.retain(|c| self.itens.iter().any(|i| i.caminho == *c));
                if !self.pendente.is_empty() {
                    if let Some(i) = self.itens.iter().find(|i| i.caminho == self.pendente).cloned() { self.pendente.clear(); self.sel = vec![i.caminho.clone()]; self.renomear(i) }
                }
                self.sujar();
            }
            Msg::Papel(nome, arq, p) => {
                if arq != self.papel { return }
                let anima = self.anima;
                if let Some(t) = self.telas.iter_mut().find(|t| t.nome == nome) {
                    if p.is_none() && t.fundo.is_some() { return }
                    if anima && t.fundo.is_some() { t.antigo = t.fundo.take(); t.revela = Some(Instant::now()) }
                    t.fundo = p;
                    t.papel.sujo = true;
                }
                if e_animado(&arq) && self.animado.is_none() {
                    self.depois(450 + if anima { 420 } else { 0 }, move |a| if a.papel == arq { a.abrir_animado() });
                }
            }
            Msg::Imagem(k, p) => { self.imagens.guardar(k, p); self.sujar() }
            Msg::Feito(v, ren) => { if ren { if let Some(c) = v["caminho"].as_str() { self.pendente = c.into() } } if let Some(c) = v["caminho"].as_str().filter(|_| !ren) { self.sel = vec![c.into()] } self.relistar() }
            Msg::Info(v) => if let Some(p) = &mut self.props { p.info = v; p.sup.sujo = true },
            Msg::Soltou(pasta, u) => { let mut a = vec!["soltar".to_string(), pasta]; a.extend(u); self.rodar_aux(a, None, false) }
            Msg::Arquivo(2, n) => if n == "preferencias.json" {
                let n = prefs();
                if n == self.p { return }
                let relista = (&n.pasta, n.ocultos, n.lixeira) != (&self.p.pasta, self.p.ocultos, self.p.lixeira);
                let ordem = n.ordenar != self.p.ordenar;
                if n.px() != self.p.px() { self.imagens.esquecer(); self.pedidas.clear() }
                self.p = n;
                if ordem { let o = self.p.ordenar.clone(); ordenar(&mut self.itens, &o) }
                if relista { if !self.p.pasta.is_empty() { self.pasta = self.p.pasta.clone() } self.relistar() }
                self.sujar();
            },
            Msg::Arquivo(3, n) => { if n == "background" { self.trocar_papel() } else { self.tema = dados::Config::ler().tema; self.sujar() } }
            Msg::Arquivo(..) => self.relistar(),
            Msg::Pedido(p, s) => { let r = self.pedido(&p); if let Some(mut s) = s { let _ = s.write_all(r.as_bytes()); } }
        }
    }
    fn pedido(&mut self, p: &str) -> String {
        let (c, resto) = p.split_once(' ').unwrap_or((p, ""));
        let nome_da_tela = || crate::compositor::pedir("j/monitors").split("\"focused\": true").next().and_then(|s| s.rsplit("\"name\": \"").next()).and_then(|s| s.split('"').next()).map(String::from);
        match c {
            "estado" => return json!({ "entrando": self.entrando.len(), "icones": self.itens.len(), "menu": self.menu.is_some(), "selecao": self.sel.iter().filter_map(|c| self.achar(c)).map(|i| i.nome.clone()).collect::<Vec<_>>(),
                "renomear": self.ren.is_some(), "propriedades": self.props.is_some(), "papel": self.papel, "animado": self.animado.is_some(), "px": self.p.px(),
                "telas": self.telas.iter().map(|t| json!({ "nome": t.nome, "oculto": t.oculto, "fundo": t.fundo.is_some() })).collect::<Vec<_>>() }).to_string(),
            "atualizar" => self.relistar(),
            "zoom" => self.zoom(resto.parse().unwrap_or(0)),
            // Ctrl + roda (o compositor avisa): só vale com o mouse sobre a área de trabalho
            "roda" => if self.mouse.as_ref().is_some_and(|m| self.telas.iter().any(|t| t.mesa.e(&m.0) && self.tem_icones(&t.nome))) { self.zoom(resto.parse().unwrap_or(0)) },
            "selecionar" => self.sel = self.itens.iter().filter(|i| i.nome == resto).map(|i| i.caminho.clone()).collect(),
            "menu" => {
                let tela = nome_da_tela().filter(|n| self.tela(n).is_some()).or(self.telas.first().map(|t| t.nome.clone())).unwrap_or_default();
                let (w, h) = self.tela(&tela).map_or((0.0, 0.0), |t| (t.mesa.w as f32, t.mesa.h as f32));
                self.sel.clear();
                self.abrir_menu(&tela, (w / 2.0, h / 2.0), false);
            }
            "menu-icone" => {
                let Some(i) = self.itens.iter().position(|i| i.nome == resto) else { return "nao".into() };
                let tela = self.telas.iter().find(|t| self.tem_icones(&t.nome)).map(|t| t.nome.clone()).unwrap_or_default();
                let l = self.lugares_em(&tela).get(i).copied().unwrap_or((100.0, 100.0));
                let (cw, ch) = self.p.celula();
                self.sel = vec![self.itens[i].caminho.clone()];
                self.abrir_menu(&tela, (l.0 + cw * 0.7, l.1 + ch * 0.5), true);
            }
            "acao" => { let id: &'static str = Box::leak(resto.to_string().into_boxed_str()); self.menu = None; self.executar(id) }
            "fechar" => { self.menu = None; self.props = None; self.ren = None }
            "renomear-para" => if let Some(r) = &mut self.ren { r.campo = Campo { s: resto.chars().collect(), cur: 0, anc: 0 }; self.concluir(true) },
            _ => return "desconhecido".into(),
        }
        self.sujar();
        "ok".into()
    }

    // ── menu ──
    fn linhas_area(&self) -> Vec<Linha> {
        let p = &self.p;
        vec![
            l("exibir", "Exibir", '\u{F11D9}').sub(vec![
                l("grande", "Ícones grandes", ' ').radio(p.nome_tamanho() == "grande"), l("medio", "Ícones médios", ' ').radio(p.nome_tamanho() == "medio"),
                l("pequeno", "Ícones pequenos", ' ').radio(p.nome_tamanho() == "pequeno"), sep(),
                l("auto", "Organizar ícones automaticamente", ' ').marca(p.automatico), l("grade", "Alinhar ícones à grade", ' ').marca(p.grade), sep(),
                l("mostrar", "Mostrar ícones da área de trabalho", ' ').marca(p.mostrar), l("mostrarLixeira", "Mostrar a Lixeira", ' ').marca(p.lixeira)]),
            l("classificar", "Classificar por", '\u{F04BA}').sub(vec![
                l("nome", "Nome", ' ').radio(p.ordenar == "nome"), l("tamanho", "Tamanho", ' ').radio(p.ordenar == "tamanho"),
                l("tipo", "Tipo de item", ' ').radio(p.ordenar == "tipo"), l("data", "Data de modificação", ' ').radio(p.ordenar == "data")]),
            l("atualizar", "Atualizar", '\u{F0450}').tecla("F5"), sep(),
            l("novo", "Novo", '\u{F0417}').sub(vec![l("novaPasta", "Pasta", '\u{F0257}'), l("novoTexto", "Documento de texto", '\u{F0224}')]), sep(),
            l("colar", "Colar", '\u{F0192}').tecla("Ctrl+V"), l("colarAtalho", "Colar atalho", '\u{F0339}'), sep(),
            l("mostrarArea", "Mostrar a área de trabalho", '\u{F0379}'), sep(),
            l("terminal", "Abrir no Terminal", '\u{F018D}'), l("pasta", "Abrir a pasta da área de trabalho", '\u{F0770}'), sep(),
            l("proximoFundo", "Próximo papel de parede", '\u{F02F9}'), l("fundo", "Alterar papel de parede…", '\u{F0E09}'), sep(),
            l("exibicao", "Configurações de exibição", '\u{F0379}'), l("personalizar", "Personalizar", '\u{F03D8}'), l("config", "Configurações", '\u{F0493}'),
        ]
    }
    fn linhas_icone(&self) -> (Vec<Linha>, Vec<Linha>) {
        let um = (self.sel.len() == 1).then(|| self.achar(&self.sel[0]).cloned()).flatten();
        if let Some(i) = um.as_ref().filter(|i| i.lixeira) {
            return (vec![l("abrir", "Abrir", '\u{F03CC}').tecla("Enter"), l("esvaziarLixeira", "Esvaziar Lixeira", '\u{F0A7A}').se(i.cheia), sep(), l("ocultarLixeira", "Ocultar a Lixeira da área de trabalho", '\u{F0209}')], vec![]);
        }
        let mut v = vec![Linha { forte: true, ..l("abrir", &if self.sel.len() > 1 { format!("{}{} itens", t("Abrir "), self.sel.len()) } else { t("Abrir") }, '\u{F03CC}').tecla("Enter") }];
        if um.as_ref().is_some_and(|i| i.pasta) { v.push(l("terminalItem", "Abrir no Terminal", '\u{F018D}')) }
        if um.as_ref().is_some_and(|i| !i.imagem.is_empty()) { v.push(l("definirFundo", "Definir como papel de parede", '\u{F0E09}')) }
        v.extend([sep(), l("copiarCaminho", if self.sel.len() > 1 { "Copiar caminhos" } else { "Copiar como caminho" }, '\u{F0339}'), l("revelar", "Mostrar no Arquivos", '\u{F0770}'),
            l("enviarLocalSend", "Enviar com LocalSend (celular e PC)", '\u{F011C}'), sep(), l("propriedades", "Propriedades", '\u{F02FD}').tecla("Alt+Enter").se(self.sel.len() == 1)]);
        if um.as_ref().is_some_and(|i| i.atalho) { v.extend([sep(), l("desinstalar", "Desinstalar", '\u{F09E7}')]) }
        let r = vec![l("recortar", "Recortar", '\u{F0190}'), l("copiar", "Copiar", '\u{F018F}'), l("renomear", "Renomear", '\u{F0455}').se(self.sel.len() == 1), l("excluir", "Excluir", '\u{F01B4}')];
        (v, r)
    }
    fn abrir_menu(&mut self, tela: &str, p: (f32, f32), icone: bool) {
        let Some(t) = self.tela(tela) else { return };
        let o = t.saida.clone();
        let (dx, dy) = deslocamento(tela);
        let (linhas, rapidas) = if icone { self.linhas_icone() } else { (self.linhas_area(), vec![]) };
        let s = self.camada(&o, "simba-area-menu");
        self.menu = Some(Menu { x: p.0 + dx, y: p.1 + dy, icone, linhas, rapidas, sel: None, sub: None, subsel: None, sup: s });
    }
    fn camada(&self, o: &wl_output::WlOutput, nome: &str) -> Sup {
        let esc = self.b.saidas.info(o).map_or(1, |i| i.scale_factor).max(1) as f32;
        let c = self.b.camadas.create_layer_surface(&self.b.qh, self.b.comp.create_surface(&self.b.qh), Layer::Overlay, Some(nome.to_string()), Some(o));
        c.set_anchor(Anchor::all());
        c.set_exclusive_zone(-1);
        c.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        c.commit();
        let v = self.b.fina.vista(c.wl_surface(), &self.b.qh);
        Sup::nova(c, v, esc)
    }
    fn executar(&mut self, id: &'static str) {
        let cfg = |p: &[&str]| { let mut c = vec!["configuracoes"]; c.extend(p); soltar(&c) };
        let um = (self.sel.len() == 1).then(|| self.achar(&self.sel[0]).cloned()).flatten();
        let preset = |a: &mut Area, n: &str| { a.p.px = 0; a.p.tamanho = n.into(); gravar("iconePx", Value::Null); gravar("tamanho", json!(n)); a.imagens.esquecer(); a.pedidas.clear() };
        match id {
            "grande" | "medio" | "pequeno" => preset(self, id),
            "auto" => { self.p.automatico = !self.p.automatico; gravar("automatico", json!(self.p.automatico)); if self.p.automatico { self.p.posicoes = json!({}); gravar("posicoes", json!({})) } }
            "grade" => { self.p.grade = !self.p.grade; gravar("grade", json!(self.p.grade)) }
            "mostrar" => { self.p.mostrar = !self.p.mostrar; gravar("mostrarIcones", json!(self.p.mostrar)) }
            "mostrarLixeira" => { self.p.lixeira = !self.p.lixeira; gravar("lixeira", json!(self.p.lixeira)); self.relistar() }
            "ocultarLixeira" => { self.p.lixeira = false; gravar("lixeira", json!(false)); self.sel.clear(); self.relistar();
                soltar(&["notify-send", "-a", "Área de trabalho", &t("Lixeira oculta. Para mostrar de novo: botão direito na área de trabalho › Exibir › Mostrar a Lixeira")]) }
            "esvaziarLixeira" => self.rodar_aux(vec!["esvaziar-lixeira".into()], Some(t("Lixeira esvaziada")), false),
            "nome" | "tamanho" | "tipo" | "data" => { self.p.ordenar = id.into(); gravar("ordenar", json!(id)); self.p.posicoes = json!({}); gravar("posicoes", json!({})); ordenar(&mut self.itens, id) }
            "atualizar" => self.relistar(),
            "novaPasta" => self.rodar_aux(vec!["nova-pasta".into(), self.pasta.clone()], None, true),
            "novoTexto" => self.rodar_aux(vec!["novo-texto".into(), self.pasta.clone()], None, true),
            "colar" => self.colar(false),
            "colarAtalho" => self.colar(true),
            "mostrarArea" => { crate::compositor::pedir("dispatch janelas.mostrar_area()"); }
            "terminal" => soltar(&["simba-app", "--", "xdg-terminal-exec", &format!("--dir={}", self.pasta)]),
            "pasta" => soltar(&["simba-app", "--", "nautilus", "--new-window", &self.pasta]),
            "proximoFundo" => soltar(&["simba-theme-bg-next"]),
            "fundo" => cfg(&["personalizacao", "papel"]),
            "exibicao" => cfg(&["tela"]),
            "personalizar" => cfg(&["personalizacao"]),
            "config" => cfg(&["inicio"]),
            "abrir" => self.abrir_itens(),
            "terminalItem" => if let Some(i) = um { soltar(&["simba-app", "--", "xdg-terminal-exec", &format!("--dir={}", i.caminho)]) },
            "definirFundo" => if let Some(i) = um { soltar(&["simba-theme-bg-set", &i.caminho]) },
            "copiarCaminho" => soltar(&["wl-copy", &self.sel.join("\n")]),
            "revelar" => if let Some(c) = self.sel.first() { soltar(&["simba-app", "--", "nautilus", "--new-window", "--select", c]) },
            "enviarLocalSend" => { let mut c = vec!["localsend".to_string()]; c.extend(self.arquivos_sel()); if c.len() > 1 { soltar(&c) } }
            "propriedades" => if let Some(i) = um.filter(|i| !i.lixeira) { self.propriedades(&i.caminho) },
            "desinstalar" => if let Some(i) = um { soltar(&[aux().as_str(), "desinstalar", &i.caminho]) },
            "recortar" => self.copiar(true),
            "copiar" => self.copiar(false),
            "renomear" => if let Some(i) = um { self.renomear(i) },
            "excluir" => self.excluir(),
            _ => {}
        }
        self.sujar();
    }
    fn renomear(&mut self, i: Item) {
        if i.lixeira { return }
        let Some(tela) = self.telas.iter().find(|t| self.tem_icones(&t.nome)).map(|t| (t.nome.clone(), t.saida.clone())) else { return };
        let s: Vec<char> = i.nome.chars().collect();
        // sem a extensão, como no Windows
        let fim = if i.pasta { s.len() } else { i.nome.rfind('.').filter(|p| *p > 0).map_or(s.len(), |p| i.nome[..p].chars().count()) };
        let sup = self.camada(&tela.1, "simba-area-renomear");
        self.ren = Some(Renomear { item: i, campo: Campo { s, cur: fim, anc: 0 }, tela: tela.0, sup });
    }
    fn concluir(&mut self, salvar: bool) {
        let Some(r) = self.ren.take() else { return };
        let n = r.campo.texto().trim().to_string();
        if salvar && !n.is_empty() && n != r.item.nome { self.rodar_aux(vec!["renomear".into(), r.item.caminho, n], None, false) }
    }
    fn propriedades(&mut self, caminho: &str) {
        let Some(o) = self.telas.first().map(|t| t.saida.clone()) else { return };
        let s = self.camada(&o, "simba-area-propriedades");
        self.props = Some(Props { info: Value::Null, sup: s });
        let (c, tx) = (caminho.to_string(), self.tx.clone());
        std::thread::spawn(move || { let v = serde_json::from_str(&dados::saida(&[&aux(), "info", &c])).unwrap_or(json!({ "erro": true })); let _ = tx.send(Msg::Info(v)); });
    }

    // ── desenho ──
    fn pintar(&mut self) {
        let (shm, qh) = (&self.b.shm, &self.b.qh);
        // papel de parede: cópia direta; na troca, a imagem nova entra por uma faixa inclinada que se abre do meio
        for t in &mut self.telas {
            if t.oculto {
                enviar(&mut t.papel, shm, qh, 1, 1, |b| b.fill(0));
                continue;
            }
            let Some(f) = t.fundo.as_ref().filter(|_| !self.sem_capa) else { continue };
            let (w, h) = (f.width() as i32, f.height() as i32);
            let k = t.revela.map_or(1.0, |q| (q.elapsed().as_secs_f32() / 0.42).min(1.0));
            let k = if k < 0.5 { 4.0 * k * k * k } else { 1.0 - (-2.0 * k + 2.0).powi(3) / 2.0 };
            let antigo = t.antigo.as_ref().filter(|a| a.width() == f.width() && a.height() == f.height() && k < 1.0);
            if antigo.is_some() { t.papel.sujo = true }
            let feito = enviar(&mut t.papel, shm, qh, w, h, |b| {
                copiar(b, f.data());
                let Some(a) = antigo else { return };
                let inclina = -0.18f32;
                let alcance = w as f32 / 2.0 + inclina.abs() * h as f32 / 2.0 + 4.0;
                for y in 0..h {
                    let meio = w as f32 / 2.0 + inclina * (h as f32 / 2.0 - y as f32);
                    let (x0, x1) = ((meio - alcance * k).max(0.0) as usize, (meio + alcance * k).clamp(0.0, w as f32) as usize);
                    let l = (y * w) as usize * 4;
                    for (de, ate) in [(0, x0), (x1.max(x0), w as usize)] { if ate > de { copiar(&mut b[l + de * 4..l + ate * 4], &a.data()[l + de * 4..l + ate * 4]) } }
                }
            });
            if feito && k >= 1.0 && t.antigo.is_some() { t.antigo = None; t.revela = None }
        }
        let apertado = self.aperto.is_some();
        let pmouse = |s: &Sup, m: &Option<(wl_surface::WlSurface, (f32, f32))>| m.as_ref().filter(|m| s.e(&m.0)).map(|m| m.1);
        let nomes: Vec<String> = self.telas.iter().filter(|t| t.mesa.sujo && t.mesa.pronta && !t.mesa.esperando).map(|t| t.nome.clone()).collect();
        for n in nomes {
            let lug = self.lugares_em(&n);
            let i = self.telas.iter().position(|t| t.nome == n).unwrap();
            let precisa: Vec<(String, u32)> = {
                let e = self.telas[i].mesa.esc;
                self.itens.iter().take(lug.len()).filter_map(|it| { let a = if it.imagem.is_empty() { &it.icone } else { &it.imagem }; (!a.is_empty()).then(|| (a.clone(), (self.p.px() as f32 * e).round() as u32)) })
                    .filter(|k| !self.imagens.tem(&(format!("sombra:{}", k.0), k.1)) && !self.pedidas.contains(k)).collect()
            };
            if !precisa.is_empty() {
                let (tx, escuro) = (self.tx.clone(), self.tema.escuro());
                self.pedidas.extend(precisa.iter().cloned());
                std::thread::spawn(move || for k in precisa {
                    let p = carregar(&k.0, k.1).and_then(|p| com_sombra(&p, escuro));
                    if tx.send(Msg::Imagem((format!("sombra:{}", k.0), k.1), p)).is_err() { return }
                });
            }
            let mut luz = vec![1.0; self.itens.len()];
            if !self.entrando.is_empty() {
                let (agora, e, px) = (Instant::now(), self.telas[i].mesa.esc, self.p.px() as f32);
                for (it, l) in self.itens.iter().zip(&mut luz) {
                    let Some((vez, ini)) = self.entrando.get_mut(&it.caminho) else { continue };
                    let a = if it.imagem.is_empty() { &it.icone } else { &it.imagem };
                    if ini.is_none() && (a.is_empty() || self.imagens.tem(&(format!("sombra:{a}"), (px * e).round() as u32))) { *ini = Some(agora + Duration::from_millis(*vez as u64 * 22)) }
                    let k = ini.map_or(0.0, |q| agora.saturating_duration_since(q).as_secs_f32() / 0.24).min(1.0);
                    *l = 1.0 - (1.0 - k).powi(3);
                    if k >= 1.0 { self.entrando.remove(&it.caminho); }
                }
            }
            // sem figura ainda, quem acorda o desenho é a chegada dela
            let segue = self.entrando.values().any(|x| x.1.is_some());
            let (itens, sel, p, aperto, menu_sel, alvo) = (&self.itens, &self.sel, &self.p, &self.aperto, self.menu.is_some(), self.alvo.as_deref());
            let t = &mut self.telas[i];
            let m = pmouse(&t.mesa, &self.mouse);
            quadro(&mut t.mesa, shm, qh, self.letras, &mut self.imagens, &self.tema, m, apertado, |ui| desenhar_mesa(ui, itens, sel, p, &lug, aperto.as_ref().filter(|a| a.tela == n), m.filter(|_| !menu_sel), &luz, alvo));
            if segue { t.mesa.sujo = true }
        }
        let c = &self.tema;
        if let Some(mn) = &mut self.menu {
            let m = pmouse(&mn.sup, &self.mouse);
            let (w, h) = (mn.sup.w as f32, mn.sup.h as f32);
            let (x, y, linhas, rapidas, sel, sub, subsel) = (mn.x, mn.y, &mn.linhas, &mn.rapidas, mn.sel, mn.sub, mn.subsel);
            quadro(&mut mn.sup, shm, qh, self.letras, &mut self.imagens, c, m, apertado, |ui| desenhar_menu(ui, (w, h), (x, y), linhas, rapidas, sel, sub, subsel));
        }
        if let Some(r) = &mut self.ren {
            let (dx, dy) = deslocamento(&r.tela);
            let i = self.itens.iter().position(|i| i.caminho == r.item.caminho);
            let lug = self.telas.iter().find(|t| t.nome == r.tela).map(|t| lugares(&self.itens, &self.p, t.mesa.w as f32, t.mesa.h as f32)).unwrap_or_default();
            let g = i.and_then(|i| lug.get(i)).map_or((r.sup.w as f32 / 2.0 - 60.0, r.sup.h as f32 / 2.0 - 40.0), |l| (l.0 + dx, l.1 + dy));
            let (cel, px, campo) = (self.p.celula(), self.p.px() as f32, &r.campo);
            quadro(&mut r.sup, shm, qh, self.letras, &mut self.imagens, c, None, false, |ui| desenhar_campo(ui, campo, g, cel, px));
        }
        if let Some(pr) = &mut self.props {
            let m = pmouse(&pr.sup, &self.mouse);
            let (w, h, info) = (pr.sup.w as f32, pr.sup.h as f32, &pr.info);
            quadro(&mut pr.sup, shm, qh, self.letras, &mut self.imagens, c, m, apertado, |ui| desenhar_props(ui, (w, h), info));
        }
    }
}
/// Onde a área de trabalho começa na tela (a barra reserva o resto).
fn deslocamento(tela: &str) -> (f32, f32) {
    let v: Value = serde_json::from_str(&crate::compositor::pedir("j/monitors")).unwrap_or_default();
    v.as_array().into_iter().flatten().find(|m| m["name"] == tela).map_or((0.0, 0.0), |m| (m["reserved"][0].as_f64().unwrap_or(0.0) as f32, m["reserved"][1].as_f64().unwrap_or(0.0) as f32))
}

/// No lugar do número do clique: o ícone já saiu num arrasto de verdade e aqui fica só a sombra dele.
const LEVANDO: u32 = u32::MAX;
fn desenhar_mesa(ui: &mut Ui, itens: &[Item], sel: &[String], p: &Prefs, lug: &[(f32, f32)], ap: Option<&Aperto>, mouse: Option<(f32, f32)>, luz: &[f32], alvo: Option<&str>) {
    let (cw, ch) = p.celula();
    let i = p.px() as f32;
    let fs = if i >= 64.0 { 13.0 } else if i <= 32.0 { 11.0 } else { 12.0 };
    let branco = Cor(255, 255, 255, 255);
    let desloc = ap.filter(|a| a.arrasto).map_or((0.0, 0.0), |a| (a.atual.0 - a.inicio.0, a.atual.1 - a.inicio.1));
    let lider = ap.filter(|a| a.arrasto || a.serial == LEVANDO).and_then(|a| a.item.clone());
    for ((it, l), luz) in itens.iter().zip(lug).zip(luz) {
        if *luz <= 0.0 { continue }
        let branco = branco.alfa(*luz);
        let s = sel.contains(&it.caminho);
        let vai = lider.as_ref().is_some_and(|c| *c == it.caminho || (s && sel.contains(c)));
        let (x, y) = if vai { (l.0 + desloc.0, l.1 + desloc.1) } else { *l };
        let r = ret(x, y, cw - 4.0, ch - 4.0);
        let em = mouse.is_some_and(|m| r.tem(m)) && ap.is_none();
        if alvo == Some(it.caminho.as_str()) { ui.t.caixa(r, 4.0, ui.c.realce().alfa(0.35)); ui.t.borda(r, 4.0, ui.c.realce()) }
        else if s { ui.t.caixa(r, 4.0, branco.alfa(0.22)); ui.t.borda(r, 4.0, branco.alfa(0.35)) } else if em { ui.t.caixa(r, 4.0, branco.alfa(0.12)) }
        // entrando: cresce de 80% até o tamanho certo
        let fig = ret(x + (r.w - i) / 2.0, y + 6.0, i, i).dentro(i * 0.1 * (1.0 - luz));
        let arq = if it.imagem.is_empty() { &it.icone } else { &it.imagem };
        let k = (format!("sombra:{arq}"), (i * ui.t.esc) as u32);
        let alfa = if vai && desloc == (0.0, 0.0) { 0.4 } else if vai { 0.85 } else { *luz };
        match ui.t.imagens.pegar_pronta(&k) {
            Some(pm) => { let pm = pm.clone(); ui.t.colado(&pm, fig, alfa) }
            None => if arq.is_empty() || ui.t.imagens.tem(&k) {
                ui.t.simbolo(if it.lixeira { '\u{F0A7A}' } else if it.pasta { '\u{F024B}' } else if it.atalho { '\u{F08C6}' } else { '\u{F0219}' }, i * 0.8, branco, fig)
            },
        }
        if it.link {
            let q = ret(fig.x, fig.baixo() - (i * 0.28).max(10.0), (i * 0.28).max(10.0), (i * 0.28).max(10.0));
            ui.t.caixa(q, 2.0, Cor(0, 0, 0, 140));
            ui.t.simbolo('\u{F005C}', q.w * 0.9, branco, q);
        }
        if !it.sync.is_empty() && *luz >= 1.0 {
            let d = (i * 0.35).round().clamp(16.0, 22.0);
            let q = ret(if it.link { fig.dir() - d + 1.0 } else { fig.x - 1.0 }, fig.baixo() - d + 1.0, d, d);
            let (cor, g) = match it.sync.as_str() { "cloud" => (Cor(66, 133, 244, 255), '\u{F015F}'), "syncing" => (Cor(66, 133, 244, 255), '\u{F04E6}'), "paused" => (Cor(251, 188, 5, 255), '\u{F03E4}'), "error" => (Cor(234, 67, 53, 255), '\u{F0156}'), _ => (Cor(52, 168, 83, 255), '\u{F012C}') };
            ui.t.caixa(q.dentro(-1.0), d / 2.0 + 1.0, Cor(0, 0, 0, 100));
            ui.t.caixa(q, d / 2.0, branco);
            ui.t.caixa(q.dentro(1.5), d / 2.0 - 1.5, cor);
            ui.t.simbolo(g, d * 0.62, branco, q);
        }
        // nome: branco com contorno escuro, legível em qualquer fundo
        let linhas = ui.t.letras.quebrar(&it.rotulo, fs, r.w - 6.0, if s { 4 } else { 2 });
        let mut ly = fig.baixo() + 4.0;
        for txt in &linhas {
            let lr = ret(r.x + 3.0, ly, r.w - 6.0, fs * 1.3);
            for (dx, dy, a) in [(-1.0, 0.0, 0.35), (1.0, 0.0, 0.35), (0.0, -1.0, 0.35), (0.0, 1.0, 0.35), (1.0, 1.0, 0.85)] { ui.t.texto(txt, fs, false, Cor(0, 0, 0, 255).alfa(a * luz), ret(lr.x + dx, lr.y + dy, lr.w, lr.h), Al::Meio); }
            ui.t.texto(txt, fs, false, branco, lr, Al::Meio);
            ly += fs * 1.3;
        }
    }
    if let Some(a) = ap.filter(|a| a.laco) {
        let r = ret(a.inicio.0.min(a.atual.0), a.inicio.1.min(a.atual.1), (a.atual.0 - a.inicio.0).abs(), (a.atual.1 - a.inicio.1).abs());
        ui.t.caixa(r, 4.0, ui.c.realce().alfa(0.18));
        ui.t.borda(r, 4.0, ui.c.realce().alfa(0.75));
    }
}

fn largura_menu(ui: &Ui, l: &[Linha]) -> f32 {
    l.iter().map(|x| ui.t.letras.largura(&x.rotulo, 13.0, x.forte) + 60.0 + if x.tecla.is_empty() { 0.0 } else { 60.0 }).fold(0.0, f32::max).clamp(250.0, 340.0)
}
fn altura_menu(l: &[Linha], rapidas: bool) -> f32 { l.iter().map(Linha::alto).sum::<f32>() + 10.0 + if rapidas { 51.0 } else { 0.0 } }
#[allow(clippy::too_many_arguments)]
fn desenhar_menu(ui: &mut Ui, tela: (f32, f32), p: (f32, f32), linhas: &[Linha], rapidas: &[Linha], sel: Option<usize>, sub: Option<usize>, subsel: Option<usize>) {
    ui.zona(ret(0.0, 0.0, tela.0, tela.1), Acao::Fechar);
    let w = largura_menu(ui, linhas);
    let h = altura_menu(linhas, !rapidas.is_empty());
    let r = ret((p.0 + 2.0).min(tela.0 - w - 6.0).max(6.0).round(), (p.1 + 2.0).min(tela.1 - h - 6.0).max(6.0).round(), w, h);
    let topo = cartao_menu(ui, r, linhas, rapidas, sel, false);
    let Some(i) = sub else { return };
    let Some(s) = linhas.get(i).filter(|x| !x.sub.is_empty()) else { return };
    let sw = largura_menu(ui, &s.sub);
    let sh = altura_menu(&s.sub, false);
    let y = topo + linhas[..i].iter().map(Linha::alto).sum::<f32>();
    let x = if r.dir() + sw + 4.0 < tela.0 { r.dir() - 4.0 } else { r.x - sw + 4.0 };
    cartao_menu(ui, ret(x.round(), (y - 6.0).min(tela.1 - sh - 6.0).max(6.0).round(), sw, sh), &s.sub, &[], subsel, true);
}
/// Um cartão de menu; devolve onde a primeira linha começa.
fn cartao_menu(ui: &mut Ui, r: Ret, linhas: &[Linha], rapidas: &[Linha], sel: Option<usize>, e_sub: bool) -> f32 {
    ui.cartao(r, 8.0);
    let c = ui.c;
    let mut y = r.y + 5.0;
    if !rapidas.is_empty() {
        for (j, q) in rapidas.iter().enumerate() {
            let b = ret(r.x + 9.0 + j as f32 * 46.0, y + 3.0, 44.0, 40.0);
            if q.ativo && ui.toque(b, 6.0, Acao::Id(q.id)) {
                let dw = ui.t.letras.largura(&q.rotulo, 11.0, false) + 14.0;
                let d = ret(b.x + (b.w - dw) / 2.0, b.y - 30.0, dw, 24.0);
                if d.y > 0.0 { ui.t.caixa(d, 4.0, c.texto); ui.t.texto(&q.rotulo, 11.0, false, c.fundo, d, Al::Meio); }
            }
            ui.t.simbolo(q.glifo, 18.0, if q.ativo { c.texto } else { c.texto.alfa(0.35) }, b);
        }
        y += 46.0;
        ui.t.caixa(ret(r.x + 5.0, y, r.w - 10.0, 1.0), 0.0, c.linha());
        y += 5.0;
    }
    let topo = y;
    for (i, x) in linhas.iter().enumerate() {
        let k = ret(r.x + 5.0, y, r.w - 10.0, x.alto());
        y += k.h;
        if x.sep { ui.t.caixa(ret(k.x + 8.0, k.y + 4.0, k.w - 16.0, 1.0), 0.0, c.linha()); continue }
        if x.ativo {
            ui.zona(k, Acao::MenuLinha(e_sub, i));
            if sel == Some(i) { ui.t.caixa(k, 6.0, c.texto.alfa(0.09)); ui.t.caixa(ret(k.x, k.y + 9.0, 3.0, 16.0), 1.5, c.realce()) }
        }
        let cor = if x.ativo { c.texto } else { c.texto.alfa(0.4) };
        let g = match x.marca { Some(true) => '\u{F012C}', Some(false) => ' ', None => x.glifo };
        ui.t.simbolo(g, 16.0, if x.marca == Some(true) || x.radio { c.realce() } else { cor }, ret(k.x + 12.0, k.y, 18.0, k.h));
        let fim = if x.tecla.is_empty() { 0.0 } else { ui.t.texto(&x.tecla, 11.0, false, c.texto3(), ret(k.x, k.y, k.w - 12.0, k.h), Al::Dir) + 12.0 };
        ui.t.texto(&x.rotulo, 13.0, x.forte, cor, ret(k.x + 42.0, k.y, k.w - 70.0 - fim, k.h), Al::Esq);
        if !x.sub.is_empty() { ui.t.simbolo('\u{F0142}', 14.0, c.texto2(), ret(k.dir() - 24.0, k.y, 14.0, k.h)) }
    }
    topo
}
fn desenhar_campo(ui: &mut Ui, campo: &Campo, g: (f32, f32), cel: (f32, f32), px: f32) {
    let c = ui.c;
    let (tela_w, tela_h) = (ui.t.pm.width() as f32 / ui.t.esc, ui.t.pm.height() as f32 / ui.t.esc);
    ui.zona(ret(0.0, 0.0, tela_w, tela_h), Acao::Fechar);
    let fs = if px >= 64.0 { 13.0 } else if px <= 32.0 { 11.0 } else { 12.0 };
    let txt = campo.texto();
    let w = (ui.t.letras.largura(&txt, fs, false) + 18.0).clamp(cel.0 - 4.0, 260.0);
    let r = ret((g.0 + (cel.0 - 4.0) / 2.0 - w / 2.0).clamp(4.0, tela_w - w - 4.0).round(), (g.1 + px + 10.0).round(), w.round(), fs + 12.0);
    ui.cartao(r, 4.0);
    ui.t.borda(r, 4.0, c.realce());
    ui.zona(r, Acao::Nada);
    let tw = ui.t.letras.largura(&txt, fs, false);
    let x0 = if tw + 12.0 > r.w { r.dir() - 6.0 - tw } else { r.x + (r.w - tw) / 2.0 };
    let pos = |n: usize| x0 + ui.t.letras.largura(&campo.s[..n].iter().collect::<String>(), fs, false);
    let (a, b) = campo.sel();
    ui.t.corte = Some(r.dentro(2.0));
    if a != b { let (xa, xb) = (pos(a), pos(b)); ui.t.caixa(ret(xa, r.y + 3.0, xb - xa, r.h - 6.0), 0.0, c.realce().alfa(0.45)) }
    ui.t.texto(&txt, fs, false, c.texto, ret(x0, r.y, tw + 4.0, r.h), Al::Esq);
    ui.t.caixa(ret(pos(campo.cur), r.y + 4.0, 1.0, r.h - 8.0), 0.0, c.texto);
    ui.t.corte = None;
}
fn tamanho_legivel(b: f64) -> String {
    let u = ["bytes", "KB", "MB", "GB", "TB"];
    let (mut v, mut i) = (b, 0);
    while v >= 1024.0 && i < 4 { v /= 1024.0; i += 1 }
    let s = if i == 0 { format!("{v}") } else { format!("{:.*}", if v < 10.0 { 2 } else { 1 }, v) };
    let s = if dados::portugues() { s.replace('.', ",") } else { s };
    if i == 0 { format!("{s} {}", u[0]) } else { format!("{s} {} ({} bytes)", u[i], b as u64) }
}
fn data_legivel(s: f64) -> String {
    if s <= 0.0 { return String::new() }
    let mut d: libc::tm = unsafe { std::mem::zeroed() };
    let n = s as libc::time_t;
    unsafe { libc::localtime_r(&n, &mut d); }
    dados::formatar(&t("dddd, d 'de' MMMM 'de' yyyy, HH:mm"), &d)
}
fn permissoes(o: &str) -> String {
    let Ok(n) = u32::from_str_radix(o, 8) else { return String::new() };
    let q = |b: u32| { let v: Vec<String> = [(4, "ler"), (2, "escrever"), (1, "executar")].iter().filter(|x| b & x.0 != 0).map(|x| t(x.1)).collect(); if v.is_empty() { t("nada") } else { v.join(", ") } };
    format!("{}{}{}{}{}{}", t("Você: "), q(n >> 6), t(" · Grupo: "), q((n >> 3) & 7), t(" · Outros: "), q(n & 7))
}
fn desenhar_props(ui: &mut Ui, tela: (f32, f32), v: &Value) {
    let c = ui.c;
    ui.t.caixa(ret(0.0, 0.0, tela.0, tela.1), 0.0, Cor(0, 0, 0, 90));
    ui.zona(ret(0.0, 0.0, tela.0, tela.1), Acao::Fechar);
    let s = |k: &str| v[k].as_str().map(String::from).or_else(|| v[k].as_f64().map(|n| n.to_string())).unwrap_or_default();
    let mut linhas = vec![];
    if !v.is_null() {
        let casa = dados::casa().to_string_lossy().into_owned();
        let tam = tamanho_legivel(v["tamanho"].as_f64().unwrap_or(0.0)) + &if v["pasta"] == true { format!(" · {} {}{}", s("arquivos"), t("arquivos"), if v["parcial"] == true { t(" (contagem parcial)") } else { String::new() }) } else { String::new() };
        linhas = vec![(t("Nome"), s("nome")), (t("Local"), s("local").replacen(&casa, "~", 1)), (t("Tamanho"), tam), (t("Modificado"), data_legivel(v["mtime"].as_f64().unwrap_or(0.0))),
            (t("Acessado"), data_legivel(v["acesso"].as_f64().unwrap_or(0.0))), (t("Permissões"), permissoes(&s("permissoes")))];
        if !s("destino").is_empty() { linhas.push((t("Aponta para"), s("destino"))) }
    }
    let w = 480.0f32.min(tela.0 - 40.0);
    let quebras: Vec<Vec<String>> = linhas.iter().map(|(_, b)| ui.t.letras.quebrar(b, 13.0, w - 44.0 - 110.0, 3)).collect();
    let h = 22.0 + 46.0 + 13.0 + quebras.iter().map(|q| q.len().max(1) as f32 * 18.0 + 8.0).sum::<f32>() + 62.0;
    let r = ret(((tela.0 - w) / 2.0).round(), ((tela.1 - h) / 2.0).round(), w, h.round());
    ui.cartao(r, 12.0);
    ui.t.simbolo(if v["pasta"] == true { '\u{F024B}' } else { '\u{F0219}' }, 30.0, c.texto, ret(r.x + 22.0, r.y + 22.0, 34.0, 40.0));
    ui.t.texto(&if v.is_null() { t("Carregando…") } else { s("rotulo") }, 16.0, true, c.texto, ret(r.x + 70.0, r.y + 20.0, w - 92.0, 22.0), Al::Esq);
    ui.t.texto(&if s("tipoDescricao").is_empty() { s("mime") } else { s("tipoDescricao") }, 12.0, false, c.texto2(), ret(r.x + 70.0, r.y + 44.0, w - 92.0, 18.0), Al::Esq);
    let mut y = r.y + 22.0 + 46.0 + 6.0;
    ui.t.caixa(ret(r.x + 22.0, y, w - 44.0, 1.0), 0.0, c.linha());
    y += 7.0;
    for ((a, _), q) in linhas.iter().zip(&quebras) {
        ui.t.texto(a, 13.0, false, c.texto3(), ret(r.x + 22.0, y, 104.0, 18.0), Al::Esq);
        for (n, x) in q.iter().enumerate() { ui.t.texto(x, 13.0, false, c.texto, ret(r.x + 22.0 + 110.0, y + n as f32 * 18.0, w - 44.0 - 110.0, 18.0), Al::Esq); }
        y += q.len().max(1) as f32 * 18.0 + 8.0;
    }
    for (j, (rot, id)) in [("Abrir local", "abrirLocal"), ("OK", "ok")].into_iter().enumerate() {
        let b = ret(r.dir() - 22.0 - 96.0 * (2 - j) as f32 - 8.0 * (1 - j) as f32, r.baixo() - 22.0 - 34.0, 96.0, 34.0);
        if j == 1 { ui.t.caixa(b, 6.0, c.realce()) } else { ui.t.caixa(b, 6.0, c.texto.alfa(0.08)) }
        ui.toque(b, 6.0, Acao::Id(id));
        ui.t.texto(&t(rot), 13.0, j == 1, if j == 1 { c.sobre_realce() } else { c.texto }, b, Al::Meio);
    }
}

// ── entrada ─────────────────────────────────────────────────────────────────
impl Area {
    fn tela_da(&self, s: &wl_surface::WlSurface) -> Option<String> { self.telas.iter().find(|t| t.mesa.e(s)).map(|t| t.nome.clone()) }
    fn mouse_mesa(&mut self, e: &PointerEvent, tela: String) {
        let p = (e.position.0 as f32, e.position.1 as f32);
        let ctrl = self.b.mods.ctrl;
        match e.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                let antes = self.mouse.replace((e.surface.clone(), p)).map(|m| m.1);
                let (cw, ch) = self.p.celula();
                let (automatico, lug) = (self.p.automatico, self.lugares_em(&tela));
                if self.levado.is_some() { return }
                if let Some(a) = &mut self.aperto {
                    a.atual = p;
                    let longe = ((p.0 - a.inicio.0).powi(2) + (p.1 - a.inicio.1).powi(2)).sqrt() > 6.0;
                    if a.botao == ESQ && longe && a.item.is_some() && !a.arrasto {
                        a.arrasto = !automatico;
                        if self.levar(&e.surface) { return self.sujar() }
                        if automatico { return }
                    }
                    let Some(a) = &mut self.aperto else { return };
                    if a.botao == ESQ && longe && a.item.is_none() && !lug.is_empty() { a.laco = true }
                    if a.laco {
                        let (x1, y1, x2, y2) = (a.inicio.0.min(p.0), a.inicio.1.min(p.1), a.inicio.0.max(p.0), a.inicio.1.max(p.1));
                        self.sel = self.itens.iter().zip(&lug).filter(|(_, l)| l.0 + 6.0 < x2 && l.0 + cw - 6.0 > x1 && l.1 + 4.0 < y2 && l.1 + ch - 6.0 > y1).map(|(i, _)| i.caminho.clone()).collect();
                    }
                    self.sujar();
                } else if antes.map(|q| self.item_em(&tela, q)) != Some(self.item_em(&tela, p)) { self.sujar() }
            }
            PointerEventKind::Leave { .. } => { self.mouse = None; self.sujar() }
            PointerEventKind::Press { button, serial, .. } => {
                let it = self.item_em(&tela, p).map(|i| self.itens[i].caminho.clone());
                // Shift + botão direito: a Roda de Arquivos, com o que está escolhido (fora de um ícone, ela deixa escolher)
                if button == DIR && self.b.mods.shift {
                    match &it { Some(c) if !self.sel.contains(c) => self.sel = vec![c.clone()], None => self.sel.clear(), _ => {} }
                    let l = self.arquivos_sel();
                    if it.is_none() || !l.is_empty() {
                        let mut c = vec![crate::roda::eu(), "roda".into(), "--".into()];
                        c.extend(l);
                        soltar(&c);
                        return self.sujar();
                    }
                }
                match (&it, button) {
                    (Some(c), ESQ) => {
                        if ctrl { if let Some(k) = self.sel.iter().position(|x| x == c) { self.sel.remove(k); } else { self.sel.push(c.clone()) } }
                        else if !self.sel.contains(c) { self.sel = vec![c.clone()] }
                        if self.clique.as_ref().is_some_and(|q| q.0 == *c && q.1.elapsed() < Duration::from_millis(450)) { self.clique = None; self.sel = vec![c.clone()]; self.abrir_itens() }
                        else { self.clique = Some((c.clone(), Instant::now())) }
                    }
                    (None, ESQ) => if !ctrl { self.sel.clear() },
                    (Some(c), DIR) => { if !self.sel.contains(c) { self.sel = vec![c.clone()] } self.abrir_menu(&tela, p, true) }
                    (None, DIR) => { self.sel.clear(); self.abrir_menu(&tela, p, false) }
                    _ => {}
                }
                self.aperto = Some(Aperto { botao: button, inicio: p, atual: p, tela, item: it, arrasto: false, laco: false, serial });
                self.sujar();
            }
            PointerEventKind::Release { .. } => {
                if self.levado.is_some() { return }
                if let Some(a) = self.aperto.take() {
                    if a.arrasto { let t = a.tela.clone(); self.soltar_em(&t, a, p) }
                }
                self.sujar();
            }
            PointerEventKind::Axis { vertical, .. } => if ctrl {
                let v = if vertical.value120 != 0 { vertical.value120 as f64 / 120.0 } else { vertical.discrete as f64 };
                if v != 0.0 { self.zoom(-v.signum() as i64) }
            },
        }
    }
    /// Começa o arrasto do sistema com os ícones escolhidos. Falso = segue o arrasto só daqui de dentro.
    fn levar(&mut self, de: &wl_surface::WlSurface) -> bool {
        let (Some(ddm), Some(dev), Some(a)) = (&self.ddm, &self.dispositivo, &mut self.aperto) else { return false };
        let arqs: Vec<&Item> = self.itens.iter().filter(|i| !i.lixeira && self.sel.contains(&i.caminho)).collect();
        let Some(it) = self.itens.iter().find(|i| Some(&i.caminho) == a.item.as_ref()) else { return false };
        let uris: String = arqs.iter().map(|i| uri(&i.caminho) + "\r\n").collect();
        let textos = arqs.iter().map(|i| i.caminho.as_str()).collect::<Vec<_>>().join("\n");
        let mut tipos = vec![MIME_ICONE];
        if !arqs.is_empty() { tipos.extend([MIME_URI, "text/plain;charset=utf-8"]) }
        // a figura que acompanha o cursor, com a quantidade quando são vários
        let lado = self.p.px() as f32;
        let esc = self.telas.iter().find(|t| t.nome == a.tela).map_or(1.0, |t| t.mesa.esc);
        let n = esc.ceil().max(1.0) as i32;
        let px = lado as i32 * n;
        let figura = if it.imagem.is_empty() { &it.icone } else { &it.imagem };
        let pronta = self.imagens.pegar_pronta(&(format!("sombra:{figura}"), (lado * esc) as u32)).cloned();
        let icone = self.b.comp.create_surface(&self.b.qh);
        let mut mem = smithay_client_toolkit::shm::slot::SlotPool::new((px * px * 4) as usize, &self.b.shm).ok();
        if let (Some(m), Some(pm)) = (&mut mem, tiny_skia::Pixmap::new(px as u32, px as u32)) {
            let mut t = crate::tela::Tela { pm, esc: n as f32, letras: self.letras, imagens: &mut self.imagens, corte: None };
            let r = ret(0.0, 0.0, lado, lado);
            match pronta {
                Some(f) => t.colado(&f, r, 1.0),
                None => t.simbolo(if it.lixeira { '\u{F0A7A}' } else if it.pasta { '\u{F024B}' } else { '\u{F0219}' }, lado * 0.8, Cor(255, 255, 255, 255), r),
            }
            if arqs.len() > 1 {
                let q = ret(lado - 20.0, 0.0, 20.0, 20.0);
                t.caixa(q, 10.0, self.tema.realce());
                t.texto(&arqs.len().to_string(), 11.0, true, self.tema.sobre_realce(), q, Al::Meio);
            }
            if let Ok((b, buf)) = m.create_buffer(px, px, px * 4, wl_shm::Format::Argb8888) {
                crate::tela::copiar(buf, t.pm.data());
                icone.set_buffer_scale(n);
                if b.attach_to(&icone).is_ok() && smithay_client_toolkit::reexports::client::Proxy::version(&icone) >= 5 { icone.offset(-(lado as i32) / 2, -(lado as i32) / 2) }
                icone.damage_buffer(0, 0, px, px);
            }
        }
        let fonte = ddm.create_drag_and_drop_source(&self.b.qh, tipos, DndAction::Copy | DndAction::Move);
        fonte.start_drag(dev, de, Some(&icone), a.serial);
        icone.commit();
        (a.arrasto, a.serial, self.clique) = (false, LEVANDO, None);
        self.levado = Some(Levado { _fonte: fonte, icone, _mem: mem, uris, textos });
        true
    }
    fn acabou_de_levar(&mut self) { if self.levado.take().is_some() { self.aperto = None; self.alvo = None; self.sujar() } }
    fn mouse_menu(&mut self, e: &PointerEvent) {
        let p = (e.position.0 as f32, e.position.1 as f32);
        self.mouse = Some((e.surface.clone(), p));
        let Some(m) = &mut self.menu else { return };
        let z = m.sup.em(p).map(|z| z.1.clone());
        m.sup.sujo = true;
        match (e.kind.clone(), z) {
            (PointerEventKind::Motion { .. } | PointerEventKind::Enter { .. }, Some(Acao::MenuLinha(false, i))) => { m.sel = Some(i); m.sub = (!m.linhas[i].sub.is_empty()).then_some(i).or(if m.sub == Some(i) { m.sub } else { None }); m.subsel = None }
            (PointerEventKind::Motion { .. }, Some(Acao::MenuLinha(true, i))) => m.subsel = Some(i),
            (PointerEventKind::Press { .. }, Some(Acao::Fechar) | None) => self.menu = None,
            (PointerEventKind::Release { .. }, Some(Acao::MenuLinha(s, i))) => self.ativar(s, i),
            (PointerEventKind::Release { .. }, Some(Acao::Id(id))) => { self.menu = None; self.executar(id) }
            _ => {}
        }
    }
    fn ativar(&mut self, sub: bool, i: usize) {
        let Some(m) = &mut self.menu else { return };
        let x = if sub { m.sub.and_then(|s| m.linhas.get(s)).and_then(|l| l.sub.get(i)) } else { m.linhas.get(i) }.cloned();
        let Some(x) = x.filter(|x| x.ativo && !x.sep) else { return };
        if !x.sub.is_empty() { m.sub = Some(i); m.subsel = x.sub.iter().position(|l| l.ativo && !l.sep); return }
        self.menu = None;
        self.executar(x.id);
    }
    fn tecla_menu(&mut self, e: &KeyEvent) {
        let ctrl = self.b.mods.ctrl;
        let Some(m) = &mut self.menu else { return };
        m.sup.sujo = true;
        let prox = |l: &[Linha], i: Option<usize>, d: i64| -> Option<usize> {
            let n = l.len() as i64;
            let mut k = i.map_or(if d > 0 { -1 } else { 0 }, |x| x as i64);
            for _ in 0..n { k = (k + d).rem_euclid(n); if !l[k as usize].sep && l[k as usize].ativo { return Some(k as usize) } }
            None
        };
        if let Some(s) = m.sub.filter(|_| m.subsel.is_some()) {
            let l = m.linhas[s].sub.clone();
            match e.keysym {
                Keysym::Down => m.subsel = prox(&l, m.subsel, 1), Keysym::Up => m.subsel = prox(&l, m.subsel, -1),
                Keysym::Left | Keysym::Escape => m.subsel = None,
                Keysym::Return | Keysym::KP_Enter | Keysym::space => { let i = m.subsel.unwrap_or(0); self.ativar(true, i) }
                _ => {}
            }
            return;
        }
        let icone = m.icone;
        match e.keysym {
            Keysym::Escape => self.menu = None,
            Keysym::Down => { m.sel = prox(&m.linhas, m.sel, 1); m.sub = None }
            Keysym::Up => { m.sel = prox(&m.linhas, m.sel, -1); m.sub = None }
            Keysym::Right | Keysym::Return | Keysym::KP_Enter | Keysym::space if m.sel.is_some() => { let i = m.sel.unwrap(); if e.keysym != Keysym::Right || !m.linhas[i].sub.is_empty() { self.ativar(false, i) } }
            Keysym::F5 => { self.menu = None; self.relistar() }
            Keysym::Delete if icone => { self.menu = None; self.excluir() }
            Keysym::F2 if icone => { self.menu = None; self.executar("renomear") }
            Keysym::c | Keysym::C if ctrl && icone => { self.menu = None; self.copiar(false) }
            Keysym::x | Keysym::X if ctrl && icone => { self.menu = None; self.copiar(true) }
            Keysym::v | Keysym::V if ctrl => { self.menu = None; self.colar(false) }
            _ => {}
        }
    }
}

impl Cliente for Area {
    fn base(&mut self) -> &mut Base<Self> { &mut self.b }
    fn sup(&mut self, s: &wl_surface::WlSurface) -> Option<&mut Sup> {
        for t in &mut self.telas { if t.papel.e(s) { return Some(&mut t.papel) } if t.mesa.e(s) { return Some(&mut t.mesa) } }
        self.menu.as_mut().map(|m| &mut m.sup).filter(|x| x.e(s))
            .or(self.ren.as_mut().map(|m| &mut m.sup).filter(|x| x.e(s)))
            .or(self.props.as_mut().map(|m| &mut m.sup).filter(|x| x.e(s)))
    }
    fn nova_saida(&mut self, o: wl_output::WlOutput) {
        if self.telas.iter().any(|t| t.saida == o) { return }
        let info = self.b.saidas.info(&o);
        let (nome, (x, y)) = (info.as_ref().and_then(|i| i.name.clone()).unwrap_or_default(), info.as_ref().and_then(|i| i.logical_position).unwrap_or((0, 0)));
        let esc = info.map_or(1, |i| i.scale_factor).max(1) as f32;
        let papel = self.b.camadas.create_layer_surface(&self.b.qh, self.b.comp.create_surface(&self.b.qh), Layer::Background, Some(CAMADA_FUNDO), Some(&o));
        papel.set_anchor(Anchor::all());
        papel.set_exclusive_zone(-1);
        papel.set_keyboard_interactivity(KeyboardInteractivity::None);
        if let Ok(r) = Region::new(&self.b.comp) { papel.wl_surface().set_input_region(Some(r.wl_region())) }
        papel.commit();
        // a mesa fica só na parte livre da tela (sem a barra): as coordenadas já começam ali
        let mesa = self.b.camadas.create_layer_surface(&self.b.qh, self.b.comp.create_surface(&self.b.qh), Layer::Bottom, Some("simba-area"), Some(&o));
        mesa.set_anchor(Anchor::all());
        mesa.set_exclusive_zone(0);
        mesa.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
        mesa.commit();
        let (vp, vm) = (self.b.fina.vista(papel.wl_surface(), &self.b.qh), self.b.fina.vista(mesa.wl_surface(), &self.b.qh));
        self.telas.push(Tela { saida: o, nome, x, y, papel: Sup::nova(papel, vp, esc), mesa: Sup::nova(mesa, vm, esc), fundo: None, antigo: None, revela: None, oculto: false });
    }
    fn saida_foi(&mut self, o: wl_output::WlOutput) { self.telas.retain(|t| t.saida != o) }
    fn configurada(&mut self, s: &wl_surface::WlSurface) {
        // papel novo ou tela que mudou de tamanho: carrega na medida
        let Some(t) = self.telas.iter().find(|t| t.papel.e(s)) else { return };
        let precisa = t.fundo.as_ref().is_none_or(|f| (f.width(), f.height()) != (crate::escala::px(t.papel.w, t.papel.esc) as u32, crate::escala::px(t.papel.h, t.papel.esc) as u32));
        if precisa && !t.oculto {
            let (nome, arq, tx, w, h) = (t.nome.clone(), self.papel.clone(), self.tx.clone(), crate::escala::px(t.papel.w, t.papel.esc) as u32, crate::escala::px(t.papel.h, t.papel.esc) as u32);
            std::thread::spawn(move || { let p = cobrir(&arq, w, h); let _ = tx.send(Msg::Papel(nome, arq, p)); });
        }
    }
    fn fechada(&mut self, s: &wl_surface::WlSurface) {
        if self.menu.as_ref().is_some_and(|m| m.sup.e(s)) { self.menu = None }
        if self.ren.as_ref().is_some_and(|m| m.sup.e(s)) { self.ren = None }
        if self.props.as_ref().is_some_and(|m| m.sup.e(s)) { self.props = None }
    }
    fn mouse(&mut self, e: &PointerEvent) {
        if let Some(n) = self.tela_da(&e.surface) { return self.mouse_mesa(e, n) }
        if self.menu.as_ref().is_some_and(|m| m.sup.e(&e.surface)) { return self.mouse_menu(e) }
        let p = (e.position.0 as f32, e.position.1 as f32);
        self.mouse = Some((e.surface.clone(), p));
        if let Some(r) = &self.ren { if r.sup.e(&e.surface) && matches!(e.kind, PointerEventKind::Press { .. }) && r.sup.em(p).is_some_and(|z| z.1 == Acao::Fechar) { self.concluir(true) } return }
        if let Some(pr) = &mut self.props {
            pr.sup.sujo = true;
            let z = pr.sup.em(p).map(|z| z.1.clone());
            match (&e.kind, z) {
                (PointerEventKind::Press { .. }, Some(Acao::Fechar)) => self.props = None,
                (PointerEventKind::Release { .. }, Some(Acao::Id("ok"))) => self.props = None,
                (PointerEventKind::Release { .. }, Some(Acao::Id("abrirLocal"))) => {
                    if let Some(c) = pr.info["caminho"].as_str() { soltar(&["simba-app", "--", "nautilus", "--new-window", "--select", c]) }
                    self.props = None
                }
                _ => {}
            }
        }
    }
    fn tecla(&mut self, e: KeyEvent, _: bool) {
        let (ctrl, shift, alt) = (self.b.mods.ctrl, self.b.mods.shift, self.b.mods.alt);
        if self.menu.is_some() { return self.tecla_menu(&e) }
        if let Some(r) = &mut self.ren {
            r.sup.sujo = true;
            match e.keysym { Keysym::Return | Keysym::KP_Enter => self.concluir(true), Keysym::Escape => self.concluir(false), _ => r.campo.tecla(&e, ctrl, shift) }
            return;
        }
        if self.props.is_some() { if matches!(e.keysym, Keysym::Escape | Keysym::Return | Keysym::KP_Enter) { self.props = None } return }
        // área de trabalho com o teclado (depois de um clique nela)
        match e.keysym {
            Keysym::Delete => self.excluir(),
            Keysym::F2 => self.executar("renomear"),
            Keysym::Return | Keysym::KP_Enter if alt => self.executar("propriedades"),
            Keysym::Return | Keysym::KP_Enter => self.abrir_itens(),
            Keysym::Escape => self.sel.clear(),
            Keysym::F5 => self.relistar(),
            Keysym::a | Keysym::A if ctrl => self.sel = self.itens.iter().map(|i| i.caminho.clone()).collect(),
            Keysym::c | Keysym::C if ctrl => self.copiar(false),
            Keysym::x | Keysym::X if ctrl => self.copiar(true),
            Keysym::v | Keysym::V if ctrl => self.colar(false),
            _ => {}
        }
        self.sujar();
    }
    fn novo_assento(&mut self, s: &wl_seat::WlSeat) {
        if let (Some(d), None) = (&self.ddm, &self.dispositivo) { self.dispositivo = Some(d.get_data_device(&self.b.qh, s)) }
    }
}
crate::cliente!(Area);

// ── arquivos soltos vindos do gerenciador de arquivos ───────────────────────
/// Caminho → endereço file://, com tudo que não é simples em %XX.
pub fn uri(c: &str) -> String {
    c.bytes().fold("file://".to_string(), |mut s, b| {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) { s.push(b as char) } else { s += &format!("%{b:02X}") }
        s
    })
}
impl Area {
    fn oferta(&self) -> Option<DragOffer> { self.dispositivo.as_ref()?.data().drag_offer() }
}
impl DataDeviceHandler for Area {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, x: f64, y: f64, s: &wl_surface::WlSurface) {
        let Some(o) = self.oferta() else { return };
        let serve = self.tela_da(s).is_some() && { let q = if self.levado.is_some() { MIME_ICONE } else { MIME_URI }; o.with_mime_types(|m| m.iter().any(|x| x == q)) };
        o.accept_mime_type(o.serial, serve.then(|| if self.levado.is_some() { MIME_ICONE } else { MIME_URI }.to_string()));
        if serve { o.set_actions(DndAction::Copy | DndAction::Move, DndAction::Copy); self.mirar(s, (x, y)) }
    }
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) { if self.alvo.take().is_some() { self.sujar() } }
    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, x: f64, y: f64) {
        if let Some(o) = self.oferta() { self.mirar(&o.surface, (x, y)) }
    }
    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}
    fn drop_performed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        let Some(o) = self.oferta() else { return };
        if self.levado.is_some() {
            // solto aqui mesmo: muda de lugar, ou vai para a Lixeira
            let (p, s) = ((o.x as f32, o.y as f32), self.tela_da(&o.surface));
            o.finish();
            o.destroy();
            if let (Some(a), Some(tela)) = (self.aperto.take(), s) { self.soltar_em(&tela, a, p) }
            return self.sujar();
        }
        let pasta = self.tela_da(&o.surface).and_then(|t| self.recebe_em(&t, (o.x as f32, o.y as f32))).filter(|i| !i.lixeira).map_or(self.pasta.clone(), |i| i.caminho.clone());
        if self.alvo.take().is_some() { self.sujar() }
        let Ok(mut p) = o.receive("text/uri-list".into()) else { return };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let mut s = String::new();
            let _ = p.read_to_string(&mut s);
            let u: Vec<String> = s.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from).collect();
            if !u.is_empty() { let _ = tx.send(Msg::Soltou(pasta, u)); }
        });
        o.finish();
        o.destroy();
    }
}
impl DataOfferHandler for Area {
    fn source_actions(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &mut DragOffer, _: DndAction) {}
    fn selected_action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &mut DragOffer, _: DndAction) {}
}
impl DataSourceHandler for Area {
    fn accept_mime(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: Option<String>) {}
    fn send_request(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, tipo: String, mut p: smithay_client_toolkit::data_device_manager::WritePipe) {
        let Some(l) = &self.levado else { return };
        let s = match tipo.as_str() { MIME_URI => l.uris.clone(), MIME_ICONE => String::new(), _ => l.textos.clone() };
        // quem lê pode demorar: não segura a área de trabalho
        std::thread::spawn(move || { let _ = std::io::Write::write_all(&mut p, s.as_bytes()); });
    }
    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) { self.acabou_de_levar() }
    fn dnd_dropped(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}
    fn dnd_finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) { self.acabou_de_levar() }
    fn action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: DndAction) {}
}

#[cfg(test)]
mod testes {
    use super::*;
    fn it(n: &str) -> Item { Item { nome: n.into(), caminho: format!("/d/{n}"), rotulo: n.into(), ..Default::default() } }
    #[test]
    fn uri_escapa_espaco_e_acento() { assert_eq!(uri("/a b/ção#1.txt"), "file:///a%20b/%C3%A7%C3%A3o%231.txt") }
    #[test]
    fn lugares_respeitam_posicoes_e_preenchem_o_resto() {
        let mut p = prefs();
        (p.tamanho, p.px, p.automatico, p.grade) = ("medio".into(), 0, false, true);
        p.posicoes = json!({ "b": { "c": 2, "r": 1 }, "c": { "c": 2, "r": 1 }, "d": { "c": 99, "r": 0 } });
        let l = lugares(&[it("a"), it("b"), it("c"), it("d")], &p, 1366.0, 736.0);
        assert_eq!(l[0], (10.0, 10.0));
        assert_eq!(l[1], (10.0 + 2.0 * 98.0, 10.0 + 106.0));
        assert_eq!(l[2], (10.0, 10.0 + 106.0));                 // célula já ocupada: vai para a próxima livre
        assert_eq!(l[3].0, 10.0 + 12.0 * 98.0);                  // além da grade: encosta na última coluna
    }
    #[test]
    fn lixeira_e_pastas_primeiro() {
        let mut v = vec![it("b.txt"), Item { pasta: true, ..it("Zeta") }, Item { lixeira: true, ..it("Lixeira") }, it("A.txt")];
        ordenar(&mut v, "nome");
        assert_eq!(v.iter().map(|i| i.nome.as_str()).collect::<Vec<_>>(), ["Lixeira", "Zeta", "A.txt", "b.txt"]);
    }
    #[test]
    fn campo_de_texto() {
        let mut c = Campo { s: "foto.png".chars().collect(), cur: 4, anc: 0 };
        let k = |s: Keysym, u: Option<&str>| KeyEvent { time: 0, raw_code: 0, keysym: s, utf8: u.map(String::from) };
        c.tecla(&k(Keysym::x, Some("x")), false, false);
        assert_eq!(c.texto(), "x.png");
        c.tecla(&k(Keysym::BackSpace, None), false, false);
        c.tecla(&k(Keysym::slash, Some("/")), false, false);
        assert_eq!(c.texto(), ".png");
    }
    #[test]
    fn cobrir_corta_o_que_sobra() {
        let dir = std::env::temp_dir().join(format!("simba-cobrir-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut p = tiny_skia::Pixmap::new(400, 100).unwrap();
        p.fill(tiny_skia::Color::from_rgba8(10, 20, 30, 255));
        let a = dir.join("x.png");
        p.save_png(&a).unwrap();
        let r = cobrir(a.to_str().unwrap(), 50, 50).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!((r.width(), r.height(), r.pixel(25, 25).unwrap().red()), (50, 50, 10));
    }
}
