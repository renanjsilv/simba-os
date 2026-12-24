//! O que a central consulta enquanto está aberta: música, chamada, redes e Bluetooth.

use crate::dados::saida;
use serde_json::{json, Value as Json};
use std::{collections::HashMap, io::Write, process::{Command, Stdio}};
use zbus::{blocking::{fdo::DBusProxy, Connection, Proxy}, zvariant::{OwnedValue, Value}};

const MPRIS: &str = "/org/mpris/MediaPlayer2";
/// O que está tocando; senão, o último com música carregada.
pub fn midia(c: &Connection) -> Json {
    let nomes = DBusProxy::new(c).and_then(|p| Ok(p.list_names()?)).unwrap_or_default();
    let mut achado = Json::Null;
    for n in nomes.iter().filter(|n| n.starts_with("org.mpris.MediaPlayer2.")) {
        let Ok(p) = Proxy::new(c, n.as_str(), MPRIS, "org.freedesktop.DBus.Properties") else { continue };
        let Ok(m) = p.call::<_, _, HashMap<String, OwnedValue>>("GetAll", &("org.mpris.MediaPlayer2.Player",)) else { continue };
        let Some(Value::Dict(d)) = m.get("Metadata").map(|v| &**v) else { continue };
        let campo = |k: &str| -> String {
            let v = d.iter().find(|(c, _)| matches!(c, Value::Str(s) if s.as_str() == k)).map(|(_, v)| if let Value::Value(b) = v { &**b } else { v });
            match v { Some(Value::Str(s)) => s.to_string(), Some(Value::Array(a)) => a.iter().filter_map(|x| if let Value::Str(s) = x { Some(s.to_string()) } else { None }).collect::<Vec<_>>().join(", "), _ => String::new() }
        };
        if campo("xesam:title").is_empty() { continue }
        let toca = matches!(m.get("PlaybackStatus").map(|v| &**v), Some(Value::Str(s)) if s.as_str() == "Playing");
        let app = p.call::<_, _, OwnedValue>("Get", &("org.mpris.MediaPlayer2", "Identity")).ok().and_then(|v| String::try_from(v).ok()).unwrap_or_default();
        achado = json!({ "nome": n.as_str(), "titulo": campo("xesam:title"), "artista": campo("xesam:artist"), "app": app, "toca": toca, "capa": capa(&campo("mpris:artUrl")) });
        if toca { break }
    }
    achado
}
/// Capa: arquivo local direto; da internet, baixa uma vez para o cache.
fn capa(u: &str) -> String {
    if let Some(p) = u.strip_prefix("file://") { return p.replace("%20", " ") }
    if !u.starts_with("https://") { return String::new() }
    let soma = u.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    let d = crate::cache().join("capas");
    let f = d.join(format!("{soma:x}"));
    if !f.exists() {
        let _ = std::fs::create_dir_all(&d);
        for v in std::fs::read_dir(&d).into_iter().flatten().flatten().skip(20) { let _ = std::fs::remove_file(v.path()); }
        saida(&["curl", "-sfL", "--proto", "=https", "--max-time", "5", "--max-filesize", "3000000", "-o", &f.to_string_lossy(), "--", u]);
    }
    if f.exists() { f.to_string_lossy().into_owned() } else { String::new() }
}
pub fn mandar(c: &Connection, nome: &str, acao: &str) { let _ = Proxy::new(c, nome, MPRIS, "org.mpris.MediaPlayer2.Player").and_then(|p| p.call_method(acao, &())); }

/// "a\:b:c" → ["a:b", "c"]
fn campos(l: &str) -> Vec<String> {
    let (mut v, mut c) = (vec![String::new()], l.chars());
    while let Some(x) = c.next() { match x { '\\' => v.last_mut().unwrap().extend(c.next()), ':' => v.push(String::new()), x => v.last_mut().unwrap().push(x) } }
    v
}
fn nmcli(a: &[&str]) -> String { let mut c = vec!["env", "LC_ALL=C", "nmcli", "-t"]; c.extend(a); saida(&c) }
pub fn redes() -> Json {
    let salvas: Vec<String> = nmcli(&["-f", "NAME,TYPE", "connection", "show"]).lines().map(campos).filter(|c| c.get(1).is_some_and(|t| t.contains("wireless"))).map(|c| c[0].clone()).collect();
    juntar_redes(&nmcli(&["-f", "IN-USE,SIGNAL,SECURITY,SSID", "device", "wifi", "list", "--rescan", "no"]), &salvas)
}
fn juntar_redes(texto: &str, salvas: &[String]) -> Json {
    let mut l: Vec<(bool, bool, i64, bool, String)> = vec![];
    for c in texto.lines().map(campos).filter(|c| c.len() >= 4 && !c[3].is_empty()) {
        let n = (c[0] == "*", salvas.contains(&c[3]), c[1].parse().unwrap_or(0), !c[2].is_empty() && c[2] != "--", c[3].clone());
        // o mesmo nome em vários roteadores vira uma linha só, com o melhor sinal
        match l.iter_mut().find(|x| x.4 == n.4) { Some(x) => { x.0 |= n.0; x.2 = x.2.max(n.2) } None => l.push(n) }
    }
    l.sort_by(|a, b| (b.0, b.1, b.2).cmp(&(a.0, a.1, a.2)));
    l.into_iter().take(20).map(|(usa, salva, sinal, senha, nome)| json!({ "nome": nome, "usa": usa, "salva": salva, "sinal": sinal, "senha": senha })).collect()
}
/// Conecta; a senha vai pela entrada do nmcli, nunca na linha de comando.
pub fn conectar(nome: &str, salva: bool, senha: Option<&str>) -> Result<(), String> {
    if nome.starts_with('-') { return Err(crate::dados::t("Não foi possível conectar. Tente de novo.")) }
    let mut c = Command::new("nmcli");
    c.env("LC_ALL", "C").args(["--wait", "50"]);
    if salva { c.args(["connection", "up", "id", nome]) } else { c.args(["--ask", "device", "wifi", "connect", nome]) };
    let r = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().and_then(|mut f| {
        if let (Some(mut e), Some(s)) = (f.stdin.take(), senha) { let _ = writeln!(e, "{s}"); }
        f.wait_with_output()
    });
    let Ok(o) = r else { return Err(crate::dados::t("Não foi possível conectar. Tente de novo.")) };
    let txt = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)).to_lowercase();
    if o.status.success() && !txt.contains("error") { return Ok(()) }
    // rede nova que falhou não fica salva com a senha errada
    if !salva { saida(&["nmcli", "connection", "delete", "id", nome]); }
    Err(crate::dados::t(if txt.contains("secrets") || txt.contains("password") || txt.contains("psk") { "Senha incorreta. Confira (maiúsculas contam) e tente de novo." }
        else if txt.contains("timeout") || txt.contains("timed out") || txt.contains("ip configuration") { "A rede não respondeu. Chegue mais perto ou reinicie o roteador." } else { "Não foi possível conectar. Tente de novo." }))
}
pub fn aparelhos() -> Json {
    let l = |f: &str| -> Vec<(String, String)> { saida(&["bluetoothctl", "devices", f]).lines().filter_map(|l| { let mut p = l.trim().splitn(3, ' '); (p.next()? == "Device").then_some(())?; Some((p.next()?.to_string(), p.next()?.to_string())) }).collect() };
    let ligados = l("Connected");
    let mut v: Vec<Json> = l("Paired").into_iter().map(|(m, n)| json!({ "usa": ligados.iter().any(|x| x.0 == m), "mac": m, "nome": n })).collect();
    v.sort_by_key(|d| d["usa"] != true);
    v.into()
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn redes_do_nmcli() {
        let v = juntar_redes(":40:WPA2:Casa\\: 2\n*:70:WPA2:Minha\n:90::Aberta\n:95:WPA2:Minha\n:50:WPA2:\n", &["Casa: 2".into()]);
        let n: Vec<_> = v.as_array().unwrap().iter().map(|x| (x["nome"].as_str().unwrap(), x["sinal"].as_i64().unwrap(), x["senha"] == true)).collect();
        assert_eq!(n, [("Minha", 95, true), ("Casa: 2", 40, true), ("Aberta", 90, false)]);
    }
}
