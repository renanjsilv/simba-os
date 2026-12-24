//! Notificações (org.freedesktop.Notifications): recebe, guarda no histórico e desenha os cartões.
//! Os arquivos do histórico têm o mesmo formato do shell anterior.

use crate::{apps::Apps, dados::{self, estado}, tela::*, ui::*};
use serde_json::{json, Value as Json};
use std::{collections::HashMap, path::PathBuf, sync::{atomic::{AtomicU32, Ordering}, Mutex}};
use tiny_skia::Pixmap;
use zbus::{blocking::{connection::Builder, Connection}, message::Header, zvariant::{OwnedValue, Value}};

const NOME: &str = "org.freedesktop.Notifications";
const CAMINHO: &str = "/org/freedesktop/Notifications";

pub struct Aviso {
    pub id: u32, pub quando: i64, pub app: String, pub icone: String, pub titulo: String, pub corpo: String, pub imagem: String,
    pub crua: Option<Pixmap>, pub glifo: String, pub exec: String, pub urgencia: u8, pub passageiro: bool, pub padrao: bool,
    /// milissegundos que ainda fica na tela; para de contar com o mouse em cima
    pub resta: i64, pub nasceu: std::time::Instant,
}
pub enum Pedido { Novo(Box<Aviso>), Fechar(u32) }

struct Servidor { avisar: Mutex<Box<dyn Fn(Pedido) + Send>>, ids: AtomicU32 }
#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Servidor {
    #[allow(clippy::too_many_arguments)]
    fn notify(&self, app_name: String, replaces_id: u32, app_icon: String, summary: String, body: String, actions: Vec<String>, hints: HashMap<String, OwnedValue>, _expire_timeout: i32, #[zbus(header)] _h: Header<'_>) -> u32 {
        let id = if replaces_id > 0 { replaces_id } else { self.ids.fetch_add(1, Ordering::Relaxed) };
        let s = |k: &str| match hints.get(k).map(|v| &**v) { Some(Value::Str(s)) => s.to_string(), _ => String::new() };
        // O motor do Simba Web se apresenta como Chromium
        let web = s("desktop-entry") == "chromium-browser" && !std::path::Path::new("/usr/bin/chromium").exists();
        let corpo = corpo(&body, &app_name, &app_icon);
        let app_name = if web { "Simba Web".into() } else { app_name };
        let a = Aviso {
            id, quando: agora_ms(), titulo: limpar(&summary), corpo, icone: app_icon, app: app_name,
            imagem: Some(s("image-path")).filter(|x| !x.is_empty()).unwrap_or(s("image_path")),
            crua: ["image-data", "image_data", "icon_data"].iter().find_map(|k| hints.get(*k)).and_then(|v| crua(v)),
            glifo: s("simba-glyph"), exec: s("simba-exec-argv"), urgencia: match hints.get("urgency").map(|v| &**v) { Some(Value::U8(u)) => *u, _ => 1 },
            passageiro: matches!(hints.get("transient").map(|v| &**v), Some(Value::Bool(true) | Value::I32(1))), padrao: actions.chunks(2).any(|c| c[0] == "default"),
            resta: 5000, nasceu: std::time::Instant::now(),
        };
        (self.avisar.lock().unwrap())(Pedido::Novo(Box::new(a)));
        id
    }
    fn close_notification(&self, id: u32) { (self.avisar.lock().unwrap())(Pedido::Fechar(id)) }
    fn get_capabilities(&self) -> Vec<&'static str> { vec!["body", "body-markup", "actions", "icon-static", "persistence"] }
    fn get_server_information(&self) -> (&'static str, &'static str, &'static str, &'static str) { ("simba-barra", "Simba OS", env!("CARGO_PKG_VERSION"), "1.2") }
}
/// Atende o serviço de notificações; se outro programa já atende, fica na fila até ele sair.
pub fn iniciar(avisar: impl Fn(Pedido) + Send + 'static) -> Option<Connection> {
    let c = Builder::session().ok()?.serve_at(CAMINHO, Servidor { avisar: Mutex::new(Box::new(avisar)), ids: AtomicU32::new(1) }).ok()?.build().ok()?;
    c.request_name_with_flags(NOME, Default::default()).ok()?;
    Some(c)
}
/// 1 = acabou o tempo, 2 = dispensado, 3 = o programa pediu.
pub fn fechado(c: &Connection, id: u32, por: u32) { let _ = c.emit_signal(None::<()>, CAMINHO, NOME, "NotificationClosed", &(id, por)); }
pub fn acionado(c: &Connection, id: u32) { let _ = c.emit_signal(None::<()>, CAMINHO, NOME, "ActionInvoked", &(id, "default")); }

fn agora_ms() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as i64 }
fn crua(v: &Value) -> Option<Pixmap> {
    let Value::Structure(s) = v else { return None };
    let [Value::I32(w), Value::I32(h), Value::I32(passo), Value::Bool(_), Value::I32(8), Value::I32(canais), Value::Array(b)] = s.fields() else { return None };
    let (w, h, passo, n) = (*w as usize, *h as usize, *passo as usize, *canais as usize);
    if w == 0 || h == 0 || w > 2048 || h > 2048 || !(3..=4).contains(&n) || passo < w * n { return None }
    let b: Vec<u8> = b.try_clone().ok()?.try_into().ok()?;
    if b.len() < passo * (h - 1) + w * n { return None }
    let mut p = Pixmap::new(w as u32, h as u32)?;
    for (i, d) in p.data_mut().chunks_exact_mut(4).enumerate() {
        let o = &b[(i / w) * passo + (i % w) * n..][..n];
        let a = if n == 4 { o[3] } else { 255 } as u16;
        for c in 0..3 { d[c] = (o[c] as u16 * a / 255) as u8 }
        d[3] = a as u8;
    }
    Some(p)
}
/// Tira as marcas (<b>, <a>, <img>…) e desfaz as entidades: aqui o texto é sempre texto.
pub fn limpar(s: &str) -> String {
    let (mut r, mut i) = (String::new(), 0);
    while i < s.len() {
        let resto = &s[i..];
        let c = resto.chars().next().unwrap();
        if c == '<' && resto[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') {
            let Some(f) = resto.find('>') else { break };
            if resto[1..f].to_lowercase().starts_with("br") { r.push(' ') }
            i += f + 1;
            continue;
        }
        if c == '&' {
            if let Some((e, x)) = [("&amp;", "&"), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&apos;", "'"), ("&#39;", "'"), ("&nbsp;", " ")].iter().find(|(e, _)| resto.starts_with(e)) { r.push_str(x); i += e.len(); continue }
        }
        r.push(c);
        i += c.len_utf8();
    }
    r.trim().to_string()
}
/// Navegadores põem o endereço do site na frente do texto.
fn corpo(s: &str, app: &str, icone: &str) -> String {
    let t = limpar(s);
    let de = format!("{app} {icone}").to_lowercase();
    if !["chrom", "brave", "vivaldi", "microsoft-edge", "opera"].iter().any(|n| de.contains(n)) { return t }
    let (p, resto) = t.split_once(char::is_whitespace).unwrap_or((&t, ""));
    let d = p.trim_start_matches("https://").trim_start_matches("http://").split('/').next().unwrap_or("");
    let site = d.contains('.') && d.chars().all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c)) && d.rsplit('.').next().is_some_and(|f| f.len() >= 2 && f.chars().all(|c| c.is_ascii_alphabetic()));
    if site { resto.trim().to_string() } else { t }
}

impl Aviso {
    /// Só passam pelo "Não perturbe" as confirmações do próprio sistema e os alertas críticos de script.
    pub fn fura_silencio(&self) -> bool { self.app == "simba-action" || (self.app == "notify-send" && self.urgencia == 2) }
    pub fn descartavel(&self) -> bool { self.passageiro || self.app == "notify-send" || self.app == "simba-action" }
    fn nome(&self) -> String { format!("{}-{}", self.quando, self.id) }
}

// ── histórico ───────────────────────────────────────────────────────────────
fn pasta() -> PathBuf { estado().join("simba/notifications") }
fn arquivo_local(s: &str) -> Option<String> {
    let p = s.strip_prefix("file://").unwrap_or(s);
    // só o que costuma vir codificado em endereço de arquivo
    p.starts_with('/').then(|| if s.starts_with("file://") { p.replace("%20", " ") } else { p.into() })
}
/// Grava no histórico (os 10 últimos) e guarda cópia das imagens, que o programa apaga ao fechar.
pub fn gravar(a: &mut Aviso) {
    let (h, im) = (pasta().join("history"), pasta().join("images"));
    let _ = std::fs::create_dir_all(&h);
    let _ = std::fs::create_dir_all(&im);
    if let Some(p) = &a.crua { let f = im.join(format!("{}-image", a.nome())); if p.encode_png().is_ok_and(|b| std::fs::write(&f, b).is_ok()) { a.imagem = f.to_string_lossy().into_owned(); a.crua = None } }
    let nome = a.nome();
    for (campo, papel) in [(&mut a.imagem, "image"), (&mut a.icone, "appIcon")] {
        let Some(de) = arquivo_local(campo) else { continue };
        let para = im.join(format!("{nome}-{papel}"));
        if de != para.to_string_lossy() && std::fs::copy(&de, &para).is_err() { continue }
        *campo = para.to_string_lossy().into_owned();
    }
    let url = |s: &str| if s.starts_with('/') { format!("file://{s}") } else { s.to_string() };
    let v = json!({ "id": a.id, "originalId": a.id, "app": a.app, "appIcon": url(&a.icone), "summary": a.titulo, "body": a.corpo, "image": url(&a.imagem), "glyph": a.glifo, "execArgv": a.exec, "urgency": a.urgencia, "expireTimeout": 0, "timestamp": a.quando });
    let _ = std::fs::write(h.join(nome + ".json"), format!("{v}\n"));
    let l = nomes();
    for n in l.iter().skip(10) { tirar(n) }
}
/// Do mais novo para o mais antigo.
fn nomes() -> Vec<String> {
    let mut l: Vec<String> = std::fs::read_dir(pasta().join("history")).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".json")).collect();
    l.sort_by_key(|n| std::cmp::Reverse(n.split('-').next().and_then(|x| x.parse::<i64>().ok()).unwrap_or(0)));
    l
}
pub fn tirar(n: &str) {
    if n.contains('/') { return }
    let _ = std::fs::remove_file(pasta().join("history").join(n));
    let raiz = n.trim_end_matches(".json");
    for p in ["image", "appIcon"] { let _ = std::fs::remove_file(pasta().join("images").join(format!("{raiz}-{p}"))); }
}
pub fn limpar_tudo() { for n in nomes() { tirar(&n) } }
/// Lista para o painel; urgentes primeiro.
pub fn historico() -> Vec<Json> {
    let mut l: Vec<Json> = nomes().into_iter().take(10).filter_map(|n| { let mut v = dados::json(pasta().join("history").join(&n)); if !v.is_object() { return None } v["arquivo"] = n.into(); Some(v) }).collect();
    l.sort_by_key(|v| v["urgency"] != 2);
    l
}
fn preferencia() -> PathBuf { estado().join("simba/notifications.json") }
pub fn silencio() -> bool { dados::json(preferencia())["dnd"] == true }
pub fn silenciar(s: bool) { let _ = std::fs::write(preferencia(), format!("{}\n", serde_json::to_string_pretty(&json!({ "version": 3, "dnd": s })).unwrap())); }

/// Comando do clique: lista de argumentos em JSON, nunca texto de shell.
pub fn comando(s: &str) -> Option<Vec<String>> {
    let v: Vec<String> = serde_json::from_str(s).ok()?;
    v.first().is_some_and(|p| !p.is_empty() && !p.starts_with('-')).then_some(v)
}
/// Para onde levar um aviso do próprio sistema que veio sem ação.
pub fn destino(app: &str, titulo: &str) -> Vec<String> {
    let (a, t) = (app.to_lowercase(), titulo.to_lowercase());
    let p = if a == "conta" || a == "simba conta" || t.contains("backup") { "contas" } else if a.starts_with("configura") { "notificacoes" } else if t.contains("atualiza") { "sistema" }
        else if a.contains("bluetooth") { "bluetooth" } else if a.contains("wi-fi") || a.contains("rede") || a == "networkmanager" { "rede" } else { return vec!["/usr/share/simba/bin/simba-compositor-focus-app".into(), app.into()] };
    vec!["configuracoes".into(), p.into()]
}

// ── cartões ─────────────────────────────────────────────────────────────────
#[derive(Clone, Copy)]
pub struct Medida { px: f32, titulo: f32, corpo: f32, icone: f32, pub largura: f32, linhas: usize, pixel: bool }
pub fn medida() -> Medida {
    let v = dados::json(dados::config().join("simba/notificacoes.json"));
    let pixel = matches!(v["estilo"].as_str().unwrap_or("rpg"), "rpg" | "balao" | "janela" | "conquista" | "portatil" | "vidro-pixel");
    match (pixel, v["tamanho"].as_str().unwrap_or("pequeno")) {
        (true, "grande") => Medida { px: 2.0, titulo: 20.0, corpo: 15.0, icone: 48.0, largura: 384.0, linhas: 3, pixel },
        (true, "medio") => Medida { px: 2.0, titulo: 10.0, corpo: 12.0, icone: 32.0, largura: 336.0, linhas: 3, pixel },
        (true, _) => Medida { px: 1.0, titulo: 10.0, corpo: 11.0, icone: 24.0, largura: 304.0, linhas: 2, pixel },
        (_, "grande") => Medida { px: 2.0, titulo: 14.0, corpo: 13.0, icone: 40.0, largura: 380.0, linhas: 4, pixel },
        (_, "medio") => Medida { px: 2.0, titulo: 13.0, corpo: 12.0, icone: 32.0, largura: 340.0, linhas: 3, pixel },
        _ => Medida { px: 2.0, titulo: 12.0, corpo: 11.0, icone: 24.0, largura: 300.0, linhas: 2, pixel },
    }
}
pub struct Fontes { pub pixel: Letras, pub texto: Letras }
impl Medida {
    fn margens(&self) -> [f32; 4] { if self.pixel { [7.0, 6.0, 13.0, 6.0].map(|v| v * self.px) } else { [14.0, 11.0, 30.0, 11.0] } }
    fn textos(&self, a: &Aviso, f: &Fontes) -> (Vec<String>, Vec<String>, bool) {
        let ic = !(a.icone.is_empty() && a.imagem.is_empty() && a.glifo.is_empty() && a.crua.is_none());
        let m = self.margens();
        let w = self.largura - m[0] - m[2] - if ic { self.icone + 10.0 } else { 0.0 };
        (if self.pixel { &f.pixel } else { &f.texto }.quebrar(&a.titulo, self.titulo, w, 2), f.texto.quebrar(&a.corpo, self.corpo, w, self.linhas), ic)
    }
    pub fn altura(&self, a: &Aviso, f: &Fontes) -> f32 {
        let (t, c, ic) = self.textos(a, f);
        let m = self.margens();
        let h = t.len() as f32 * (self.titulo * 1.4).round() + c.len() as f32 * (self.corpo * 1.35).round() + if c.is_empty() { 0.0 } else { 2.0 };
        (h.max(if ic { self.icone } else { 0.0 }) + m[1] + m[3]).ceil()
    }
}
/// Retângulo com cantos em degrau, linha a linha, como nos jogos antigos.
fn degrau(t: &mut Tela, r: Ret, px: f32, q: i32, c: Cor) {
    for j in 0..q {
        let i = (q - j) as f32 * px;
        t.caixa(ret(r.x + i, r.y + j as f32 * px, r.w - 2.0 * i, px), 0.0, c);
        t.caixa(ret(r.x + i, r.baixo() - (j + 1) as f32 * px, r.w - 2.0 * i, px), 0.0, c);
    }
    let q = q as f32 * px;
    t.caixa(ret(r.x, r.y + q, r.w, r.h - 2.0 * q), 0.0, c);
}
pub fn arte(ui: &mut Ui, apps: &mut Apps, imagem: &str, icone: &str, glifo: &str, r: Ret) -> bool {
    let arq = arquivo_local(imagem).or_else(|| arquivo_local(icone)).or_else(|| (!icone.is_empty() && apps.tem_icone(icone)).then(|| apps.icone(icone)).flatten());
    if let Some(a) = arq { if std::path::Path::new(&a).exists() { ui.t.imagem(&a, r, 1.0); return true } }
    let Some(g) = glifo.chars().next() else { return false };
    ui.t.simbolo(g, r.w * 0.75, ui.c.texto, r);
    true
}
pub fn desenhar(ui: &mut Ui, l: &[Aviso], apps: &mut Apps, f: &'static Fontes, m: Medida, animado: bool) -> bool {
    let mut mexe = false;
    let c = ui.c;
    // o mais novo embaixo, perto do relógio
    let mut y = l.iter().map(|a| m.altura(a, f) + 8.0).sum::<f32>();
    for (i, a) in l.iter().enumerate() {
        let h = m.altura(a, f);
        y -= h + 8.0;
        let p = (a.nasceu.elapsed().as_secs_f32() / 0.32).min(1.0);
        let dx = if animado { mexe |= p < 1.0; 36.0 * 2f32.powf(-10.0 * p) * (p < 1.0) as i32 as f32 } else { 0.0 };
        let r = ret((dx + 4.0).round(), y + 4.0, m.largura, h);
        let em = ui.zona(r, Acao::Aviso(a.id));
        let forte = c.texto.alfa(1.0);
        if m.pixel {
            degrau(ui.t, r, m.px, 2, forte);
            degrau(ui.t, r.dentro(m.px), m.px, 1, c.fundo.alfa(1.0));
            let d = r.dentro(2.0 * m.px);
            degrau(ui.t, d, m.px, 1, c.fundo.mistura(c.texto, 0.45));
            degrau(ui.t, d.dentro(m.px), m.px, 0, c.fundo.alfa(1.0));
            for (j, (x, w)) in [(0.0, 5.0), (1.0, 3.0), (2.0, 1.0)].into_iter().enumerate() { ui.t.caixa(ret(r.dir() + (x - 10.0) * m.px, r.baixo() + (j as f32 - 7.0) * m.px, w * m.px, m.px), 0.0, forte) }
        } else {
            ui.t.caixa(r, 12.0, c.cartao());
            ui.t.borda(r, 12.0, c.texto.alfa(0.14));
        }
        let mg = m.margens();
        let (tit, cor, ic) = m.textos(a, f);
        let mut x = r.x + mg[0];
        if ic {
            let k = ret(x, r.y + mg[1] + if m.pixel { m.px } else { ((h - mg[1] - mg[3] - m.icone) / 2.0).max(0.0) }, m.icone, m.icone);
            if let Some(p) = &a.crua { ui.t.pixels(p, k) } else { arte(ui, apps, &a.imagem, &a.icone, &a.glifo, k); }
            x += m.icone + 10.0;
        }
        let w = r.dir() - mg[2] - x;
        let (at, ac) = ((m.titulo * 1.4).round(), (m.corpo * 1.35).round());
        let usado = tit.len() as f32 * at + cor.len() as f32 * ac + if cor.is_empty() { 0.0 } else { 2.0 };
        let mut ty = r.y + mg[1] + ((h - mg[1] - mg[3] - usado) / 2.0).max(0.0).floor();
        let antes = ui.t.letras;
        ui.t.letras = if m.pixel { &f.pixel } else { &f.texto };
        for l in &tit { ui.t.texto(l, m.titulo, true, c.texto, ret(x, ty, w, at), Al::Esq); ty += at }
        ui.t.letras = &f.texto;
        ty += 2.0;
        for l in &cor { ui.t.texto(l, m.corpo, false, c.texto.alfa(0.78), ret(x, ty, w, ac), Al::Esq); ty += ac }
        ui.t.letras = antes;
        if em { let k = ret(r.dir() - 22.0, r.y + 3.0, 18.0, 18.0); ui.zona(k, Acao::FecharAviso(a.id)); ui.t.caixa(k, 4.0, c.fundo.mistura(c.texto, 0.18)); ui.t.simbolo('\u{F0156}', 11.0, c.texto, k) }
        let _ = i;
    }
    mexe
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn texto_sem_marcas() {
        assert_eq!(limpar("a &lt;b&gt; <b>forte</b><img src=\"http://x/y.png\"> 1 < 2"), "a <b> forte 1 < 2");
        assert_eq!(limpar("<im<img src=x>g src=y>fim"), "g src=y>fim");
        assert_eq!(corpo("web.whatsapp.com Oi, tudo bem?", "Brave", ""), "Oi, tudo bem?");
        assert_eq!(corpo("Olá. Tudo bem", "Brave", ""), "Olá. Tudo bem");
        assert_eq!(corpo("exemplo.com oi", "Outro", ""), "exemplo.com oi");
    }
    #[test]
    fn comando_do_clique_so_lista() {
        assert_eq!(comando(r#"["abrir","a b"]"#).unwrap().len(), 2);
        for r in ["", "rm -rf /", "[]", r#"["-x"]"#, r#"[1]"#] { assert!(comando(r).is_none(), "{r}") }
    }
}
