//! Tema, preferências, idioma, data e vigia de arquivos.

use crate::tela::Cor;
use serde_json::Value;
use std::{collections::HashMap, ffi::CString, os::unix::ffi::OsStrExt, path::{Path, PathBuf}, process::{Command, Stdio}, sync::OnceLock};

pub fn casa() -> PathBuf { PathBuf::from(std::env::var_os("HOME").unwrap_or_default()) }
pub fn estado() -> PathBuf { std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).unwrap_or(casa().join(".local/state")) }
pub fn config() -> PathBuf { std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or(casa().join(".config")) }
pub fn json(p: impl AsRef<Path>) -> Value { std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null) }

// ── idioma ──────────────────────────────────────────────────────────────────
pub fn idioma() -> &'static str {
    static I: OnceLock<String> = OnceLock::new();
    I.get_or_init(|| {
        let l = ["SIMBA_IDIOMA", "LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty())).unwrap_or("pt_BR".into());
        let l = l.split(['.', '@']).next().unwrap_or("").to_string();
        if l == "C" || l == "POSIX" { "en".into() } else { l }
    })
}
pub fn portugues() -> bool { idioma().starts_with("pt") }
/// Texto em português → idioma da sessão (catálogos do Simba).
pub fn t(s: &str) -> String {
    static M: OnceLock<HashMap<String, String>> = OnceLock::new();
    let m = M.get_or_init(|| {
        let mut m = HashMap::new();
        if !portugues() {
            for n in [idioma().split('_').next().unwrap_or(""), idioma()] {
                if let Value::Object(o) = json(format!("/usr/share/simba-apps/idiomas/{n}.json")) { m.extend(o.into_iter().filter_map(|(k, v)| Some((k, v.as_str()?.to_string())))) }
            }
        }
        m
    });
    m.get(s).cloned().unwrap_or_else(|| s.into())
}

// ── tema e barra ────────────────────────────────────────────────────────────
/// "[seção]" + "chave = valor" → "seção.chave"; basta para os arquivos do tema.
fn toml(p: impl AsRef<Path>) -> HashMap<String, String> {
    let (mut m, mut s) = (HashMap::new(), String::new());
    for l in std::fs::read_to_string(p).unwrap_or_default().lines() {
        let l = l.trim();
        if l.starts_with('#') { continue }
        if let Some(n) = l.strip_prefix('[') { s = format!("{}.", n.trim_end_matches(']')); continue }
        if let Some((k, v)) = l.split_once('=') {
            let v = v.trim();
            let v = if let Some(r) = v.strip_prefix('"') { r.split('"').next().unwrap_or("") } else { v.split('#').next().unwrap_or("").trim() };
            m.insert(format!("{s}{}", k.trim()), v.to_string());
        }
    }
    m
}

#[derive(Clone, PartialEq)]
pub struct Tema { pub barra: Cor, pub barra_texto: Cor, pub fundo: Cor, pub texto: Cor, pub acento: Cor, pub aviso: Cor }
impl Tema {
    pub fn escuro(&self) -> bool { self.fundo.luz() < 0.5 }
    pub fn cartao(&self) -> Cor { self.fundo.mistura(self.texto, if self.escuro() { 0.08 } else { 0.02 }) }
    /// Destaque para algo aceso na barra, com `fg` no lugar do cinza.
    pub fn realce_em(&self, fg: Cor) -> Cor { if self.acento.saturacao() > 0.18 { self.acento } else { fg } }
    /// Destaque cinza some no meio do cinza: nesse caso vale a cor do texto.
    pub fn realce(&self) -> Cor { if self.acento.saturacao() > 0.18 { self.acento } else { self.texto } }
    pub fn sobre_realce(&self) -> Cor { if self.realce().luz() > 0.55 { Cor(0, 0, 0, 255) } else { Cor(255, 255, 255, 255) } }
    pub fn linha(&self) -> Cor { self.texto.alfa(0.12) }
    pub fn texto2(&self) -> Cor { self.texto.alfa(0.72) }
    pub fn texto3(&self) -> Cor { self.texto.alfa(0.5) }
}

/// Em que borda da tela a barra está.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lado { Cima, Baixo, Esq, Dir }
impl Lado { pub fn vertical(self) -> bool { matches!(self, Lado::Esq | Lado::Dir) } }

pub struct Config {
    pub tema: Tema,
    pub altura: f32,
    pub lado: Lado,
    /// fundo quase transparente: a cor do texto segue o papel de parede
    pub vidro: bool,
    pub oculta: bool,
    pub esquerda: Vec<Value>,
    pub centro: Vec<Value>, pub ancora: String,
    pub direita: Vec<Value>,
    pub iniciar: Value,
}
impl Config {
    pub fn ler() -> Config {
        let atual = estado().join("simba/current/theme");
        let c = toml(atual.join("colors.toml"));
        let mut b = toml(atual.join("shell.toml"));
        b.extend(toml(config().join("simba/shell.toml")));
        let cor = |m: &HashMap<String, String>, k: &str, p: Cor| m.get(k).and_then(|v| Cor::hex(v)).unwrap_or(p);
        let num = |k: &str, p: f32| b.get(k).and_then(|v| v.parse().ok()).unwrap_or(p);
        let fundo = cor(&c, "background", Cor(16, 16, 16, 255));
        let texto = cor(&c, "foreground", Cor(255, 255, 255, 255));
        let e = json(config().join("simba/shell.json"));
        let e = if e.is_null() { json("/usr/share/simba/config/simba/shell.json") } else { e };
        let transparente = e["bar"]["transparent"].as_bool().unwrap_or(false);
        let alfa = if transparente { 0.0 } else { num("bar.background-alpha", 1.0) * (1.0 - e["bar"]["transparency"].as_f64().unwrap_or(0.0) as f32 / 100.0) };
        let escala = if b.get("bar.scale-with-font").is_none_or(|v| v == "true") { num("font.base-size", 12.0) / 12.0 } else { 1.0 };
        let lado = match e["bar"]["position"].as_str() { Some("top") => Lado::Cima, Some("left") => Lado::Esq, Some("right") => Lado::Dir, _ => Lado::Baixo };
        let l = |k: &str| e["bar"]["layout"][k].as_array().cloned().unwrap_or_default().into_iter().map(|v| if v.is_string() { serde_json::json!({ "id": v }) } else { v }).collect();
        Config {
            tema: Tema { barra: cor(&b, "bar.background", fundo).alfa(alfa), barra_texto: cor(&b, "bar.text", texto), fundo, texto, acento: cor(&c, "accent", texto), aviso: cor(&c, "red", Cor(200, 60, 60, 255)) },
            altura: (if lado.vertical() { num("bar.size-vertical", 28.0) } else { num("bar.size-horizontal", 26.0) } * escala).round().clamp(20.0, 80.0),
            lado, vidro: alfa <= 0.5,
            oculta: estado().join("simba/toggles/bar-off").exists(),
            esquerda: l("left"), centro: l("center"), ancora: e["bar"]["centerAnchor"].as_str().unwrap_or("simba.clock").into(), direita: l("right"),
            iniciar: json(config().join("configuracoes/preferencias.json"))["iniciar"].clone(),
        }
    }
}

/// Um arquivo do tema atual, com o que a pessoa mudou em ~/.config/simba por cima.
pub fn toml_tema(f: &str) -> HashMap<String, String> { let mut m = toml(estado().join("simba/current/theme").join(f)); m.extend(toml(config().join("simba").join(f))); m }

// ── data ────────────────────────────────────────────────────────────────────
pub fn agora() -> libc::tm {
    // Seguro: localtime_r só escreve no tm que recebe
    unsafe { let s = libc::time(std::ptr::null_mut()); let mut r = std::mem::zeroed(); libc::localtime_r(&s, &mut r); r }
}
const DIAS: [&str; 7] = ["domingo", "segunda-feira", "terça-feira", "quarta-feira", "quinta-feira", "sexta-feira", "sábado"];
const MESES: [&str; 12] = ["janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"];
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
pub fn dia_nome(i: usize) -> &'static str { if portugues() { DIAS[i] } else { DAYS[i] } }
pub fn mes_nome(i: usize) -> &'static str { if portugues() { MESES[i] } else { MONTHS[i] } }
/// Formato de data do Qt ("dddd, d 'de' MMMM"), usado nas preferências da barra.
pub fn formatar(f: &str, d: &libc::tm) -> String {
    let c: Vec<char> = f.chars().collect();
    let (mut r, mut i, h12) = (String::new(), 0, f.contains("AP") || f.contains("ap"));
    let curto = |s: &str| s.chars().take(3).collect::<String>();
    while i < c.len() {
        if c[i] == '\'' {
            i += 1;
            while i < c.len() && c[i] != '\'' { r.push(c[i]); i += 1 }
            i += 1;
            continue;
        }
        let n = c[i..].iter().take_while(|x| **x == c[i]).count();
        let h = if h12 { (d.tm_hour + 11) % 12 + 1 } else { d.tm_hour };
        let v = |v: i32| if n >= 2 { format!("{v:02}") } else { v.to_string() };
        match c[i] {
            'H' => r += &v(d.tm_hour), 'h' => r += &v(h), 'm' => r += &v(d.tm_min), 's' => r += &v(d.tm_sec),
            'd' if n >= 4 => r += dia_nome(d.tm_wday as usize), 'd' if n == 3 => r += &curto(dia_nome(d.tm_wday as usize)), 'd' => r += &v(d.tm_mday),
            'M' if n >= 4 => r += mes_nome(d.tm_mon as usize), 'M' if n == 3 => r += &curto(mes_nome(d.tm_mon as usize)), 'M' => r += &v(d.tm_mon + 1),
            'y' if n >= 4 => r += &(d.tm_year + 1900).to_string(), 'y' => r += &format!("{:02}", d.tm_year % 100),
            'A' | 'a' if c.get(i + 1).is_some_and(|x| *x == 'P' || *x == 'p') => { r += if d.tm_hour < 12 { "AM" } else { "PM" }; i += 2; continue }
            o => r.extend(std::iter::repeat_n(o, n)),
        }
        i += n;
    }
    r
}

// ── processos ───────────────────────────────────────────────────────────────
/// Abre e esquece: o neto fica com o init, sem zumbi e sem morrer com a barra.
pub fn soltar<S: AsRef<str>>(cmd: &[S]) {
    use std::os::unix::process::CommandExt;
    let Some((p, a)) = cmd.split_first() else { return };
    let mut c = Command::new(p.as_ref());
    c.args(a.iter().map(|s| s.as_ref())).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // Seguro: entre fork e exec só chamadas simples do sistema
    unsafe { c.pre_exec(|| { match libc::fork() { -1 => return Err(std::io::Error::last_os_error()), 0 => {} _ => libc::_exit(0) } libc::setsid(); Ok(()) }); }
    if let Ok(mut f) = c.spawn() { let _ = f.wait(); }
}
pub fn saida(cmd: &[&str]) -> String {
    Command::new(cmd[0]).args(&cmd[1..]).stdin(Stdio::null()).stderr(Stdio::null()).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

/// Avisa quando algo muda numa das pastas (inotify); o índice diz qual.
pub fn vigiar(pastas: Vec<PathBuf>, avisar: impl Fn(usize, String) + Send + 'static) {
    std::thread::spawn(move || {
        // Seguro: descritor próprio desta linha de execução, buffer maior que qualquer evento
        unsafe {
            let fd = libc::inotify_init1(libc::IN_CLOEXEC);
            let ids: Vec<i32> = pastas.iter().map(|p| CString::new(p.as_os_str().as_bytes()).map_or(-1, |c|
                libc::inotify_add_watch(fd, c.as_ptr(), libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_CREATE | libc::IN_DELETE))).collect();
            let mut b = [0u8; 8192];
            loop {
                let n = libc::read(fd, b.as_mut_ptr().cast(), b.len());
                if n <= 0 { return }
                let mut o = 0;
                while o + 16 <= n as usize {
                    let campo = |k: usize| u32::from_ne_bytes(b[o + k..o + k + 4].try_into().unwrap());
                    let (wd, len) = (campo(0) as i32, campo(12) as usize);
                    let nome = String::from_utf8_lossy(&b[o + 16..o + 16 + len]).trim_end_matches('\0').to_string();
                    if let Some(i) = ids.iter().position(|x| *x == wd) { avisar(i, nome) }
                    o += 16 + len;
                }
            }
        }
    });
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn data_no_formato_do_qt() {
        let mut d: libc::tm = unsafe { std::mem::zeroed() };
        (d.tm_year, d.tm_mon, d.tm_mday, d.tm_hour, d.tm_min, d.tm_wday) = (126, 11, 5, 15, 7, 6);
        assert_eq!(formatar("HH:mm", &d), "15:07");
        assert_eq!(formatar("h:mm AP", &d), "3:07 PM");
        if portugues() { assert_eq!(formatar("dddd, d 'de' MMMM 'de' yyyy", &d), "sábado, 5 de dezembro de 2026"); }
        assert_eq!(formatar("dd/MM/yy", &d), "05/12/26");
    }
}
