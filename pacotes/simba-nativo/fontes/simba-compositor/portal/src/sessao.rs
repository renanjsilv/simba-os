//! O que o usuário escolheu compartilhar, e a conversa com o seletor.

use serde_json::Value;
use std::{io::{Read, Write}, os::unix::net::UnixStream, process::Command};

pub type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Debug, Clone, PartialEq)]
pub enum Escolha { Tela(String), Janela(String), Pedaco(String, [i32; 4]) }
impl Escolha {
    pub fn tipo(&self) -> u32 { if matches!(self, Escolha::Janela(_)) { 2 } else { 1 } }
}

pub fn compositor(p: &str) -> Res<String> {
    let mut s = UnixStream::connect(format!("{}/compositor/{}/.socket.sock", std::env::var("XDG_RUNTIME_DIR")?, std::env::var("SIMBA_INSTANCIA")?))?;
    s.set_read_timeout(Some(std::time::Duration::from_secs(4)))?;
    s.write_all(p.as_bytes())?;
    let mut r = String::new();
    s.read_to_string(&mut r)?;
    Ok(r)
}
fn janelas() -> Vec<Value> { compositor("j/clients").ok().and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_default() }

/// `[SELECTION]r/screen:eDP-1`, `/window:<endereço>` ou `/region:eDP-1@x,y,l,a`. O "r" autoriza lembrar.
pub fn ler(s: &str) -> Option<(Escolha, bool)> {
    let l = s.lines().find_map(|l| l.trim().strip_prefix("[SELECTION]"))?;
    let (op, r) = l.split_once('/')?;
    let (tipo, v) = r.split_once(':')?;
    let e = match tipo {
        "screen" if !v.is_empty() => Escolha::Tela(v.into()),
        "window" => {
            let n = v.strip_prefix("0x").map_or_else(|| v.parse().ok(), |h| u64::from_str_radix(h, 16).ok())?;
            Escolha::Janela(identificador(&format!("0x{n:x}"))?)
        }
        "region" => {
            let (o, r) = v.split_once('@')?;
            let n: Vec<i32> = r.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            Escolha::Pedaco(o.into(), n.try_into().ok().filter(|r: &[i32; 4]| r[2] > 0 && r[3] > 0)?)
        }
        _ => return None,
    };
    Some((e, op.contains('r')))
}
fn identificador(endereco: &str) -> Option<String> {
    janelas().iter().find(|j| j["address"] == endereco)?["identificador"].as_str().filter(|s| !s.is_empty()).map(String::from)
}

/// Pergunta à pessoa. `tipos`: 1 tela, 2 janela.
pub fn perguntar(app: &str, tipos: u32) -> Option<(Escolha, bool)> {
    // o Simba Remoto tem um seletor que responde sozinho quando ele acabou de pedir a tela
    let padrao = if std::path::Path::new("/usr/bin/simba-seletor-tela").exists() { "simba-seletor-tela" } else { "simba-escolher-tela" };
    let o = Command::new(std::env::var("SIMBA_SELETOR").unwrap_or(padrao.into()))
        .env("SIMBA_SELETOR_APP", app).env("SIMBA_SELETOR_TIPOS", tipos.to_string()).stdin(std::process::Stdio::null()).output().ok()?;
    ler(&String::from_utf8_lossy(&o.stdout))
}

/// O que é guardado para o app não perguntar de novo. A janela é reconhecida pelo programa e pelo título.
pub fn lembranca(e: &Escolha) -> String {
    match e {
        Escolha::Tela(n) => format!("tela\n{n}"),
        Escolha::Pedaco(n, r) => format!("pedaco\n{n}\n{},{},{},{}", r[0], r[1], r[2], r[3]),
        Escolha::Janela(id) => janelas().iter().find(|j| j["identificador"] == id.as_str()).map(|j| format!("janela\n{}\n{}", j["class"].as_str().unwrap_or(""), j["title"].as_str().unwrap_or(""))).unwrap_or_default(),
    }
}
/// Só vale se o que foi escolhido ainda existe.
pub fn lembrar(s: &str) -> Option<Escolha> {
    let p: Vec<&str> = s.splitn(3, '\n').collect();
    let tem_tela = |n: &str| compositor("j/monitors").ok().and_then(|r| serde_json::from_str::<Vec<Value>>(&r).ok()).is_some_and(|l| l.iter().any(|m| m["name"] == n));
    match p[..] {
        ["tela", n] if tem_tela(n) => Some(Escolha::Tela(n.into())),
        ["pedaco", n, r] if tem_tela(n) => Some(Escolha::Pedaco(n.into(), r.split(',').filter_map(|x| x.parse().ok()).collect::<Vec<_>>().try_into().ok()?)),
        ["janela", c, t] => janelas().iter().find(|j| j["class"] == c && j["title"] == t)?["identificador"].as_str().map(|i| Escolha::Janela(i.into())),
        _ => None,
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn le_a_escolha() {
        assert_eq!(ler("lixo\n[SELECTION]r/screen:eDP-1\n"), Some((Escolha::Tela("eDP-1".into()), true)));
        assert_eq!(ler("[SELECTION]/region:A@1,2,30,40"), Some((Escolha::Pedaco("A".into(), [1, 2, 30, 40]), false)));
        for s in ["", "[SELECTION]", "[SELECTION]/screen:", "[SELECTION]/region:A@1,2,0,4", "[SELECTION]/outra:x"] { assert_eq!(ler(s), None, "{s}") }
    }
}
