//! Os outros jeitos do Menu Iniciar: moderno (Windows 11 novo), compacto (Windows 10) e tela cheia.
//! A pesquisa, os recentes, a energia e os menus por cima são os mesmos do clássico (iniciar.rs).

use crate::{apps::Apps, dados::{self, t}, iniciar::*, tela::*, ui::*};
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Estilo { Classico, Moderno, Compacto, Cheia }
impl Estilo {
    pub fn de(pref: &Value) -> Estilo { match pref["estilo"].as_str() { Some("moderno") => Estilo::Moderno, Some("compacto") => Estilo::Compacto, Some("telaCheia") => Estilo::Cheia, _ => Estilo::Classico } }
    /// Largura e altura do cartão; a tela cheia usa tudo.
    pub fn tamanho(self) -> (f32, f32) { match self { Estilo::Classico => (640.0, 688.0), Estilo::Moderno => (780.0, 820.0), Estilo::Compacto => (620.0, 640.0), Estilo::Cheia => (f32::MAX, f32::MAX) } }
    /// Quantos fixados aparecem ao abrir, e o tamanho do ícone deles.
    pub fn fixados(self) -> (usize, f32) { match self { Estilo::Classico => (18, 32.0), Estilo::Moderno => (16, 32.0), Estilo::Compacto => (15, 36.0), Estilo::Cheia => (27, 56.0) } }
}

/// Aplicativo em bloco: ícone em cima, nome embaixo. `n` é o lugar entre os fixados (dá para arrastar).
#[allow(clippy::too_many_arguments)]
pub fn bloco(ui: &mut Ui, m: &mut Iniciar, a: &mut Apps, id: &str, n: Option<usize>, k: Ret, ic: f32, linhas: usize, foco: bool) {
    let c = ui.c;
    if let Some(n) = n { m.blocos.push((ui.t.corte.map_or(k, |q| k.cruza(&q)), n)) }
    if ui.t.corte.is_some_and(|q| k.baixo() <= q.y || k.y >= q.baixo()) { return }
    let d = k.dentro(2.0);
    if n.is_some() && m.arrasto.as_deref() == Some(id) { ui.t.caixa(d, 6.0, c.texto.alfa(0.05)); return ui.t.borda(d, 6.0, c.realce().alfa(0.5)) }
    let Some((nome, arq)) = a.app(id).map(|x| (x.nome.clone(), x.icone.clone())) else { return };
    if foco { ui.t.caixa(d, 6.0, c.texto.alfa(0.09)); ui.t.borda(d, 6.0, c.realce().alfa(0.6)) }
    if m.arrasto.is_none() { ui.toque(d, 6.0, Acao::App(id.into())); }
    let texto = linhas as f32 * 14.0;
    let y = k.y + ((k.h - ic - 6.0 - texto) / 2.0).floor().max(4.0);
    if let Some(q) = a.icone(&arq) { ui.t.imagem(&q, ret(k.x + ((k.w - ic) / 2.0).floor(), y, ic, ic), 1.0) }
    for (i, l) in ui.t.letras.quebrar(&nome, 11.0, k.w - 8.0, linhas).iter().enumerate() { ui.t.texto(l, 11.0, false, c.texto, ret(k.x + 4.0, y + ic + 6.0 + i as f32 * 14.0, k.w - 8.0, 15.0), Al::Meio); }
}
/// Uma grade de blocos a partir de `y`; devolve onde ela acaba.
#[allow(clippy::too_many_arguments)]
fn grade(ui: &mut Ui, m: &mut Iniciar, a: &mut Apps, ids: &[String], fixos: bool, (x, y): (f32, f32), col: usize, (lw, lh): (f32, f32), ic: f32) -> f32 {
    for (i, id) in ids.iter().enumerate() {
        let k = ret(x + (i % col) as f32 * lw, y + (i / col) as f32 * lh, lw, lh);
        let foco = m.focavel(k, id);
        bloco(ui, m, a, id, fixos.then_some(i), k, ic, 2, foco);
    }
    y + ids.len().div_ceil(col) as f32 * lh
}
/// Lista por letra; `y` é onde começa.
fn por_letra(ui: &mut Ui, m: &mut Iniciar, a: &mut Apps, l: Vec<(String, String, String, Option<char>)>, x: f32, w: f32, mut y: f32) {
    for (id, nome, ic, n) in l {
        if let Some(n) = n { if a_vista(ui, y, 30.0) { ui.t.texto(&n.to_string(), 12.0, true, ui.c.texto2(), ret(x + 14.0, y + 6.0, 40.0, 24.0), Al::Esq); } y += 30.0 }
        app_em_linha(ui, m, a, id, &nome, &ic, ret(x, y, w, 40.0));
        y += 42.0;
    }
}
fn app_em_linha(ui: &mut Ui, m: &mut Iniciar, a: &mut Apps, id: String, nome: &str, ic: &str, k: Ret) {
    let foco = m.focavel(k, &id);
    if a_vista(ui, k.y, k.h) { let q = a.icone(ic); linha(ui, k, q, ' ', nome, "", foco, Acao::App(id)) }
}
fn altura_das_letras(l: &[(String, String, String, Option<char>)]) -> f32 { l.iter().map(|x| if x.3.is_some() { 72.0 } else { 42.0 }).sum() }
fn a_vista(ui: &Ui, y: f32, h: f32) -> bool { ui.t.corte.is_none_or(|q| y + h > q.y && y < q.baixo()) }

// ── categorias ──────────────────────────────────────────────────────────────
const CATEGORIAS: [(&str, &[&str]); 7] = [
    ("Produtividade", &["Office", "TextEditor", "WordProcessor", "Spreadsheet", "Presentation", "Calendar", "ContactManagement", "Viewer"]),
    ("Internet e social", &["Network", "WebBrowser", "Email", "Chat", "InstantMessaging", "FileTransfer", "RemoteAccess"]),
    ("Criatividade e mídia", &["Graphics", "Photography", "AudioVideo", "Audio", "Video", "Music", "Player", "Recorder"]),
    ("Jogos", &["Game"]),
    ("Desenvolvimento", &["Development", "IDE", "Building", "Debugger"]),
    ("Utilitários e ferramentas", &["Utility", "Accessories", "FileManager", "Archiving", "Calculator", "Compression", "TerminalEmulator"]),
    ("Sistema", &["Settings", "System", "Monitor", "PackageManager", "HardwareSettings", "Security"]),
];
fn nome_da(c: usize) -> String { t(CATEGORIAS.get(c).map_or("Outros", |x| x.0)) }
fn categoria(cats: &[String]) -> usize { CATEGORIAS.iter().position(|(_, l)| cats.iter().any(|c| l.contains(&c.as_str()))).unwrap_or(CATEGORIAS.len()) }
pub fn usos(uso: &Value, id: &str) -> (i64, i64) { let n = |k: &str| uso[id][k].as_f64().unwrap_or(0.0) as i64; (n("n"), n("ultimo")) }
/// Só as que têm algum aplicativo, os mais usados na frente.
fn categorias(a: &Apps, uso: &Value) -> Vec<(usize, Vec<String>)> {
    let mut v: Vec<(usize, Vec<String>)> = (0..=CATEGORIAS.len()).map(|c| (c, vec![])).collect();
    for x in &a.lista { v[categoria(&x.cats)].1.push(x.id.clone()) }
    for (_, l) in &mut v { l.sort_by_key(|id| std::cmp::Reverse(usos(uso, id).0)) }   // estável: empate fica por nome
    v.retain(|x| !x.1.is_empty());
    v
}

// ── moderno ─────────────────────────────────────────────────────────────────
pub fn moderno(ui: &mut Ui, m: &mut Iniciar, a: &mut Apps, g: &Guardado, pref: &Value, q: Ret) {
    let c = ui.c;
    let todos = m.lista(pref, a);
    let f = &todos[..if m.tudo_fix { todos.len() } else { todos.len().min(16) }];
    let recentes = pref["recentes"] != false;
    let nr = g.recentes.len().min(if m.tudo_rec { 9 } else { 3 });
    let visao = pref["visaoTodos"].as_str().filter(|v| ["grade", "lista"].contains(v)).unwrap_or("categoria").to_string();
    let lw = (q.w / 8.0).floor();
    let (hf, hr) = (38.0 + f.len().div_ceil(8) as f32 * 88.0 + 10.0, if recentes { 38.0 + nr.div_ceil(3).max(1) as f32 * 50.0 + 14.0 } else { 0.0 });
    let cats = if visao == "categoria" { categorias(a, &g.uso) } else { vec![] };
    let aberta = m.cat.and_then(|n| cats.iter().find(|x| x.0 == n)).cloned();
    let letras = if visao == "lista" { letras(a) } else { vec![] };
    let ht = 42.0 + match (&aberta, visao.as_str()) { (Some(x), _) => x.1.len() as f32 * 42.0, (_, "categoria") => cats.len().div_ceil(3) as f32 * 160.0, (_, "grade") => a.lista.len().div_ceil(8) as f32 * 88.0, _ => altura_das_letras(&letras) };
    let mut y = rolar(ui, m, hf + hr + ht, q);

    let mais = |abre: bool| t(if abre { "Mostrar menos" } else { "Mostrar tudo" });
    cabecalho(ui, ret(q.x, y, q.w, 32.0), &t("Fixado"), &if todos.len() > 16 { mais(m.tudo_fix) } else { String::new() }, false, Acao::Ini("tudo-fix"));
    grade(ui, m, a, f, true, (q.x, y + 38.0), 8, (lw, 88.0), 32.0);
    y += hf;
    if recentes {
        cabecalho(ui, ret(q.x, y, q.w, 32.0), &t("Recomendado"), &if g.recentes.len() > 3 { t(if m.tudo_rec { "Mostrar menos" } else { "Mostrar mais" }) } else { String::new() }, false, Acao::Ini("tudo-rec"));
        if nr == 0 { ui.t.texto(&t("Os arquivos que você abrir vão aparecer aqui."), 11.0, false, c.texto3(), ret(q.x, y + 44.0, q.w, 24.0), Al::Meio); }
        let w = (q.w / 3.0).floor();
        for (n, x) in g.recentes.iter().take(nr).enumerate() { recente(ui, a, x, ret(q.x + (n % 3) as f32 * w, y + 38.0 + (n / 3) as f32 * 50.0, w - 4.0, 48.0), false) }
        y += hr;
    }
    if let Some((n, ids)) = aberta {
        cabecalho(ui, ret(q.x, y, q.w, 32.0), &nome_da(n), &t("Todas as categorias"), true, Acao::Ini("categorias"));
        y += 42.0;
        // aberta, a categoria é uma lista por nome
        let l: Vec<_> = a.lista.iter().filter(|x| ids.contains(&x.id)).map(|x| (x.id.clone(), x.nome.clone(), x.icone.clone(), None)).collect();
        por_letra(ui, m, a, l, q.x, q.w, y);
    } else {
        ui.t.texto(&t("Todos"), 14.0, true, c.texto, ret(q.x, y, 200.0, 32.0), Al::Esq);
        let mut x = q.dir();
        for (v, nome) in [("lista", "Lista"), ("grade", "Grade"), ("categoria", "Categoria")] {
            let nome = t(nome);
            let w = ui.t.letras.largura(&nome, 12.0, false) + 22.0;
            x -= w;
            let k = ret(x, y + 3.0, w - 4.0, 26.0);
            ui.t.caixa(k, 4.0, if v == visao { c.realce().alfa(0.85) } else { c.texto.alfa(0.07) });
            ui.toque(k, 4.0, Acao::Ini(v));
            ui.t.texto(&nome, 12.0, false, if v == visao { c.sobre_realce() } else { c.texto }, k, Al::Meio);
        }
        y += 42.0;
        match visao.as_str() {
            "categoria" => caixas(ui, m, a, &cats, (q.x, y), q.w),
            "grade" => { let l: Vec<String> = a.lista.iter().map(|x| x.id.clone()).collect(); grade(ui, m, a, &l, false, (q.x, y), 8, (lw, 88.0), 32.0); }
            _ => por_letra(ui, m, a, letras, q.x, q.w, y),
        }
    }
    ui.t.corte = None;
}
/// Uma caixa por categoria: os mais usados à mão; tocar no resto abre a lista.
fn caixas(ui: &mut Ui, m: &mut Iniciar, a: &mut Apps, cats: &[(usize, Vec<String>)], (x, y): (f32, f32), w: f32) {
    let c = ui.c;
    let lw = ((w - 24.0) / 3.0).floor();
    for (i, (n, ids)) in cats.iter().enumerate() {
        let k = ret(x + (i % 3) as f32 * (lw + 12.0), y + (i / 3) as f32 * 160.0, lw, 118.0);
        let foco = m.focavel(k, &format!("cat:{n}"));
        if !a_vista(ui, k.y, 152.0) { continue }
        ui.t.caixa(k, 8.0, c.texto.alfa(0.05));
        ui.t.borda(k, 8.0, if foco { c.realce().alfa(0.6) } else { c.linha() });
        ui.toque(ret(k.x, k.y, k.w, 144.0), 8.0, Acao::Cat(*n));
        ui.t.texto(&nome_da(*n), 12.0, false, c.texto, ret(k.x, k.baixo() + 4.0, k.w, 20.0), Al::Meio);
        let cabem = if ids.len() > 4 { 3 } else { ids.len() };
        let vaga = |j: usize| ret(k.x + (j % 2) as f32 * lw / 2.0, k.y + 4.0 + (j / 2) as f32 * 55.0, lw / 2.0, 55.0);
        for (j, id) in ids.iter().take(cabem).enumerate() {
            let v = vaga(j);
            let d = ret(v.x + (v.w - 50.0) / 2.0, v.y + 2.0, 50.0, 50.0);
            ui.toque(d, 6.0, Acao::App(id.clone()));
            let ic = a.app(id).map(|x| x.icone.clone()).unwrap_or_default();
            if let Some(q) = a.icone(&ic) { ui.t.imagem(&q, d.dentro(8.0), 1.0) }
        }
        if ids.len() > 4 {
            let v = vaga(3);
            for (j, id) in ids[3..].iter().take(4).enumerate() {
                let ic = a.app(id).map(|x| x.icone.clone()).unwrap_or_default();
                if let Some(q) = a.icone(&ic) { ui.t.imagem(&q, ret(v.x + v.w / 2.0 - 17.0 + (j % 2) as f32 * 18.0, v.y + 10.0 + (j / 2) as f32 * 18.0, 16.0, 16.0), 1.0) }
            }
        }
    }
}

// ── compacto ────────────────────────────────────────────────────────────────
pub fn compacto(ui: &mut Ui, m: &mut Iniciar, a: &mut Apps, g: &Guardado, pref: &Value, r: Ret) {
    let c = ui.c;
    let pasta = |k: &str| Acao::Cmd(vec!["sh".into(), "-c".into(), format!("exec simba-app -- xdg-open \"$(xdg-user-dir {k})\"")]);
    ui.t.caixa(ret(r.x + 52.0, r.y + 1.0, 1.0, r.h - 2.0), 0.0, c.linha());
    let botao = |n: f32| ret(r.x + 6.0, r.baixo() - 8.0 - 44.0 * n, 40.0, 40.0);
    let nome = m.nome(g);
    m.conta_em = botao(6.0);
    let av = m.conta_em;
    ui.toque(av, 6.0, m.acao_da_conta(g));
    avatar(ui, &nome, ret(av.x + 6.0, av.y + 6.0, 28.0, 28.0));
    let lista = [('\u{F0219}', pasta("DOCUMENTS")), ('\u{F02E9}', pasta("PICTURES")), ('\u{F024B}', abrir(&dados::casa().to_string_lossy())), ('\u{F0493}', Acao::Cmd(vec!["configuracoes".into(), "inicio".into()])), ('\u{F0425}', Acao::Energia)];
    for (i, (gl, ac)) in lista.into_iter().enumerate() { let k = botao(5.0 - i as f32); ui.toque(k, 6.0, ac); ui.t.simbolo(gl, 18.0, c.texto, k) }
    m.energia_em = botao(1.0);

    let x = r.x + 60.0;
    if !m.texto.trim().is_empty() {
        busca(ui, m, ret(x, r.y + 12.0, r.dir() - x - 12.0, 36.0), &t("Pesquisar"));
        return resultados(ui, m, a, ret(x, r.y + 58.0, r.dir() - x - 16.0, r.h - 58.0 - 12.0));
    }
    busca(ui, m, ret(x, r.y + 12.0, 256.0, 36.0), &t("Pesquisar"));
    let q = ret(x, r.y + 58.0, 250.0, r.h - 58.0 - 12.0);
    m.divisa = r.x + 322.0;
    let mut usados: Vec<&crate::apps::App> = if pref["maisUsados"] == false { vec![] } else { a.lista.iter().filter(|x| usos(&g.uso, &x.id).0 > 0).collect() };
    usados.sort_by_key(|x| std::cmp::Reverse(usos(&g.uso, &x.id)));
    let usados: Vec<_> = usados.into_iter().take(6).map(|x| (x.id.clone(), x.nome.clone(), x.icone.clone())).collect();
    let hu = if usados.is_empty() { 0.0 } else { 30.0 + usados.len() as f32 * 42.0 };
    let l = letras(a);
    let y = rolar(ui, m, hu + altura_das_letras(&l), q);
    if !usados.is_empty() && a_vista(ui, y, 30.0) { ui.t.texto(&t("Mais usados"), 12.0, true, c.texto2(), ret(q.x + 14.0, y + 4.0, q.w, 24.0), Al::Esq); }
    for (n, (id, nome, ic)) in usados.into_iter().enumerate() { app_em_linha(ui, m, a, id, &nome, &ic, ret(q.x, y + 30.0 + n as f32 * 42.0, q.w, 40.0)) }
    por_letra(ui, m, a, l, q.x, q.w, y + hu);
    ui.t.corte = None;

    // fixados em blocos quadrados
    let f = m.lista(pref, a);
    let p = ret(m.divisa + 12.0, r.y + 12.0, r.dir() - m.divisa - 24.0, r.h - 24.0);
    ui.t.texto(&t("Fixado"), 14.0, true, c.texto, ret(p.x, p.y, p.w, 36.0), Al::Esq);
    let lado = (p.w / 3.0).floor();
    let cabem = ((p.h - 46.0) / lado) as usize;
    m.linha = m.linha.min(f.len().div_ceil(3).saturating_sub(cabem));
    for (n, id) in f.iter().enumerate().skip(m.linha * 3).take(cabem * 3) {
        let i = n - m.linha * 3;
        let k = ret(p.x + (i % 3) as f32 * lado, p.y + 46.0 + (i / 3) as f32 * lado, lado, lado);
        ui.t.caixa(k.dentro(2.0), 6.0, c.texto.alfa(0.06));
        let foco = m.focavel(k, id);
        bloco(ui, m, a, id, Some(n), k, 36.0, 1, foco);
    }
}

// ── tela cheia ──────────────────────────────────────────────────────────────
pub fn cheia(ui: &mut Ui, m: &mut Iniciar, a: &mut Apps, g: &Guardado, pref: &Value, r: Ret) {
    let c = ui.c;
    let bw = 620f32.min(r.w - 48.0);
    busca(ui, m, ret(r.x + ((r.w - bw) / 2.0).floor(), r.y + 48.0, bw, 44.0), &t("Pesquisar aplicativos, configurações e arquivos"));
    let (y0, h) = (r.y + 116.0, r.h - 116.0 - 84.0);
    if m.texto.trim().is_empty() {
        let col = ((r.w - 160.0) / 132.0).floor().clamp(4.0, 9.0);
        let q = ret(r.x + ((r.w - col * 132.0) / 2.0).floor(), y0, col * 132.0, h);
        let (f, todos): (_, Vec<String>) = (m.lista(pref, a), a.lista.iter().map(|x| x.id.clone()).collect());
        let col = col as usize;
        let alto = |n: usize| 40.0 + n.div_ceil(col) as f32 * 118.0;
        let mut y = rolar(ui, m, alto(f.len()) + 16.0 + alto(todos.len()), q);
        for (fixos, tit, l) in [(true, "Fixado", &f), (false, "Todos os aplicativos", &todos)] {
            ui.t.texto(&t(tit), 16.0, true, c.texto, ret(q.x + 12.0, y, q.w, 32.0), Al::Esq);
            y = grade(ui, m, a, l, fixos, (q.x, y + 40.0), col, (132.0, 118.0), 56.0) + 16.0;
        }
        ui.t.corte = None;
    } else { let w = 800f32.min(r.w - 48.0); resultados(ui, m, a, ret(r.x + ((r.w - w) / 2.0).floor(), y0, w, h)) }
    let nome = m.nome(g);
    let w = ui.t.letras.largura(&nome, 13.0, false) + 58.0;
    let k = ret(r.dir() - 28.0 - 40.0, r.baixo() - 28.0 - 40.0, 40.0, 40.0);
    ui.toque(k, 6.0, Acao::Energia);
    ui.t.simbolo('\u{F0425}', 18.0, c.texto, k);
    m.energia_em = k;
    m.conta_em = ret(k.x - 8.0 - w, k.y, w, 40.0);
    let e = m.conta_em;
    ui.toque(e, 6.0, m.acao_da_conta(g));
    avatar(ui, &nome, ret(e.x + 6.0, e.y + 5.0, 30.0, 30.0));
    ui.texto(&nome, 13.0, c.texto, ret(e.x + 46.0, e.y, w - 46.0, 40.0));
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn categoria_dos_apps() {
        let c = |l: &[&str]| nome_da(categoria(&l.iter().map(|s| s.to_string()).collect::<Vec<_>>()));
        assert_eq!(c(&["Network", "WebBrowser"]), t("Internet e social"));
        assert_eq!(c(&["Game", "X-Coisa"]), t("Jogos"));
        assert_eq!(c(&["X-Nada"]), t("Outros"));
        assert_eq!(c(&[]), t("Outros"));
    }
}
