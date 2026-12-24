//! `simbactl` do Simba: manda um pedido ao compositor pelo soquete da sessão e mostra a resposta.
//! Mesmo protocolo e mesmos argumentos de antes, para os scripts continuarem iguais. Serve
//! também para falar com o compositor, se for ele que estiver no ar.

use std::{io::{Read, Write}, os::unix::net::UnixStream, path::{Path, PathBuf}, process::exit, time::Duration};

const AJUDA: &str = "uso: simbactl [opções] <comando> [argumentos]

  -j               resposta em JSON
  -r               recarrega o que o comando mudou
  --batch \"a ; b\"  vários comandos de uma vez
  -i, --instance   assinatura da sessão, ou o número dela em `simbactl instances`
  -q, --quiet      não mostra a resposta

comandos: activewindow activeworkspace binds clients configerrors cursorpos devices dispatch eval
  getoption luz instances layers monitors reload switchxkblayout version workspaces";

fn pasta() -> PathBuf {
    let rt = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)
        .unwrap_or_else(|| { use std::os::unix::fs::MetadataExt; format!("/run/user/{}", std::fs::metadata("/proc/self").map_or(0, |m| m.uid())).into() });
    rt.join("compositor")
}
/// Sessões vivas, da mais antiga para a mais nova.
fn sessoes() -> Vec<String> {
    let mut l: Vec<_> = std::fs::read_dir(pasta()).into_iter().flatten().flatten()
        .filter(|d| UnixStream::connect(d.path().join(".socket.sock")).is_ok())
        .map(|d| (d.metadata().and_then(|m| m.modified()).ok(), d.file_name().to_string_lossy().into_owned())).collect();
    l.sort();
    l.into_iter().map(|x| x.1).collect()
}
fn falar(s: &Path, pedido: &str) -> std::io::Result<String> {
    let mut c = UnixStream::connect(s)?;
    c.set_read_timeout(Some(Duration::from_secs(8)))?;
    c.write_all(pedido.as_bytes())?;
    let mut r = vec![];
    c.read_to_end(&mut r)?;
    Ok(String::from_utf8_lossy(&r).into_owned())
}
fn sair(m: &str) -> ! { eprintln!("{m}"); exit(1) }

fn main() {
    let (mut op, mut lote, mut quieto, mut inst, mut cmd) = (String::new(), false, false, None, Vec::<String>::new());
    let mut a = std::env::args().skip(1);
    let mut cru = false;
    while let Some(x) = a.next() {
        if cru { cmd.push(x); continue }
        match x.as_str() {
            // depois de "dispatch"/"eval" pode vir texto que começa com "-": só as opções conhecidas são nossas
            "--" if !cmd.is_empty() => { cmd.push(x); cru = true }
            "-j" | "-r" | "-a" => op.push_str(&x[1..]),
            "--batch" => lote = true,
            "-q" | "--quiet" => quieto = true,
            "-i" | "--instance" => inst = Some(a.next().unwrap_or_else(|| sair(AJUDA))),
            "-h" | "--help" => { println!("{AJUDA}"); return }
            _ => cmd.push(x),
        }
    }
    if cmd.is_empty() { println!("{AJUDA}"); exit(1) }
    if cmd[0] == "instances" {
        let l = sessoes();
        let itens: Vec<String> = l.iter().map(|s| {
            let r = falar(&pasta().join(s).join(".socket.sock"), "j/instances").unwrap_or_default();
            let r = r.trim().trim_start_matches('[').trim_end_matches(']').trim().to_string();
            if r.starts_with('{') { r } else { format!("{{\"instance\":\"{s}\"}}") }
        }).collect();
        if op.contains('j') { println!("[{}]", itens.join(",")) } else { for s in &l { println!("instance {s}:") } }
        return;
    }
    let sig = match inst {
        Some(i) => match i.parse::<usize>() { Ok(n) if i.len() < 4 => sessoes().get(n).cloned().unwrap_or_else(|| sair("no such instance")), _ => i },
        None => std::env::var("SIMBA_INSTANCIA").ok().filter(|s| !s.is_empty())
            .unwrap_or_else(|| sair("SIMBA_INSTANCIA not set! (a sessão do Simba está rodando?)")),
    };
    let p = pasta().join(sig);
    let (soquete, pedido) = if cmd[0] == "luz" { (p.join(".luz.sock"), cmd[1..].join(" ")) }
        else if lote { (p.join(".socket.sock"), format!("[[BATCH]]{}", cmd.join(" ").split(';').map(|c| if op.is_empty() { c.trim().into() } else { format!("{op}/{}", c.trim()) }).collect::<Vec<String>>().join(";"))) }
        else { (p.join(".socket.sock"), format!("{op}/{}", cmd.join(" "))) };
    match falar(&soquete, &pedido) {
        Ok(r) => {
            if !quieto { println!("{r}") }
            // mesmo código de saída de antes
            if r.starts_with("error") { exit(7) }
        }
        Err(e) => sair(&format!("Couldn't connect to {}. ({e})", soquete.display())),
    }
}
