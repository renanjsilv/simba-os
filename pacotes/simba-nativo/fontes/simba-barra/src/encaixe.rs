//! Layouts de encaixe da janela (Super+Z ou o mouse parado no maximizar): cinco miniaturas; clicar numa
//! zona põe a janela nela e as usadas por último nas outras. `simba-barra layouts [endereço x y monitor]`.

use crate::{apps::Apps, dados, compositor, sobreposta::{self, *}, tela::*, ui::*};
use std::time::{Duration, Instant};

const LAYOUTS: [&[[f32; 4]]; 5] = [
    &[[0.0, 0.0, 0.5, 1.0], [0.5, 0.0, 0.5, 1.0]],
    &[[0.0, 0.0, 0.6667, 1.0], [0.6667, 0.0, 0.3333, 1.0]],
    &[[0.0, 0.0, 0.3333, 1.0], [0.3333, 0.0, 0.3334, 1.0], [0.6667, 0.0, 0.3333, 1.0]],
    &[[0.0, 0.0, 0.5, 1.0], [0.5, 0.0, 0.5, 0.5], [0.5, 0.5, 0.5, 0.5]],
    &[[0.0, 0.0, 0.5, 0.5], [0.5, 0.0, 0.5, 0.5], [0.0, 0.5, 0.5, 0.5], [0.5, 0.5, 0.5, 0.5]],
];

/// Quem cai na zona `z` quando a janela vai para a `escolhida`: 0 é ela, n é a n-ésima usada por último.
fn quem(z: usize, escolhida: usize) -> usize { if z == escolhida { 0 } else { z + (z < escolhida) as usize } }
/// O pedido de encaixe, como o janelas.lua o espera.
fn pedido(addr: &str, l: usize, z: usize) -> String {
    let zonas = LAYOUTS[l].iter().map(|z| z.map(|v| v.to_string()).join(" ")).collect::<Vec<_>>().join(";");
    format!("janelas.encaixar(\"{addr}\", \"{zonas}\", {})", z + 1)
}

struct Encaixe { addr: String, ponto: (f32, f32), origem: (f32, f32), icones: Vec<Option<String>>, dentro: bool, longe: Option<Instant>, folga: Duration, fim: Option<i32>, onde: Option<Ret> }
impl Cena for Encaixe {
    fn fim(&self) -> Option<i32> { self.fim }
    fn tocavel(&self) -> Option<Ret> { self.onde }
    fn pedido(&mut self, _: &str) { self.fim = Some(0) }
    fn clique(&mut self, a: Option<Acao>) {
        let Some(Acao::Area(n)) = a else { return };
        compositor::despachar(&pedido(&self.addr, n as usize / 10, n as usize % 10));
        self.fim = Some(0)
    }
    fn passo(&mut self) -> Option<Duration> {
        // sobre o menu ou ainda no botão maximizar, fica
        let c = compositor::pedir("cursorpos");
        let mut c = c.split(',').filter_map(|v| v.trim().parse::<f32>().ok());
        let no_botao = matches!((c.next(), c.next()), (Some(x), Some(y)) if (x - self.ponto.0).abs() <= 24.0 && y <= self.ponto.1 + 9.0 && y >= self.ponto.1 - 40.0);
        if self.dentro || no_botao { self.longe = None } else if self.longe.get_or_insert_with(Instant::now).elapsed() >= self.folga { self.fim = Some(0) }
        Some(Duration::from_millis(120))
    }
    fn desenhar(&mut self, ui: &mut Ui, o: &Onde) {
        let c = ui.c;
        let (w, h) = (5.0 * 78.0 + 4.0 * 10.0 + 20.0, 70.0);
        let r = ret((self.ponto.0 - self.origem.0 - w / 2.0).min(o.w - w - 6.0).max(6.0).round(), (self.ponto.1 - self.origem.1 + 8.0).round(), w, h);
        self.onde = Some(ret(r.x, r.y - 6.0, r.w, r.h + 6.0));
        self.dentro = ui.zona(self.onde.unwrap(), Acao::Nada);
        ui.t.caixa(r, 12.0, c.fundo.alfa(0.97));
        ui.t.borda(r, 12.0, c.texto.alfa(0.14));
        for (l, zonas) in LAYOUTS.iter().enumerate() {
            let x = r.x + 10.0 + l as f32 * 88.0;
            let rs: Vec<Ret> = zonas.iter().map(|z| ret(x + z[0] * 78.0 + 2.0, r.y + 10.0 + z[1] * 50.0 + 2.0, z[2] * 78.0 - 4.0, z[3] * 50.0 - 4.0)).collect();
            let sobre = rs.iter().enumerate().map(|(i, r)| ui.zona(*r, Acao::Area((l * 10 + i) as i64))).collect::<Vec<_>>().iter().position(|s| *s);
            for (i, r) in rs.iter().enumerate() {
                let q = sobre.map(|s| quem(i, s)).filter(|q| *q < self.icones.len());
                let (fundo, borda) = if sobre == Some(i) { (c.realce(), c.realce()) } else { (if q.is_some() { c.realce().alfa(0.35) } else { c.texto.alfa(0.16) }, c.texto.alfa(0.28)) };
                ui.t.caixa(*r, 4.0, fundo);
                ui.t.borda(*r, 4.0, borda);
                if let Some(Some(a)) = q.map(|q| self.icones[q].clone()) { let l = 18f32.min(r.w - 6.0).min(r.h - 6.0); ui.t.imagem(&a, ret(r.x + (r.w - l) / 2.0, r.y + (r.h - l) / 2.0, l, l), 1.0) }
            }
        }
    }
}

pub fn rodar(a: &[String]) -> i32 {
    let js = |c: &str| serde_json::from_str::<serde_json::Value>(&compositor::pedir(&format!("j/{c}"))).unwrap_or_default();
    let addr = match a.first() { Some(a) => a.clone(), None => js("activewindow")["address"].as_str().unwrap_or("").into() };
    let todas = js("clients");
    let todas = todas.as_array().cloned().unwrap_or_default();
    let Some(j) = todas.iter().find(|j| j["address"] == addr.as_str()) else { return 0 };
    let tem = |j: &serde_json::Value, m: &str| j["tags"].as_array().into_iter().flatten().any(|t| t.as_str().unwrap_or("").trim_end_matches('*') == m);
    let n = |v: &serde_json::Value| v.as_f64().unwrap_or(0.0) as f32;
    let (x, y, w) = (n(&j["at"][0]), n(&j["at"][1]), n(&j["size"][0]));
    // o maximizar é o do meio dos três botões de 46; nos apps com botões próprios, mais ou menos ali
    let ponto = match (a.get(1).and_then(|v| v.parse().ok()), a.get(2).and_then(|v| v.parse().ok())) { (Some(x), Some(y)) => (x, y), _ if tem(j, "janelas-barra") => (x + w - 69.0, y), _ => (x + w - 60.0, y + 40.0) };
    let Some(l) = sobreposta::unica("layouts", if a.is_empty() { "fechar" } else { "" }) else { return 0 };
    let mons = js("monitors");
    let mons = mons.as_array().cloned().unwrap_or_default();
    let m = mons.iter().find(|m| m["id"] == j["monitor"]).cloned().unwrap_or_default();
    let mut outras: Vec<_> = todas.iter().filter(|o| o["address"] != j["address"] && o["fullscreen"] == 0 && (o["workspace"]["name"] == j["workspace"]["name"] || o["workspace"]["name"] == compositor::MINIMIZADAS) && tem(o, "janelas-app")).collect();
    outras.sort_by_key(|o| o["focusHistoryID"].as_i64());
    let mut apps = Apps::ler(dados::idioma());
    let icones = std::iter::once(j).chain(outras).take(4).map(|j| {
        let classe = j["class"].as_str().unwrap_or("");
        let nome = apps.app(&apps.da_classe(classe)).map(|a| a.icone.clone()).filter(|i| !i.is_empty()).unwrap_or(classe.into());
        apps.icone(&nome)
    }).collect();
    let folga = Duration::from_millis(if a.is_empty() { 4000 } else { 350 });
    let e = Encaixe { addr: addr.clone(), ponto, origem: (n(&m["x"]), n(&m["y"])), icones, dentro: false, longe: None, folga, fim: None, onde: None };
    sobreposta::rodar(Box::new(e), Opcoes { teclado: false, mouse: false, monitor: m["name"].as_str().unwrap_or("").into(), ..Opcoes::cheia("botoes-janela-snap") }, Some(l))
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn quem_vai_para_cada_zona() {
        assert_eq!((0..4).map(|z| quem(z, 2)).collect::<Vec<_>>(), [1, 2, 0, 3]);
        assert_eq!(pedido("0xa", 0, 1), "janelas.encaixar(\"0xa\", \"0 0 0.5 1;0.5 0 0.5 1\", 2)");
    }
}
