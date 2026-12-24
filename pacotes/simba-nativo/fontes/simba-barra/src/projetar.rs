//! Super+P: "Projetar" (só o notebook, duplicar, estender, só a segunda tela), a confirmação com volta
//! automática, os números de "Identificar" e o que fazer quando uma tela é ligada ou desligada.
//! Quem muda as telas é o mesmo auxiliar de antes (`configuracoes/bin/tela`), que desfaz sozinho em 15 s.

use crate::{dados::{self, soltar, t}, compositor, sobreposta::{self, *}, tela::*, ui::*};
use serde_json::Value;
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym, Modifiers};
use std::{process::Command, sync::mpsc, time::{Duration, Instant}};

const MODOS: [(&str, &str, &str); 4] = [
    ("notebook", "Somente tela do notebook", "Desliga a segunda tela"), ("duplicar", "Duplicar", "A mesma imagem nas duas"),
    ("estender", "Estender", "Uma área de trabalho maior"), ("segunda", "Somente segunda tela", "Desliga a tela do notebook"),
];
fn modo_nome(m: &str) -> String { MODOS.iter().find(|x| x.0 == m).map_or(m.into(), |x| t(x.1)) }
fn tela_json(a: &[&str]) -> Value { let b = aux("tela"); let mut c = vec![b.as_str()]; c.extend(a); serde_json::from_str(&dados::saida(&c)).unwrap_or_default() }
fn avisar(s: &str) { soltar(&["simba-notification-send", "-g", "󰍹", s]) }

/// Fundo fosco: a tela fotografada pequena, borrada e esticada. Se não der, fica só a cor.
fn vidro(nome: &str) -> Option<tiny_skia::Pixmap> {
    let mut p = crate::capturar::tela(nome, Some(0.06))?;
    crate::captura::desfocar(&mut p, 2);
    Some(p)
}

// ── escolher o modo ─────────────────────────────────────────────────────────
struct Projetar { estado: Value, sel: usize, nova: String, fundo: Option<tiny_skia::Pixmap>, aplicando: Option<mpsc::Receiver<Result<(), String>>>, fim: Option<i32> }
impl Projetar {
    fn so_uma(&self) -> bool { self.estado["externas"].as_array().is_some_and(|l| l.is_empty()) }
    fn atual(&self) -> &str { match self.estado["modo"].as_str().unwrap_or("") { "unico" => "notebook", m => m } }
    fn pode(&self, i: usize) -> bool { !self.so_uma() || i == 0 }
    fn mover(&mut self, d: isize) { for _ in 0..4 { self.sel = (self.sel as isize + d).rem_euclid(4) as usize; if self.pode(self.sel) { break } } }
    fn aplicar(&mut self) {
        if self.aplicando.is_some() || !self.pode(self.sel) { return }
        let m = MODOS[self.sel].0;
        if m == self.atual() {
            // escolher o que já está em uso para uma tela nova ainda quer dizer "lembre disto"
            if !self.nova.is_empty() { dados::saida(&[&aux("tela"), "lembrar"]); avisar(&format!("{}{}: {}{}", t("Tela "), self.nova, modo_nome(m), t(" lembrado · Super+P para mudar"))) }
            self.fim = Some(0);
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.aplicando = Some(rx);
        std::thread::spawn(move || {
            let r = Command::new(aux("tela")).args(["modo", m, "15"]).output();
            let _ = tx.send(match r {
                Ok(o) if o.status.success() => Ok(()),
                Ok(o) => Err(String::from_utf8_lossy(if o.stderr.is_empty() { &o.stdout } else { &o.stderr }).trim().into()),
                Err(e) => Err(e.to_string()),
            });
        });
    }
}
impl Cena for Projetar {
    fn fim(&self) -> Option<i32> { self.fim }
    fn passo(&mut self) -> Option<Duration> {
        match self.aplicando.as_ref()?.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return Some(Duration::from_millis(40)),
            Ok(Ok(())) => { if let Ok(eu) = std::env::current_exe() { soltar(&[&*eu.to_string_lossy(), "confirmar-tela", &format!("{}{}”?", t("Manter “"), modo_nome(MODOS[self.sel].0))]) } }
            Ok(Err(e)) => avisar(&format!("{}{e}", t("Não foi possível mudar o modo: "))),
            Err(_) => {}
        }
        self.fim = Some(0);
        None
    }
    fn pedido(&mut self, p: &str) {
        match p.split_once(' ').unwrap_or((p, "")) {
            ("fechar", _) => self.fim = Some(0),
            ("selecionar", m) => if let Some(i) = MODOS.iter().position(|x| x.0 == m) { self.sel = i },
            _ => self.mover(1),
        }
    }
    fn sobre(&mut self, a: &Acao) { if let Acao::Resultado(i) = a { if self.pode(*i) && self.aplicando.is_none() { self.sel = *i } } }
    fn clique(&mut self, a: Option<Acao>) {
        match a {
            Some(Acao::Resultado(i)) => if self.pode(i) { self.sel = i; self.aplicar() },
            Some(Acao::Id("tela")) => { soltar(&["configuracoes", "tela"]); self.fim = Some(0) }
            _ => if self.aplicando.is_none() { self.fim = Some(0) },
        }
    }
    fn tecla(&mut self, e: &KeyEvent, m: &Modifiers) {
        match e.keysym {
            Keysym::Escape => self.fim = Some(0),
            Keysym::Left | Keysym::Up | Keysym::ISO_Left_Tab => self.mover(-1),
            Keysym::Tab if m.shift => self.mover(-1),
            // com Super apertado quem conta é o atalho, que chega como pedido
            Keysym::Right | Keysym::Down | Keysym::Tab => self.mover(1),
            Keysym::p | Keysym::P if !m.logo => self.mover(1),
            Keysym::Return | Keysym::KP_Enter | Keysym::space => self.aplicar(),
            k => if let Some(i) = [Keysym::_1, Keysym::_2, Keysym::_3, Keysym::_4].iter().position(|x| *x == k) { if self.pode(i) { self.sel = i; self.aplicar() } },
        }
    }
    fn desenhar(&mut self, ui: &mut Ui, o: &Onde) {
        let c = ui.c;
        if let Some(p) = &self.fundo {
            let k = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
            let e = tiny_skia::Transform::from_scale(ui.t.pm.width() as f32 / p.width() as f32, ui.t.pm.height() as f32 / p.height() as f32);
            ui.t.pm.draw_pixmap(0, 0, p.as_ref(), &k, e, None);
        }
        ui.t.caixa(ret(0.0, 0.0, o.w, o.h), 0.0, c.fundo.alfa(if self.fundo.is_none() { 0.86 } else if c.escuro() { 0.66 } else { 0.5 }));
        let cw = ((o.w - 48.0).min(900.0) - 42.0) / 4.0;
        let cw = cw.min(200.0).floor();
        let (total, x0) = (cw * 4.0 + 42.0, ((o.w - cw * 4.0 - 42.0) / 2.0).round());
        let y0 = ((o.h - 372.0) / 2.0).round();
        let tit = t(if self.nova.is_empty() { "Projetar" } else { "Nova tela detectada" });
        let tw = ui.t.letras.largura(&tit, 30.0, true);
        let tx = (o.w - tw - 38.0) / 2.0;
        ui.t.simbolo('\u{F037A}', 26.0, c.texto, ret(tx, y0, 28.0, 40.0));
        ui.t.texto(&tit, 30.0, true, c.texto, ret(tx + 38.0, y0, tw + 4.0, 40.0), Al::Esq);
        let sub = if !self.nova.is_empty() { format!("“{}{}", self.nova, t("” — como usar esta tela? A escolha fica lembrada para ela.")) }
            else { t(if self.so_uma() { "Só uma tela conectada. Conecte um monitor ou projetor para duplicar ou estender." } else { "Super+P ou ← → escolhem · Enter aplica · Esc fecha" }) };
        ui.t.texto(&sub, 13.0, false, c.texto2(), ret(20.0, y0 + 46.0, o.w - 40.0, 20.0), Al::Meio);
        let atual = self.atual().to_string();
        for (i, (id, nome, dica)) in MODOS.iter().enumerate() {
            let (sel, ok) = (i == self.sel, self.pode(i));
            let mut r = ret(x0 + i as f32 * (cw + 14.0), y0 + 92.0, cw, 214.0);
            if sel { r = ret(r.x - 4.0, r.y - 5.0, r.w + 8.0, r.h + 10.0); for j in 1..=6 { ui.t.borda(r.dentro(-(j as f32)), 12.0 + j as f32, Cor(0, 0, 0, 255).alfa(0.22 - j as f32 * 0.03)) } }
            let k = if ok { 1.0 } else { 0.38 };
            ui.t.caixa(r, 12.0, c.fundo.mistura(c.texto, if sel { 0.16 } else { 0.08 }).alfa(if ok { 0.97 } else { 0.4 }));
            if sel { ui.t.borda(r, 12.0, c.realce()); ui.t.borda(r.dentro(1.0), 11.0, c.realce()) } else { ui.t.borda(r, 12.0, c.texto.alfa(0.14 * k)) }
            if sel && self.aplicando.is_some() { ui.t.caixa(r, 12.0, c.realce().alfa(0.12)) }
            ilustrar(ui, id, sel, k, ret(r.x + (r.w - 150.0) / 2.0, r.y + 22.0, 150.0, 84.0));
            let l = ui.t.letras.quebrar(&t(nome), 14.0, r.w - 28.0, 2);
            let mut y = r.y + 116.0;
            for l in &l { ui.t.texto(l, 14.0, true, c.texto.alfa(k), ret(r.x + 8.0, y, r.w - 16.0, 19.0), Al::Meio); y += 19.0 }
            for l in ui.t.letras.quebrar(&t(dica), 11.0, r.w - 28.0, 2) { ui.t.texto(&l, 11.0, false, c.texto.alfa(0.5 * k), ret(r.x + 8.0, y + 4.0, r.w - 16.0, 15.0), Al::Meio); y += 15.0 }
            let pe = ret(r.x, r.baixo() - 32.0, r.w, 20.0);
            if *id == atual {
                let s = t("EM USO");
                let w = ui.t.letras.largura(&s, 10.0, true) + 18.0;
                let q = ret(r.x + (r.w - w) / 2.0, pe.y, w, 20.0);
                ui.t.caixa(q, 10.0, c.realce().alfa(0.16));
                ui.t.texto(&s, 10.0, true, c.realce(), q, Al::Meio);
            } else { ui.t.texto(&(i + 1).to_string(), 11.0, false, c.texto.alfa(0.5 * k), pe, Al::Meio); }
            if ok { ui.zona(r, Acao::Resultado(i)); }
        }
        let s = t("Mais configurações de tela");
        let w = ui.t.letras.largura(&s, 13.0, false) + 54.0;
        let b = ret(((o.w - w) / 2.0).round().max(x0.min(x0 + total)), y0 + 334.0, w, 34.0);
        ui.toque(b, 8.0, Acao::Id("tela"));
        ui.t.simbolo('\u{F0493}', 16.0, c.texto2(), ret(b.x + 12.0, b.y, 18.0, b.h));
        ui.texto(&s, 13.0, c.texto2(), ret(b.x + 38.0, b.y, w - 44.0, b.h));
    }
}
/// Notebook à esquerda, monitor à direita: cheio = ligado, contorno riscado = desligado.
fn ilustrar(ui: &mut Ui, modo: &str, sel: bool, k: f32, r: Ret) {
    let c = ui.c;
    let (cor, sobre, apagada) = (if sel { c.realce() } else { c.texto2() }, if sel { c.sobre_realce() } else { c.fundo }, c.texto.alfa(0.3 * k));
    let mut peca = |q: Ret, liga: bool, s: &str, px: f32| {
        if liga { ui.t.caixa(q, 4.0, cor.alfa(cor.3 as f32 / 255.0 * k)); ui.t.texto(s, px, true, sobre, q, Al::Meio); }
        else { ui.t.borda(q, 4.0, apagada); ui.t.simbolo('\u{F0156}', 16.0, apagada, q) }
    };
    let (nb, mon) = (modo != "segunda", modo != "notebook");
    peca(ret(r.x + 10.0, r.y + 22.0, 48.0, 32.0), nb, if modo == "duplicar" { "1|2" } else { "1" }, 12.0);
    peca(ret(r.x + 72.0, r.y + 4.0, 74.0, 48.0), mon, match modo { "duplicar" => "1|2", "segunda" => "1", _ => "2" }, 14.0);
    let pe = |l: bool| if l { cor.alfa(cor.3 as f32 / 255.0 * 0.85 * k) } else { apagada };
    ui.t.caixa(ret(r.x + 4.0, r.y + 56.0, 60.0, 5.0), 2.0, pe(nb));
    ui.t.caixa(ret(r.x + 105.0, r.y + 52.0, 8.0, 12.0), 0.0, pe(mon));
    ui.t.caixa(ret(r.x + 94.0, r.y + 64.0, 30.0, 4.0), 2.0, pe(mon));
}
/// `simba-barra projetar [fechar|selecionar <modo>|nova <nome da tela>]`
pub fn rodar(a: &[String]) -> i32 {
    let p = a.join(" ");
    if p == "fechar" || a.first().is_some_and(|x| x == "selecionar") { sobreposta::mandar("projetar", &p); return 0 }
    let Some(l) = sobreposta::unica("projetar", &p) else { return 0 };
    let nova = a.split_first().filter(|x| x.0 == "nova").map(|x| x.1.join(" ")).unwrap_or_default();
    let foco = compositor::Mundo::ler().focado().unwrap_or("").to_string();
    let f = std::thread::spawn(move || vidro(&foco));
    let estado = tela_json(&["estado"]);
    let mut c = Projetar { estado, sel: 2, nova, fundo: f.join().unwrap_or(None), aplicando: None, fim: None };
    if c.nova.is_empty() { if let Some(i) = MODOS.iter().position(|m| m.0 == c.atual()) { c.sel = i } }
    if !c.pode(c.sel) { c.sel = 0 }
    sobreposta::rodar(Box::new(c), Opcoes::cheia("simba-projetar"), Some(l))
}

// ── manter ou desfazer ──────────────────────────────────────────────────────
const SEGUNDOS: f32 = 15.0;
struct Confirmar { titulo: String, inicio: Instant, fim: Option<i32> }
impl Confirmar {
    fn manter(&mut self) { if self.fim.is_none() { self.fim = Some(0); dados::saida(&[&aux("tela"), "manter"]); dados::saida(&[&aux("tela"), "lembrar"]); } }
    fn reverter(&mut self) { if self.fim.is_none() { self.fim = Some(0); dados::saida(&[&aux("tela"), "reverter"]); avisar(&t("Configurações de exibição revertidas")) } }
    fn falta(&self) -> f32 { (SEGUNDOS - self.inicio.elapsed().as_secs_f32()).max(0.0) }
}
impl Cena for Confirmar {
    fn fim(&self) -> Option<i32> { self.fim }
    fn passo(&mut self) -> Option<Duration> { if self.falta() <= 0.0 { self.reverter() } Some(Duration::from_millis(100)) }
    fn pedido(&mut self, p: &str) { match p { "manter" => self.manter(), "reverter" => self.reverter(), "" => {} _ => { self.titulo = p.into(); self.inicio = Instant::now() } } }
    fn tecla(&mut self, e: &KeyEvent, _: &Modifiers) { match e.keysym { Keysym::Return | Keysym::KP_Enter => self.manter(), Keysym::Escape => self.reverter(), _ => {} } }
    fn clique(&mut self, a: Option<Acao>) { match a { Some(Acao::Id("manter")) => self.manter(), Some(Acao::Id("reverter")) => self.reverter(), _ => {} } }
    fn desenhar(&mut self, ui: &mut Ui, o: &Onde) {
        let c = ui.c;
        ui.t.caixa(ret(0.0, 0.0, o.w, o.h), 0.0, Cor(0, 0, 0, 255).alfa(0.45));
        let w = (o.w - 40.0).min(540.0);
        let l = ui.t.letras.quebrar(&self.titulo, 18.0, w - 150.0, 2);
        let h = 178.0 + (l.len() as f32 - 1.0).max(0.0) * 24.0;
        let r = ret(((o.w - w) / 2.0).round(), ((o.h - h) / 2.0).round(), w, h);
        ui.cartao(r, 12.0);
        let falta = self.falta();
        // anel do tempo: pontos ao longo do círculo
        let (cx, cy) = (r.x + 56.0, r.y + 56.0);
        for i in 0..90 {
            let a = i as f32 / 90.0;
            let ang = (a - 0.25) * std::f32::consts::TAU;
            let cor = if a < falta / SEGUNDOS { c.realce() } else { c.texto.alfa(0.14) };
            ui.t.caixa(ret(cx + 28.0 * ang.cos() - 2.0, cy + 28.0 * ang.sin() - 2.0, 4.0, 4.0), 2.0, cor);
        }
        let n = falta.ceil() as i32;
        ui.t.texto(&n.to_string(), 22.0, true, c.texto, ret(cx - 30.0, cy - 30.0, 60.0, 60.0), Al::Meio);
        let mut y = r.y + 26.0;
        for l in &l { ui.t.texto(l, 18.0, true, c.texto, ret(r.x + 106.0, y, w - 130.0, 24.0), Al::Esq); y += 24.0 }
        let s = format!("{}{n}{}", t("Revertendo para as configurações anteriores em "), t(if n == 1 { " segundo." } else { " segundos." }));
        for l in ui.t.letras.quebrar(&s, 13.0, w - 130.0, 2) { ui.texto(&l, 13.0, c.texto2(), ret(r.x + 106.0, y + 4.0, w - 130.0, 18.0)); y += 18.0 }
        let y = r.baixo() - 56.0;
        let mut x = r.dir() - 24.0;
        for (id, s, cheio) in [("manter", "Manter alterações", true), ("reverter", "Reverter", false)] {
            let s = t(s);
            let bw = ui.t.letras.largura(&s, 13.0, false) + 32.0;
            let b = ret((x - bw).round(), y, bw.round(), 34.0);
            ui.t.caixa(b, 7.0, if cheio { c.realce() } else { c.texto.alfa(0.1) });
            ui.toque(b, 7.0, Acao::Id(id));
            ui.t.texto(&s, 13.0, false, if cheio { c.sobre_realce() } else { c.texto }, b, Al::Meio);
            x = b.x - 10.0;
        }
        ui.texto(&t("Enter mantém · Esc reverte"), 11.0, c.texto3(), ret(r.x + 24.0, y, x - r.x - 30.0, 34.0));
    }
}
/// `simba-barra confirmar-tela [pergunta|manter|reverter]`
pub fn confirmar(a: &[String]) -> i32 {
    let p = a.join(" ");
    if p == "manter" || p == "reverter" { sobreposta::mandar("confirmar-tela", &p); return 0 }
    let titulo = if p.is_empty() { t("Manter estas configurações de exibição?") } else { p };
    let Some(l) = sobreposta::unica("confirmar-tela", &titulo) else { return 0 };
    sobreposta::rodar(Box::new(Confirmar { titulo, inicio: Instant::now(), fim: None }), Opcoes { todas: true, ..Opcoes::cheia("simba-confirmar") }, Some(l))
}

// ── identificar ─────────────────────────────────────────────────────────────
struct Identificar { ordem: Vec<(String, String)>, inicio: Instant }
impl Cena for Identificar {
    fn fim(&self) -> Option<i32> { (self.inicio.elapsed() > Duration::from_millis(2600)).then_some(0) }
    fn passo(&mut self) -> Option<Duration> { Some(Duration::from_millis(2700).saturating_sub(self.inicio.elapsed()).max(Duration::from_millis(1))) }
    fn desenhar(&mut self, ui: &mut Ui, o: &Onde) {
        let (c, r) = (ui.c, ret(0.0, 0.0, o.w, o.h));
        let i = self.ordem.iter().position(|x| x.0 == o.nome);
        ui.t.caixa(r, 14.0, c.fundo.alfa(0.92));
        ui.t.borda(r, 14.0, c.realce());
        ui.t.borda(r.dentro(1.0), 13.0, c.realce());
        ui.t.texto(&i.map_or(1, |i| i + 1).to_string(), 110.0, true, c.texto, ret(0.0, 0.0, o.w, o.h - 30.0), Al::Meio);
        ui.t.texto(&format!("{}{}", o.nome, i.map_or(String::new(), |i| self.ordem[i].1.clone())), 12.0, false, c.texto2(), ret(8.0, o.h - 36.0, o.w - 16.0, 20.0), Al::Meio);
    }
}
/// `simba-barra identificar`: um número grande em cada tela, da esquerda para a direita.
pub fn identificar() -> i32 {
    let Some(l) = sobreposta::unica("identificar", "") else { return 0 };
    let v: Value = serde_json::from_str(&compositor::pedir("j/monitors")).unwrap_or_default();
    let mut m: Vec<_> = v.as_array().into_iter().flatten().map(|m| (m["x"].as_i64(), m["y"].as_i64(), m["name"].as_str().unwrap_or("").to_string(), format!(" · {}×{}", m["width"], m["height"]))).collect();
    m.sort();
    let op = Opcoes { todas: true, teclado: false, mouse: false, canto: Some((220, 200)), ..Opcoes::cheia("simba-identificar") };
    sobreposta::rodar(Box::new(Identificar { ordem: m.into_iter().map(|m| (m.2, m.3)).collect(), inicio: Instant::now() }), op, Some(l))
}

// ── ligar e desligar telas ──────────────────────────────────────────────────
fn conectou(saida: &str) {
    let r = tela_json(&["conectado", saida]);
    let nome = r["nome"].as_str().unwrap_or(saida);
    match r["acao"].as_str().unwrap_or("") {
        a @ ("aplicado" | "igual") => avisar(&format!("{}{nome}{}{}{}{}", t("Tela "), t(": modo "), modo_nome(r["modo"].as_str().unwrap_or("")), if a == "aplicado" { t(" aplicado") } else { String::new() }, t(" · Super+P para mudar"))),
        "novo" if dados::json(dados::config().join("configuracoes/preferencias.json"))["monitores"]["perguntar"] != false && !sobreposta::mandar("confirmar-tela", "") =>
            if let Ok(eu) = std::env::current_exe() { soltar(&[&*eu.to_string_lossy(), "projetar", "nova", nome]) },
        _ => {}
    }
}
/// Fica nos serviços da barra: aplica o modo lembrado de cada tela e nunca deixa o notebook sem nenhuma.
pub fn vigiar() {
    let (tx, rx) = mpsc::channel::<(bool, String)>();
    std::thread::spawn(move || compositor::ouvir_linhas(|l| {
        let (e, d) = l.split_once(">>").unwrap_or((l, ""));
        match e {
            "monitoradded" => { let _ = tx.send((true, d.into())); }
            "monitorremoved" => { let _ = tx.send((false, d.into())); }
            _ => {}
        }
    }));
    std::thread::spawn(move || {
        // ao entrar: o que já estava ligado também tem modo lembrado
        std::thread::sleep(Duration::from_secs(3));
        dados::saida(&[&aux("tela"), "seguranca"]);
        let v = tela_json(&["estado"]);
        for m in v["monitores"].as_array().into_iter().flatten().filter(|m| m["name"] != v["interna"] && m["disabled"] != true) { conectou(m["name"].as_str().unwrap_or("")) }
        while let Ok(p) = rx.recv() {
            // vários avisos de uma vez viram uma conferência só
            let mut l = vec![p];
            while let Ok(p) = rx.recv_timeout(Duration::from_millis(if l.iter().any(|x| x.0) { 1500 } else { 800 })) { l.push(p) }
            if l.iter().any(|x| !x.0) { sobreposta::mandar("projetar", "fechar"); dados::saida(&[&aux("tela"), "seguranca"]); }
            let mut novas: Vec<String> = l.into_iter().filter(|x| x.0).map(|x| x.1).collect();
            novas.dedup();
            for n in novas { conectou(&n) }
        }
    });
}
