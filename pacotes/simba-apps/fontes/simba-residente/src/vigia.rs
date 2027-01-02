//! Sincronização na hora: vigia as pastas da Conta e, quando um arquivo muda, chama o
//! conta-sync.service sem esperar o timer (que continua valendo para o que muda em outros
//! computadores e na nuvem). Roda numa linha de execução do ícone da nuvem (simba-sync-tray).
//! As pastas são os atalhos de ~/Simba Conta, que o `conta` mantém iguais às escolhidas.

use std::collections::HashMap;
use std::ffi::{CString, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Sem novidades por este tempo, envia (uma cópia de vários arquivos vira um envio só).
const CALMA: Duration = Duration::from_secs(3);
/// Mudando sem parar (gravação longa): envia assim mesmo.
const LIMITE: Duration = Duration::from_secs(60);
/// Descanso entre dois envios, e o primeiro depois de uma falha (dobra até MAX).
const FOLGA: Duration = Duration::from_secs(5);
const FALHA: Duration = Duration::from_secs(30);
const MAX: Duration = Duration::from_secs(300);
/// De quanto em quanto tempo confere se a lista de pastas mudou.
const LISTA: Duration = Duration::from_secs(60);

const EVENTOS: u32 = libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_MOVED_FROM | libc::IN_DELETE | libc::IN_CREATE
    | libc::IN_ONLYDIR | libc::IN_DONT_FOLLOW | libc::IN_EXCL_UNLINK;

/// Mesmas exclusões do bisync (conta.py, _bisync).
fn pasta_ignorada(n: &OsStr) -> bool {
    let b = n.as_bytes();
    matches!(b, b".git" | b"node_modules" | b".cache" | b"__pycache__") || b.starts_with(b".Trash-")
}
fn arquivo_ignorado(n: &[u8]) -> bool {
    n == b".simba-conta" || n.ends_with(b".part") || n.ends_with(b".crdownload") || n.ends_with(b".partial")
        || (n.starts_with(b".~lock.") && n.ends_with(b"#"))
}

fn pastas() -> Vec<PathBuf> {
    let mut l: Vec<PathBuf> = std::fs::read_dir(crate::home().join("Simba Conta")).into_iter().flatten().flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_symlink()))
        .filter_map(|e| std::fs::canonicalize(e.path()).ok()).filter(|p| p.is_dir()).collect();
    l.sort();
    l.dedup();
    l
}

struct Vigia { fd: i32, por_id: HashMap<i32, PathBuf>, cheio: bool }
impl Drop for Vigia {
    // Seguro: descritor só deste objeto
    fn drop(&mut self) { unsafe { libc::close(self.fd); } }
}
impl Vigia {
    fn novo(raizes: &[PathBuf]) -> Option<Vigia> {
        // Seguro: chamada simples, resultado conferido
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        if fd < 0 { return None }
        let mut v = Vigia { fd, por_id: HashMap::new(), cheio: false };
        for r in raizes { v.por(r) }
        Some(v)
    }
    fn por(&mut self, raiz: &Path) {
        let mut fila = vec![raiz.to_path_buf()];
        while let Some(p) = fila.pop() {
            let Ok(c) = CString::new(p.as_os_str().as_bytes()) else { continue };
            // Seguro: texto terminado em zero que vive até o fim da chamada
            let id = unsafe { libc::inotify_add_watch(self.fd, c.as_ptr(), EVENTOS) };
            if id < 0 {
                if std::io::Error::last_os_error().raw_os_error() == Some(libc::ENOSPC) && !self.cheio {
                    self.cheio = true;
                    eprintln!("simba-sync-tray: limite de pastas vigiadas; o resto sincroniza pelo timer");
                }
                continue;
            }
            for e in std::fs::read_dir(&p).into_iter().flatten().flatten() {
                if e.file_type().is_ok_and(|t| t.is_dir()) && !pasta_ignorada(&e.file_name()) { fila.push(e.path()) }
            }
            self.por_id.insert(id, p);
        }
    }
    /// Lê o que houver: (algo mudou, a árvore de pastas precisa ser refeita).
    fn ler(&mut self) -> (bool, bool) {
        let (mut mudou, mut refazer) = (false, false);
        let mut b = [0u8; 16384];
        loop {
            // Seguro: o tamanho passado é o do próprio buffer
            let n = unsafe { libc::read(self.fd, b.as_mut_ptr().cast(), b.len()) };
            if n <= 0 { return (mudou, refazer) }
            let mut o = 0;
            while o + 16 <= n as usize {
                let campo = |k: usize| u32::from_ne_bytes([b[o + k], b[o + k + 1], b[o + k + 2], b[o + k + 3]]);
                let (id, tipo, tam) = (campo(0) as i32, campo(4), campo(12) as usize);
                let nome = b.get(o + 16..o + 16 + tam).unwrap_or(&[]).split(|c| *c == 0).next().unwrap_or(&[]).to_vec();
                o += 16 + tam;
                if tipo & libc::IN_Q_OVERFLOW != 0 { mudou = true; refazer = true; continue }
                if tipo & libc::IN_IGNORED != 0 { self.por_id.remove(&id); continue }
                if tipo & libc::IN_ISDIR != 0 {
                    if pasta_ignorada(OsStr::from_bytes(&nome)) { continue }
                    mudou = true;
                    if tipo & (libc::IN_CREATE | libc::IN_MOVED_TO) != 0 {
                        if let Some(p) = self.por_id.get(&id).map(|p| p.join(OsStr::from_bytes(&nome))) { self.por(&p) }
                    }
                    // a pasta saiu daqui, mas o núcleo segue vigiando com o caminho velho
                    if tipo & libc::IN_MOVED_FROM != 0 { refazer = true }
                } else if tipo & (libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_MOVED_FROM | libc::IN_DELETE) != 0 && !arquivo_ignorado(&nome) {
                    mudou = true;
                }
            }
        }
    }
    fn esperar(&self, t: Duration) {
        let mut p = libc::pollfd { fd: self.fd, events: libc::POLLIN, revents: 0 };
        // Seguro: um só descritor, válido enquanto o objeto existe
        unsafe { libc::poll(&mut p, 1, t.as_millis() as i32); }
    }
}

fn systemctl(a: &[&str]) -> String {
    Command::new("systemctl").arg("--user").args(a).stdin(Stdio::null()).stderr(Stdio::null()).output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
}

/// Nunca volta. Sem pastas escolhidas, só confere a lista de tempos em tempos.
pub fn vigiar() {
    let mut raizes = pastas();
    let Some(mut v) = Vigia::novo(&raizes) else { return };
    let mut conferida = Instant::now();
    let mut mudancas: Option<(Instant, Instant)> = None; // (primeira, última) ainda não enviada
    let mut envio: Option<Child> = None;
    let mut livre = Instant::now();
    let mut pena = FALHA;
    loop {
        v.esperar(if mudancas.is_some() || envio.is_some() { Duration::from_millis(500) } else { LISTA });
        let (mudou, mut refazer) = v.ler();
        let agora = Instant::now();
        if mudou { mudancas = Some((mudancas.map_or(agora, |m| m.0), agora)) }
        if conferida.elapsed() >= LISTA {
            conferida = agora;
            let n = pastas();
            if n != raizes { raizes = n; refazer = true }
        }
        if refazer { if let Some(n) = Vigia::novo(&raizes) { v = n } }

        if let Some(f) = &mut envio {
            let certo = match f.try_wait() { Ok(None) => continue, Ok(Some(s)) => s.success(), Err(_) => false };
            envio = None;
            // falhou (o `conta` já avisa a pessoa): insistir a cada gravação só piora
            livre = Instant::now() + if certo { FOLGA } else { pena };
            pena = if certo { FALHA } else { (pena * 2).min(MAX) };
        }
        let Some((primeira, ultima)) = mudancas else { continue };
        if agora < livre || (ultima.elapsed() < CALMA && primeira.elapsed() < LIMITE) { continue }
        // backup automático desligado nas Configurações: respeita
        if systemctl(&["is-active", "conta-sync.timer"]) != "active" { mudancas = None; continue }
        // já há uma rodada em andamento, que pode ter passado desta pasta: espera e faz outra
        if systemctl(&["is-active", "conta-sync.service"]) == "activating" { livre = agora + Duration::from_secs(2); continue }
        mudancas = None;
        envio = Command::new("systemctl").args(["--user", "start", "conta-sync.service"])
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok();
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn ignora_o_mesmo_que_o_bisync() {
        for n in ["a.part", "x.crdownload", ".~lock.doc.odt#", ".simba-conta", "f.ab12.partial"] { assert!(arquivo_ignorado(n.as_bytes()), "{n}") }
        for n in ["nota.txt", "parte", "lock#", ".oculto"] { assert!(!arquivo_ignorado(n.as_bytes()), "{n}") }
        assert!(pasta_ignorada(OsStr::new("node_modules")) && pasta_ignorada(OsStr::new(".Trash-1000")) && !pasta_ignorada(OsStr::new("Fotos")));
    }
}
