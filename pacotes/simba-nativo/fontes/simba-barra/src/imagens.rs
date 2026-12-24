//! Seletor de imagens em carrossel (papel de parede, temas): o que `simba-menu-images` abre com
//! `simba-shell image-selector open …`. A escolha vai para o arquivo que o script passou e o arquivo
//! de "acabou" é sempre criado, senão o script espera para sempre.

use crate::{dados::{self, t}, sobreposta::{self, *}, tela::*, ui::*};
use serde_json::{json, Value};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym, Modifiers};
use std::{collections::HashMap, io::Read, sync::{mpsc, Mutex}, time::Duration};
use tiny_skia::{PathBuilder, Pixmap, Stroke, Transform};

const GRANDE: (f32, f32) = (768.0, 475.0);
const FATIA: (f32, f32) = (108.0, 432.0);
const PASSO: f32 = 78.0;
const INCLINA: f32 = 28.0;
const PERTO: isize = 16;

/// O "acabou" que ainda falta gravar.
static FALTA: Mutex<String> = Mutex::new(String::new());
fn acabar() { if let Ok(mut f) = FALTA.lock() { if !f.is_empty() { let _ = std::fs::write(&*f, ""); f.clear() } } }

#[derive(Clone, PartialEq, Debug)]
struct Imagem { arq: String, mini: String }
/// "caminho\tminiatura" por linha; o mesmo nome de arquivo só entra uma vez.
fn linhas(s: &str) -> Vec<Imagem> {
    let mut vistos = std::collections::HashSet::new();
    s.lines().filter_map(|l| {
        let mut c = l.split('\t');
        let arq = c.next().filter(|a| !a.is_empty())?;
        vistos.insert(arq.rsplit('/').next()?.to_string()).then(|| Imagem { arq: arq.into(), mini: c.next().filter(|m| !m.is_empty()).unwrap_or(arq).into() })
    }).collect()
}
fn nome(arq: &str) -> String { let n = arq.rsplit('/').next().unwrap_or(""); n.rsplit_once('.').map_or(n, |x| x.0).into() }
/// "azul-escuro_2" → "Azul Escuro 2"
fn rotulo(arq: &str) -> String {
    nome(arq).split(['-', '_', ' ']).filter(|p| !p.is_empty()).map(|p| { let mut c = p.chars(); c.next().map_or(String::new(), |a| a.to_uppercase().chain(c).collect()) }).collect::<Vec<_>>().join(" ")
}
fn combina(i: &Imagem, filtro: &str) -> bool { let f = filtro.to_lowercase(); f.is_empty() || nome(&i.arq).to_lowercase().contains(&f) || rotulo(&i.arq).to_lowercase().contains(&f) }

/// Foto cobrindo w×h e recortada em paralelogramo, com as laterais suavizadas.
fn recortar(o: &Pixmap, w: u32, h: u32, esc: f32) -> Option<Pixmap> {
    let e = (w as f32 / o.width() as f32).max(h as f32 / o.height() as f32);
    let mut o = std::borrow::Cow::Borrowed(o);
    // reduzir muito de uma vez serrilha: metade por metade antes
    let mut e2 = e;
    while e2 < 0.5 {
        let mut m = Pixmap::new((o.width() / 2).max(1), (o.height() / 2).max(1))?;
        m.draw_pixmap(0, 0, o.as_ref().as_ref(), &tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() }, Transform::from_scale(0.5, 0.5), None);
        o = std::borrow::Cow::Owned(m);
        e2 *= 2.0;
    }
    let mut p = Pixmap::new(w, h)?;
    let e = (w as f32 / o.width() as f32).max(h as f32 / o.height() as f32);
    let t = Transform::from_scale(e, e).post_translate((w as f32 - o.width() as f32 * e) / 2.0, (h as f32 - o.height() as f32 * e) / 2.0);
    p.draw_pixmap(0, 0, o.as_ref().as_ref(), &tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() }, t, None);
    let s = INCLINA * esc;
    for (y, l) in p.data_mut().chunks_exact_mut(w as usize * 4).enumerate() {
        let k = (y as f32 + 0.5) / h as f32;
        let (a, b) = (s * (1.0 - k), w as f32 - s * k);
        for (x, q) in l.chunks_exact_mut(4).enumerate() {
            let c = ((x as f32 + 1.0 - a).clamp(0.0, 1.0) * (b - x as f32).clamp(0.0, 1.0) * 256.0) as u16;
            if c < 256 { for v in q { *v = (*v as u16 * c >> 8) as u8 } }
        }
    }
    Some(p)
}
/// Abre a imagem no próprio tamanho (PNG direto; o resto pelo decodificador do resvg).
fn abrir(arq: &str) -> Option<Pixmap> {
    let b = std::fs::read(arq).ok()?;
    if let Ok(p) = Pixmap::decode_png(&b) { return Some(p) }
    let mut op = resvg::usvg::Options::default();
    op.resources_dir = std::path::Path::new(arq).parent().map(Into::into);
    let (w, h) = ((GRANDE.0 * 2.0) as u32, (GRANDE.1 * 2.0) as u32);
    let n = std::path::Path::new(arq).file_name()?.to_str()?.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;");
    let s = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"><image href="{n}" width="{w}" height="{h}" preserveAspectRatio="xMidYMid slice"/></svg>"#);
    let t = resvg::usvg::Tree::from_str(&s, &op).ok()?;
    let mut p = Pixmap::new(w, h)?;
    resvg::render(&t, Transform::identity(), &mut p.as_mut());
    Some(p)
}

type Pronta = (u64, usize, f32, Option<(Pixmap, Pixmap)>);
struct Seletor {
    l: Vec<Imagem>, sel: usize, filtro: String, rotulos: bool, filtra: bool, escolha: String, fim: Option<i32>, vez: u64, esc: f32,
    fatias: HashMap<usize, Option<Pixmap>>, grandes: HashMap<usize, Pixmap>, pedidas: std::collections::HashSet<usize>, tx: mpsc::Sender<Pronta>, rx: mpsc::Receiver<Pronta>,
}
impl Seletor {
    fn novo(v: &Value) -> Seletor { let (tx, rx) = mpsc::channel(); let mut s = Seletor { l: vec![], sel: 0, filtro: String::new(), rotulos: false, filtra: false, escolha: String::new(), fim: None, vez: 0, esc: 1.0, fatias: Default::default(), grandes: Default::default(), pedidas: Default::default(), tx, rx }; s.carregar(v); s }
    fn carregar(&mut self, v: &Value) {
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let liga = |k: &str| v[k] == true || v[k] == "true";
        // quem estava esperando a escolha anterior é dispensado
        if FALTA.lock().is_ok_and(|f| *f != s("doneFile")) { acabar() }
        if let Ok(mut f) = FALTA.lock() { *f = s("doneFile") }
        let mut r = s("imageRows");
        if r.is_empty() {
            let base = std::env::var("SIMBA_PATH").unwrap_or("/usr/share/simba".into());
            let d = Some(s("imageDirs")).filter(|d| !d.is_empty()).unwrap_or(dados::estado().join("simba/current/theme/backgrounds").to_string_lossy().into());
            r = dados::saida(&[&format!("{base}/ajudantes/listar-imagens.sh"), &d]);
        }
        self.l = linhas(&r);
        self.sel = self.l.iter().position(|i| i.arq == s("selectedImage")).unwrap_or(0);
        (self.escolha, self.rotulos, self.filtra) = (s("selectionFile"), liga("showLabels"), liga("filterable"));
        self.filtro.clear();
        self.vez += 1;
        self.fatias.clear(); self.grandes.clear(); self.pedidas.clear();
        if self.l.is_empty() { self.fim = Some(0) }
    }
    fn andar(&mut self, d: isize) {
        let (n, mut i) = (self.l.len() as isize, self.sel as isize);
        for _ in 0..n { i = (i + d).rem_euclid(n); if combina(&self.l[i as usize], &self.filtro) { self.sel = i as usize; return } }
    }
    fn filtrar(&mut self, f: String) {
        self.filtro = f;
        if !combina(&self.l[self.sel], &self.filtro) { if let Some(i) = self.l.iter().position(|x| combina(x, &self.filtro)) { self.sel = i } }
    }
    fn escolher(&mut self) {
        let i = &self.l[self.sel];
        if combina(i, &self.filtro) && !self.escolha.is_empty() { let _ = std::fs::write(&self.escolha, format!("{}\n", i.arq)); }
        self.fim = Some(0);
    }
    /// (índice, distância da escolhida) das que aparecem, só entre as que combinam.
    fn visiveis(&self) -> Vec<(usize, isize)> {
        let v: Vec<usize> = (0..self.l.len()).filter(|i| combina(&self.l[*i], &self.filtro)).collect();
        let Some(c) = v.iter().position(|i| *i == self.sel) else { return vec![] };
        v.into_iter().enumerate().map(|(p, i)| (i, p as isize - c as isize)).filter(|x| x.1.abs() <= PERTO).collect()
    }
    /// Pede às linhas de trabalho o que falta, da escolhida para fora.
    fn pedir(&mut self) {
        let mut v = self.visiveis();
        v.sort_by_key(|x| x.1.abs());
        // a grande só fica para as vizinhas: memória
        let perto: Vec<usize> = v.iter().take(7).map(|x| x.0).collect();
        self.grandes.retain(|i, _| perto.contains(i));
        for (n, (i, _)) in v.into_iter().enumerate() {
            if self.pedidas.len() >= 3 { return }
            let falta = !self.fatias.contains_key(&i) || n < 5 && !self.grandes.contains_key(&i) && self.fatias[&i].is_some();
            if !falta || !self.pedidas.insert(i) { continue }
            let (tx, vez, esc, arq, orig) = (self.tx.clone(), self.vez, self.esc, self.l[i].mini.clone(), self.l[i].arq.clone());
            std::thread::spawn(move || {
                let r = abrir(&arq).or_else(|| abrir(&orig)).and_then(|o| {
                    let g = recortar(&o, (GRANDE.0 * esc) as u32, (GRANDE.1 * esc) as u32, esc)?;
                    Some((recortar(&o, (FATIA.0 * esc) as u32, (FATIA.1 * esc) as u32, esc)?, g))
                });
                let _ = tx.send((vez, i, esc, r));
            });
        }
    }
}
fn contorno(ui: &mut Ui, r: Ret, c: Cor, px: f32) {
    let e = ui.t.esc;
    let mut b = PathBuilder::new();
    b.move_to((r.x + INCLINA) * e, r.y * e); b.line_to(r.dir() * e, r.y * e); b.line_to((r.dir() - INCLINA) * e, r.baixo() * e); b.line_to(r.x * e, r.baixo() * e); b.close();
    let mut p = tiny_skia::Paint::default();
    p.set_color_rgba8(c.0, c.1, c.2, c.3);
    p.anti_alias = true;
    if let Some(b) = b.finish() { ui.t.pm.stroke_path(&b, &p, &Stroke { width: px * e, ..Default::default() }, Transform::identity(), None); }
}
impl Cena for Seletor {
    fn fim(&self) -> Option<i32> { self.fim }
    fn passo(&mut self) -> Option<Duration> {
        while let Ok((vez, i, esc, r)) = self.rx.try_recv() {
            if vez != self.vez || esc != self.esc { continue }
            self.pedidas.remove(&i);
            match r { Some((f, g)) => { self.fatias.insert(i, Some(f)); self.grandes.insert(i, g); } None => { self.fatias.insert(i, None); } }
        }
        self.pedir();
        (!self.pedidas.is_empty()).then_some(Duration::from_millis(15))
    }
    fn pedido(&mut self, p: &str) {
        if p.starts_with('{') { return self.carregar(&serde_json::from_str(p).unwrap_or_default()) }
        self.fim = Some(0);
        if let Some(d) = p.strip_prefix("cancelar ") { let _ = std::fs::write(d, ""); }
    }
    fn roda(&mut self, v: f32) { self.andar(if v > 0.0 { 1 } else { -1 }) }
    fn clique(&mut self, a: Option<Acao>) { match a { Some(Acao::Resultado(i)) if i == self.sel => self.escolher(), Some(Acao::Resultado(i)) => self.sel = i, Some(_) => {} None => self.fim = Some(0) } }
    fn tecla(&mut self, e: &KeyEvent, m: &Modifiers) {
        match e.keysym {
            Keysym::Escape if !self.filtro.is_empty() => self.filtrar(String::new()),
            Keysym::Escape => self.fim = Some(0),
            Keysym::Return | Keysym::KP_Enter => self.escolher(),
            Keysym::Left | Keysym::ISO_Left_Tab => self.andar(-1),
            Keysym::Tab if m.shift => self.andar(-1),
            Keysym::Right | Keysym::Tab => self.andar(1),
            Keysym::BackSpace if self.filtra => { let mut f = self.filtro.clone(); if m.ctrl { f.clear() } else { f.pop(); } self.filtrar(f) }
            _ if self.filtra => if let Some(s) = e.utf8.as_ref().filter(|s| !s.is_empty() && !s.chars().any(char::is_control) && !m.ctrl && !m.alt && !m.logo) { let f = format!("{}{s}", self.filtro); self.filtrar(f) },
            _ => {}
        }
    }
    fn desenhar(&mut self, ui: &mut Ui, o: &Onde) {
        let c = ui.c;
        if ui.t.esc != self.esc { self.esc = ui.t.esc; self.fatias.clear(); self.grandes.clear(); self.pedidas.clear() }
        ui.t.caixa(ret(0.0, 0.0, o.w, o.h), 0.0, c.fundo.alfa(0.55));
        let pe = if self.rotulos { if self.filtra { 104.0 } else { 74.0 } } else if self.filtra { 60.0 } else { 30.0 };
        let y0 = ((o.h - GRANDE.1 - 30.0 - pe) / 2.0 + 30.0).round();
        let x0 = ((o.w - GRANDE.0) / 2.0).round();
        let mut v = self.visiveis();
        v.sort_by_key(|x| -x.1.abs());
        for (i, d) in v {
            let r = match d {
                0 => ret(x0, y0, GRANDE.0, GRANDE.1),
                d if d < 0 => ret(x0 + d as f32 * PASSO, y0 + (GRANDE.1 - FATIA.1) / 2.0, FATIA.0, FATIA.1),
                d => ret(x0 + GRANDE.0 - 30.0 + (d - 1) as f32 * PASSO, y0 + (GRANDE.1 - FATIA.1) / 2.0, FATIA.0, FATIA.1),
            };
            if r.dir() < 0.0 || r.x > o.w { continue }
            let p = if d == 0 { self.grandes.get(&i) } else { self.fatias.get(&i).and_then(|f| f.as_ref()) };
            match p {
                Some(p) => { let e = ui.t.esc; ui.t.pm.draw_pixmap((r.x * e).round() as i32, (r.y * e).round() as i32, p.as_ref(), &Default::default(), Transform::identity(), None) }
                None => ui.t.caixa(ret(r.x + INCLINA, r.y, r.w - 2.0 * INCLINA, r.h), 0.0, c.cartao().alfa(0.6)),
            }
            if d != 0 { sombrear(ui, r, c.fundo.alfa(0.42)) }
            contorno(ui, r, if d == 0 { c.realce() } else { c.texto.alfa(0.25) }, if d == 0 { 3.0 } else { 1.0 });
            // a zona pega o miolo; nas pontas inclinadas vale a de cima
            ui.zona(ret(r.x + INCLINA / 2.0, r.y, r.w - INCLINA, r.h), Acao::Resultado(i));
        }
        let mut y = y0 + GRANDE.1 + 16.0;
        let mut escrever = |ui: &mut Ui, s: &str, px: f32, forte: bool, cor: Cor| {
            for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] { ui.t.texto(s, px, forte, c.fundo.alfa(0.7), ret(x0 + dx, y + dy, GRANDE.0, px * 1.4), Al::Meio); }
            ui.t.texto(s, px, forte, cor, ret(x0, y, GRANDE.0, px * 1.4), Al::Meio);
            y += px * 1.4 + 8.0;
        };
        if self.rotulos { let s = if self.visiveis().is_empty() { t("Nenhum resultado") } else { rotulo(&self.l[self.sel].arq) }; escrever(ui, &s, 22.0, true, c.texto) }
        if self.filtra && !self.filtro.is_empty() { escrever(ui, &self.filtro, 16.0, false, c.texto.alfa(0.85)) }
    }
}
fn sombrear(ui: &mut Ui, r: Ret, c: Cor) {
    let e = ui.t.esc;
    let mut b = PathBuilder::new();
    b.move_to((r.x + INCLINA) * e, r.y * e); b.line_to(r.dir() * e, r.y * e); b.line_to((r.dir() - INCLINA) * e, r.baixo() * e); b.line_to(r.x * e, r.baixo() * e); b.close();
    let mut p = tiny_skia::Paint::default();
    p.set_color_rgba8(c.0, c.1, c.2, c.3);
    p.anti_alias = true;
    if let Some(b) = b.finish() { ui.t.pm.fill_path(&b, &p, tiny_skia::FillRule::Winding, Transform::identity(), None); }
}

/// O processo do seletor: o pedido chega pela entrada padrão.
pub fn rodar() -> i32 {
    let mut s = String::new();
    let _ = std::io::stdin().take(8 << 20).read_to_string(&mut s);
    let Some(l) = sobreposta::unica("imagens", &s) else { return 0 };
    let c = Seletor::novo(&serde_json::from_str(&s).unwrap_or_default());
    let r = if c.fim.is_some() { 0 } else { sobreposta::rodar(Box::new(c), Opcoes::cheia("simba-image-selector"), Some(l)) };
    acabar();
    r
}
/// Abre sem esperar a escolha.
pub fn abrir_com(v: &Value) -> bool {
    use std::{io::Write, os::unix::process::CommandExt, process::{Command, Stdio}};
    let Ok(eu) = std::env::current_exe() else { return false };
    let Ok(mut f) = Command::new(eu).arg("imagens").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn() else { return false };
    f.stdin.take().is_some_and(|mut e| e.write_all(v.to_string().as_bytes()).is_ok())
}
/// Os campos na ordem do `image-selector open` antigo.
pub fn pedido_antigo(a: &[String]) -> Value {
    let g = |i: usize| a.get(i).cloned().unwrap_or_default();
    json!({ "imageDirs": g(0), "imageRows": base64(&g(1)), "selectedImage": g(2), "selectionFile": g(3), "doneFile": g(4), "showLabels": g(5), "filterable": g(6) })
}
fn base64(s: &str) -> String {
    let (mut r, mut v, mut n) = (vec![], 0u32, 0);
    for b in s.bytes() {
        let k = match b { b'A'..=b'Z' => b - b'A', b'a'..=b'z' => b - b'a' + 26, b'0'..=b'9' => b - b'0' + 52, b'+' => 62, b'/' => 63, _ => continue };
        (v, n) = (v << 6 | k as u32, n + 6);
        if n >= 8 { n -= 8; r.push((v >> n) as u8); v &= (1 << n) - 1 }
    }
    String::from_utf8_lossy(&r).into_owned()
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn contrato_dos_scripts() {
        assert_eq!(base64("L2EvYi5wbmcJL2MuanBnCg=="), "/a/b.png\t/c.jpg\n");
        let l = linhas("/a/azul-escuro_2.png\t/m/1.jpg\n/b/azul-escuro_2.png\n\n/b/c.jpg\n");
        assert_eq!(l, [Imagem { arq: "/a/azul-escuro_2.png".into(), mini: "/m/1.jpg".into() }, Imagem { arq: "/b/c.jpg".into(), mini: "/b/c.jpg".into() }]);
        assert_eq!(rotulo(&l[0].arq), "Azul Escuro 2");
        assert!(combina(&l[0], "escuro 2") && combina(&l[0], "ESCURO_") && !combina(&l[1], "azul"));
    }
}
