//! O serviço pedido na roda: uma fila só por sessão, com um cartão no canto da tela (andamento, cancelar, mostrar o resultado).

use super::{copiar, glifo, mostrar, motor::{self, Modo::{self, *}, Motores}, nome};
use crate::{dados::t, sobreposta::{self, *}, tela::*, ui::*};
use serde_json::json;
use std::{path::PathBuf, sync::{atomic::{AtomicBool, Ordering::Relaxed}, mpsc, Arc}, time::{Duration, Instant}};

pub fn modo_nome(m: Modo) -> &'static str { match m { Converter => "converter", Ferramentas => "ferramentas", Acoes => "acoes" } }
fn modo_de(s: &str) -> Option<Modo> { [Converter, Ferramentas].into_iter().find(|m| modo_nome(*m) == s) }
struct Lote { modo: Modo, op: String, arqs: Vec<PathBuf> }
fn ler(a: &[String]) -> Option<Lote> {
    let [m, op, arqs @ ..] = a else { return None };
    let l = Lote { modo: modo_de(m)?, op: op.clone(), arqs: arqs.iter().skip_while(|s| *s == "--").filter_map(|p| std::path::absolute(p).ok()).collect() };
    (!l.arqs.is_empty()).then_some(l)
}
fn frase(modo: Modo, op: &str) -> String { if modo == Converter { format!("{} {op}", t("Converter para")) } else { t(op) } }

/// `roda-fazer <converter|ferramentas> <opção> <arquivos…>`: faz sem tela e responde um JSON por arquivo.
pub fn fazer(a: &[String]) -> i32 {
    let Some(l) = ler(a) else { eprintln!("simba-barra roda-fazer <converter|ferramentas> <opção> <arquivos…>"); return 2 };
    let (m, nunca, mut ruim) = (Motores::achar(), AtomicBool::new(false), 0);
    for p in &l.arqs {
        println!("{}", match motor::fazer(p, l.modo, &l.op, &m, &nunca) {
            Ok(f) => json!({ "arquivo": p, "saida": f.saida, "copia": f.copia }),
            Err(e) => { ruim = 1; json!({ "arquivo": p, "erro": e }) }
        });
    }
    ruim
}

enum Nova { Comeca(String, usize, usize, String), Fez(motor::Feito), Falhou(String, String), Acabou }
struct Trabalho {
    manda: mpsc::Sender<Lote>, chega: mpsc::Receiver<Nova>, cancela: Arc<AtomicBool>,
    /// Lotes entregues que ainda não acabaram.
    fila: usize, titulo: String, op: String, arquivo: String, i: usize, n: usize,
    feitos: usize, saidas: Vec<PathBuf>, copias: Vec<String>, erros: Vec<(String, String)>, cancelado: bool,
    copiou: bool, ate: Option<Instant>, em_cima: bool, inicio: Instant, fim: Option<i32>,
}
const LARGO: f32 = 372.0;
const ALTO: f32 = 104.0;

pub fn trabalhar(a: &[String]) -> i32 {
    let Some(l) = ler(a) else { return 2 };
    let Some(ouvido) = sobreposta::unica("roda-trabalho", &serde_json::to_string(a).unwrap_or_default()) else { return 0 };
    let (manda, pega) = mpsc::channel::<Lote>();
    let (conta, chega) = mpsc::channel();
    let cancela = Arc::new(AtomicBool::new(false));
    let para = cancela.clone();
    std::thread::spawn(move || {
        let m = Motores::achar();
        for l in pega {
            let mut pastas: Vec<_> = l.arqs.iter().filter_map(|p| p.parent()).collect();
            pastas.sort(); pastas.dedup();
            for p in pastas { motor::limpar(p) }
            let n = l.arqs.len();
            for (i, p) in l.arqs.iter().enumerate() {
                if para.load(Relaxed) { break }
                let _ = conta.send(Nova::Comeca(nome(p), i, n, frase(l.modo, &l.op) + "\n" + &l.op));
                let _ = conta.send(match motor::fazer(p, l.modo, &l.op, &m, &para) { Ok(f) => Nova::Fez(f), Err(e) => Nova::Falhou(nome(p), e) });
            }
            if conta.send(Nova::Acabou).is_err() { return }
        }
    });
    let c = Trabalho { manda, chega, cancela, fila: 0, titulo: frase(l.modo, &l.op), op: l.op.clone(), arquivo: nome(&l.arqs[0]), i: 0, n: l.arqs.len(), feitos: 0, saidas: vec![], copias: vec![], erros: vec![], cancelado: false,
        copiou: false, ate: None, em_cima: false, inicio: Instant::now(), fim: None };
    let mut c = Box::new(c);
    c.entra(l);
    sobreposta::rodar(c, Opcoes { teclado: false, canto: Some((LARGO as u32 + 16, ALTO as u32 + 16)), ..Opcoes::cheia("simba-roda-trabalho") }, Some(ouvido))
}
impl Trabalho {
    fn entra(&mut self, l: Lote) {
        // pedido novo depois de tudo pronto começa a contar do zero; no meio, soma ao que já está andando
        if self.fila == 0 { self.feitos = 0; self.saidas.clear(); self.copias.clear(); self.erros.clear(); self.cancelado = false; self.cancela.store(false, Relaxed) }
        self.fila += 1;
        self.ate = None;
        let _ = self.manda.send(l);
    }
    fn acabou(&mut self) {
        if !self.copias.is_empty() { self.copiou = copiar(&self.copias.join("\n")) }
        self.ate = Some(Instant::now() + Duration::from_secs(if self.erros.is_empty() { 7 } else { 15 }));
    }
}
impl Cena for Trabalho {
    fn fim(&self) -> Option<i32> { self.fim }
    fn pedido(&mut self, p: &str) { if let Some(l) = serde_json::from_str::<Vec<String>>(p).ok().and_then(|a| ler(&a)) { self.entra(l) } }
    fn passo(&mut self) -> Option<Duration> {
        while let Ok(n) = self.chega.try_recv() {
            match n {
                Nova::Comeca(a, i, n, f) => { let (f, op) = f.split_once('\n').unwrap_or((&f, "")); (self.titulo, self.op, self.arquivo, self.i, self.n) = (f.into(), op.into(), a, i, n) }
                Nova::Fez(f) => { self.feitos += 1; self.saidas.extend(f.saida); self.copias.extend(f.copia) }
                Nova::Falhou(_, e) if e == motor::CANCELADO => self.cancelado = true,
                Nova::Falhou(a, e) => { eprintln!("simba-barra: {a}: {e}"); self.erros.push((a, e)) }
                Nova::Acabou => { self.fila -= 1; if self.fila == 0 { self.acabou() } }
            }
        }
        let Some(ate) = self.ate else { return Some(Duration::from_millis(40)) };
        if self.em_cima { self.ate = Some(ate.max(Instant::now() + Duration::from_secs(3))) }
        if Instant::now() >= ate { self.fim = Some(if self.erros.is_empty() { 0 } else { 1 }) }
        Some(Duration::from_millis(250))
    }
    fn clique(&mut self, a: Option<Acao>) {
        match a {
            Some(Acao::Id("cancelar")) => { self.cancelado = true; self.cancela.store(true, Relaxed) }
            Some(Acao::Id("mostrar")) => { mostrar(&self.saidas); self.fim = Some(0) }
            Some(Acao::Id("fechar")) => self.fim = Some(0),
            _ => {}
        }
    }
    fn desenhar(&mut self, ui: &mut Ui, _: &Onde) {
        let c = ui.c;
        self.em_cima = ui.mouse.is_some();
        let r = ret(8.0, 6.0, LARGO, ALTO);
        ui.cartao(r, 14.0);
        let (x, w) = (r.x + 56.0, r.w - 72.0);
        let anda = self.ate.is_none();
        let (g, cor) = if anda { (glifo(&self.op), c.realce()) } else if !self.erros.is_empty() { ('\u{F0028}', c.aviso) } else if self.cancelado { ('\u{F0156}', c.texto2()) } else { ('\u{F05E0}', c.realce()) };
        ui.t.simbolo(g, 26.0, cor, ret(r.x + 12.0, r.y + 12.0, 34.0, 34.0));
        let arqs = |n: usize| format!("{n} {}", t(if n == 1 { "arquivo" } else { "arquivos" }));
        let tit = if anda { if self.cancelado { t("Cancelando…") } else { self.titulo.clone() } }
            else if self.cancelado && self.feitos == 0 { t("Cancelado") } else if self.cancelado { format!("{} · {} {}", t("Cancelado"), self.feitos, t(if self.feitos == 1 { "pronto" } else { "prontos" })) }
            else if self.erros.is_empty() { format!("{} · {}", t("Pronto"), arqs(self.feitos)) }
            else if self.feitos == 0 { t("Não deu certo") }
            else { format!("{} · {} {}", arqs(self.feitos), self.erros.len(), t(if self.erros.len() == 1 { "falhou" } else { "falharam" })) };
        ui.t.texto(&tit, 14.0, true, c.texto, ret(x, r.y + 10.0, w - 24.0, 20.0), Al::Esq);
        let botao = |ui: &mut Ui, dir: f32, s: &str, id: &'static str, forte: bool| {
            let s = t(s);
            let bw = ui.t.letras.largura(&s, 12.0, true) + 28.0;
            let b = ret(dir - bw, r.baixo() - 38.0, bw, 28.0);
            ui.t.caixa(b, 14.0, if forte { c.realce() } else { c.texto.alfa(0.1) });
            ui.toque(b, 14.0, Acao::Id(id));
            ui.t.texto(&s, 12.0, true, if forte { c.sobre_realce() } else { c.texto }, b, Al::Meio);
        };
        if anda {
            let det = if self.n > 1 { format!("{} {} {} · {}", self.i + 1, t("de"), self.n, self.arquivo) } else { self.arquivo.clone() };
            ui.t.texto(&det, 12.0, false, c.texto2(), ret(x, r.y + 32.0, w, 18.0), Al::Esq);
            let b = ret(x, r.baixo() - 26.0, w - 110.0, 5.0);
            ui.t.caixa(b, 2.5, c.texto.alfa(0.14));
            // vários arquivos: quanto já foi; um só: vai e volta, porque os programas não dizem quanto falta
            let q = if self.n > 1 { ret(b.x, b.y, (b.w * (self.i as f32 + 0.5) / self.n as f32).max(5.0), b.h) } else { let k = (self.inicio.elapsed().as_secs_f32() * 1.8).sin() * 0.5 + 0.5; ret(b.x + (b.w - 60.0) * k, b.y, 60.0, b.h) };
            ui.t.caixa(q, 2.5, c.realce());
            if !self.cancelado { botao(ui, r.dir() - 12.0, "Cancelar", "cancelar", false) }
            return;
        }
        let f = ret(r.dir() - 32.0, r.y + 8.0, 24.0, 24.0);
        ui.toque(f, 12.0, Acao::Id("fechar"));
        ui.t.simbolo('\u{F0156}', 15.0, c.texto2(), f);
        let det = if let Some((a, e)) = self.erros.first() { format!("{a}: {e}") } else if let Some(p) = self.saidas.last() { if self.saidas.len() == 1 { nome(p) } else { self.saidas.iter().map(|p| nome(p)).collect::<Vec<_>>().join(", ") } }
            else if self.copias.is_empty() { String::new() } else if !self.copiou { t("Não foi possível copiar") } else { let s = self.copias[0].split_whitespace().collect::<Vec<_>>().join(" "); format!("{}: {s}", t("Copiado")) };
        let tem = !self.saidas.is_empty();
        let l = ui.t.letras.quebrar(&det, 12.0, w, if tem { 1 } else { 3 });
        for (i, l) in l.iter().enumerate() { ui.t.texto(l, 12.0, false, c.texto2(), ret(x, r.y + 32.0 + 17.0 * i as f32, w, 18.0), Al::Esq); }
        if tem { botao(ui, r.dir() - 12.0, "Mostrar na pasta", "mostrar", true) }
    }
}
