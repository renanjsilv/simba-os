//! Tela de entrada do Simba OS: o serviço (root) que pede a senha e abre a área de trabalho de cada pessoa.
//!
//!   simba-entrada servir            o serviço (simba-entrada.service)
//!   simba-entrada trocar [login]    leva o vídeo para a sessão aberta da pessoa ou para a tela de entrada
//!   simba-entrada auxiliar …        interno: um processo por entrada, dono da sessão do PAM
//!
//! Cada terminal de vídeo (VT) em uso é um posto: mostra a tela de entrada, vira a sessão de quem entrou e volta a ser
//! tela de entrada quando a pessoa sai. A tela roda sem poderes, com o usuário `simba-entrada`, e fala com o serviço por um
//! soquete; quem confere a senha é sempre o auxiliar, pelo PAM. Um defeito na tela nunca vira uma entrada sem senha.

use std::{
    ffi::{c_char, c_int, c_void, CStr, CString},
    fs::File,
    io::{BufRead, Read, Write},
    os::{fd::{AsRawFd, FromRawFd, OwnedFd, RawFd}, unix::{fs::PermissionsExt, net::{UnixListener, UnixStream}, process::CommandExt}},
    path::Path,
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicI32, Ordering},
    time::{Duration, Instant},
};

const PORTA: &str = "/run/simba-entrada/porta";
const JA_ENTROU: &str = "/run/simba-entrada/ja-entrou";
const ULTIMO: &str = "/var/lib/simba/ultima-entrada";
const AUTOMATICA: &str = "/etc/simba/entrada-automatica";
const TELA: &str = "simba-entrada";
const PASTA: &str = "/usr/lib/simba/entrada";
/// A tela tem este tempo para dizer que está de pé; depois disso conta como falha.
const PRAZO_TELA: Duration = Duration::from_secs(45);
/// A área de trabalho tem este tempo para aparecer antes de a tela de entrada sair da frente sozinha.
/// Recomeça quando ela pede a vez: computador lento demora a chegar lá, e fechar antes da hora deixaria a tela preta.
const PRAZO_SESSAO: Duration = Duration::from_secs(45);
/// Saída que manda o systemd abrir a reserva em vez de tentar de novo.
const DESISTIU: i32 = 75;

fn diga(s: &str) { eprintln!("simba-entrada: {s}") }

// ── contas ──────────────────────────────────────────────────────────────────
#[derive(Clone, Debug, PartialEq)]
struct Conta { login: String, uid: u32, gid: u32, casa: String, shell: String }
fn conta(login: &str) -> Option<Conta> {
    let c = CString::new(login).ok()?;
    let mut buf = vec![0 as c_char; 16384];
    // Seguro: a libc escreve só em `p` e `buf`, que vivem até o fim da função
    unsafe {
        let (mut p, mut r) = (std::mem::zeroed::<libc::passwd>(), std::ptr::null_mut());
        if libc::getpwnam_r(c.as_ptr(), &mut p, buf.as_mut_ptr(), buf.len(), &mut r) != 0 || r.is_null() { return None }
        let s = |x: *const c_char| if x.is_null() { String::new() } else { CStr::from_ptr(x).to_string_lossy().into_owned() };
        Some(Conta { login: s(p.pw_name), uid: p.pw_uid, gid: p.pw_gid, casa: s(p.pw_dir), shell: s(p.pw_shell) })
    }
}
/// Só pessoas entram por aqui: nem o root nem contas de serviço.
fn pessoa(login: &str) -> Option<Conta> {
    conta(login).filter(|c| (1000..60000).contains(&c.uid) && !c.shell.ends_with("nologin") && !c.shell.ends_with("/false"))
}

// ── vídeo ───────────────────────────────────────────────────────────────────
const VT_GETSTATE: libc::c_ulong = 0x5603;
const VT_ACTIVATE: libc::c_ulong = 0x5606;
const VT_WAITACTIVE: libc::c_ulong = 0x5607;
const KDSETMODE: libc::c_ulong = 0x4B3A;
const KD_TEXT: libc::c_ulong = 0;
const KD_GRAPHICS: libc::c_ulong = 1;
#[repr(C)] #[derive(Default)] struct EstadoVt { ativo: u16, sinal: u16, usados: u16 }
fn vt() -> EstadoVt {
    let mut e = EstadoVt::default();
    // Seguro: a estrutura tem o tamanho que o kernel escreve
    if let Ok(f) = File::open("/dev/tty0") { unsafe { libc::ioctl(f.as_raw_fd(), VT_GETSTATE, &mut e); } }
    e
}
fn ir_para(n: u32) {
    // Seguro: só muda o terminal em primeiro plano
    if let Ok(f) = File::open("/dev/tty0") { unsafe { libc::ioctl(f.as_raw_fd(), VT_ACTIVATE, n as libc::c_ulong); } }
}

// ── sessões que o logind conhece ────────────────────────────────────────────
#[derive(Debug, PartialEq)]
struct Aberta { login: String, vt: u32, lider: i32 }
/// Área de trabalho de uma pessoa num VT (login em texto e acesso remoto não contam).
fn aberta(texto: &str) -> Option<Aberta> {
    let v = |k: &str| texto.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).unwrap_or("");
    (v("CLASS") == "user" && v("SEAT") == "seat0" && matches!(v("TYPE"), "wayland" | "x11") && v("STATE") != "closing").then_some(())?;
    Some(Aberta { login: v("USER").into(), vt: v("VTNR").parse().ok().filter(|n| *n > 0)?, lider: v("LEADER").parse().ok()? })
}
fn abertas() -> Vec<Aberta> {
    std::fs::read_dir("/run/systemd/sessions").into_iter().flatten().flatten().filter(|e| !e.file_name().to_string_lossy().contains('.'))
        .filter_map(|e| aberta(&std::fs::read_to_string(e.path()).ok()?)).collect()
}

// ── serviço ─────────────────────────────────────────────────────────────────
enum Tipo { Tela { pronta: bool }, Sessao { login: String, mostrou: bool } }
struct Posto { vt: u32, tipo: Tipo, filho: Option<Child>, pid: i32, fd: OwnedFd, nasceu: Instant, encerrar: Option<Instant> }
/// Entrada aceita ou em conferência: vira sessão quando a tela sai da frente.
struct Entrando { filho: Child, login: String, vt: u32, aceito: bool, saida: Vec<u8> }
struct Cliente { s: UnixStream, uid: u32, lido: Vec<u8>, tela: bool, fim: bool }
/// Quem pediu para trocar de pessoa espera a tela nova aparecer; se não der, o vídeo volta para onde estava.
struct Espera { cliente: RawFd, de: u16, prazo: Instant }
struct Servico { postos: Vec<Posto>, entrando: Option<Entrando>, clientes: Vec<Cliente>, sugerido: String, motivo: String, falhas: u32, espera: Option<Espera>, tentar: Option<(Instant, u32)>, tela_uid: u32 }

fn pidfd(pid: i32) -> std::io::Result<OwnedFd> {
    // Seguro: descritor novo, com um dono só
    unsafe { let f = libc::syscall(libc::SYS_pidfd_open, pid, 0) as c_int; if f < 0 { Err(std::io::Error::last_os_error()) } else { libc::fcntl(f, libc::F_SETFD, libc::FD_CLOEXEC); Ok(OwnedFd::from_raw_fd(f)) } }
}
fn auxiliar(tipo: &str, login: &str, vt: u32) -> std::io::Result<Child> {
    Command::new("/proc/self/exe").arg0("simba-entrada").args(["auxiliar", tipo, login, &vt.to_string()]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()
}
fn apagar(b: &mut [u8]) {
    // Seguro: escreve só dentro do vetor; volátil para o compilador não pular a limpeza
    for x in b { unsafe { std::ptr::write_volatile(x, 0) } }
}

impl Servico {
    fn sessao_de(&self, login: &str) -> Option<u32> { self.postos.iter().find(|p| matches!(&p.tipo, Tipo::Sessao { login: l, .. } if l == login)).map(|p| p.vt) }
    fn tela(&self) -> Option<usize> { self.postos.iter().position(|p| matches!(p.tipo, Tipo::Tela { .. })) }
    fn vt_livre(&self) -> u32 {
        let e = vt();
        if self.postos.is_empty() { return 1 }
        // o 1 fica vago quando quem estava nele sai; do 2 ao 6 o systemd abre login em texto sozinho
        (1..=1).chain(7..=12).find(|n| !self.postos.iter().any(|p| p.vt == *n) && e.usados & (1 << n) == 0).unwrap_or(13)
    }
    fn abrir_tela(&mut self, vt: u32) {
        match auxiliar("tela", TELA, vt).and_then(|c| Ok((pidfd(c.id() as i32)?, c))) {
            Ok((fd, c)) => self.postos.push(Posto { vt, tipo: Tipo::Tela { pronta: false }, pid: c.id() as i32, filho: Some(c), fd, nasceu: Instant::now(), encerrar: None }),
            Err(e) => { diga(&format!("não consegui abrir a tela: {e}")); self.falhou(vt) }
        }
    }
    /// A tela caiu sozinha. Três quedas seguidas: abre a reserva, a não ser que haja sessão aberta para onde voltar.
    fn falhou(&mut self, vt: u32) {
        self.falhas += 1;
        diga(&format!("a tela de entrada falhou no vídeo {vt} ({}ª vez)", self.falhas));
        if self.nao_trocou() { return }
        if self.falhas < 3 { self.tentar = Some((Instant::now() + Duration::from_millis(700), vt)); return }
        if let Some(p) = self.postos.first() { ir_para(p.vt); self.falhas = 0; return }
        diga("a tela de entrada não abre; passando para a reserva");
        std::process::exit(DESISTIU);
    }
    /// Pedido de troca que não deu certo: devolve o vídeo a quem pediu.
    fn nao_trocou(&mut self) -> bool {
        let Some(e) = self.espera.take() else { return false };
        ir_para(e.de as u32);
        self.dizer(e.cliente, "erro\ttela");
        self.falhas = 0;
        true
    }
    fn dizer(&mut self, fd: RawFd, s: &str) { if let Some(c) = self.clientes.iter_mut().find(|c| c.s.as_raw_fd() == fd) { if writeln!(c.s, "{s}").is_err() { c.fim = true } } }
    fn dizer_tela(&mut self, s: &str) { for c in self.clientes.iter_mut().filter(|c| c.tela) { if writeln!(c.s, "{s}").is_err() { c.fim = true } } }
    fn estado(&self) -> String {
        let l: Vec<&str> = self.postos.iter().filter_map(|p| match &p.tipo { Tipo::Sessao { login, .. } => Some(login.as_str()), _ => None }).collect();
        let ultimo = std::fs::read_to_string(ULTIMO).unwrap_or_default();
        format!("estado\t{}\t{}\t{}\t{}", self.sugerido, l.join(","), ultimo.trim(), self.motivo)
    }
    fn fechar_tela(&mut self) {
        if let Some(i) = self.tela() { let p = &mut self.postos[i]; if p.encerrar.is_none() { sinal(p.pid, libc::SIGTERM); p.encerrar = Some(Instant::now() + Duration::from_secs(5)) } }
    }
    fn pedido(&mut self, i: usize, linha: &mut Vec<u8>) {
        let (fd, uid) = (self.clientes[i].s.as_raw_fd(), self.clientes[i].uid);
        let Ok(t) = std::str::from_utf8(linha) else { return };
        let mut p = t.splitn(3, '\t');
        let (cmd, login) = (p.next().unwrap_or(""), p.next().unwrap_or(""));
        if uid != self.tela_uid && uid != 0 {
            // qualquer pessoa com sessão aberta aqui pode pedir a troca, e só isso
            let dela = self.postos.iter().position(|p| matches!(&p.tipo, Tipo::Sessao { login, .. } if conta(login).is_some_and(|c| c.uid == uid)));
            match (cmd, dela) {
                ("trocar", Some(_)) => {}
                // ainda se preparando: o prazo dela recomeça
                ("vivo", Some(s)) => {
                    let p = &mut self.postos[s];
                    if matches!(p.tipo, Tipo::Sessao { mostrou: false, .. }) && p.nasceu.elapsed() < Duration::from_secs(120) { p.nasceu = Instant::now() }
                    return
                }
                ("vez" | "mostrou", Some(s)) => return self.andamento(s, cmd == "mostrou"),
                _ => return self.dizer(fd, "erro\tnegado"),
            }
        }
        match cmd {
            "ola" => { self.clientes[i].tela = true; let e = self.estado(); self.dizer(fd, &e) }
            "pronta" => {
                if let Some(t) = self.tela() { if let Tipo::Tela { pronta } = &mut self.postos[t].tipo { *pronta = true } }
                self.falhas = 0;
                if let Some(e) = self.espera.take() { self.dizer(e.cliente, "ok") }
            }
            "ativar" => if let Some(v) = self.sessao_de(login) { lembrar(login); ir_para(v); self.fechar_tela() } else { let e = self.estado(); self.dizer(fd, &e) },
            "entrar" => {
                if self.entrando.is_some() { return }
                if let Some(v) = self.sessao_de(login) { lembrar(login); ir_para(v); return self.fechar_tela() }
                let (Some(c), Some(_)) = (pessoa(login), self.tela()) else { return self.dizer(fd, "erro\tsenha") };
                let vt = self.vt_livre();
                match auxiliar("senha", &c.login, vt) {
                    Ok(mut f) => {
                        let mut s = p.next().unwrap_or("").as_bytes().to_vec();
                        s.push(b'\n');
                        let _ = f.stdin.as_mut().map(|x| x.write_all(&s));
                        apagar(&mut s);
                        self.entrando = Some(Entrando { filho: f, login: c.login, vt, aceito: false, saida: vec![] });
                    }
                    Err(e) => { diga(&e.to_string()); self.dizer(fd, "erro\tsistema") }
                }
            }
            "suspender" | "desligar" | "reiniciar" => {
                let a = match cmd { "suspender" => "suspend", "desligar" => "poweroff", _ => "reboot" };
                if let Ok(mut c) = Command::new("systemctl").arg(a).stdin(Stdio::null()).spawn() { std::thread::spawn(move || { let _ = c.wait(); }); }
            }
            "trocar" => {
                if let Some(v) = self.sessao_de(login) { lembrar(login); ir_para(v); self.fechar_tela(); return self.dizer(fd, "ok") }
                if self.espera.is_some() { return self.dizer(fd, "erro\tocupado") }
                self.sugerido = if pessoa(login).is_some() { login.into() } else { String::new() };
                self.motivo.clear();
                let de = vt().ativo;
                match self.tela() {
                    Some(t) if self.postos[t].encerrar.is_none() => {
                        ir_para(self.postos[t].vt);
                        let e = self.estado();
                        self.dizer_tela(&e);
                        self.dizer(fd, "ok");
                    }
                    _ => { self.espera = Some(Espera { cliente: fd, de, prazo: Instant::now() + Duration::from_secs(20) }); let v = self.vt_livre(); self.abrir_tela(v) }
                }
            }
            _ => self.dizer(fd, "erro\tpedido"),
        }
    }
    /// O auxiliar respondeu: aceito, recusado ou morto no meio.
    fn conferido(&mut self) {
        let Some(e) = &mut self.entrando else { return };
        let mut b = [0u8; 1024];
        let n = e.filho.stdout.as_mut().and_then(|s| s.read(&mut b).ok()).unwrap_or(0);
        e.saida.extend_from_slice(&b[..n]);
        let linha = e.saida.split(|c| *c == b'\n').next().filter(|_| e.saida.contains(&b'\n')).map(|l| String::from_utf8_lossy(l).into_owned());
        if e.aceito && n == 0 { e.filho.stdout = None; return }
        match linha.as_deref() {
            Some("ok") if !e.aceito => {
                e.aceito = true;
                self.dizer_tela("ok");
                // a tela de entrada fica à vista até a área de trabalho estar desenhada (ver `andamento`)
                self.comecar();
            }
            Some(_) if e.aceito => {}
            None if n > 0 => {}
            r => {
                let r = r.filter(|r| r.starts_with("erro")).unwrap_or("erro\tsistema").to_string();
                let mut f = self.entrando.take().unwrap().filho;
                let _ = f.kill();
                let _ = f.wait();
                if self.tela().is_some() { self.dizer_tela(&r) } else { self.abrir_tela(1) }
            }
        }
    }
    /// A sessão nova diz que vai desenhar (o vídeo passa para ela) e depois que já desenhou (a tela de entrada fecha atrás).
    fn andamento(&mut self, i: usize, desenhou: bool) {
        let (vt_dela, nova) = (self.postos[i].vt, self.postos[i].nasceu.elapsed() < Duration::from_secs(120));
        let Tipo::Sessao { mostrou, .. } = &mut self.postos[i].tipo else { return };
        if *mostrou || !nova { return }
        *mostrou = desenhou;
        if !desenhou { self.postos[i].nasceu = Instant::now() }
        // só sai da frente a tela de entrada: outra pessoa que esteja usando o vídeo não é interrompida
        if let Some(t) = self.tela() { if vt().ativo as u32 == self.postos[t].vt { ir_para(vt_dela) } }
        if desenhou { self.fechar_tela() }
    }
    /// Senha aceita: a sessão começa no terminal reservado para ela.
    fn comecar(&mut self) {
        let Some(mut e) = self.entrando.take() else { return };
        let vt = e.vt;
        let vai = e.filho.stdin.take().map(|mut s| s.write_all(b"vai\n"));
        match (vai, pidfd(e.filho.id() as i32)) {
            (Some(Ok(())), Ok(fd)) => {
                diga(&format!("{} entrou no vídeo {vt}", e.login));
                lembrar(&e.login);
                let _ = File::create(JA_ENTROU);
                (self.sugerido, self.motivo) = (String::new(), String::new());
                self.postos.push(Posto { vt, tipo: Tipo::Sessao { login: e.login, mostrou: false }, pid: e.filho.id() as i32, filho: Some(e.filho), fd, nasceu: Instant::now(), encerrar: None });
            }
            _ => { let _ = e.filho.kill(); let _ = e.filho.wait(); self.motivo = "sistema".into(); if self.tela().is_some() { let s = self.estado(); self.dizer_tela(&s) } else { self.abrir_tela(1) } }
        }
    }
    fn acabou(&mut self, i: usize) {
        let mut p = self.postos.remove(i);
        let bem = p.filho.as_mut().and_then(|f| f.wait().ok()).is_none_or(|s| s.success());
        match p.tipo {
            Tipo::Tela { pronta } => {
                for c in self.clientes.iter_mut().filter(|c| c.tela) { c.fim = true }
                if let Some(e) = self.entrando.take() { let mut f = e.filho; let _ = f.kill(); let _ = f.wait(); }
                if p.encerrar.is_some() && !self.postos.is_empty() { return }
                if pronta && p.nasceu.elapsed() > Duration::from_secs(10) { self.falhas = 0; self.tentar = Some((Instant::now() + Duration::from_millis(300), p.vt)) } else { self.falhou(p.vt) }
            }
            Tipo::Sessao { login, .. } => {
                diga(&format!("{login} saiu do vídeo {}", p.vt));
                self.motivo = if !bem && p.nasceu.elapsed() < Duration::from_secs(20) { "sessao".into() } else { String::new() };
                if let Some(t) = self.tela() {
                    // não chegou a abrir: a tela de entrada, que ainda está atrás, volta e diz por quê
                    let (v, e) = (self.postos[t].vt, self.estado());
                    if vt().ativo as u32 == p.vt { ir_para(v) }
                    self.dizer_tela(&e);
                }
                // saiu alguém que não estava na frente: o vídeo dos outros fica como está
                else if vt().ativo as u32 == p.vt || self.postos.is_empty() { self.abrir_tela(p.vt) }
            }
        }
    }
    fn relogio(&mut self) {
        let agora = Instant::now();
        if self.espera.as_ref().is_some_and(|e| agora > e.prazo) { self.nao_trocou(); self.fechar_tela() }
        if let Some((_, v)) = self.tentar.filter(|t| agora >= t.0) { self.tentar = None; if self.tela().is_none() { self.abrir_tela(v) } }
        // sessão que não avisa (demorou, ou é de outra versão): passa a frente para ela mesmo assim
        let parada = |p: &Posto| matches!(p.tipo, Tipo::Sessao { mostrou: false, .. }) && p.filho.is_some() && p.nasceu.elapsed() > PRAZO_SESSAO;
        if let Some(i) = self.tela().and_then(|_| self.postos.iter().position(parada)) { self.andamento(i, true) }
        for p in &mut self.postos {
            if p.encerrar.is_some_and(|e| agora > e) { sinal(p.pid, libc::SIGKILL); matar_sessao_da_tela(); p.encerrar = Some(agora + Duration::from_secs(5)) }
            if matches!(p.tipo, Tipo::Tela { pronta: false }) && p.encerrar.is_none() && p.nasceu.elapsed() > PRAZO_TELA { diga("a tela de entrada não respondeu a tempo"); sinal(p.pid, libc::SIGTERM); p.nasceu = agora }
        }
    }
}
/// A pessoa que aparece primeiro na próxima tela de entrada.
fn lembrar(login: &str) { if std::fs::write(ULTIMO, login).is_err() { diga("não guardei quem entrou por último") } }
fn sinal(pid: i32, s: c_int) { if pid > 1 { unsafe { libc::kill(pid, s); } } }
/// Último recurso: tudo que roda com o usuário da tela (só existe para ela).
fn matar_sessao_da_tela() { let _ = Command::new("loginctl").args(["kill-user", TELA, "--signal=SIGKILL"]).stdin(Stdio::null()).stderr(Stdio::null()).status(); }

fn entrada_automatica() -> Option<Conta> {
    if Path::new(JA_ENTROU).exists() { return None }
    let t = std::fs::read_to_string(AUTOMATICA).ok()?;
    pessoa(t.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#'))?)
}

fn servir() -> Result<(), Box<dyn std::error::Error>> {
    if unsafe { libc::geteuid() } != 0 { return Err("só o serviço do sistema roda isto".into()) }
    let tela_uid = conta(TELA).ok_or("falta o usuário simba-entrada (systemd-sysusers)")?.uid;
    // Seguro: máscara e descritor locais; os programas abertos daqui voltam à máscara vazia no exec
    let sinais = unsafe {
        let mut m: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut m);
        for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] { libc::sigaddset(&mut m, s); }
        libc::sigprocmask(libc::SIG_BLOCK, &m, std::ptr::null_mut());
        let f = libc::signalfd(-1, &m, libc::SFD_CLOEXEC);
        if f < 0 { return Err(std::io::Error::last_os_error().into()) }
        OwnedFd::from_raw_fd(f)
    };
    std::fs::create_dir_all("/run/simba-entrada")?;
    std::fs::create_dir_all("/var/lib/simba")?;
    let _ = std::fs::remove_file(PORTA);
    let porta = UnixListener::bind(PORTA)?;
    // aberta a todos: quem pode o quê é decidido pelo dono do processo do outro lado
    std::fs::set_permissions(PORTA, std::fs::Permissions::from_mode(0o666))?;
    porta.set_nonblocking(true)?;
    let mut s = Servico { postos: vec![], entrando: None, clientes: vec![], sugerido: String::new(), motivo: String::new(), falhas: 0, espera: None, tentar: None, tela_uid };
    // o serviço pode ter reiniciado com gente dentro: reencontra as sessões em vez de cobri-las
    for a in abertas() { if let Ok(fd) = pidfd(a.lider) { diga(&format!("sessão de {} já aberta no vídeo {}", a.login, a.vt)); s.postos.push(Posto { vt: a.vt, tipo: Tipo::Sessao { login: a.login, mostrou: true }, pid: a.lider, filho: None, fd, nasceu: Instant::now(), encerrar: None }) } }
    if s.postos.is_empty() {
        match entrada_automatica().and_then(|c| Some((auxiliar("auto", &c.login, 1).ok()?, c.login))) {
            Some((filho, login)) => s.entrando = Some(Entrando { filho, login, vt: 1, aceito: false, saida: vec![] }),
            None => s.abrir_tela(1),
        }
    }
    loop {
        let mut l = vec![(sinais.as_raw_fd(), 'q'), (porta.as_raw_fd(), 'p')];
        l.extend(s.postos.iter().map(|p| (p.fd.as_raw_fd(), 's')));
        l.extend(s.entrando.iter().filter_map(|e| Some((e.filho.stdout.as_ref()?.as_raw_fd(), 'e'))));
        l.extend(s.clientes.iter().map(|c| (c.s.as_raw_fd(), 'c')));
        let mut pf: Vec<libc::pollfd> = l.iter().map(|(f, _)| libc::pollfd { fd: *f, events: libc::POLLIN, revents: 0 }).collect();
        let ocupado = s.espera.is_some() || s.tentar.is_some() || s.postos.iter().any(|p| p.encerrar.is_some() || matches!(p.tipo, Tipo::Tela { pronta: false } | Tipo::Sessao { mostrou: false, .. }));
        // Seguro: vetor vivo durante a chamada
        if unsafe { libc::poll(pf.as_mut_ptr(), pf.len() as _, if ocupado { 250 } else { -1 }) } < 0 { continue }
        for ((fd, t), p) in l.into_iter().zip(&pf) {
            if p.revents == 0 { continue }
            match t {
                'q' => {
                    // desligando ou parando: some só a tela de entrada; as sessões das pessoas não são deste serviço
                    s.fechar_tela();
                    if let Some(i) = s.tela() { for _ in 0..40 { if s.postos[i].filho.as_mut().is_none_or(|f| matches!(f.try_wait(), Ok(Some(_)) | Err(_))) { break } std::thread::sleep(Duration::from_millis(100)) } }
                    let _ = std::fs::remove_file(PORTA);
                    return Ok(());
                }
                'p' => while let Ok((c, _)) = porta.accept() {
                    let _ = c.set_nonblocking(true);
                    if let Some(uid) = dono(&c).filter(|_| s.clientes.len() < 32) { s.clientes.push(Cliente { s: c, uid, lido: Vec::with_capacity(4096), tela: false, fim: false }) }
                },
                's' => if let Some(i) = s.postos.iter().position(|p| p.fd.as_raw_fd() == fd) { s.acabou(i) },
                'e' => if s.entrando.as_ref().is_some_and(|e| e.filho.stdout.as_ref().is_some_and(|o| o.as_raw_fd() == fd)) { s.conferido() },
                _ => {
                    let Some(i) = s.clientes.iter().position(|c| c.s.as_raw_fd() == fd) else { continue };
                    let mut b = [0u8; 2048];
                    let c = &mut s.clientes[i];
                    match c.s.read(&mut b) { Ok(0) => c.fim = true, Ok(n) if c.lido.len() + n <= 4096 => c.lido.extend_from_slice(&b[..n]), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {} _ => c.fim = true }
                    apagar(&mut b);
                    while let Some(k) = s.clientes[i].lido.iter().position(|x| *x == b'\n') {
                        let c = &mut s.clientes[i];
                        let mut linha = c.lido[..k].to_vec();
                        let resto = c.lido.len() - k - 1;
                        c.lido.copy_within(k + 1.., 0);
                        apagar(&mut c.lido[resto..]);
                        c.lido.truncate(resto);
                        s.pedido(i, &mut linha);
                        apagar(&mut linha);
                    }
                }
            }
        }
        s.clientes.retain(|c| !c.fim);
        s.relogio();
    }
}
fn dono(s: &UnixStream) -> Option<u32> {
    // Seguro: o kernel preenche a estrutura do tamanho informado
    unsafe {
        let (mut c, mut n) = (std::mem::zeroed::<libc::ucred>(), std::mem::size_of::<libc::ucred>() as libc::socklen_t);
        (libc::getsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut c).cast(), &mut n) == 0).then_some(c.uid)
    }
}

// ── auxiliar: dono da sessão do PAM ─────────────────────────────────────────
#[repr(C)] struct Mensagem { estilo: c_int, texto: *const c_char }
#[repr(C)] struct Resposta { texto: *mut c_char, codigo: c_int }
#[repr(C)] struct Conversa { f: extern "C" fn(c_int, *mut *const Mensagem, *mut *mut Resposta, *mut c_void) -> c_int, dados: *mut c_void }
#[link(name = "pam")]
extern "C" {
    fn pam_start(servico: *const c_char, quem: *const c_char, conv: *const Conversa, h: *mut *mut c_void) -> c_int;
    fn pam_set_item(h: *mut c_void, item: c_int, v: *const c_void) -> c_int;
    fn pam_authenticate(h: *mut c_void, flags: c_int) -> c_int;
    fn pam_acct_mgmt(h: *mut c_void, flags: c_int) -> c_int;
    fn pam_setcred(h: *mut c_void, flags: c_int) -> c_int;
    fn pam_open_session(h: *mut c_void, flags: c_int) -> c_int;
    fn pam_close_session(h: *mut c_void, flags: c_int) -> c_int;
    fn pam_putenv(h: *mut c_void, v: *const c_char) -> c_int;
    fn pam_getenvlist(h: *mut c_void) -> *mut *mut c_char;
    fn pam_end(h: *mut c_void, status: c_int) -> c_int;
}
struct Dados { senha: Option<CString>, avisos: Vec<String> }
extern "C" fn conversar(n: c_int, msgs: *mut *const Mensagem, resp: *mut *mut Resposta, dados: *mut c_void) -> c_int {
    const ERRO_CONV: c_int = 19;
    if n <= 0 || n > 32 { return ERRO_CONV }
    // Seguro: o PAM garante n mensagens válidas; ele libera as respostas com free()
    unsafe {
        let d = &mut *(dados as *mut Dados);
        let r = libc::calloc(n as usize, std::mem::size_of::<Resposta>()) as *mut Resposta;
        if r.is_null() { return ERRO_CONV }
        for i in 0..n as usize {
            let m = &**msgs.add(i);
            match (m.estilo, &d.senha) {
                (1, Some(s)) => (*r.add(i)).texto = libc::strdup(s.as_ptr()),
                (1 | 2, _) => { libc::free(r.cast()); return ERRO_CONV }
                _ if !m.texto.is_null() => d.avisos.push(CStr::from_ptr(m.texto).to_string_lossy().replace(['\n', '\t'], " ")),
                _ => {}
            }
        }
        *resp = r;
    }
    0
}
static FILHO: AtomicI32 = AtomicI32::new(0);
extern "C" fn repassar(s: c_int) {
    let p = FILHO.load(Ordering::SeqCst);
    // Seguro: kill e _exit podem ser chamados de dentro de um sinal
    unsafe { if p > 0 { libc::kill(p, s); } else if p == 0 { libc::_exit(1) } }
}

fn ambiente(c: &Conta, do_pam: impl Iterator<Item = String>) -> Vec<(String, String)> {
    let mut a: Vec<(String, String)> = [("HOME", c.casa.as_str()), ("USER", &c.login), ("LOGNAME", &c.login), ("SHELL", &c.shell), ("PATH", "/usr/local/sbin:/usr/local/bin:/usr/bin")].map(|(k, v)| (k.into(), v.into())).into();
    for l in do_pam { if let Some((k, v)) = l.split_once('=') { a.retain(|x| x.0 != k); a.push((k.into(), v.into())) } }
    a
}
/// `auxiliar <senha|auto|tela> <login> <vt>`: confere, espera o "vai" e segura a sessão até ela acabar.
fn auxiliar_principal(a: &[String]) -> Result<i32, String> {
    let (Some(tipo), Some(login), Some(vt)) = (a.first(), a.get(1), a.get(2).and_then(|v| v.parse::<u32>().ok())) else { return Err("uso interno".into()) };
    if unsafe { libc::geteuid() } != 0 { return Err("só o serviço do sistema roda isto".into()) }
    // Seguro: sem outras linhas de execução; ninguém lê a senha pela memória de um processo caído nem por ptrace
    unsafe {
        libc::prctl(libc::PR_SET_DUMPABLE, 0);
        libc::prctl(libc::PR_SET_NAME, c"simba-entrada".as_ptr());
        libc::setsid();
        for s in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] { libc::signal(s, repassar as *const () as libc::sighandler_t); }
    }
    let tela = tipo == "tela";
    let c = if tela { conta(login) } else { pessoa(login) }.ok_or("conta desconhecida")?;
    let mut entrada = std::io::BufReader::with_capacity(4096, std::io::stdin());
    let senha = if tipo == "senha" {
        let mut b = Vec::with_capacity(4096);
        entrada.read_until(b'\n', &mut b).map_err(|e| e.to_string())?;
        if b.last() == Some(&b'\n') { b.pop(); }
        let s = CString::new(b.as_slice());
        apagar(&mut b);
        Some(s.map_err(|_| "senha inválida")?)
    } else { None };
    let servico = match tipo.as_str() { "senha" => c"simba-entrada", "auto" => c"simba-entrada-auto", "tela" => c"simba-entrada-tela", _ => return Err("uso interno".into()) };
    let (quem, tty) = (CString::new(c.login.as_str()).unwrap(), CString::new(format!("tty{vt}")).unwrap());
    let responder = |s: &str| { if !tela { println!("{s}"); let _ = std::io::stdout().flush(); } };
    let mut d = Dados { senha, avisos: vec![] };
    let conv = Conversa { f: conversar, dados: (&raw mut d).cast() };
    let mut h = std::ptr::null_mut();
    // Seguro: conv, d e os textos vivem até o pam_end, no fim desta função
    unsafe {
        if pam_start(servico.as_ptr(), quem.as_ptr(), &conv, &mut h) != 0 { responder("erro\tsistema"); return Err("o PAM não abriu".into()) }
        pam_set_item(h, 3, tty.as_ptr().cast());
        let r = pam_authenticate(h, 0);
        if let Some(s) = d.senha.take() { apagar(&mut s.into_bytes()) }
        let (r, tipo_erro) = if r != 0 { (r, "senha") } else { (pam_acct_mgmt(h, 0), "conta") };
        if r != 0 { responder(&format!("erro\t{tipo_erro}\t{}", d.avisos.join(" "))); pam_end(h, r); return Ok(1) }
    }
    responder("ok");
    if !tela {
        let mut v = String::new();
        let _ = entrada.read_line(&mut v);
        if v != "vai\n" { unsafe { pam_end(h, 0); } return Ok(1) }
    }
    // Seguro: terminal próprio desta sessão; os descritores ficam abertos enquanto ela existir
    let terminal = unsafe {
        let arq = CString::new(format!("/dev/tty{vt}")).unwrap();
        let t = libc::open(arq.as_ptr(), libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC);
        if t < 0 { pam_end(h, 0); return Err(format!("não abri o vídeo {vt}: {}", std::io::Error::last_os_error())) }
        libc::ioctl(t, libc::TIOCSCTTY, 1);
        // sem eco nem cursor: nada digitado entre uma tela e outra aparece
        let mut m: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(t, &mut m) == 0 { m.c_lflag &= !(libc::ECHO | libc::ISIG | libc::ICANON); libc::tcsetattr(t, libc::TCSAFLUSH, &m); }
        let limpar = b"\x1b[?25l\x1b[2J\x1b[H";
        libc::write(t, limpar.as_ptr().cast(), limpar.len());
        // modo gráfico desde já: o console em texto não pinta de preto por cima da imagem que está no monitor
        libc::ioctl(t, KDSETMODE, KD_GRAPHICS);
        // com a tela de entrada à vista, quem escolhe a hora de trocar de vídeo é a própria sessão
        if tipo != "senha" {
            libc::ioctl(t, VT_ACTIVATE, vt as libc::c_ulong);
            libc::alarm(10);
            libc::ioctl(t, VT_WAITACTIVE, vt as libc::c_ulong);
            libc::alarm(0);
        }
        for v in ["XDG_SEAT=seat0".into(), format!("XDG_VTNR={vt}"), format!("XDG_SESSION_CLASS={}", if tela { "greeter" } else { "user" }), "XDG_SESSION_TYPE=wayland".into(), "XDG_SESSION_DESKTOP=Simba".into()] {
            pam_putenv(h, CString::new(v).unwrap().as_ptr());
        }
        libc::initgroups(quem.as_ptr(), c.gid);
        pam_setcred(h, 2);
        let r = pam_open_session(h, 0);
        if r != 0 { libc::ioctl(t, KDSETMODE, KD_TEXT); pam_setcred(h, 4); pam_end(h, r); return Err(format!("o PAM não abriu a sessão de {} ({r}): {}", c.login, d.avisos.join("; "))) }
        t
    };
    let do_pam = unsafe {
        let l = pam_getenvlist(h);
        let mut v = vec![];
        let mut i = 0;
        while !l.is_null() && !(*l.add(i)).is_null() { v.push(CStr::from_ptr(*l.add(i)).to_string_lossy().into_owned()); i += 1 }
        v
    };
    let mut p = Command::new(format!("{PASTA}/{}", if tela { "tela" } else { "sessao" }));
    if !tela { p.arg("/usr/lib/simba/sessao/iniciar"); }
    let erro_padrao = unsafe { libc::fcntl(2, libc::F_DUPFD_CLOEXEC, 3) };
    p.env_clear().envs(ambiente(&c, do_pam.into_iter())).stdin(Stdio::null());
    if erro_padrao >= 0 { p.stdout(unsafe { Stdio::from_raw_fd(erro_padrao) }); }
    let (uid, gid, casa) = (c.uid, c.gid, CString::new(c.casa.as_str()).unwrap_or_default());
    // Seguro: processo de uma linha só; larga os poderes antes de abrir o programa e desiste se não conseguir
    unsafe {
        p.pre_exec(move || {
            if libc::initgroups(quem.as_ptr(), gid) != 0 || libc::setgid(gid) != 0 || libc::setuid(uid) != 0 || libc::setuid(0) == 0 { return Err(std::io::Error::from_raw_os_error(libc::EPERM)) }
            if libc::chdir(casa.as_ptr()) != 0 { libc::chdir(c"/".as_ptr()); }
            Ok(())
        });
    }
    let r = match p.spawn() {
        Ok(mut f) => { FILHO.store(f.id() as i32, Ordering::SeqCst); let r = f.wait(); FILHO.store(-1, Ordering::SeqCst); r.ok().and_then(|s| s.code()).unwrap_or(1) }
        Err(e) => { diga(&format!("não abri a sessão: {e}")); 1 }
    };
    unsafe { libc::ioctl(terminal, KDSETMODE, KD_TEXT); pam_close_session(h, 0); pam_setcred(h, 4); pam_end(h, 0); }
    Ok(r)
}

// ── pedido de troca ─────────────────────────────────────────────────────────
fn trocar(login: &str) -> Result<(), String> {
    let mut s = UnixStream::connect(PORTA).map_err(|e| format!("a tela de entrada não está rodando ({e})"))?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
    writeln!(s, "trocar\t{}", login.replace(['\n', '\t'], "")).map_err(|e| e.to_string())?;
    let mut r = String::new();
    std::io::BufReader::new(s).read_line(&mut r).map_err(|e| e.to_string())?;
    if r.trim() == "ok" { Ok(()) } else { Err(format!("a troca não aconteceu ({})", r.trim().replace('\t', " "))) }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let r = match a.first().map(String::as_str) {
        Some("servir") => servir().map(|_| 0).map_err(|e| e.to_string()),
        Some("auxiliar") => auxiliar_principal(&a[1..]),
        Some("trocar") => trocar(a.get(1).map_or("", |s| s)).map(|_| 0),
        _ => { eprintln!("uso: simba-entrada servir | trocar [login]"); Ok(2) }
    };
    std::process::exit(r.unwrap_or_else(|e| { diga(&e); 1 }))
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn so_area_de_trabalho_conta_como_aberta() {
        let t = "USER=ana\nCLASS=user\nSEAT=seat0\nTYPE=wayland\nSTATE=online\nVTNR=7\nLEADER=812\n";
        assert_eq!(aberta(t), Some(Aberta { login: "ana".into(), vt: 7, lider: 812 }));
        for (de, para) in [("=user", "=greeter"), ("wayland", "tty"), ("seat0", ""), ("VTNR=7", "VTNR=0"), ("online", "closing")] { assert_eq!(aberta(&t.replace(de, para)), None, "{para}") }
    }
    #[test]
    fn contas_de_servico_nao_entram() {
        assert!(conta("root").is_some() && pessoa("root").is_none() && pessoa("nobody").is_none() && pessoa("não existe").is_none());
    }
    #[test]
    fn ambiente_do_pam_vence() {
        let c = Conta { login: "ana".into(), uid: 1000, gid: 1000, casa: "/home/ana".into(), shell: "/bin/bash".into() };
        let a = ambiente(&c, ["PATH=/x".to_string(), "XDG_VTNR=1".into(), "lixo".into()].into_iter());
        assert_eq!(a.iter().filter(|x| x.0 == "PATH").map(|x| x.1.as_str()).collect::<Vec<_>>(), ["/x"]);
        assert!(a.contains(&("HOME".into(), "/home/ana".into())) && a.contains(&("XDG_VTNR".into(), "1".into())));
    }
}
