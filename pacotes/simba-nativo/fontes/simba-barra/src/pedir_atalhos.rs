//! "Este app quer usar atalhos": a pessoa vê os atalhos globais que um app pediu (pelo portal), escolhe as
//! teclas de cada um e deixa ou não. Entra e sai JSON; sai 1 se ela não deixou.

use crate::{compositor, dados::t, escolher::nome_do_app, sobreposta::{self, *}, tela::*, ui::*};
use serde_json::{json, Value};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym, Modifiers};
use std::io::Read;

struct Item { id: String, descricao: String, teclas: String, aviso: String }
struct Pedir { app: String, itens: Vec<Item>, ocupadas: Vec<(u64, String)>, ouvindo: Option<usize>, topo: usize, linhas: usize, fim: Option<i32> }

/// "CTRL+SHIFT+a" → bits como os do `simbactl binds` e a tecla em minúsculas.
fn ler(s: &str) -> Option<(u64, String)> {
    let mut p: Vec<&str> = s.split('+').map(str::trim).filter(|x| !x.is_empty()).collect();
    let k = p.pop()?.to_lowercase();
    let mut m = 0;
    for x in p { m |= match x.to_uppercase().as_str() { "SHIFT" => 1, "CTRL" | "CONTROL" => 4, "ALT" | "MOD1" => 8, "LOGO" | "SUPER" => 64, _ => return None } }
    Some((m, k))
}
/// Uma letra sozinha não vira atalho: a pessoa não conseguiria mais escrevê-la em lugar nenhum.
fn serve((m, k): &(u64, String)) -> bool {
    m & (4 | 8 | 64) != 0 || k.starts_with("xf86") || ["pause", "scroll_lock", "insert", "print", "menu"].contains(&k.as_str())
        || k.strip_prefix('f').is_some_and(|n| n.parse::<u8>().is_ok())
}
fn nome_da_tecla(k: Keysym) -> Option<String> {
    let n = k.name()?;
    let n = n.strip_prefix("XK_").unwrap_or(n).replace("XF86XK_", "XF86").replace("XF86_", "XF86");
    Some(if n.chars().count() == 1 { n.to_lowercase() } else { n })
}
impl Pedir {
    fn por(&mut self, i: usize, teclas: String) {
        let lida = ler(&teclas);
        let aviso = match &lida {
            Some(l) if !serve(l) => t("Junte Ctrl, Alt ou Super"),
            Some(l) if self.ocupadas.contains(l) => t("Já é um atalho do sistema"),
            Some(l) if self.itens.iter().enumerate().any(|(j, x)| j != i && ler(&x.teclas).as_ref() == Some(l)) => t("Já está nesta lista"),
            _ => String::new(),
        };
        let x = &mut self.itens[i];
        x.teclas = if aviso.is_empty() && lida.is_some() { teclas } else { String::new() };
        x.aviso = aviso;
    }
    fn mover(&mut self, d: isize) { self.topo = (self.topo as isize + d).clamp(0, self.itens.len().saturating_sub(self.linhas) as isize) as usize }
}
impl Cena for Pedir {
    fn fim(&self) -> Option<i32> { self.fim }
    fn roda(&mut self, v: f32) { self.mover(v.signum() as isize) }
    fn clique(&mut self, a: Option<Acao>) {
        self.ouvindo = None;
        match a {
            Some(Acao::Resultado(i)) => self.ouvindo = Some(i),
            Some(Acao::Id("permitir")) => {
                println!("{}", json!(self.itens.iter().map(|x| json!({ "id": x.id, "teclas": x.teclas })).collect::<Vec<_>>()));
                self.fim = Some(0);
            }
            Some(Acao::Id("negar")) => self.fim = Some(1),
            _ => {}
        }
    }
    fn tecla(&mut self, e: &KeyEvent, m: &Modifiers) {
        let Some(i) = self.ouvindo else {
            match e.keysym { Keysym::Escape => self.fim = Some(1), Keysym::Down => self.mover(1), Keysym::Up => self.mover(-1), _ => {} }
            return;
        };
        match e.keysym {
            Keysym::Escape => { self.ouvindo = None; return }
            Keysym::BackSpace if !(m.ctrl || m.alt || m.logo) => { self.ouvindo = None; return self.por(i, String::new()) }
            k if k.is_modifier_key() => return,
            _ => {}
        }
        let Some(k) = nome_da_tecla(e.keysym) else { return };
        let mut s = String::new();
        for (x, n) in [(m.logo, "LOGO+"), (m.ctrl, "CTRL+"), (m.alt, "ALT+"), (m.shift, "SHIFT+")] { if x { s += n } }
        self.ouvindo = None;
        self.por(i, s + &k);
    }
    fn desenhar(&mut self, ui: &mut Ui, o: &Onde) {
        const L: f32 = 52.0;
        let c = ui.c;
        ui.t.caixa(ret(0.0, 0.0, o.w, o.h), 0.0, Cor(0, 0, 0, 255).alfa(0.45));
        let w = (o.w - 48.0).min(620.0);
        self.linhas = (((o.h - 250.0) / L).floor().max(1.0) as usize).min(self.itens.len());
        self.topo = self.topo.min(self.itens.len() - self.linhas);
        let h = 198.0 + self.linhas as f32 * L;
        let r = ret(((o.w - w) / 2.0).round(), ((o.h - h) / 2.0).round(), w, h);
        ui.t.caixa(r, 12.0, c.fundo);
        ui.t.borda(r, 12.0, c.texto.alfa(0.14));
        ui.zona(r, Acao::Nada);
        let quem = if self.app.is_empty() { t("Um app") } else { self.app.clone() };
        let titulo = ui.t.letras.cortar(&format!("{quem} {}", t("quer usar atalhos de teclado")), 20.0, true, w - 48.0);
        ui.t.texto(&titulo, 20.0, true, c.texto, ret(r.x + 24.0, r.y + 20.0, w - 48.0, 28.0), Al::Esq);
        ui.t.texto(&t("Valem também fora do app. Clique num atalho para trocar as teclas."), 13.0, false, c.texto2(), ret(r.x + 24.0, r.y + 52.0, w - 48.0, 20.0), Al::Esq);
        for (k, (i, it)) in self.itens.iter().enumerate().skip(self.topo).take(self.linhas).enumerate() {
            let q = ret(r.x + 24.0, r.y + 92.0 + k as f32 * L, w - 48.0, L - 6.0);
            let ouve = self.ouvindo == Some(i);
            ui.t.caixa(q, 8.0, c.texto.alfa(if ouve { 0.14 } else { 0.06 }));
            if ouve { ui.t.borda(q, 8.0, c.realce()) }
            let ts = if ouve || it.teclas.is_empty() { vec![] } else { crate::config::nomes_das_teclas(&it.teclas) };
            let (dito, cor) = if ouve { (t("Aperte as teclas…"), c.realce()) } else if !it.aviso.is_empty() { (it.aviso.clone(), c.texto2()) } else { (t("Sem teclas"), c.texto2()) };
            let mut x = q.dir() - 12.0;
            if ts.is_empty() {
                let l = ui.t.letras.largura(&dito, 13.0, false);
                x -= l;
                ui.t.texto(&dito, 13.0, false, cor, ret(x, q.y, l + 2.0, q.h), Al::Esq);
            }
            for s in ts.iter().rev() {
                let l = (ui.t.letras.largura(s, 13.0, true) + 16.0).max(28.0);
                x -= l;
                let b = ret(x, q.y + 9.0, l, 28.0);
                ui.t.caixa(b, 5.0, c.texto.alfa(0.12));
                ui.t.borda(b, 5.0, c.texto.alfa(0.18));
                ui.t.texto(s, 13.0, true, c.texto, b, Al::Meio);
                x -= 6.0;
            }
            let lw = x - q.x - 24.0;
            let d = ui.t.letras.cortar(if it.descricao.is_empty() { &it.id } else { &it.descricao }, 14.0, false, lw);
            ui.t.texto(&d, 14.0, false, c.texto, ret(q.x + 12.0, q.y, lw, q.h), Al::Esq);
            ui.zona(q, Acao::Resultado(i));
        }
        let mut x = r.dir() - 24.0;
        for (s, id) in [("Permitir", "permitir"), ("Não permitir", "negar")] {
            let s = t(s);
            let sim = id == "permitir";
            let bw = ui.t.letras.largura(&s, 13.0, sim) + 36.0;
            x -= bw;
            let b = ret(x, r.baixo() - 60.0, bw, 36.0);
            ui.t.caixa(b, 6.0, if sim { c.realce() } else { c.texto.alfa(0.08) });
            ui.toque(b, 6.0, Acao::Id(id));
            ui.t.texto(&s, 13.0, sim, if sim { c.sobre_realce() } else { c.texto }, b, Al::Meio);
            x -= 10.0;
        }
    }
}

pub fn rodar() -> i32 {
    let mut s = String::new();
    let _ = std::io::stdin().read_to_string(&mut s);
    let v: Value = serde_json::from_str(&s).unwrap_or_default();
    let binds: Vec<Value> = serde_json::from_str(&compositor::pedir("j/binds")).unwrap_or_default();
    let ocupadas = binds.iter().map(|b| (b["modmask"].as_u64().unwrap_or(0), b["key"].as_str().unwrap_or("").to_lowercase())).filter(|b| !b.1.is_empty()).collect();
    let x = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    let itens: Vec<Item> = v["atalhos"].as_array().into_iter().flatten().map(|a| Item { id: x(a, "id"), descricao: x(a, "descricao"), teclas: x(a, "teclas"), aviso: String::new() }).collect();
    if itens.is_empty() { return 1 }
    let mut c = Pedir { app: nome_do_app(&x(&v, "app")), itens, ocupadas, ouvindo: None, topo: 0, linhas: 1, fim: None };
    for i in 0..c.itens.len() { let k = c.itens[i].teclas.clone(); c.por(i, k) }
    sobreposta::rodar(Box::new(c), Opcoes::cheia("simba-pedir-atalhos"), None)
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn combinacoes() {
        assert_eq!(ler("CTRL+SHIFT+a"), Some((5, "a".into())));
        assert!(serve(&ler("LOGO+m").unwrap()) && serve(&ler("F13").unwrap()) && serve(&ler("XF86AudioPlay").unwrap()));
        assert!(!serve(&ler("a").unwrap()) && !serve(&ler("SHIFT+a").unwrap()) && !serve(&ler("Return").unwrap()));
        assert_eq!(nome_da_tecla(Keysym::A).as_deref(), Some("a"));
        assert_eq!(nome_da_tecla(Keysym::F5).as_deref(), Some("F5"));
        assert_eq!(nome_da_tecla(Keysym::XF86_AudioPlay).as_deref(), Some("XF86AudioPlay"));
    }
}
