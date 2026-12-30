//! Ponte para servidores FTP que não listam pastas pelo caminho (ftpd do Switch e outros): eles
//! respondem "MLSD pasta" com uma lista vazia. A ponte fica entre o rclone e o servidor, troca o
//! pedido por CWD pasta + MLSD + CWD de volta e repassa o resto, inclusive as conexões de dados.
//!     simba-explorador --ponte-ftp <servidor> <porta> <comando do rclone…>
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{Shutdown, TcpListener, TcpStream, ToSocketAddrs},
    process::Command,
    sync::atomic::{AtomicI32, Ordering},
    time::Duration,
};

type B = BufReader<TcpStream>;
fn fim() -> io::Error {
    io::ErrorKind::ConnectionAborted.into()
}
fn ligar(h: &str, p: u16, prazo: u64) -> io::Result<TcpStream> {
    let mut e = fim();
    for a in (h, p).to_socket_addrs()? {
        match TcpStream::connect_timeout(&a, Duration::from_secs(prazo)) {
            Ok(s) => return Ok(s),
            Err(x) => e = x,
        }
    }
    Err(e)
}
fn linha(r: &mut B) -> io::Result<Vec<u8>> {
    let mut v = vec![];
    if r.read_until(b'\n', &mut v)? == 0 { Err(fim()) } else { Ok(v) }
}
/// Uma resposta inteira (pode ter várias linhas: "250-… 250 fim").
fn resposta(r: &mut B) -> io::Result<Vec<u8>> {
    let l = linha(r)?;
    let mut tudo = l.clone();
    if l.get(3) == Some(&b'-') {
        let f = [&l[..3], b" "].concat();
        loop {
            let l = linha(r)?;
            tudo.extend(&l);
            if l.starts_with(&f) {
                break;
            }
        }
    }
    Ok(tudo)
}
fn porta_dados(r: &str) -> Option<u16> {
    if r.starts_with("229") {
        return r.split("|||").nth(1)?.split('|').next()?.parse().ok();
    }
    if !r.starts_with("227") {
        return None;
    }
    let n: Vec<u16> = r[3..].split(|c: char| !c.is_ascii_digit()).filter_map(|x| x.parse().ok()).collect();
    (n.len() >= 6).then(|| n[n.len() - 2] * 256 + n[n.len() - 1])
}
/// "MLSD pasta" → ("MLSD", "pasta"); opções como "LIST -la pasta" ficam com o comando.
fn separa(c: &str) -> Option<(String, String)> {
    let (k, mut resto) = c.split_once(' ')?;
    if !["MLSD", "LIST", "NLST"].contains(&k.to_ascii_uppercase().as_str()) {
        return None;
    }
    let mut k = k.to_string();
    while resto.starts_with('-') && let Some((o, r)) = resto.split_once(' ') {
        k = format!("{k} {o}");
        resto = r;
    }
    (!resto.is_empty() && !resto.starts_with('-')).then(|| (k, resto.into()))
}

struct Ftp(B, String);
impl Ftp {
    fn cmd(&mut self, c: &str) -> io::Result<String> {
        self.0.get_mut().write_all(format!("{c}\r\n").as_bytes())?;
        Ok(String::from_utf8_lossy(&resposta(&mut self.0)?).into_owned())
    }
    fn listar(&mut self, c: &str) -> io::Result<Option<Vec<String>>> {
        let p = self.cmd("PASV")?;
        let p = porta_dados(&p).ok_or_else(fim)?;
        let mut d = ligar(&self.1, p, 10)?;
        d.set_read_timeout(Some(Duration::from_secs(10)))?;
        let r = self.cmd(c)?;
        if r.starts_with('5') {
            return Ok(None);
        }
        let mut v = vec![];
        d.read_to_end(&mut v)?;
        if r.starts_with('1') {
            resposta(&mut self.0)?;
        }
        let ruim = |l: &str| l.is_empty() || l.starts_with("total ") || [" .", " ..", ";.", ";.."].iter().any(|f| l.ends_with(f));
        Ok(Some(String::from_utf8_lossy(&v).lines().map(|l| l.trim_end().to_string()).filter(|l| !ruim(l)).collect()))
    }
}
/// Some(true) se a listagem pelo caminho vem vazia e a de dentro da pasta não; None se não deu para saber.
pub fn precisa(host: &str, porta: u16, usuario: &str, senha: &str) -> io::Result<Option<bool>> {
    let s = ligar(host, porta, 10)?;
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut f = Ftp(BufReader::new(s), host.into());
    resposta(&mut f.0)?;
    if f.cmd(&format!("USER {usuario}"))?.starts_with('3') && !f.cmd(&format!("PASS {senha}"))?.starts_with('2') {
        return Err(fim());
    }
    let inicio = f.cmd("PWD")?.split('"').nth(1).unwrap_or("/").to_string();
    let (c, pastas): (_, Vec<String>) = match f.listar("MLSD")? {
        Some(r) => ("MLSD", r.iter().filter(|l| l.to_ascii_lowercase().contains("type=dir;")).filter_map(|l| l.split_once("; ").map(|x| x.1.into())).collect()),
        None => ("LIST", f.listar("LIST")?.unwrap_or_default().iter().filter(|l| l.starts_with('d')).filter_map(|l| {
            let mut r = l.as_str();
            for _ in 0..8 {
                r = r.split_once(' ')?.1.trim_start();
            }
            Some(r.to_string())
        }).collect()),
    };
    for p in pastas.iter().take(12) {
        let entrou = f.cmd(&format!("CWD {p}"))?.starts_with('2');
        let dentro = if entrou { f.listar(c)?.unwrap_or_default() } else { vec![] };
        f.cmd(&format!("CWD {inicio}"))?;
        if !dentro.is_empty() {
            return Ok(Some(f.listar(&format!("{c} {p}"))?.unwrap_or_default().is_empty()));
        }
    }
    Ok(None)
}

fn passar(mut de: TcpStream, mut para: TcpStream) {
    if io::copy(&mut de, &mut para).is_ok() {
        let _ = para.shutdown(Shutdown::Write); // fim normal: o outro lado ainda pode responder
    } else {
        let _ = (de.shutdown(Shutdown::Both), para.shutdown(Shutdown::Both));
    }
}
/// Troca a porta de dados do servidor por uma da ponte, que leva os dados até ele.
fn trocar_porta(r: Vec<u8>, host: &str) -> io::Result<Vec<u8>> {
    let Some(p) = porta_dados(&String::from_utf8_lossy(&r)) else { return Ok(r) };
    let e = TcpListener::bind("127.0.0.1:0")?;
    let n = e.local_addr()?.port();
    let host = host.to_string();
    std::thread::spawn(move || -> io::Result<()> {
        // espera a conexão por até 60 s (o rclone pode desistir dela)
        e.set_nonblocking(true)?;
        let mut c = None;
        for _ in 0..6000 {
            match e.accept() {
                Ok((s, _)) => { c = Some(s); break }
                Err(x) if x.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(10)),
                Err(x) => return Err(x),
            }
        }
        let c = c.ok_or_else(fim)?;
        c.set_nonblocking(false)?;
        let s = ligar(&host, p, 15)?;
        let (c2, s2) = (c.try_clone()?, s.try_clone()?);
        let volta = std::thread::spawn(move || passar(c2, s2));
        passar(s, c);
        let _ = volta.join();
        Ok(())
    });
    Ok(if r.starts_with(b"229") { format!("229 Entering Extended Passive Mode (|||{n}|)\r\n") } else { format!("227 Entering Passive Mode (127,0,0,1,{},{}).\r\n", n / 256, n % 256) }.into_bytes())
}
fn atender(cliente: TcpStream, host: &str, porta: u16) -> io::Result<()> {
    let mut s = BufReader::new(ligar(host, porta, 15)?);
    let mut saida = cliente.try_clone()?;
    let mut c = BufReader::new(cliente);
    fn pedir(s: &mut B, x: &[u8]) -> io::Result<Vec<u8>> {
        s.get_mut().write_all(&[x, b"\r\n"].concat())?;
        resposta(s)
    }
    let mut repassar = |s: &mut B, x: &[u8]| -> io::Result<()> {
        let mut r = trocar_porta(pedir(s, x)?, host)?;
        saida.write_all(&r)?;
        while r.first() == Some(&b'1') {
            r = resposta(s)?; // 150: a transferência começou; falta o resultado
            saida.write_all(&r)?;
        }
        Ok(())
    };
    let mut oi = c.get_ref().try_clone()?;
    oi.write_all(&resposta(&mut s)?)?;
    loop {
        let l = linha(&mut c)?;
        let l = l.strip_suffix(b"\n").unwrap_or(&l);
        let l = l.strip_suffix(b"\r").unwrap_or(l);
        let Some((k, pasta)) = std::str::from_utf8(l).ok().and_then(separa) else {
            repassar(&mut s, l)?;
            continue;
        };
        let atual = pedir(&mut s, b"PWD")?;
        let atual = String::from_utf8_lossy(&atual).strip_prefix("257 \"").and_then(|x| x.rfind('"').map(|f| x[..f].replace("\"\"", "\"")));
        let r = pedir(&mut s, format!("CWD {pasta}").as_bytes())?;
        let (Some(atual), true) = (atual, r.starts_with(b"2")) else {
            oi.write_all(if r.starts_with(b"2") { b"550 PWD\r\n" } else { &r })?;
            continue;
        };
        repassar(&mut s, k.as_bytes())?;
        if !pedir(&mut s, format!("CWD {atual}").as_bytes())?.starts_with(b"2") {
            return Err(fim()); // pasta errada daqui em diante: o rclone reconecta
        }
    }
}

pub fn main(a: &[String]) -> i32 {
    let (Some(host), Some(porta), Some(prog)) = (a.first().cloned(), a.get(1).and_then(|p| p.parse::<u16>().ok()), a.get(2)) else { return 2 };
    let Ok(e) = TcpListener::bind("127.0.0.1:0") else { return 1 };
    let n = e.local_addr().map(|x| x.port()).unwrap_or(0);
    std::thread::spawn(move || for c in e.incoming().flatten() {
        let h = host.clone();
        std::thread::spawn(move || atender(c, &h, porta));
    });
    static FILHO: AtomicI32 = AtomicI32::new(0);
    extern "C" fn sinal(s: i32) {
        unsafe { libc::kill(FILHO.load(Ordering::Relaxed), s) };
    }
    let Ok(mut p) = Command::new(prog).args(&a[3..]).args(["--ftp-host", "127.0.0.1", "--ftp-port", &n.to_string()]).spawn() else { return 1 };
    FILHO.store(p.id() as i32, Ordering::Relaxed);
    let f = sinal as extern "C" fn(i32) as libc::sighandler_t;
    unsafe {
        libc::signal(libc::SIGTERM, f);
        libc::signal(libc::SIGINT, f);
    }
    p.wait().ok().and_then(|s| s.code()).unwrap_or(1)
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn protocolo() {
        assert_eq!(porta_dados("227 Entering Passive Mode (192,168,0,2,19,137)."), Some(19 * 256 + 137));
        assert_eq!(porta_dados("229 Entering Extended Passive Mode (|||5001|)"), Some(5001));
        assert_eq!(separa("MLSD minha pasta"), Some(("MLSD".into(), "minha pasta".into())));
        assert_eq!(separa("LIST -la x"), Some(("LIST -la".into(), "x".into())));
        assert!(separa("MLSD").is_none() && separa("RETR x").is_none() && separa("LIST -la").is_none());
    }
}
