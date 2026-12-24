//! Tela: organização dos monitores (arrastar e encaixar), modo de projeção (Super+P),
//! telas conhecidas, resolução/taxa/escala/orientação, brilho e luz noturna. Usa os auxiliares
//! `bin/tela`, `bin/bloco`, `bin/ajudante luz` e `bin/luz-agenda`. Mudanças de tela pedem
//! confirmação e se desfazem sozinhas em 15 s (o `tela pendente`/`tela modo` armam a volta mesmo sem a janela).
use super::*;
use serde_json::{json, Value};
use std::{collections::HashMap, time::Instant};

use crate::sobreposta::aux;

pub fn nova() -> Box<dyn Pagina> {
    let mut p = Tela {
        estado: None, ler: Tarefa::vazia(), rascunho: HashMap::new(), sel: String::new(), aplicando: Tarefa::vazia(),
        brilho: -1, luz: (false, None), ler_luz: Tarefa::vazia(), conhecidas: Value::Null, ler_conh: Tarefa::vazia(), lido_conh: Instant::now(),
        arrasto: None, concluir: Tarefa::vazia(), feito: Tarefa::vazia(), agenda: Tarefa::vazia(),
    };
    p.carregar();
    p.ler_conh = rodar(&[&aux("tela"), "memoria"]);
    Box::new(p)
}

#[derive(Clone, PartialEq)]
struct Rasc { modo: String, escala: f64, giro: i64, x: f64, y: f64 }

struct Tela {
    estado: Option<Value>, ler: Tarefa<(i32, String)>, rascunho: HashMap<String, Rasc>, sel: String,
    /// aplicar organização ou modo: (código, erro, título da confirmação)
    aplicando: Tarefa<(i32, String, String)>,
    brilho: i64, luz: (bool, Option<i64>), ler_luz: Tarefa<(i32, String)>,
    conhecidas: Value, ler_conh: Tarefa<(i32, String)>, lido_conh: Instant,
    /// (monitor, desvio do ponteiro dentro da caixa, onde está agora, mexeu)
    arrasto: Option<(String, (f32, f32), (f32, f32), bool)>,
    /// `simba-barra confirmar-tela` aberto em todas as telas (ele mesmo mantém ou desfaz)
    concluir: Tarefa<(i32, String)>, feito: Tarefa<(i32, String)>, agenda: Tarefa<(i32, String, String)>,
}

/// Roda com entrada padrão (o `bloco` e o `luz-agenda` leem o conteúdo dela) e devolve (código, saída, erro).
fn executar(cmd: Vec<String>, entrada: Option<String>) -> Tarefa<(i32, String, String)> {
    Tarefa::nova(move || executar_ja(&cmd, entrada))
}
fn executar_ja(cmd: &[String], entrada: Option<String>) -> (i32, String, String) {
    use std::{io::Write, process::{Command, Stdio}};
    let Ok(mut f) = Command::new(&cmd[0]).args(&cmd[1..]).stdin(if entrada.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() else { return (-1, String::new(), String::new()) };
    if let (Some(e), Some(mut i)) = (entrada, f.stdin.take()) { let _ = i.write_all(e.as_bytes()); }
    f.wait_with_output().map(|o| (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())).unwrap_or((-1, String::new(), String::new()))
}
/// Outra parte deste programa (telas por cima de tudo).
fn eu(a: &[&str]) -> Tarefa<(i32, String)> {
    let b = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or("simba-barra".into());
    rodar(&std::iter::once(b.as_str()).chain(a.iter().copied()).collect::<Vec<_>>())
}
fn sv(a: &[&str]) -> Vec<String> { a.iter().map(|s| s.to_string()).collect() }
fn ler_brilho() -> i64 {
    std::fs::read_dir("/sys/class/backlight").into_iter().flatten().flatten().next().and_then(|e| {
        let n = |f: &str| std::fs::read_to_string(e.path().join(f)).ok()?.trim().parse::<f64>().ok();
        Some((n("brightness")? * 100.0 / n("max_brightness")?.max(1.0)).round() as i64)
    }).unwrap_or(-1)
}
/// Número como o JavaScript escreve (1, 1.25, 1.333).
fn num(v: f64) -> String { let s = format!("{v:.3}"); s.trim_end_matches('0').trim_end_matches('.').to_string() }
fn modo_texto(m: &Value) -> String { format!("{}x{}@{:.2}", m["width"].as_i64().unwrap_or(0), m["height"].as_i64().unwrap_or(0), m["refreshRate"].as_f64().unwrap_or(60.0)) }
fn inicial(m: &Value) -> Rasc {
    Rasc { modo: modo_texto(m), escala: m["scale"].as_f64().unwrap_or(1.0), giro: m["transform"].as_i64().unwrap_or(0), x: m["x"].as_f64().unwrap_or(0.0), y: m["y"].as_f64().unwrap_or(0.0) }
}
fn mesmo(a: &Rasc, b: &Rasc) -> bool { a.modo == b.modo && (a.escala - b.escala).abs() <= 0.001 && a.giro == b.giro && a.x == b.x && a.y == b.y }
/// "2026-11-18T10:49:45-03:00" → segundos desde 1970.
fn epoca(iso: &str) -> Option<i64> {
    let (data, resto) = iso.split_once('T')?;
    let d: Vec<i64> = data.split('-').filter_map(|x| x.parse().ok()).collect();
    let hora = &resto[..8.min(resto.len())];
    let h: Vec<i64> = hora.split(':').filter_map(|x| x.parse().ok()).collect();
    if d.len() < 3 || h.len() < 3 { return None }
    let fuso = &resto[8.min(resto.len())..];
    let desvio = if fuso.len() >= 6 { let s = if fuso.starts_with('-') { -1 } else { 1 }; s * (fuso[1..3].parse::<i64>().ok()? * 3600 + fuso[4..6].parse::<i64>().ok()? * 60) } else { 0 };
    // dias desde a época (algoritmo civil)
    let (y, m) = if d[1] <= 2 { (d[0] - 1, d[1] + 9) } else { (d[0], d[1] - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + d[2] - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let dias = era * 146097 + doe - 719468;
    Some(dias * 86400 + h[0] * 3600 + h[1] * 60 + h[2] - desvio)
}
fn quando(iso: &str) -> String {
    let Some(e) = epoca(iso) else { return String::new() };
    // Seguro: time só lê o relógio
    let agora = unsafe { libc::time(std::ptr::null_mut()) } as i64;
    let s = agora - e;
    if s < 120 { return "agora".into() }
    if s < 3600 { return format!("{}{} min", t("há "), (s as f64 / 60.0).round()) }
    if s < 86400 { return format!("{}{} h", t("há "), (s as f64 / 3600.0).round()) }
    // Seguro: localtime_r só escreve no tm que recebe
    let tm = unsafe { let mut tm = std::mem::zeroed(); let x = e as libc::time_t; libc::localtime_r(&x, &mut tm); tm };
    crate::dados::formatar(&t("d 'de' MMM, HH:mm"), &tm)
}

impl Tela {
    fn carregar(&mut self) {
        self.ler = rodar(&[&aux("tela"), "estado"]);
        self.ler_luz = rodar(&[&aux("ajudante"), "luz"]);
        self.brilho = ler_brilho();
    }
    fn monitores(&self) -> Vec<Value> { self.estado.as_ref().and_then(|v| v["monitores"].as_array().cloned()).unwrap_or_default() }
    fn ativos(&self) -> Vec<Value> { self.monitores().into_iter().filter(|m| !m["disabled"].as_bool().unwrap_or(false)).collect() }
    fn ordem(&self) -> Vec<String> {
        let mut a = self.ativos();
        a.sort_by(|p, q| (p["x"].as_i64().unwrap_or(0), p["y"].as_i64().unwrap_or(0)).cmp(&(q["x"].as_i64().unwrap_or(0), q["y"].as_i64().unwrap_or(0))));
        a.iter().filter_map(|m| m["name"].as_str().map(String::from)).collect()
    }
    fn numero(&self, nome: &str) -> usize { self.ordem().iter().position(|n| n == nome).map_or(0, |i| i + 1) }
    fn alterado(&self) -> bool {
        self.ativos().iter().any(|m| self.rascunho.get(m["name"].as_str().unwrap_or("")).is_some_and(|b| !mesmo(&inicial(m), b)))
    }
    fn tamanho(&self, nome: &str) -> (f64, f64) {
        let Some(d) = self.rascunho.get(nome) else { return (0.0, 0.0) };
        let p: Vec<f64> = d.modo.split('@').next().unwrap_or("").split('x').filter_map(|x| x.parse().ok()).collect();
        let (mut w, mut h) = (p.first().copied().unwrap_or(0.0) / d.escala, p.get(1).copied().unwrap_or(0.0) / d.escala);
        if d.giro % 2 == 1 { std::mem::swap(&mut w, &mut h) }
        (w.round(), h.round())
    }
    /// Encaixa `nome` ao lado do monitor mais perto (com ímã nas bordas) e leva tudo para começar em 0,0.
    fn encaixar(&mut self, nome: &str, x: f64, y: f64) {
        let eu = self.tamanho(nome);
        let mut melhor: Option<(f64, f64, f64)> = None;
        let ativos: Vec<String> = self.ativos().iter().filter_map(|m| m["name"].as_str().map(String::from)).collect();
        for o in ativos.iter().filter(|o| *o != nome) {
            let tt = self.tamanho(o);
            let Some(r) = self.rascunho.get(o) else { continue };
            let (ox, oy) = (r.x, r.y);
            let lim = |v: f64, a: f64, b: f64| v.min(b).max(a);
            for (mut cx, mut cy) in [(ox + tt.0, lim(y, oy - eu.1 + 40.0, oy + tt.1 - 40.0)), (ox - eu.0, lim(y, oy - eu.1 + 40.0, oy + tt.1 - 40.0)),
                (lim(x, ox - eu.0 + 40.0, ox + tt.0 - 40.0), oy - eu.1), (lim(x, ox - eu.0 + 40.0, ox + tt.0 - 40.0), oy + tt.1)] {
                if (cy - oy).abs() < 60.0 { cy = oy }
                if (cy + eu.1 - (oy + tt.1)).abs() < 60.0 { cy = oy + tt.1 - eu.1 }
                if (cx - ox).abs() < 60.0 { cx = ox }
                let d = (cx - x).hypot(cy - y);
                if melhor.is_none_or(|m| d < m.2) { melhor = Some((cx.round(), cy.round(), d)) }
            }
        }
        if let (Some(m), Some(r)) = (melhor, self.rascunho.get_mut(nome)) { (r.x, r.y) = (m.0, m.1) }
        let mx = ativos.iter().filter_map(|n| self.rascunho.get(n)).map(|r| r.x).fold(f64::INFINITY, f64::min);
        let my = ativos.iter().filter_map(|n| self.rascunho.get(n)).map(|r| r.y).fold(f64::INFINITY, f64::min);
        for n in &ativos { if let Some(r) = self.rascunho.get_mut(n) { r.x -= mx; r.y -= my } }
    }
    fn bloco_monitores(&self) -> String {
        let mut l = vec!["-- Telas organizadas no app Configurações › Tela".to_string()];
        for m in self.ativos() {
            let n = m["name"].as_str().unwrap_or("");
            let Some(d) = self.rascunho.get(n) else { continue };
            l.push(format!("simba.monitor({{ output = \"{n}\", mode = \"{}\", position = \"{}x{}\", scale = {}{} }})", d.modo, d.x, d.y, num(d.escala), if d.giro != 0 { format!(", transform = {}", d.giro) } else { String::new() }));
        }
        l.join("\n")
    }
    fn aplicar(&mut self) {
        let bloco = self.bloco_monitores();
        let arquivo = crate::dados::config().join("compositor/monitors.lua").to_string_lossy().to_string();
        self.aplicando = Tarefa::nova(move || {
            let tela = aux("tela");
            executar_ja(&sv(&[&tela, "snapshot"]), None);
            executar_ja(&sv(&[&aux("bloco"), &arquivo]), Some(bloco));
            executar_ja(&sv(&["bash", "-c", &format!("simbactl reload >/dev/null; '{tela}' pendente 15")]), None);
            (0, String::new(), t("Manter estas configurações de exibição?"))
        });
    }
    fn aplicar_modo(&mut self, modo: &str) {
        let atual = self.estado.as_ref().map(|e| { let m = e["modo"].as_str().unwrap_or(""); if m == "unico" { "notebook".to_string() } else { m.to_string() } }).unwrap_or_default();
        if self.estado.is_none() || modo == atual || self.aplicando.rodando() { return }
        let modo = modo.to_string();
        self.aplicando = Tarefa::nova(move || {
            let (c, _, e) = executar_ja(&sv(&[&aux("tela"), "modo", &modo, "15"]), None);
            (c, e, t("Manter este modo de exibição?"))
        });
    }
    fn ler_luz(&mut self) { self.ler_luz = rodar(&[&aux("ajudante"), "luz"]) }
    fn agendar_luz(&mut self) {
        let ligar = pref("luzNoturna.agendar").as_bool().unwrap_or(false);
        let (ini, fim) = (pref("luzNoturna.inicio").as_str().unwrap_or("20:00").to_string(), pref("luzNoturna.fim").as_str().unwrap_or("07:00").to_string());
        let temp = pref("luzNoturna.temperatura").as_i64().unwrap_or(4000);
        let bloco = if ligar {
            format!("# Luz noturna programada (app Configurações): liga às {ini}{}{fim}.\nprofile {{\n    time = {ini}\n    temperature = {temp}\n}}\nprofile {{\n    time = {fim}\n    identity = true\n}}", t(", desliga às "))
        } else { String::new() };
        self.agenda = executar(sv(&[&aux("luz-agenda"), if ligar { "ligar" } else { "desligar" }]), Some(bloco));
    }

    // ── peças desenhadas ────────────────────────────────────────────────────
    fn palco(&mut self, k: &mut Kit) {
        let c = k.c;
        let r = k.reservar(270.0);
        if k.visivel(r) {
            k.t.caixa(r, c.raio_grande, c.superficie);
            k.t.borda(r, c.raio_grande, c.linha);
            // grade de pontos
            let ponto = c.linha_forte.alfa(c.linha_forte.3 as f32 / 255.0 * 0.5);
            let mut y = r.y + 12.0;
            while y < r.baixo() - 4.0 { let mut x = r.x + 12.0; while x < r.dir() - 4.0 { k.t.caixa(ret(x, y, 1.2, 1.2), 0.0, ponto); x += 18.0 } y += 18.0 }
        }
        let ativos = self.ativos();
        let nomes: Vec<String> = ativos.iter().filter_map(|m| m["name"].as_str().map(String::from)).collect();
        let (mut minx, mut miny, mut maxx, mut maxy) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for n in &nomes {
            let Some(d) = self.rascunho.get(n) else { continue };
            let tt = self.tamanho(n);
            (minx, miny, maxx, maxy) = (minx.min(d.x), miny.min(d.y), maxx.max(d.x + tt.0), maxy.max(d.y + tt.1));
        }
        let caixa = if minx.is_finite() { (minx, miny, maxx - minx, maxy - miny) } else { (0.0, 0.0, 1.0, 1.0) };
        let fator = (((r.w - 120.0) as f64) / (caixa.2 + 600.0).max(1.0)).min(((r.h - 70.0) as f64) / (caixa.3 + 300.0).max(1.0)) as f32;
        let ox = r.x + (r.w - caixa.2 as f32 * fator) / 2.0 - caixa.0 as f32 * fator;
        let oy = r.y + (r.h - 30.0 - caixa.3 as f32 * fator) / 2.0 - caixa.1 as f32 * fator;
        let corte = k.t.corte;
        k.t.corte = Some(corte.map_or(r, |x| x.cruza(&r)));
        // o arrastado por último (por cima)
        let mut ordem: Vec<usize> = (0..ativos.len()).collect();
        ordem.sort_by_key(|&i| (self.arrasto.as_ref().is_some_and(|a| a.0 == nomes[i]), nomes[i] == self.sel));
        let mut soltar_em = None;
        for i in ordem {
            let (m, n) = (&ativos[i], &nomes[i]);
            let Some(d) = self.rascunho.get(n).cloned() else { continue };
            let tt = self.tamanho(n);
            let mut b = ret(ox + d.x as f32 * fator, oy + d.y as f32 * fator, tt.0 as f32 * fator, tt.1 as f32 * fator);
            if let Some((a, _, p, _)) = &self.arrasto { if a == n { (b.x, b.y) = *p } }
            let sel = self.sel == *n;
            let arrastando = self.arrasto.as_ref().is_some_and(|a| a.0 == *n);
            if arrastando { for (j, a) in [(6.0, 0.06), (3.0, 0.12)] { k.t.caixa(ret(b.x - j + 4.0, b.y - j + 10.0, b.w + 2.0 * j, b.h + 2.0 * j), c.raio + j, Cor(0, 0, 0, 255).alfa(a)) } }
            else { k.t.caixa(ret(b.x, b.y + 3.0, b.w, b.h), c.raio, Cor(0, 0, 0, 255).alfa(0.12)) }
            k.t.caixa(b, c.raio, if sel { c.realce } else { c.superficie_max });
            if !sel { k.t.borda(b, c.raio, c.linha_forte) }
            let espelho = m["mirrorOf"].as_str().is_some_and(|x| x != "none" && !x.is_empty());
            let num = if espelho { "1|2".to_string() } else { self.numero(n).to_string() };
            let px = (b.h * 0.35).clamp(18.0, 40.0);
            let alto = px * 1.2 + 16.0;
            let y0 = b.y + (b.h - alto) / 2.0;
            k.texto(&num, px, true, if sel { c.sobre_realce } else { c.texto }, ret(b.x, y0, b.w, px * 1.2), Al::Meio);
            k.texto(n, T_LEGENDA, false, if sel { c.sobre_realce.alfa(0.8) } else { c.texto2 }, ret(b.x, y0 + px * 1.2, b.w, 16.0), Al::Meio);
            // apertar seleciona; arrastar move (com mais de uma tela)
            if self.arrasto.is_none() && k.m.aberta.is_none() && k.e.desceu.is_some_and(|p| b.tem(p) && k.vista.tem(p)) {
                self.sel = n.clone();
                let p = k.e.desceu.unwrap();
                if nomes.len() > 1 { self.arrasto = Some((n.clone(), (p.0 - b.x, p.1 - b.y), (b.x, b.y), false)) }
                k.de_novo = true;
            }
        }
        k.t.corte = corte;
        if let Some((n, desvio, pos, mexeu)) = self.arrasto.clone() {
            let novo = k.e.mouse.map_or(pos, |p| (p.0 - desvio.0, p.1 - desvio.1));
            let moveu = mexeu || (novo.0 - pos.0).abs() + (novo.1 - pos.1).abs() > 4.0;
            if k.e.apertado { self.arrasto = Some((n, desvio, if moveu { novo } else { pos }, moveu)); k.de_novo = true }
            else {
                self.arrasto = None;
                if moveu { soltar_em = Some((n, ((novo.0 - ox) / fator) as f64, ((novo.1 - oy) / fator) as f64)) }
                k.de_novo = true;
            }
        }
        if let Some((n, x, y)) = soltar_em { self.encaixar(&n, x, y) }
        // rodapé: dica e botões
        let fy = r.baixo() - 12.0 - 32.0;
        let (ident, desc, apl) = (t("Identificar"), t("Descartar"), t("Aplicar"));
        let mut x = r.dir() - 12.0;
        let alterado = self.alterado();
        if alterado {
            let w = k.largura(&apl, T_CORPO, true) + 28.0;
            x -= w;
            if k.botao_se(ret(x, fy, w, 32.0), &apl, '\0', Tipo::Primario, true, self.aplicando.rodando()) { self.aplicar() }
            let w = k.largura(&desc, T_CORPO, true) + 28.0;
            x -= w + 8.0;
            if k.botao_em(ret(x, fy, w, 32.0), &desc, '\0', Tipo::Normal) { self.carregar() }
            x -= 8.0;
        }
        let w = k.largura(&ident, T_CORPO, true) + 52.0;
        x -= w;
        if k.botao_em(ret(x, fy, w, 32.0), &ident, MONITOR_SCREENSHOT, Tipo::Normal) {
            if let Ok(b) = std::env::current_exe() { soltar(&[&*b.to_string_lossy(), "identificar"]) }
        }
        let dica = if nomes.len() > 1 { t("Arraste as telas para combinar com a posição real delas.") } else { t("Uma tela ativa.") };
        k.texto(&dica, T_LEGENDA + 1.0, false, c.texto3, ret(r.x + 12.0, fy, x - r.x - 20.0, 32.0), Al::Esq);
    }

    /// Desenho de um modo: notebook à esquerda, monitor à direita.
    fn ilustracao(k: &mut Kit, r: Ret, modo: &str, destaque: bool) {
        let c = k.c;
        let (nb, mon) = (modo != "segunda", modo != "notebook");
        let ligada = if destaque { c.realce } else { c.texto2 };
        let texto = if destaque { c.sobre_realce } else { c.fundo };
        let rr = c.raio_pequeno.min(4.0);
        let (x0, y0) = (r.x + (r.w - 150.0) / 2.0, r.y + (r.h - 84.0) / 2.0);
        // notebook
        let tela = ret(x0 + 10.0, y0 + 22.0, 48.0, 32.0);
        if nb { k.t.caixa(tela, rr, ligada); k.texto(if modo == "duplicar" { "1|2" } else { "1" }, 12.0, true, texto, tela, Al::Meio); }
        else { k.t.borda(tela, rr, c.linha_forte); k.glifo(CLOSE, 20.0, c.linha_forte, tela) }
        k.t.caixa(ret(x0 + 4.0, y0 + 56.0, 60.0, 5.0), 2.0, if nb { ligada.alfa(0.85) } else { c.linha_forte });
        // monitor
        let tm = ret(x0 + 72.0, y0 + 4.0, 74.0, 48.0);
        if mon { k.t.caixa(tm, rr, ligada); k.texto(match modo { "duplicar" => "1|2", "segunda" => "1", _ => "2" }, 14.0, true, texto, tm, Al::Meio); }
        else { k.t.borda(tm, rr, c.linha_forte); k.glifo(CLOSE, 24.0, c.linha_forte, tm) }
        let pe = if mon { ligada.alfa(0.85) } else { c.linha_forte };
        k.t.caixa(ret(x0 + 105.0, y0 + 52.0, 8.0, 12.0), 0.0, pe);
        k.t.caixa(ret(x0 + 94.0, y0 + 64.0, 30.0, 4.0), 2.0, pe);
        if modo == "duplicar" { k.texto("⇄", 13.0, false, if destaque { c.realce } else { c.texto3 }, ret(x0 + 58.0, y0 + 22.0, 16.0, 20.0), Al::Meio); }
    }
}

impl Pagina for Tela {
    fn subtitulo(&self) -> String { t("Monitores, resolução, escala, brilho e luz noturna. Mudanças de tela pedem confirmação e se desfazem sozinhas em 15 s.") }
    fn desenhar(&mut self, k: &mut Kit) {
        let c = k.c;
        // ── respostas ──
        if let Some((_, o)) = self.ler.pronta().cloned() {
            self.ler = Tarefa::vazia();
            if let Ok(v) = serde_json::from_str::<Value>(&o) {
                self.rascunho = v["monitores"].as_array().into_iter().flatten().filter_map(|m| Some((m["name"].as_str()?.to_string(), inicial(m)))).collect();
                let ms = v["monitores"].as_array().cloned().unwrap_or_default();
                if self.sel.is_empty() || !ms.iter().any(|m| m["name"] == self.sel.as_str()) {
                    let ativo = |m: &&Value| !m["disabled"].as_bool().unwrap_or(false);
                    self.sel = ms.iter().filter(ativo).find(|m| m["focused"].as_bool().unwrap_or(false)).or_else(|| ms.iter().find(ativo)).and_then(|m| m["name"].as_str()).unwrap_or("").to_string();
                }
                self.estado = Some(v);
            }
        }
        if let Some((_, o)) = self.ler_luz.pronta().cloned() {
            self.ler_luz = Tarefa::vazia();
            if let Ok(v) = serde_json::from_str::<Value>(&o) { self.luz = (v["ativo"].as_bool().unwrap_or(false), v["temperatura"].as_i64()) }
        }
        if let Some((_, o)) = self.ler_conh.pronta().cloned() { self.ler_conh = Tarefa::vazia(); if let Ok(v) = serde_json::from_str(&o) { self.conhecidas = v } }
        if self.lido_conh.elapsed().as_secs() >= 4 && !self.ler_conh.rodando() { self.ler_conh = rodar(&[&aux("tela"), "memoria"]); self.lido_conh = Instant::now() }
        k.atualizar_em(4000);
        if let Some((code, err, titulo)) = self.aplicando.pronta().cloned() {
            self.aplicando = Tarefa::vazia();
            self.carregar();
            if code != 0 { k.confirmar(&if err.trim().is_empty() { t("Não foi possível mudar o modo") } else { err.trim().to_string() }, ALERT) }
            else { self.concluir = eu(&["confirmar-tela", &titulo]) }
        }
        if self.concluir.pronta().is_some() { self.concluir = Tarefa::vazia(); self.carregar(); self.ler_conh = rodar(&[&aux("tela"), "memoria"]) }
        if self.feito.pronta().is_some() { self.feito = Tarefa::vazia(); self.ler_luz(); self.ler_conh = rodar(&[&aux("tela"), "memoria"]) }
        if self.agenda.pronta().is_some() {
            self.agenda = Tarefa::vazia();
            k.confirmar(&if pref("luzNoturna.agendar").as_bool().unwrap_or(false) { t("Luz noturna programada") } else { t("Programação desligada") }, WEATHER_NIGHT);
            self.ler_luz();
        }
        k.ancora("organizacao");
        self.palco(k);

        // ── modo de projeção ──
        k.secao_desc(&t("Modo de projeção"), &t("O mesmo do atalho Super+P."));
        let atual = self.estado.as_ref().map(|e| { let m = e["modo"].as_str().unwrap_or(""); if m == "unico" { "notebook".to_string() } else { m.to_string() } }).unwrap_or_default();
        let externas = self.estado.as_ref().and_then(|e| e["externas"].as_array().map(|a| a.len())).unwrap_or(0);
        let r = k.reservar(132.0);
        let cw = (r.w - 30.0) / 4.0;
        for (i, (id, titulo)) in [("notebook", t("Somente notebook")), ("duplicar", t("Duplicar")), ("estender", t("Estender")), ("segunda", t("Somente segunda"))].into_iter().enumerate() {
            let b = ret(r.x + i as f32 * (cw + 10.0), r.y, cw, r.h);
            let ativo = atual == id;
            let ok = self.estado.is_some() && (externas > 0 || id == "notebook");
            let em = k.sobre(b) && ok;
            if k.visivel(b) {
                let a = if ok { 1.0 } else { 0.4 };
                k.t.caixa(b, c.raio_grande, if ativo || em { c.superficie_alta } else { c.superficie });
                if ativo { k.t.borda(b, c.raio_grande, c.realce); k.t.borda(b.dentro(1.0), c.raio_grande - 1.0, c.realce) } else { k.t.borda(b, c.raio_grande, c.linha) }
                Self::ilustracao(k, ret(b.x + 10.0, b.y + 10.0, b.w - 20.0, 86.0), id, ativo);
                k.texto(&titulo, T_CORPO, ativo, c.texto.alfa(a), ret(b.x + 10.0, b.y + 98.0, b.w - 20.0, 24.0), Al::Meio);
                if !ok { k.t.caixa(b, c.raio_grande, c.fundo.alfa(0.55)) }
            }
            if k.clicou(b) && ok && !ativo && !self.aplicando.rodando() { self.aplicar_modo(id) }
        }
        k.espaco(6.0);
        if self.estado.is_some() && externas == 0 { k.paragrafo(&t("Só a tela do notebook está conectada agora. Conecte um monitor para duplicar ou estender."), T_LEGENDA + 1.0, c.texto3) }

        // ── telas conhecidas ──
        k.secao(&t("Telas conhecidas"));
        k.paragrafo(&t("Cada monitor lembra o modo que você confirmou para ele e volta a usá-lo sozinho quando é conectado."), T_LEGENDA + 1.0, c.texto3);
        k.espaco(6.0);
        let mut chaves: Vec<(String, Value)> = self.conhecidas.as_object().map(|o| o.iter().map(|(a, b)| (a.clone(), b.clone())).collect()).unwrap_or_default();
        chaves.sort_by(|a, b| b.1["visto"].as_str().unwrap_or("").cmp(a.1["visto"].as_str().unwrap_or("")));
        k.cartao("conhecidas", |k| {
            let perguntar = pref("monitores.perguntar").as_bool().unwrap_or(true);
            let desc = if perguntar { t("Abre o Projetar (Super+P) para você escolher") } else { t("Telas novas só estendem a área de trabalho") };
            if let Resposta::Ligou(x) = k.linha(MONITOR_MULTIPLE, &t("Perguntar ao conectar uma tela nova"), &desc, Controle::Interruptor(perguntar)) { gravar_pref("monitores.perguntar", json!(x)) }
            for (id, v) in &chaves {
                let s = |x: &str| v[x].as_str().unwrap_or("").to_string();
                let modo = match s("modo").as_str() { "notebook" => t("Somente notebook"), "duplicar" => t("Duplicar"), "estender" => t("Estender"), "segunda" => t("Somente segunda tela"), x => x.to_string() };
                let video = s("video");
                let desc = format!("{modo}{}{}{}{}", if video.is_empty() { String::new() } else { format!(" · {}", video.split('@').next().unwrap_or("").replace('x', " × ")) },
                    t(" · vista "), quando(&s("visto")), if s("saida").is_empty() { String::new() } else { format!(" em {}", s("saida")) });
                let nome = if s("nome").is_empty() { id.clone() } else { s("nome") };
                let rot = t("Esquecer");
                let w = k.largura(&rot, T_CORPO, true) + 54.0;
                let a = k.linha_area(MONITOR, &nome, &desc, w);
                if k.botao_em(ret_meio(a, w, 32.0), &rot, LIXEIRA, Tipo::Fantasma) {
                    self.feito = rodar(&[&aux("tela"), "esquecer", id]);
                    k.confirmar(&t("Tela esquecida"), MONITOR);
                }
            }
        });
        if chaves.is_empty() { k.paragrafo(&t("Nenhuma tela lembrada ainda. Conecte um monitor e confirme um modo."), T_LEGENDA + 1.0, c.texto3) }

        // ── tela escolhida ──
        let ativos = self.ativos();
        let mon = self.monitores().into_iter().find(|m| m["name"] == self.sel.as_str()).or_else(|| ativos.first().cloned());
        match &mon {
            Some(m) => {
                let n = m["name"].as_str().unwrap_or("");
                let d = m["description"].as_str().filter(|x| !x.is_empty()).unwrap_or(n);
                k.secao_desc(&format!("{}{} · {d}", t("Tela "), self.numero(n)), &format!("{n}{}", if n.starts_with("eDP") { t(" · tela do notebook") } else { t(" · monitor externo") }));
            }
            None => k.secao(&t("Tela")),
        }
        if ativos.len() > 1 {
            let r = k.reservar(40.0);
            let mut x = r.x;
            for m in &ativos {
                let n = m["name"].as_str().unwrap_or("").to_string();
                let s = format!("{} · {n}", self.numero(&n));
                let w = k.largura(&s, T_CORPO, true) + 28.0;
                if k.botao_em(ret(x, r.y + 2.0, w, 32.0), &s, '\0', if self.sel == n { Tipo::Primario } else { Tipo::Normal }) { self.sel = n }
                x += w + 8.0;
            }
            k.espaco(4.0);
        }
        if let Some(m) = mon.filter(|m| !m["disabled"].as_bool().unwrap_or(false)) {
            let nome = m["name"].as_str().unwrap_or("").to_string();
            let modos: Vec<String> = m["availableModes"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
            let d = self.rascunho.get(&nome).cloned();
            let principal = pref("area.tela").as_str().filter(|x| !x.is_empty()).map(String::from).unwrap_or_else(|| self.ordem().first().cloned().unwrap_or_default());
            let decimal = |s: String| if crate::dados::portugues() { s.replace('.', ",") } else { s };
            let mut mudar: Option<Rasc> = None;
            let mut modo_novo: Option<String> = None;
            k.cartao("monitor", |k| {
                // resolução
                let mut res: Vec<String> = vec![];
                for x in &modos { let r = x.split('@').next().unwrap_or("").to_string(); if !res.contains(&r) { res.push(r) } }
                let rotulos: Vec<String> = res.iter().enumerate().map(|(i, r)| format!("{}{}", r.replace('x', " × "), if i == 0 { format!("  ·  {}", t("Recomendada")) } else { String::new() })).collect();
                let atual_res = d.as_ref().map(|d| d.modo.split('@').next().unwrap_or("").to_string()).unwrap_or_default();
                let i = res.iter().position(|r| *r == atual_res).unwrap_or(usize::MAX);
                let desc = format!("{}{}", t("Recomendada: "), modos.first().map(|x| x.split('@').next().unwrap_or("")).unwrap_or(""));
                if let Resposta::Escolheu(n) = k.linha(ASPECT_RATIO, &t("Resolução"), &desc, Controle::Selecao(&rotulos, i)) {
                    if let Some(x) = modos.iter().find(|x| x.split('@').next() == Some(res[n].as_str())) { modo_novo = Some(x.replace("Hz", "")) }
                }
                // taxa
                let mut taxas: Vec<String> = vec![];
                for x in modos.iter().filter(|x| x.split('@').next() == Some(atual_res.as_str())) { let hz = x.split('@').nth(1).unwrap_or("").replace("Hz", ""); if !taxas.contains(&hz) { taxas.push(hz) } }
                let rotulos: Vec<String> = taxas.iter().map(|h| { let v: f64 = h.parse().unwrap_or(0.0); decimal(if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v:.2}") }) + &t(" Hz") }).collect();
                let hz: f64 = d.as_ref().and_then(|d| d.modo.split('@').nth(1)?.parse().ok()).unwrap_or(0.0);
                let i = taxas.iter().position(|h| (h.parse::<f64>().unwrap_or(0.0) - hz).abs() < 0.05).unwrap_or(usize::MAX);
                if let Resposta::Escolheu(n) = k.linha(SINE_WAVE, &t("Taxa de atualização"), &t("Mais Hz deixa o movimento mais fluido"), Controle::Selecao(&rotulos, i)) { modo_novo = Some(format!("{atual_res}@{}", taxas[n])) }
                // escala
                let escalas = [1.0, 1.25, 1.333333, 1.5, 1.6, 1.666667, 1.75, 2.0, 2.5, 3.0];
                let rotulos: Vec<String> = escalas.iter().map(|s: &f64| format!("{}%{}", (s * 100.0).round(), if *s == 1.0 { format!("  ·  {}", t("Sem ampliação")) } else { String::new() })).collect();
                let e = d.as_ref().map_or(1.0, |d| d.escala);
                let i = escalas.iter().position(|s| (s - e).abs() < 0.01).unwrap_or(usize::MAX);
                if let Resposta::Escolheu(n) = k.linha(MAGNIFY, &t("Escala"), &t("Aumenta textos, apps e itens nesta tela"), Controle::Selecao(&rotulos, i)) { if let Some(mut x) = d.clone() { x.escala = escalas[n]; mudar = Some(x) } }
                // orientação
                let rotulos = vec![t("Paisagem"), t("Retrato"), t("Paisagem (invertida)"), t("Retrato (invertido)")];
                let g = d.as_ref().map_or(0, |d| d.giro) as usize;
                if let Resposta::Escolheu(n) = k.linha(SCREEN_ROTATION, &t("Orientação"), "", Controle::Selecao(&rotulos, g.min(3))) { if let Some(mut x) = d.clone() { x.giro = n as i64; mudar = Some(x) } }
                // usar esta tela
                let desc = if ativos.len() < 2 { t("É a única tela ativa") } else { t("Desligar muda o modo de projeção") };
                if let Resposta::Ligou(false) = k.linha(MONITOR_OFF, &t("Usar esta tela"), &desc, Controle::InterruptorSe(true, ativos.len() > 1)) {
                    if ativos.len() > 1 {
                        let interna = self.estado.as_ref().and_then(|e| e["interna"].as_str().map(String::from)).unwrap_or_default();
                        self.aplicar_modo(if nome == interna { "segunda" } else { "notebook" });
                    }
                }
                // principal
                if principal == nome {
                    k.linha(STAR, &t("Tela principal"), &t("Recebe os ícones da área de trabalho e o cursor ao entrar"), Controle::Valor(&t("É a principal")));
                } else if k.linha(STAR, &t("Tela principal"), &t("Recebe os ícones da área de trabalho e o cursor ao entrar"), Controle::Botao(&t("Tornar principal"), Tipo::Normal)) == Resposta::Clicou {
                    gravar_pref("area.tela", json!(nome));
                    super::janelas::compositor::definir("cursor:default_monitor", json!(nome));
                    k.confirmar(&format!("{nome}{}", t(" é a tela principal")), STAR);
                }
            });
            if let Some(m) = modo_novo { if let Some(mut x) = d.clone() { x.modo = m; mudar = Some(x) } }
            if let Some(x) = mudar { self.rascunho.insert(nome, x); }
        }

        // ── brilho e cor ──
        k.secao(&t("Brilho e cor"));
        let luz_ligada = self.luz.0 && self.luz.1.is_some_and(|t| t < 6000);
        let temp = pref("luzNoturna.temperatura").as_i64().unwrap_or(4000);
        let agendar = pref("luzNoturna.agendar").as_bool().unwrap_or(false);
        let mut mudou_agenda = false;
        k.cartao("brilho", |k| {
            if self.brilho >= 0 {
                match k.linha(BRIGHTNESS6, &t("Brilho"), &t("Tela do notebook · também pelas teclas de brilho"), Controle::Deslizante { valor: self.brilho.max(5) as f32, de: 5.0, ate: 100.0, passo: 1.0, sufixo: "%" }) {
                    Resposta::Moveu(v) | Resposta::Soltou(v) => { self.brilho = v as i64; soltar(&["brightnessctl", "-q", "-c", "backlight", "set", &format!("{v}%")]) }
                    _ => {}
                }
            }
            let desc = if luz_ligada { format!("{}{} K", t("Ligada · "), self.luz.1.unwrap_or(0)) } else { t("Tons quentes à noite cansam menos a vista") };
            if let Resposta::Ligou(on) = k.linha(WEATHER_NIGHT, &t("Luz noturna"), &desc, Controle::Interruptor(luz_ligada)) {
                let tt = if on { temp } else { 6500 };
                self.feito = rodar(&["bash", "-c", &format!("simbactl luz temperature {tt} >/dev/null; simba-shell nightlight refresh >/dev/null 2>&1")]);
            }
            // intensidade
            k.ancora("luzTemperatura");
            let r = k.reservar(44.0);
            let r = ret(r.x + 64.0, r.y, r.w - 64.0 - 14.0, r.h);
            let (suave, forte) = (t("Suave"), t("Forte"));
            let wf = k.largura(&forte, T_LEGENDA, false) + 4.0;
            let ws = k.largura(&suave, T_LEGENDA, false) + 8.0;
            k.texto(&t("Intensidade"), T_CORPO, false, c.texto2, ret(r.x, r.y, r.w - 220.0 - ws - wf - 16.0, r.h), Al::Esq);
            k.texto(&forte, T_LEGENDA, false, c.texto3, ret(r.dir() - wf, r.y, wf, r.h), Al::Dir);
            let ds = ret(r.dir() - wf - 8.0 - 220.0, r.y + 8.0, 220.0, 28.0);
            k.texto(&suave, T_LEGENDA, false, c.texto3, ret(ds.x - ws, r.y, ws - 4.0, r.h), Al::Dir);
            let res = k.deslizante_em("luzTemperatura", ds, (8000 - temp) as f32, 2500.0, 5500.0, 100.0, " K");
            let mostra = match res { Resposta::Moveu(v) | Resposta::Soltou(v) => v, _ => (8000 - temp) as f32 };
            // o rótulo do deslizante mostra a temperatura (8000 − valor)
            k.t.caixa(ret(ds.dir() - 52.0, ds.y, 52.0, ds.h), 0.0, c.superficie);
            k.texto(&format!("{} K", 8000 - mostra as i64), T_CORPO - 1.0, false, c.texto2, ret(ds.dir() - 52.0, ds.y, 52.0, ds.h), Al::Dir);
            if let Resposta::Soltou(v) = res {
                let tt = 8000 - v as i64;
                gravar_pref("luzNoturna.temperatura", json!(tt));
                if luz_ligada { self.feito = rodar(&["bash", "-c", &format!("simbactl luz temperature {tt} >/dev/null; simba-shell nightlight refresh")]) }
            }
            // programar
            k.ancora("luzAgenda");
            let r = k.reservar(48.0);
            let r = ret(r.x + 64.0, r.y, r.w - 64.0 - 14.0, r.h);
            k.texto(&t("Programar"), T_CORPO, false, c.texto2, ret(r.x, r.y, 160.0, r.h), Al::Esq);
            let i = ret(r.dir() - 44.0, r.y + 13.0, 44.0, 22.0);
            if let Some(on) = k.interruptor(i, agendar) { gravar_pref("luzNoturna.agendar", json!(on)); mudou_agenda = true }
            if agendar {
                let fins: Vec<String> = ["05:00", "06:00", "07:00", "08:00", "09:00"].iter().map(|s| s.to_string()).collect();
                let inicios: Vec<String> = ["18:00", "19:00", "20:00", "21:00", "22:00", "23:00"].iter().map(|s| s.to_string()).collect();
                let mut x = i.x - 12.0 - 96.0;
                let fim = pref("luzNoturna.fim").as_str().unwrap_or("07:00").to_string();
                if let Some(n) = k.selecao_em("luzFim", ret(x, r.y + 8.0, 96.0, 32.0), &fins, fins.iter().position(|s| *s == fim).unwrap_or(usize::MAX)) { gravar_pref("luzNoturna.fim", json!(fins[n])); mudou_agenda = true }
                let (as_, das) = (t("às"), t("das"));
                let w = k.largura(&as_, T_CORPO, false) + 16.0;
                x -= w;
                k.texto(&as_, T_CORPO, false, c.texto3, ret(x, r.y, w, r.h), Al::Meio);
                x -= 96.0;
                let ini = pref("luzNoturna.inicio").as_str().unwrap_or("20:00").to_string();
                if let Some(n) = k.selecao_em("luzInicio", ret(x, r.y + 8.0, 96.0, 32.0), &inicios, inicios.iter().position(|s| *s == ini).unwrap_or(usize::MAX)) { gravar_pref("luzNoturna.inicio", json!(inicios[n])); mudou_agenda = true }
                let w = k.largura(&das, T_CORPO, false) + 16.0;
                x -= w;
                k.texto(&das, T_CORPO, false, c.texto3, ret(x, r.y, w, r.h), Al::Meio);
            }
            k.espaco(6.0);
        });
        if mudou_agenda { self.agendar_luz() }
    }
}
