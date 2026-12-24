//! `simba-marcar`: a pessoa marca uma área com o mouse (ou clica numa janela) e a área sai na tela como "X,Y LxA".
//! Pela entrada chegam as áreas prontas ("X,Y LxA [nome]"): a menor embaixo do mouse fica destacada e um clique a escolhe.
//! `-r` só deixa escolher as prontas; `-f` muda o formato (%x %y %w %h, %X %Y dentro da tela, %o nome da tela, %l nome da área).

use crate::{capturar::{ler_area, Area}, sobreposta::{self, *}, ui::*};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym, Modifiers};
use std::{collections::HashMap, io::{BufRead, IsTerminal}, time::Duration};

const BRANCO: u8 = 0x40;
#[derive(Default)]
struct Marcar { telas: HashMap<String, (i32, i32, i32, i32)>, prontas: Vec<(Area, String)>, so_prontas: bool, formato: String, onde: Option<(i32, i32)>, inicio: Option<(i32, i32)>, fim: Option<i32> }

/// A menor área pronta que contém o ponto; no empate, a primeira.
fn embaixo(l: &[(Area, String)], (x, y): (i32, i32)) -> Option<&(Area, String)> {
    l.iter().filter(|(a, _)| x >= a.0 && x < a.0 + a.2 && y >= a.1 && y < a.1 + a.3).min_by_key(|(a, _)| a.2 as i64 * a.3 as i64)
}
fn entre(a: (i32, i32), b: (i32, i32)) -> Area { (a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs() + 1, (a.1 - b.1).abs() + 1) }
fn arrastou(a: (i32, i32), b: (i32, i32)) -> bool { (a.0 - b.0).abs() > 2 || (a.1 - b.1).abs() > 2 }

impl Marcar {
    /// O que está marcado agora: a área arrastada ou a pronta embaixo do mouse.
    fn marcada(&self) -> Option<(Area, String)> {
        let p = self.onde?;
        match self.inicio { Some(i) if !self.so_prontas && arrastou(i, p) => Some((entre(i, p), String::new())), _ => embaixo(&self.prontas, p).cloned() }
    }
    fn dizer(&self, (a, nome): &(Area, String)) -> String {
        let (o, t) = self.telas.iter().find(|(_, t)| a.0 >= t.0 && a.0 < t.0 + t.2 && a.1 >= t.1 && a.1 < t.1 + t.3).map_or(("", (0, 0, 0, 0)), |(n, t)| (n.as_str(), *t));
        let (mut r, mut c) = (String::new(), self.formato.chars());
        while let Some(x) = c.next() {
            if x == '\\' { r.push(match c.next() { Some('n') => '\n', Some(x) => x, None => '\\' }); continue }
            if x != '%' { r.push(x); continue }
            match c.next() {
                Some('x') => r += &a.0.to_string(), Some('y') => r += &a.1.to_string(), Some('w') => r += &a.2.to_string(), Some('h') => r += &a.3.to_string(),
                Some('X') => r += &(a.0 - t.0).to_string(), Some('Y') => r += &(a.1 - t.1).to_string(),
                Some('o') => r += o, Some('l') => r += nome, Some(x) => r.push(x), None => r.push('%'),
            }
        }
        r
    }
}
impl Cena for Marcar {
    fn fim(&self) -> Option<i32> { self.fim }
    fn segue_o_mouse(&self) -> bool { true }
    fn cruz(&self) -> bool { true }
    fn tecla(&mut self, e: &KeyEvent, _: &Modifiers) { if e.keysym == Keysym::Escape { self.fim = Some(1) } }
    fn ponteiro(&mut self, tela: &str, (x, y): (f32, f32), b: Option<(u32, bool)>) {
        let Some(t) = self.telas.get(tela) else { return };
        // arrastando para outra tela, as coordenadas continuam sendo as da primeira
        let p = (t.0 + x.floor() as i32, t.1 + y.floor() as i32);
        let (l, a) = (self.telas.values().map(|t| t.0).min().unwrap_or(0), self.telas.values().map(|t| t.1).min().unwrap_or(0));
        let (d, f) = (self.telas.values().map(|t| t.0 + t.2 - 1).max().unwrap_or(0), self.telas.values().map(|t| t.1 + t.3 - 1).max().unwrap_or(0));
        self.onde = Some((p.0.clamp(l, d), p.1.clamp(a, f)));
        match b {
            Some((0x110, true)) => self.inicio = self.onde,
            Some((0x110, false)) if self.inicio.is_some() => {
                match self.marcada() { Some(m) => { println!("{}", self.dizer(&m)); self.fim = Some(0) } None if self.so_prontas => {} None => self.fim = Some(1) }
                self.inicio = None;
            }
            Some((0x111, true)) => self.fim = Some(1),
            _ => {}
        }
    }
    fn desenhar(&mut self, ui: &mut Ui, o: &Onde) {
        ui.t.pm.data_mut().fill(BRANCO);
        let (Some((a, _)), Some(t)) = (self.marcada(), self.telas.get(o.nome)) else { return };
        let (e, w, h) = (ui.t.esc, ui.t.pm.width() as i32, ui.t.pm.height() as i32);
        let px = |v: i32| (v as f32 * e).round() as i32;
        let (x0, y0, x1, y1) = (px(a.0 - t.0), px(a.1 - t.1), px(a.0 - t.0 + a.2), px(a.1 - t.1 + a.3));
        let b = px(2).max(1);
        // borda preta por fora, limpo por dentro
        for (m, c) in [(b, [0, 0, 0, 255]), (0, [0, 0, 0, 0])] {
            let (xa, xb) = ((x0 - m).clamp(0, w) as usize * 4, (x1 + m).clamp(0, w) as usize * 4);
            for y in (y0 - m).clamp(0, h)..(y1 + m).clamp(0, h) { for p in ui.t.pm.data_mut()[y as usize * w as usize * 4..][xa..xb].chunks_exact_mut(4) { p.copy_from_slice(&c) } }
        }
    }
}

/// Áreas prontas pela entrada. Entrada aberta que não manda nada não segura a tela.
fn da_entrada() -> Vec<(Area, String)> {
    if std::io::stdin().is_terminal() { return vec![] }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || { let _ = tx.send(std::io::stdin().lock().lines().map_while(Result::ok).filter_map(|l| Some((ler_area(&l)?, l.trim().splitn(3, ' ').nth(2).unwrap_or("").to_string()))).collect()); });
    rx.recv_timeout(Duration::from_secs(1)).unwrap_or_default()
}
/// Abre as telas de marcar; devolve o código de saída (1 = a pessoa desistiu).
pub fn marcar(formato: &str, so_prontas: bool, prontas: Vec<(Area, String)>) -> i32 {
    if so_prontas && prontas.is_empty() { return 1 }
    let telas = crate::escolher::telas().into_iter().map(|(n, r)| (n, (r[0], r[1], r[2], r[3]))).collect();
    let m = Marcar { telas, prontas, so_prontas, formato: formato.into(), ..Default::default() };
    sobreposta::rodar(Box::new(m), Opcoes { todas: true, surgir: false, ..Opcoes::cheia("selection") }, None)
}
pub fn rodar(a: &[String]) -> i32 {
    let (mut f, mut r, mut i) = ("%x,%y %wx%h".to_string(), false, a.iter());
    while let Some(o) = i.next() {
        match o.as_str() {
            "-r" => r = true,
            "-f" => match i.next() { Some(v) => f = v.clone(), None => return 2 },
            _ => { eprintln!("uso: simba-marcar [-r] [-f formato]"); return 2 }
        }
    }
    marcar(&f, r, da_entrada())
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn marca_e_diz() {
        let l = vec![((0, 0, 1000, 800), "tudo".to_string()), ((100, 100, 200, 100), "janela".to_string())];
        assert_eq!(embaixo(&l, (150, 150)).unwrap().1, "janela");
        assert_eq!(embaixo(&l, (300, 150)).unwrap().1, "tudo");
        assert!(embaixo(&l, (1000, 0)).is_none());
        let mut m = Marcar { telas: [("A".to_string(), (0, 0, 1000, 800)), ("B".to_string(), (1000, 0, 500, 500))].into(), prontas: l, formato: "%o@%X,%Y,%w,%h".into(), ..Default::default() };
        m.ponteiro("B", (10.0, 20.0), Some((0x110, true)));
        m.ponteiro("B", (59.9, 69.0), None);
        assert_eq!(m.dizer(&m.marcada().unwrap()), "B@10,20,50,50");
        m.ponteiro("B", (-900.0, 20.0), None);
        assert_eq!(m.marcada().unwrap().0, (100, 20, 911, 1));
    }
}
