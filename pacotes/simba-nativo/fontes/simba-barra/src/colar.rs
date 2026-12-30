//! Histórico da área de transferência e emojis: pesquisa em cima, Enter cola no app em foco.
//! O histórico é o mesmo arquivo de sempre (`clipboard-history.json`), gravado por quem captura.

use crate::{apps::simples, dados::{self, t}, tela::*, ui::*};
use serde_json::Value;

pub struct Colar { pub emojis: bool, pub texto: String, pub sel: usize, pub rolo: f32, pub limpar: bool, hist: Vec<Value>, vistos: Vec<Linha>, ver: bool }
/// Um item na tela; `i` é a posição no arquivo (ou na lista de emojis).
struct Linha { i: usize, titulo: String, foto: String, glifo: char }
const LINHA: f32 = 44.0;
const CASA: f32 = 44.0;
const COLUNAS: usize = 8;

fn arquivo() -> std::path::PathBuf { dados::estado().join("simba/clipboard-history.json") }
/// (emoji, palavras de busca), lidos uma vez.
fn lista() -> &'static [(String, String)] {
    static L: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    L.get_or_init(|| dados::json("/usr/share/simba/ajudantes/emojis.json").as_array().into_iter().flatten()
        .filter_map(|v| Some((v["e"].as_str()?.into(), v["k"].as_str().unwrap_or("").to_lowercase()))).collect())
}
/// file:///a%20b → /a b
pub fn caminho(l: &str) -> Option<String> {
    let l = l.trim().strip_prefix("file://")?;
    let l = l.strip_prefix("localhost").unwrap_or(l);
    if !l.starts_with('/') { return None }
    let (b, mut r, mut i) = (l.as_bytes(), vec![], 0);
    while i < b.len() {
        match (b[i], l.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())) { (b'%', Some(v)) => { r.push(v); i += 3 } (c, _) => { r.push(c); i += 1 } }
    }
    String::from_utf8(r).ok()
}
fn linha(i: usize, v: &Value) -> Option<Linha> {
    let s = |k: &str| v[k].as_str().unwrap_or("");
    if s("type") == "image" {
        let quando = s("capturedAt");
        let nome = t(if s("mime") == "image/png" && !quando.is_empty() { "Captura de tela" } else { "Imagem" });
        return Some(Linha { i, titulo: if quando.is_empty() { nome } else { format!("{nome} · {quando}") }, foto: s("path").into(), glifo: '\u{F02E9}' });
    }
    // só o começo é mostrado e pesquisado: um texto enorme não pode travar cada tecla
    let bruto: String = v.as_str().unwrap_or(s("text")).chars().take(4000).collect();
    let l: Vec<String> = bruto.lines().filter_map(caminho).collect();
    let titulo = match &l[..] { [] => bruto.split_whitespace().collect::<Vec<_>>().join(" "), [a] => a.rsplit('/').next().unwrap_or(a).into(), l => format!("{} {}", l.len(), t("arquivos")) };
    if titulo.is_empty() { return None }
    let foto = l.first().filter(|a| l.len() == 1 && [".png", ".jpg", ".jpeg", ".webp", ".gif"].iter().any(|e| a.to_lowercase().ends_with(e))).cloned().unwrap_or_default();
    Some(Linha { i, titulo, foto, glifo: if l.is_empty() { '\u{F09A8}' } else { '\u{F0214}' } })
}

impl Colar {
    pub fn novo(emojis: bool) -> Colar {
        let mut c = Colar { emojis, texto: String::new(), sel: 0, rolo: 0.0, limpar: false, hist: vec![], vistos: vec![], ver: true };
        c.reler();
        c
    }
    pub fn reler(&mut self) {
        if !self.emojis { self.hist = dados::json(arquivo()).as_array().cloned().unwrap_or_default() }
        self.filtrar();
    }
    pub fn filtrar(&mut self) {
        let q = simples(self.texto.trim());
        self.vistos = if self.emojis { lista().iter().enumerate().filter(|(_, e)| q.is_empty() || q.split(' ').all(|p| e.1.contains(p))).map(|(i, e)| Linha { i, titulo: e.0.clone(), foto: String::new(), glifo: ' ' }).collect() }
            else { self.hist.iter().enumerate().filter_map(|(i, v)| linha(i, v)).filter(|l| q.is_empty() || simples(&l.titulo).contains(&q)).take(300).collect() };
        self.sel = self.sel.min(self.vistos.len().saturating_sub(1));
        self.ver = true;
    }
    pub fn escrever(&mut self) { (self.sel, self.rolo) = (0, 0.0); self.filtrar() }
    pub fn andar(&mut self, x: i64, y: i64) {
        let passo = if self.emojis { x + y * COLUNAS as i64 } else { y };
        self.sel = (self.sel as i64 + passo).clamp(0, self.vistos.len().max(1) as i64 - 1) as usize;
        self.ver = true;
    }
    pub fn vazio(&self) -> bool { self.hist.is_empty() }
    /// O comando que cola o item; `so_copiar` deixa só na área de transferência.
    pub fn comando(&self, n: usize, so_copiar: bool) -> Option<Vec<String>> {
        let l = self.vistos.get(n)?;
        let v = |l: &[&str]| Some(l.iter().filter(|s| !s.is_empty()).map(|s| s.to_string()).collect());
        if self.emojis { return v(&["simba-menu-emoji-insert", &l.titulo]) }
        let e = self.hist.get(l.i)?;
        let copia = if so_copiar { "--copy-only" } else { "" };
        if e["type"] == "image" { return v(&["simba-clipboard-paste-file", copia, e["mime"].as_str().unwrap_or("image/png"), e["path"].as_str()?]) }
        v(&["simba-clipboard-paste-text", if so_copiar { copia } else { "--shift-insert" }, "--history-index", &l.i.to_string()])
    }
    pub fn tirar(&mut self, n: usize) {
        let Some(alvo) = self.vistos.get(n).and_then(|l| self.hist.get(l.i)).cloned() else { return };
        // relê antes: algo pode ter sido copiado com a lista aberta
        self.hist = dados::json(arquivo()).as_array().cloned().unwrap_or_default();
        self.hist.retain(|v| *v != alvo);
        self.gravar();
    }
    pub fn esvaziar(&mut self) { self.hist.clear(); self.limpar = false; self.gravar() }
    fn gravar(&mut self) {
        let (a, novo) = (arquivo(), arquivo().with_extension("json.novo"));
        let ok = serde_json::to_vec_pretty(&self.hist).is_ok_and(|b| gravar_privado(&novo, &b).is_ok());
        if ok { let _ = std::fs::rename(novo, a); }
        self.filtrar();
    }
}
/// O histórico pode ter senhas copiadas: só o dono lê.
fn gravar_privado(p: &std::path::Path, b: &[u8]) -> std::io::Result<()> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(p)?.write_all(b)
}

pub fn desenhar(ui: &mut Ui, m: &mut Colar, tela: (f32, f32)) {
    let c = ui.c;
    let (w, h, raio) = if m.emojis {
        (400.0, 500.0f32.min(tela.1 - 40.0), 12.0)
    } else {
        // pequena janela estilo Windows 11: canto inferior direito, sem escurecer o resto da tela
        (380.0f32.min(tela.0 - 24.0), 440.0f32.min(tela.1 - 24.0), 10.0)
    };
    let r = if m.emojis {
        ui.t.caixa(ret(0.0, 0.0, tela.0, tela.1), 0.0, Cor(0, 0, 0, 110));
        ret(((tela.0 - w) / 2.0).round(), ((tela.1 - h) / 2.0).round(), w, h.round())
    } else {
        ret((tela.0 - w - 12.0).max(8.0).round(), (tela.1 - h - 12.0).max(8.0).round(), w.round(), h.round())
    };
    ui.cartao(r, raio);
    let mouse = ui.mouse;
    if m.limpar { ui.mouse = None }
    let (pad, barra, vao) = if m.emojis { (16.0, 40.0, 12.0) } else { (12.0, 34.0, 8.0) };
    // pesquisa
    let reserva = if m.emojis || m.vazio() { 0.0 } else { 38.0 };
    let b = ret(r.x + pad, r.y + pad, r.w - pad * 2.0 - reserva, barra);
    ui.t.caixa(b, 7.0, c.texto.alfa(0.06));
    ui.t.borda(b, 7.0, c.texto.alfa(0.16));
    let icone = if m.emojis { 17.0 } else { 15.0 };
    ui.t.simbolo('\u{F0349}', icone, c.texto2(), ret(b.x + if m.emojis { 12.0 } else { 10.0 }, b.y, icone + 1.0, b.h));
    let texto_x = if m.emojis { 40.0 } else { 30.0 };
    let k = ret(b.x + texto_x, b.y, b.w - texto_x - 12.0, b.h);
    let fonte = if m.emojis { 14.0 } else { 12.5 };
    let x = if m.texto.is_empty() { ui.texto(&t(if m.emojis { "Pesquisar emojis" } else { "Pesquisar no que foi copiado" }), fonte, c.texto3(), k); 0.0 } else { ui.texto(&m.texto, fonte, c.texto, k) };
    let cur = if m.emojis { 18.0 } else { 16.0 };
    ui.t.caixa(ret(k.x + x + 1.0, b.y + ((b.h - cur) / 2.0).round(), 1.0, cur), 0.0, c.texto);
    if !m.emojis && !m.vazio() {
        let l = ret(r.dir() - pad - 32.0, b.y + ((b.h - 32.0) / 2.0).round(), 32.0, 32.0);
        ui.toque(l, 7.0, Acao::LimparCopias);
        ui.t.simbolo('\u{F0A79}', 16.0, c.texto2(), l);
    }
    let q = ret(r.x + pad, r.y + pad + barra + vao, r.w - pad * 2.0, r.h - (pad + barra + vao) - 12.0);
    if m.vistos.is_empty() { ui.t.texto(&t(if m.texto.is_empty() { "O que você copiar vai aparecer aqui." } else { "Nada encontrado" }), if m.emojis { 13.0 } else { 12.5 }, false, c.texto3(), ret(q.x, q.y + if m.emojis { 40.0 } else { 56.0 }, q.w, 24.0), Al::Meio); }
    // rolagem: a seleção do teclado sempre à vista
    let (lin, alto) = if m.emojis { (m.vistos.len().div_ceil(COLUNAS), CASA) } else { (m.vistos.len(), LINHA) };
    let total = lin as f32 * alto;
    if std::mem::take(&mut m.ver) {
        let y = (if m.emojis { m.sel / COLUNAS } else { m.sel }) as f32 * alto;
        m.rolo = m.rolo.min(y).max(y + alto - q.h);
    }
    m.rolo = m.rolo.clamp(0.0, (total - q.h).max(0.0)).round();
    if total > q.h { let a = (q.h * q.h / total).max(24.0); ui.t.caixa(ret(q.dir() + 6.0, q.y + (q.h - a) * m.rolo / (total - q.h), 3.0, a), 1.5, c.texto3()) }
    ui.t.corte = Some(q);
    let (i0, i1) = ((m.rolo / alto) as usize, ((m.rolo + q.h) / alto).ceil() as usize);
    let por = if m.emojis { COLUNAS } else { 1 };
    for (n, l) in m.vistos.iter().enumerate().skip(i0 * por).take((i1 - i0) * por) {
        let y = q.y - m.rolo + (n / por) as f32 * alto;
        if m.emojis {
            let k = ret(q.x + 8.0 + (n % COLUNAS) as f32 * CASA, y, CASA, CASA);
            if n == m.sel { ui.t.caixa(k.dentro(2.0), 8.0, c.texto.alfa(0.14)) }
            ui.toque(k.dentro(2.0), 8.0, Acao::Colar(n));
            ui.t.emoji(&l.titulo, ret(k.x + 8.0, k.y + 8.0, 28.0, 28.0));
            continue;
        }
        let k = ret(q.x, y, q.w, LINHA - 4.0);
        if n == m.sel { ui.t.caixa(k, 7.0, c.texto.alfa(0.09)) }
        ui.toque(k, 7.0, Acao::Colar(n));
        let i = ret(k.x + 7.0, k.y + 6.0, 28.0, 28.0);
        if l.foto.is_empty() { ui.t.simbolo(l.glifo, 16.0, c.texto2(), i) } else { ui.t.imagem(&l.foto, i, 1.0) }
        let em = ui.mouse.is_some_and(|m| k.cruza(&q).tem(m));
        ui.texto(&l.titulo, 12.5, c.texto, ret(k.x + 45.0, k.y, k.w - if em { 113.0 } else { 54.0 }, k.h));
        if em {
            for (j, (g, a)) in [('\u{F018F}', Acao::SoCopiar(n)), ('\u{F0156}', Acao::TirarCopia(n))].into_iter().enumerate() {
                let b = ret(k.dir() - 64.0 + j as f32 * 32.0, k.y + 6.0, 28.0, 28.0);
                ui.toque(b, 6.0, a);
                ui.t.simbolo(g, 14.0, c.texto2(), b);
            }
        }
    }
    ui.t.corte = None;
    if m.limpar {
        ui.mouse = mouse;
        ui.zonas.push((ret(0.0, 0.0, tela.0, tela.1), Acao::NaoLimpar));
        ui.t.caixa(r, raio, Cor(0, 0, 0, 140));
        let (dw, dh) = ((r.w - 24.0).min(340.0), 142.0);
        let d = ret((r.x + (r.w - dw) / 2.0).round(), (r.y + (r.h - dh) / 2.0).round(), dw, dh);
        ui.cartao(d, 10.0);
        ui.t.texto(&t("Apagar tudo que foi copiado?"), 13.5, true, c.texto, ret(d.x + 18.0, d.y + 16.0, d.w - 36.0, 22.0), Al::Esq);
        ui.texto(&t("Isso não pode ser desfeito."), 12.0, c.texto2(), ret(d.x + 18.0, d.y + 42.0, d.w - 36.0, 20.0));
        let bw = (d.w - 36.0 - 8.0) / 2.0;
        for (j, (s, a)) in [("Cancelar", Acao::NaoLimpar), ("Apagar", Acao::EsvaziarCopias)].into_iter().enumerate() {
            let b = ret(d.x + 18.0 + j as f32 * (bw + 8.0), d.baixo() - 46.0, bw, 30.0);
            ui.t.caixa(b, 6.0, if j == 1 { c.realce() } else { c.texto.alfa(0.08) });
            ui.toque(b, 6.0, a);
            ui.t.texto(&t(s), 12.5, j == 1, if j == 1 { c.sobre_realce() } else { c.texto }, b, Al::Meio);
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use serde_json::json;
    #[test]
    fn resumo_de_cada_tipo() {
        let l = |v: Value| linha(0, &v).map(|l| (l.titulo, l.foto));
        assert_eq!(l(json!({"type": "text", "text": " a\n  b "})), Some(("a b".into(), "".into())));
        assert_eq!(l(json!({"type": "text", "text": "file:///x/Foto%20%C3%A9.png"})), Some(("Foto é.png".into(), "/x/Foto é.png".into())));
        assert_eq!(l(json!({"type": "text", "text": "file:///a\nfile:///b"})).unwrap().0.split(' ').next(), Some("2"));
        assert_eq!(l(json!({"type": "text", "text": " \n"})), None);
        assert_eq!(l(json!({"type": "image", "path": "/p.png", "mime": "image/png"})).unwrap().1, "/p.png");
    }
}
