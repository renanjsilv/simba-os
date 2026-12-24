//! Digital e rosto na tela de bloqueio, ao lado da senha e sem nunca depender dela nem atrapalhá-la.
//! A leitura (serviço PAM `simba-lock-fingerprint`) roda num processo filho: se o leitor sumir, o módulo
//! travar ou o processo morrer, a tela continua bloqueada e a senha segue valendo.
//! Só destrava quando o filho termina com 0 E devolve por último o segredo sorteado para aquela leitura.

use crate::{bloqueio, dados::{self, t}};
use std::{fs::File, io::{BufRead, BufReader, Read, Write}, os::{fd::FromRawFd, unix::process::{CommandExt, ExitStatusExt}}, process::{Command, ExitStatus, Stdio}, time::{Duration, Instant}};

pub const SERVICO: &str = "simba-lock-fingerprint";
const PAUSA: Duration = Duration::from_millis(250);
const PAUSA_MAX: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Jeito { Dedo, Rosto }
impl Jeito {
    pub fn glifo(self) -> char { match self { Jeito::Dedo => '\u{F0237}', Jeito::Rosto => '\u{F0100}' } }
    pub fn convite(self) -> String { t(match self { Jeito::Dedo => "Toque no leitor de impressão digital", Jeito::Rosto => "Olhe para a câmera" }) }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Estado { Pronta, Repita, Errada, Fora }
impl Estado {
    pub fn texto(self, j: Jeito) -> String {
        match (self, j) {
            (Estado::Pronta, j) => j.convite(),
            (Estado::Repita, _) => t("Não deu para ler. Levante o dedo e toque de novo"),
            (Estado::Errada, Jeito::Dedo) => t("Digital não reconhecida. Tente de novo"),
            (Estado::Errada, Jeito::Rosto) => t("Rosto não reconhecido. Tente de novo"),
            (Estado::Fora, _) => t("Leitor indisponível. Use a senha"),
        }
    }
    pub fn nome(self) -> &'static str { match self { Estado::Pronta => "pronta", Estado::Repita => "repita", Estado::Errada => "errada", Estado::Fora => "fora" } }
}
/// Os recados do pam_fprintd e do Howdy, em inglês, viram um estado. None = não é sobre biometria.
pub fn entender(m: &str) -> Option<(Jeito, Estado)> {
    let m = m.to_lowercase();
    let tem = |l: &[&str]| l.iter().any(|p| m.contains(p));
    if tem(&["face", "facial", "camera"]) { return Some((Jeito::Rosto, if tem(&["fail", "timeout", "not recogn", "no match"]) { Estado::Errada } else { Estado::Pronta })) }
    if tem(&["failed to match"]) { return Some((Jeito::Dedo, Estado::Errada)) }
    if tem(&["verification timed out"]) { return Some((Jeito::Dedo, Estado::Pronta)) }
    if !tem(&["finger", "swipe", "fprint"]) { return None }
    Some((Jeito::Dedo, if tem(&["again", "too short", "not centered", "remove"]) { Estado::Repita } else { Estado::Pronta }))
}

/// O que está ligado nesta conta, como a tela antiga conferia: o arquivo do PAM e a digital cadastrada (ou o rosto ligado).
fn configurada() -> Option<Jeito> {
    if !bloqueio::pasta_pam().join(SERVICO).is_file() { return None }
    if bloqueio::rosto_ativo().exists() { return Some(Jeito::Rosto) }
    let quem = bloqueio::usuario()?;
    dados::saida(&["fprintd-list", &quem.to_string_lossy()]).to_lowercase().contains("finger").then_some(Jeito::Dedo)
}
/// A única porta para destravar pela biometria.
fn valeu(fim: Option<ExitStatus>, ultima: &str, segredo: &str) -> bool {
    segredo.len() == 32 && fim.is_some_and(|f| f.code() == Some(0) && f.signal().is_none()) && ultima == format!("OK {segredo}")
}
fn sortear() -> Option<String> {
    let mut b = [0u8; 16];
    File::open("/dev/urandom").ok()?.read_exact(&mut b).ok()?;
    Some(b.iter().map(|x| format!("{x:02x}")).collect())
}

pub enum Aviso { Estado(Jeito, Estado), Certa }
/// Lê sem parar até acertar ou até `avisar` devolver false. Fica na própria linha: o filho morre junto com ela.
pub fn vigiar(avisar: impl Fn(Aviso) -> bool + Send + 'static) {
    std::thread::spawn(move || {
        let Some(mut jeito) = configurada() else { return };
        if !avisar(Aviso::Estado(jeito, Estado::Pronta)) { return }
        let (mut pausa, mut secas) = (PAUSA, 0);
        loop {
            let (inicio, mut falou) = (Instant::now(), false);
            let certa = uma_leitura(|m| if let Some((j, e)) = entender(m) { jeito = j; falou = true; avisar(Aviso::Estado(j, e)); });
            if certa { avisar(Aviso::Certa); return }
            // leitor que some falha na hora: espera cada vez mais, sem gastar CPU, e avisa
            if inicio.elapsed() < Duration::from_millis(1500) { pausa = (pausa * 2).min(PAUSA_MAX) } else { pausa = PAUSA }
            secas = if falou { 0 } else { secas + 1 };
            if secas >= 3 && !avisar(Aviso::Estado(jeito, Estado::Fora)) { return }
            std::thread::sleep(pausa);
        }
    });
}
fn uma_leitura(mut recado: impl FnMut(&str)) -> bool {
    let Some(segredo) = sortear() else { return false };
    // /proc/self/exe: vale mesmo se o programa for atualizado com a tela bloqueada
    let mut c = Command::new("/proc/self/exe");
    c.arg("bloqueio-digital").stdin(Stdio::piped()).stdout(Stdio::piped());
    // Seguro: só uma chamada simples do sistema entre fork e exec
    unsafe { c.pre_exec(|| { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL); Ok(()) }); }
    let Ok(mut f) = c.spawn() else { return false };
    let deu = f.stdin.take().is_some_and(|mut e| writeln!(e, "{segredo}").is_ok());
    let mut ultima = String::new();
    if let Some(s) = f.stdout.take().filter(|_| deu) {
        for l in BufReader::new(s.take(1 << 20)).lines().map_while(Result::ok) {
            if let Some(m) = l.strip_prefix("M ") { recado(m) }
            ultima = l;
        }
    } else { let _ = f.kill(); }
    valeu(f.wait().ok(), &ultima, &segredo)
}

/// O processo filho: `bloqueio-digital`, com o segredo na entrada.
pub fn filho() -> i32 {
    // Seguro: chamadas simples do sistema em descritores deste processo
    let mut sai = unsafe {
        libc::prctl(libc::PR_SET_DUMPABLE, 0);
        // só este programa fala com a tela de bloqueio: o que os módulos escreverem na saída vai para o nada
        let fd = libc::fcntl(1, libc::F_DUPFD_CLOEXEC, 10);
        let nada = libc::open(c"/dev/null".as_ptr(), libc::O_RDWR | libc::O_CLOEXEC);
        if fd < 0 || nada < 0 || libc::dup2(nada, 1) < 0 { return 2 }
        File::from_raw_fd(fd)
    };
    let mut segredo = String::new();
    let _ = std::io::stdin().lock().take(64).read_line(&mut segredo);
    let segredo = segredo.trim();
    if segredo.len() != 32 || !bloqueio::pasta_pam().join(SERVICO).is_file() { return 2 }
    let Ok(r) = sai.try_clone() else { return 2 };
    if bloqueio::autenticar(SERVICO, None, Some(r)).is_err() { return 1 }
    if writeln!(sai, "OK {segredo}").is_err() { return 1 }
    0
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn so_destrava_com_fim_limpo_e_segredo() {
        let s = "0123456789abcdef0123456789abcdef";
        let (ok, certa) = (Some(ExitStatus::from_raw(0)), format!("OK {s}"));
        assert!(valeu(ok, &certa, s));
        assert!(!valeu(ok, "", s), "terminou bem sem dizer nada");
        assert!(!valeu(ok, "OK", s) && !valeu(ok, "OK ", "") && !valeu(ok, "M Place your finger", s));
        assert!(!valeu(ok, &certa, "ffffffffffffffffffffffffffffffff"), "segredo de outra leitura");
        assert!(!valeu(None, &certa, s), "sem saber como terminou");
        assert!(!valeu(Some(ExitStatus::from_raw(9)), &certa, s), "morto por sinal");
        assert!(!valeu(Some(ExitStatus::from_raw(1 << 8)), &certa, s), "terminou com erro");
    }
    #[test]
    fn recados_do_leitor() {
        use {Estado::*, Jeito::*};
        for (m, r) in [("Place your right index finger on the fingerprint reader", Some((Dedo, Pronta))), ("Swipe your finger across the fingerprint reader", Some((Dedo, Pronta))),
            ("Failed to match fingerprint", Some((Dedo, Errada))), ("Verification timed out", Some((Dedo, Pronta))), ("Swipe was too short, try again", Some((Dedo, Repita))),
            ("Remove your finger, and try swiping your finger again", Some((Dedo, Repita))), ("Attempting facial authentication", Some((Rosto, Pronta))), ("The account is locked", None)] { assert_eq!(entender(m), r, "{m}") }
    }
}
