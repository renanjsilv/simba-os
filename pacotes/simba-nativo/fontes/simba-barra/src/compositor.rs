//! Conversa com o compositor pelos soquetes do compositor (o Simba novo responde aos mesmos).

use serde_json::Value;
use std::{io::{BufRead, BufReader, Read, Write}, os::unix::net::UnixStream, path::PathBuf};

fn pasta() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("compositor").join(std::env::var_os("SIMBA_INSTANCIA")?))
}
pub fn pedir(c: &str) -> String { falar(".socket.sock", c) }
/// Luz noturna: comandos para o compositor ("temperature 4000", "identity").
pub fn luz(c: &str) -> String { falar(".luz.sock", c) }
fn falar(soquete: &str, c: &str) -> String {
    let ir = || -> Option<String> {
        let mut s = UnixStream::connect(pasta()?.join(soquete)).ok()?;
        s.set_read_timeout(Some(std::time::Duration::from_secs(2))).ok()?;
        s.write_all(c.as_bytes()).ok()?;
        let mut b = vec![];
        s.read_to_end(&mut b).ok()?;
        Some(String::from_utf8_lossy(&b).into_owned())
    };
    ir().unwrap_or_default()
}
fn json(c: &str) -> Value { serde_json::from_str(&pedir(&format!("j/{c}"))).unwrap_or(Value::Null) }
pub fn despachar(lua: &str) { pedir(&format!("dispatch {lua}")); }

pub const MINIMIZADAS: &str = "special:minimizadas";

#[derive(Clone, PartialEq, Debug)]
pub struct Janela { pub endereco: String, pub classe: String, pub titulo: String, pub area: String, pub monitor: i64, pub recente: i64 }
impl Janela { pub fn minimizada(&self) -> bool { self.area == MINIMIZADAS } }

#[derive(Default, PartialEq)]
pub struct Mundo { pub janelas: Vec<Janela>, pub ativa: String, pub monitores: Vec<(i64, String, String, bool)> }
/// Pacote do app Android na frente; `None` se ninguém gravou.
fn app_android() -> Option<String> {
    let s = std::fs::read_to_string(crate::dados::estado().join("simba-android/frente")).ok()?;
    let p = s.trim();
    (!p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || "._".contains(c))).then(|| p.into())
}
impl Mundo {
    pub fn ler() -> Mundo {
        let t = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
        let mut janelas: Vec<Janela> = json("clients").as_array().into_iter().flatten().map(|c| {
            let (mut classe, mut titulo) = (t(c, "class"), t(c, "title"));
            // a janela única do Android vale pelo app que está nela (gravado pelo play.py/janelas.py)
            if classe == "Waydroid" { if let Some(p) = app_android() { (classe, titulo) = (format!("waydroid.{p}"), crate::abrindo::nome_do_app(&p).unwrap_or(titulo)) } }
            Janela { endereco: t(c, "address"), classe: if classe.is_empty() { t(c, "initialClass") } else { classe }, titulo,
                area: t(&c["workspace"], "name"), monitor: c["monitor"].as_i64().unwrap_or(0), recente: c["focusHistoryID"].as_i64().unwrap_or(99) }
        }).filter(|j| !j.classe.is_empty()).collect();
        // ordem estável na barra: o endereço não muda com o foco
        janelas.sort_by(|a, b| a.endereco.len().cmp(&b.endereco.len()).then(a.endereco.cmp(&b.endereco)));
        let monitores = json("monitors").as_array().into_iter().flatten()
            .map(|m| (m["id"].as_i64().unwrap_or(0), t(m, "name"), t(&m["activeWorkspace"], "name"), m["focused"].as_bool().unwrap_or(false))).collect();
        Mundo { janelas, ativa: t(&json("activewindow"), "address"), monitores }
    }
    pub fn area_do_monitor(&self, nome: &str) -> String {
        self.monitores.iter().find(|m| m.1 == nome).or(self.monitores.iter().find(|m| m.3)).map(|m| m.2.clone()).unwrap_or("1".into())
    }
    pub fn focado(&self) -> Option<&str> { self.monitores.iter().find(|m| m.3).map(|m| m.1.as_str()) }
}

/// Lê os eventos até o compositor sair; `avisar` recebe o nome de cada um.
pub fn ouvir(avisar: impl Fn(&str)) { ouvir_linhas(|l| avisar(l.split(">>").next().unwrap_or(""))) }
/// Cada evento inteiro (`nome>>dados`).
pub fn ouvir_linhas(mut avisar: impl FnMut(&str)) {
    let Some(s) = pasta().and_then(|p| UnixStream::connect(p.join(".socket2.sock")).ok()) else { return };
    for l in BufReader::new(s).split(b'\n').map_while(Result::ok) { avisar(&String::from_utf8_lossy(&l)) }
}

pub fn focar(j: &Janela, area: Option<&str>) {
    let a = area.map(|a| format!(", \"{a}\"")).unwrap_or_default();
    despachar(&format!("foco.janela(\"{}\"{a})", j.endereco));
}
pub fn minimizar(j: &Janela) {
    despachar(&format!("simba.dsp.window.move({{ workspace = \"{MINIMIZADAS}\", follow = false, window = \"address:{}\" }})", j.endereco));
}
pub fn fechar(j: &Janela) { despachar(&format!("simba.dsp.window.close({{ window = \"address:{}\" }})", j.endereco)); }
