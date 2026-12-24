//! Lembrete novo: "daqui a quantos minutos" e depois a mensagem. Quem guarda e avisa é o `simba-reminder`
//! (temporizadores do systemd), que abre esta tela com `simba-reminder -i`.

use crate::{dados::{soltar, t}, sobreposta::{self, *}, tela::*, ui::*};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym, Modifiers};

#[derive(Default)]
struct Lembrete { minutos: Option<u64>, texto: String, fim: Option<i32> }
/// Só número inteiro maior que zero.
fn minutos(s: &str) -> Option<u64> { let s = s.trim(); s.bytes().all(|b| b.is_ascii_digit()).then(|| s.parse().ok()).flatten().filter(|n| *n > 0) }
impl Lembrete {
    fn enviar(&mut self) {
        match self.minutos {
            None if self.texto.trim().is_empty() => self.fim = Some(0),
            None => match minutos(&self.texto) {
                Some(n) => { self.minutos = Some(n); self.texto.clear() }
                None => soltar(&["simba-notification-send", &t("Lembrete inválido"), &t("Digite o número de minutos")]),
            },
            Some(n) => {
                let (n, mut c) = (n.to_string(), vec!["simba-reminder"]);
                c.push(&n);
                if !self.texto.is_empty() { c.push(&self.texto) }
                soltar(&c);
                self.fim = Some(0);
            }
        }
    }
}
impl Cena for Lembrete {
    fn fim(&self) -> Option<i32> { self.fim }
    fn pedido(&mut self, p: &str) { if p == "summon" { *self = Self::default() } else { self.fim = Some(0) } }
    fn clique(&mut self, a: Option<Acao>) { if a.is_none() { self.fim = Some(0) } }
    fn tecla(&mut self, e: &KeyEvent, m: &Modifiers) {
        match e.keysym {
            Keysym::Escape if !self.texto.is_empty() => self.texto.clear(),
            Keysym::Escape => self.fim = Some(0),
            Keysym::Return | Keysym::KP_Enter => self.enviar(),
            Keysym::BackSpace => { if m.ctrl { self.texto.clear() } else { self.texto.pop(); } }
            _ => if let Some(s) = e.utf8.as_ref().filter(|s| !s.is_empty() && !s.chars().any(char::is_control) && !m.ctrl && !m.alt && !m.logo) { self.texto.push_str(s) },
        }
    }
    fn desenhar(&mut self, ui: &mut Ui, o: &Onde) {
        let c = ui.c;
        ui.t.caixa(ret(0.0, 0.0, o.w, o.h), 0.0, c.fundo.alfa(0.35));
        let w = (o.w - 20.0).min(340.0);
        let r = ret(((o.w - w) / 2.0).round(), ((o.h - 66.0) / 2.0).round(), w, 66.0);
        ui.cartao(r, 10.0);
        ui.t.borda(r, 10.0, c.realce());
        ui.t.simbolo('\u{F088C}', 20.0, c.realce(), ret(r.x + 14.0, r.y, 26.0, r.h));
        let q = ret(r.x + 52.0, r.y, r.w - 66.0, r.h);
        let mut x = q.x;
        if self.texto.is_empty() { ui.texto(&format!("{}...", t(if self.minutos.is_some() { "Mensagem do lembrete" } else { "Lembrar daqui a quantos minutos" })), 13.0, c.texto.alfa(0.58), q); }
        else {
            // o fim do texto fica à vista
            let mut s = self.texto.as_str();
            while ui.t.letras.largura(s, 14.0, false) > q.w - 4.0 { let mut i = s.chars(); i.next(); s = i.as_str() }
            x += ui.texto(s, 14.0, c.texto, q);
        }
        ui.t.caixa(ret(x.round() - if self.texto.is_empty() { 3.0 } else { -1.0 }, r.y + 23.0, 1.0, 20.0), 0.0, c.texto);
    }
}
/// `simba-barra lembrete [toggle|summon|hide]`
pub fn rodar(a: &str) -> i32 {
    if a == "hide" { sobreposta::mandar("lembrete", a); return 0 }
    let Some(l) = sobreposta::unica("lembrete", a) else { return 0 };
    sobreposta::rodar(Box::new(Lembrete::default()), Opcoes::cheia("simba-reminders"), Some(l))
}

#[cfg(test)]
mod testes {
    use super::minutos;
    #[test]
    fn so_minutos_validos() { assert_eq!([" 15 ", "0", "-3", "2h", "", "1.5"].map(minutos), [Some(15), None, None, None, None, None]) }
}
