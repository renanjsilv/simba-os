//! "O que compartilhar?": a janela que os apps abrem (pelo portal) para mostrar a tela, uma janela ou uma
//! área; e, com a mesma foto da tela, o conta-gotas e o congelar das capturas.
//! Resposta na saída padrão: `[SELECTION]r/screen:eDP-1`, `/window:0x…` ou `/region:eDP-1@x,y,l,a`.

use crate::{capturar, marcar, dados::t, compositor, sobreposta::{self, *}, tela::*, ui::*};
use serde_json::Value;
use smithay_client_toolkit::{seat::keyboard::{KeyEvent, Keysym, Modifiers}, shell::wlr_layer::Layer};
use std::{collections::HashMap, process::{Command, Stdio}, time::Duration};
use tiny_skia::Pixmap;

fn lista(p: &str) -> Vec<Value> { serde_json::from_str(&compositor::pedir(p)).unwrap_or_default() }
pub fn telas() -> Vec<(String, [i32; 4])> {
    let n = |v: &Value| v.as_f64().unwrap_or(0.0);
    lista("j/monitors").iter().map(|m| {
        let e = n(&m["scale"]).max(0.1);
        (m["name"].as_str().unwrap_or("").to_string(), [n(&m["x"]) as i32, n(&m["y"]) as i32, (n(&m["width"]) / e).round() as i32, (n(&m["height"]) / e).round() as i32])
    }).collect()
}
fn miniatura(e: &str, w: u32, h: u32) -> Option<Pixmap> {
    let arq = format!("{}/simba-escolher-{}", std::env::var("XDG_RUNTIME_DIR").ok()?, std::process::id());
    let r = compositor::pedir(&format!("miniatura {e} {w} {h} {arq}"));
    let b = std::fs::read(&arq);
    let _ = std::fs::remove_file(&arq);
    let b = b.ok().filter(|_| r.trim() == "ok")?;
    let n = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?));
    Pixmap::from_vec(b.get(8..)?.to_vec(), tiny_skia::IntSize::from_wh(n(0)?, n(4)?)?)
}

// ── escolher o que compartilhar ─────────────────────────────────────────────
struct Item { resposta: String, nome: String, classe: String, foto: Option<Pixmap> }
struct Escolher { app: String, itens: Vec<Item>, sel: usize, topo: usize, colunas: usize, linhas: usize, area: bool, lembrar: bool, fim: Option<i32>, quer_area: bool }
impl Escolher {
    fn confirmar(&mut self) {
        let Some(i) = self.itens.get(self.sel) else { return };
        println!("[SELECTION]{}/{}", if self.lembrar { "r" } else { "" }, i.resposta);
        self.fim = Some(0);
    }
    fn andar(&mut self, d: isize) {
        if self.itens.is_empty() { return }
        self.sel = (self.sel as isize + d).clamp(0, self.itens.len() as isize - 1) as usize;
        let l = self.sel / self.colunas.max(1);
        if l < self.topo { self.topo = l } else if l >= self.topo + self.linhas.max(1) { self.topo = l + 1 - self.linhas.max(1) }
    }
}
impl Cena for Escolher {
    fn fim(&self) -> Option<i32> { self.fim }
    fn roda(&mut self, v: f32) {
        let total = self.itens.len().div_ceil(self.colunas.max(1));
        self.topo = (self.topo as isize + v.signum() as isize).clamp(0, total.saturating_sub(self.linhas) as isize) as usize;
    }
    fn clique(&mut self, a: Option<Acao>) {
        match a {
            Some(Acao::Resultado(i)) => { self.sel = i; self.confirmar() }
            Some(Acao::Id("area")) => { self.quer_area = true; self.fim = Some(0) }
            Some(Acao::Id("lembrar")) => self.lembrar = !self.lembrar,
            Some(Acao::Id("cancelar")) | None => self.fim = Some(1),
            _ => {}
        }
    }
    fn sobre(&mut self, a: &Acao) { if let Acao::Resultado(i) = a { self.sel = *i } }
    fn tecla(&mut self, e: &KeyEvent, m: &Modifiers) {
        let c = self.colunas as isize;
        match e.keysym {
            Keysym::Escape => self.fim = Some(1),
            Keysym::Return | Keysym::KP_Enter | Keysym::space => self.confirmar(),
            Keysym::Left | Keysym::ISO_Left_Tab => self.andar(-1),
            Keysym::Tab if m.shift => self.andar(-1),
            Keysym::Right | Keysym::Tab => self.andar(1),
            Keysym::Up => self.andar(-c),
            Keysym::Down => self.andar(c),
            _ => {}
        }
    }
    fn desenhar(&mut self, ui: &mut Ui, o: &Onde) {
        let c = ui.c;
        ui.t.caixa(ret(0.0, 0.0, o.w, o.h), 0.0, Cor(0, 0, 0, 255).alfa(0.45));
        let w = (o.w - 48.0).min(900.0);
        self.colunas = ((w - 48.0) / 200.0).floor().max(1.0) as usize;
        let cw = ((w - 48.0 - 14.0 * (self.colunas - 1) as f32) / self.colunas as f32).floor();
        let ch = (cw * 0.62).round() + 40.0;
        let total = self.itens.len().div_ceil(self.colunas).max(1);
        self.linhas = (((o.h - 48.0 - 176.0) / (ch + 14.0)).floor().max(1.0) as usize).min(total);
        self.topo = self.topo.min(total - self.linhas);
        let h = 176.0 + self.linhas as f32 * (ch + 14.0) - 14.0;
        let r = ret(((o.w - w) / 2.0).round(), ((o.h - h) / 2.0).round(), w, h);
        ui.zona(ret(0.0, 0.0, o.w, o.h), Acao::Id("cancelar"));
        ui.t.caixa(r, 12.0, c.fundo);
        ui.t.borda(r, 12.0, c.texto.alfa(0.14));
        ui.zona(r, Acao::Nada);
        ui.t.texto(&t("O que você quer compartilhar?"), 20.0, true, c.texto, ret(r.x + 24.0, r.y + 20.0, w - 48.0, 28.0), Al::Esq);
        let sub = if self.app.is_empty() { t("Um app pediu para ver a sua tela.") } else { format!("{} {}", self.app, t("pediu para ver a sua tela.")) };
        ui.t.texto(&sub, 13.0, false, c.texto2(), ret(r.x + 24.0, r.y + 50.0, w - 48.0, 20.0), Al::Esq);
        let y0 = r.y + 88.0;
        if self.itens.is_empty() { ui.t.texto(&t("Nada para compartilhar agora"), 14.0, false, c.texto2(), ret(r.x, y0, w, ch), Al::Meio); }
        for (i, it) in self.itens.iter().enumerate().skip(self.topo * self.colunas).take(self.linhas * self.colunas) {
            let k = i - self.topo * self.colunas;
            let q = ret(r.x + 24.0 + (k % self.colunas) as f32 * (cw + 14.0), y0 + (k / self.colunas) as f32 * (ch + 14.0), cw, ch);
            let sel = i == self.sel;
            ui.t.caixa(q, 8.0, c.texto.alfa(if sel { 0.14 } else { 0.06 }));
            if sel { ui.t.borda(q, 8.0, c.realce()); ui.t.borda(q.dentro(1.0), 7.0, c.realce()) }
            let f = ret(q.x + 8.0, q.y + 8.0, q.w - 16.0, q.h - 48.0);
            match &it.foto {
                Some(p) => {
                    let e = (f.w / p.width() as f32).min(f.h / p.height() as f32);
                    let d = ret(f.x + (f.w - p.width() as f32 * e) / 2.0, f.y + (f.h - p.height() as f32 * e) / 2.0, p.width() as f32 * e, p.height() as f32 * e);
                    let g = ui.t.esc;
                    let m = tiny_skia::Transform::from_scale(d.w * g / p.width() as f32, d.h * g / p.height() as f32).post_translate(d.x * g, d.y * g);
                    ui.t.pm.draw_pixmap(0, 0, p.as_ref(), &tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() }, m, None);
                }
                None => ui.t.simbolo(if it.classe.is_empty() { '\u{F0379}' } else { '\u{F05AF}' }, 34.0, c.texto2(), f),
            }
            let nome = ui.t.letras.cortar(&it.nome, 12.0, sel, q.w - 20.0);
            ui.t.texto(&nome, 12.0, sel, c.texto, ret(q.x + 10.0, q.baixo() - 34.0, q.w - 20.0, 24.0), Al::Meio);
            ui.zona(q, Acao::Resultado(i));
        }
        let y = r.baixo() - 24.0 - 36.0;
        let mut x = r.x + 24.0;
        let l = ret(x, y + 8.0, 20.0, 20.0);
        if self.lembrar { ui.t.caixa(l, 4.0, c.realce()); ui.t.simbolo('\u{F012C}', 14.0, c.sobre_realce(), l) } else { ui.t.borda(l, 4.0, c.texto.alfa(0.5)) }
        let s = t("Não perguntar de novo para este app");
        let lw = ui.t.letras.largura(&s, 13.0, false);
        ui.t.texto(&s, 13.0, false, c.texto2(), ret(x + 30.0, y, lw + 4.0, 36.0), Al::Esq);
        ui.zona(ret(x, y, lw + 34.0, 36.0), Acao::Id("lembrar"));
        x = r.dir() - 24.0;
        for (s, id, cheio) in [("Cancelar", "cancelar", false), ("Escolher uma área", "area", false)] {
            if id == "area" && !self.area { continue }
            let s = t(s);
            let bw = ui.t.letras.largura(&s, 13.0, cheio) + 32.0;
            x -= bw;
            let b = ret(x, y, bw, 36.0);
            ui.t.caixa(b, 6.0, c.texto.alfa(0.08));
            ui.toque(b, 6.0, Acao::Id(id));
            ui.t.texto(&s, 13.0, cheio, c.texto, b, Al::Meio);
            x -= 10.0;
        }
    }
}

/// O nome que a pessoa conhece, se o app tem atalho no menu.
pub fn nome_do_app(app: &str) -> String {
    let do_menu = ["/usr/share/applications".to_string(), "/var/lib/flatpak/exports/share/applications".into(), format!("{}/.local/share/applications", std::env::var("HOME").unwrap_or_default())].iter()
        .filter(|_| !app.is_empty() && !app.contains('/'))
        .find_map(|d| std::fs::read_to_string(format!("{d}/{app}.desktop")).ok()?.lines().find_map(|l| l.strip_prefix("Name=").map(String::from)));
    do_menu.unwrap_or_else(|| app.rsplit('.').next().map(|a| { let mut c = a.chars(); c.next().map_or(String::new(), |p| p.to_uppercase().chain(c).collect()) }).unwrap_or_default())
}

/// `escolher-tela`: 0 com a escolha na saída, 1 se a pessoa desistiu.
pub fn rodar() -> i32 {
    let tipos: u32 = std::env::var("SIMBA_SELETOR_TIPOS").ok().and_then(|s| s.parse().ok()).filter(|t| *t & 3 != 0).unwrap_or(3);
    let mut itens = vec![];
    if tipos & 1 != 0 {
        let l = telas();
        for (n, r) in &l {
            let nome = if l.len() == 1 { t("Tela inteira") } else { format!("{} {n}", t("Tela")) };
            itens.push(Item { resposta: format!("screen:{n}"), nome, classe: String::new(), foto: capturar::tela(n, Some(400.0 / r[2].max(400) as f32)) });
        }
    }
    if tipos & 2 != 0 {
        let mut l = lista("j/clients");
        l.sort_by_key(|j| j["focusHistoryID"].as_i64().unwrap_or(0));
        for j in l.iter().filter(|j| j["mapped"] == true && j["size"][0].as_i64().unwrap_or(0) > 1) {
            let s = |k: &str| j[k].as_str().unwrap_or("").to_string();
            let nome = if s("title").is_empty() { s("class") } else { s("title") };
            itens.push(Item { resposta: format!("window:{}", s("address")), nome, classe: s("class"), foto: miniatura(&s("address"), 400, 260) });
        }
    }
    let app = std::env::var("SIMBA_SELETOR_APP").unwrap_or_default();
    let app = nome_do_app(&app);
    let c = Escolher { app, itens, sel: 0, topo: 0, colunas: 1, linhas: 1, area: tipos & 1 != 0, lembrar: true, fim: None, quer_area: false };
    let quer = std::rc::Rc::new(std::cell::Cell::new((false, true)));
    let r = sobreposta::rodar(Box::new(Vigia(c, quer.clone())), Opcoes::cheia("simba-escolher-tela"), None);
    if r == 0 && quer.get().0 { return area(quer.get().1) }
    r
}
/// Deixa ver, depois que a janela fecha, se a pessoa quis marcar uma área.
struct Vigia(Escolher, std::rc::Rc<std::cell::Cell<(bool, bool)>>);
impl Cena for Vigia {
    fn fim(&self) -> Option<i32> { self.1.set((self.0.quer_area, self.0.lembrar)); self.0.fim() }
    fn desenhar(&mut self, ui: &mut Ui, o: &Onde) { self.0.desenhar(ui, o) }
    fn tecla(&mut self, e: &KeyEvent, m: &Modifiers) { self.0.tecla(e, m) }
    fn clique(&mut self, a: Option<Acao>) { self.0.clique(a) }
    fn sobre(&mut self, a: &Acao) { self.0.sobre(a) }
    fn roda(&mut self, v: f32) { self.0.roda(v) }
}
fn area(lembrar: bool) -> i32 {
    marcar::marcar(&format!("[SELECTION]{}/region:%o@%X,%Y,%w,%h", if lembrar { "r" } else { "" }), false, vec![])
}

// ── conta-gotas e congelar ──────────────────────────────────────────────────
struct Gotas { fotos: HashMap<String, Option<Pixmap>>, lupa: bool, cor: Option<[u8; 3]>, fim: Option<i32>, copia: bool }
impl Cena for Gotas {
    fn fim(&self) -> Option<i32> { self.fim }
    fn segue_o_mouse(&self) -> bool { self.lupa }
    fn cruz(&self) -> bool { self.lupa }
    fn clique(&mut self, _: Option<Acao>) {
        let Some([r, g, b]) = self.cor else { return };
        let s = format!("#{r:02X}{g:02X}{b:02X}");
        println!("{s}");
        if self.copia { let _ = Command::new("wl-copy").arg(&s).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status(); }
        self.fim = Some(0);
    }
    fn tecla(&mut self, e: &KeyEvent, _: &Modifiers) { match e.keysym { Keysym::Escape => self.fim = Some(1), Keysym::Return | Keysym::space => self.clique(None), _ => {} } }
    fn desenhar(&mut self, ui: &mut Ui, o: &Onde) {
        let Some(Some(f)) = self.fotos.get(o.nome) else { return };
        let (kx, ky) = (f.width() as f32 / ui.t.pm.width() as f32, f.height() as f32 / ui.t.pm.height() as f32);
        if (kx, ky) == (1.0, 1.0) { ui.t.pm.data_mut().copy_from_slice(f.data()) }
        else { ui.t.pm.draw_pixmap(0, 0, f.as_ref(), &tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() }, tiny_skia::Transform::from_scale(1.0 / kx, 1.0 / ky), None) }
        let Some((x, y)) = ui.mouse.filter(|_| self.lupa) else { return };
        let ponto = |x: i32, y: i32| f.pixel(x.clamp(0, f.width() as i32 - 1) as u32, y.clamp(0, f.height() as i32 - 1) as u32).map_or([0; 3], |p| [p.red(), p.green(), p.blue()]);
        let (px, py) = ((x * ui.t.esc * kx) as i32, (y * ui.t.esc * ky) as i32);
        let cor = ponto(px, py);
        self.cor = Some(cor);
        // lupa de 11×11 pontos ao lado do cursor, sempre dentro da tela
        let (n, l) = (11, 12.0);
        let (w, h) = (n as f32 * l, n as f32 * l + 30.0);
        let q = ret(if x + 24.0 + w > o.w { x - 24.0 - w } else { x + 24.0 }, if y + 24.0 + h > o.h { y - 24.0 - h } else { y + 24.0 }, w, h);
        ui.t.caixa(q.dentro(-2.0), 6.0, Cor(20, 20, 22, 255));
        for i in 0..n { for j in 0..n {
            let [r, g, b] = ponto(px + i - n / 2, py + j - n / 2);
            ui.t.caixa(ret(q.x + i as f32 * l, q.y + j as f32 * l, l, l), 0.0, Cor(r, g, b, 255));
        } }
        let m = ret(q.x + (n / 2) as f32 * l, q.y + (n / 2) as f32 * l, l, l);
        ui.t.borda(m.dentro(-1.0), 0.0, Cor(0, 0, 0, 255));
        ui.t.borda(m, 0.0, Cor(255, 255, 255, 255));
        ui.t.texto(&format!("#{:02X}{:02X}{:02X}", cor[0], cor[1], cor[2]), 13.0, true, Cor(255, 255, 255, 255), ret(q.x, q.y + n as f32 * l, w, 30.0), Al::Meio);
    }
    fn passo(&mut self) -> Option<Duration> { None }
}
/// Mesmas opções do simba-pipeta: `-a` copia a cor; `-r -z` só congela a tela até ser encerrado.
pub fn gotas(a: &[String]) -> i32 {
    let tem = |s: &str| a.iter().any(|x| x == s);
    let congela = tem("-z") || tem("--no-zoom");
    let fotos = std::thread::scope(|s| telas().into_iter().map(|(n, _)| s.spawn(move || { let f = capturar::tela(&n, None); (n, f) })).collect::<Vec<_>>().into_iter().filter_map(|h| h.join().ok()).collect());
    let c = Gotas { fotos, lupa: !congela, cor: None, fim: None, copia: tem("-a") || tem("--autocopy") };
    sobreposta::rodar(Box::new(c), Opcoes { todas: true, teclado: !congela, mouse: !congela, surgir: false, camada: Layer::Overlay, ..Opcoes::cheia(if congela { "simba-congelar" } else { "simba-conta-gotas" }) }, None)
}
