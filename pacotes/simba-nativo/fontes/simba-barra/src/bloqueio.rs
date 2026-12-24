//! Tela de bloqueio, em processo próprio: se a barra cair a tela segue bloqueada, e se este
//! processo cair o compositor continua bloqueado e o vigia abre outro.
//! `bloquear` → `bloqueio-vigia` (reabre) → `bloqueio` (desenha e confere a senha pelo PAM).

use crate::{dados::{self, soltar, t}, digital, escala::px, tela::*};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData},
    delegate_dispatch2, delegate_registry,
    output::{OutputHandler, OutputState},
    reexports::{
        calloop::{channel, timer::{TimeoutAction, Timer}, EventLoop, LoopHandle},
        calloop_wayland_source::WaylandSource,
        client::{globals::registry_queue_init, protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface}, Connection, QueueHandle},
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers}, pointer::{cursor_shape::CursorShapeManager, PointerEvent, PointerEventKind, PointerHandler}, Capability, SeatHandler, SeatState},
    session_lock::{SessionLock, SessionLockHandler, SessionLockState, SessionLockSurface, SessionLockSurfaceConfigure},
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use std::{ffi::{c_char, c_int, c_void, CStr, CString}, io::{BufRead, Read, Write}, os::unix::net::{UnixListener, UnixStream}, path::PathBuf, process::Command, sync::{atomic::{AtomicBool, Ordering}, Mutex}, time::{Duration, Instant, SystemTime}};

const SERVICO: &str = "simba-lock-password";
const APAGA: Duration = Duration::from_secs(5);
/// O compositor confirmou: nada da sessão aparece nem recebe teclas.
static SEGURO: AtomicBool = AtomicBool::new(false);
const LETRA: &str = "Adwaita Sans";
/// Sem mexer nem digitar nada: volta para o relógio.
const CORTINA: Duration = Duration::from_secs(30);
const VIRADA: f32 = 0.32;
const ENERGIA: [(char, &str, &str); 3] = [('\u{F04B2}', "Suspender", "suspend"), ('\u{F0425}', "Desligar", "poweroff"), ('\u{F0709}', "Reiniciar", "reboot")];
/// Quanto tempo “não reconhecida” fica na tela.
const SEGURA: Duration = Duration::from_millis(1800);

fn soquete() -> PathBuf { PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or("/tmp".into())).join("simba-bloqueio.sock") }
/// Pasta das regras do PAM. A de teste só existe no programa de depuração, nunca no instalado.
pub fn pasta_pam() -> PathBuf {
    #[cfg(debug_assertions)]
    if let Some(p) = std::env::var_os("SIMBA_TESTE_PAM") { return p.into() }
    "/etc/pam.d".into()
}

/// Existe quando o reconhecimento facial está ligado (`simba-setup-security-face`).
pub fn rosto_ativo() -> PathBuf {
    #[cfg(debug_assertions)]
    if let Some(p) = std::env::var_os("SIMBA_TESTE_PAM") { return PathBuf::from(p).join("rosto-ativo") }
    "/etc/simba/rosto-ativo".into()
}

/// O mesmo que o `simba-shell lock status` responde: os scripts de suspender leem isto.
pub fn estado() -> String {
    let mut s = String::new();
    if let Ok(mut c) = UnixStream::connect(soquete()) {
        let _ = c.set_read_timeout(Some(Duration::from_millis(400)));
        let _ = c.read_to_string(&mut s);
        if s.is_empty() { s = r#"{"locked":true,"requested":true,"secure":false}"#.into() }
    }
    if s.is_empty() { r#"{"locked":false,"requested":false,"secure":false}"#.into() } else { s }
}
pub fn bloquear() -> &'static str {
    if !pasta_pam().join(SERVICO).is_file() { return "missing-pam" }
    if UnixStream::connect(soquete()).is_ok() { return "ok" }
    let Ok(eu) = std::env::current_exe() else { return "failed" };
    // Num escopo só dele: o serviço que bloqueia antes de suspender acaba logo e o systemd leva junto tudo que
    // nasceu lá dentro. Sem systemd, ou se ele não responder em 2 s, abre direto; repetido, o segundo desiste.
    soltar(&["sh", "-c", r#"timeout 2 systemctl --user is-active -q basic.target && systemd-run --user --scope --quiet --collect --slice=session.slice -- "$0" bloqueio-vigia || exec "$0" bloqueio-vigia"#, eu.to_string_lossy().as_ref()]);
    "ok"
}
pub fn vigia() {
    let Ok(eu) = std::env::current_exe() else { return };
    loop {
        match Command::new(&eu).arg("bloqueio").status().map(|s| s.code()) {
            Ok(Some(0 | 3 | 4)) | Err(_) => return,
            _ => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

// ── senha ───────────────────────────────────────────────────────────────────
#[repr(C)] struct Mensagem { estilo: c_int, texto: *const c_char }
#[repr(C)] struct Resposta { texto: *mut c_char, codigo: c_int }
#[repr(C)] struct Conversa { f: extern "C" fn(c_int, *mut *const Mensagem, *mut *mut Resposta, *mut c_void) -> c_int, dados: *mut c_void }
#[link(name = "pam")]
extern "C" {
    fn pam_start(servico: *const c_char, quem: *const c_char, conv: *const Conversa, h: *mut *mut c_void) -> c_int;
    #[cfg(debug_assertions)]
    fn pam_start_confdir(servico: *const c_char, quem: *const c_char, conv: *const Conversa, pasta: *const c_char, h: *mut *mut c_void) -> c_int;
    fn pam_authenticate(h: *mut c_void, flags: c_int) -> c_int;
    fn pam_end(h: *mut c_void, status: c_int) -> c_int;
}
/// Sem senha (digital, rosto) nenhuma pergunta é respondida; `ao_vivo` recebe os recados na hora.
struct Dados { senha: Option<CString>, avisos: Vec<String>, ao_vivo: Option<std::fs::File> }
/// O PAM pergunta, isto responde: perguntas escondidas recebem a senha, recados são guardados.
extern "C" fn conversar(n: c_int, msgs: *mut *const Mensagem, resp: *mut *mut Resposta, dados: *mut c_void) -> c_int {
    const ERRO_CONV: c_int = 19;
    const ESCONDIDA: c_int = 1;
    if n <= 0 || n > 32 { return ERRO_CONV }
    // Seguro: o PAM garante n mensagens válidas; ele libera as respostas com free()
    unsafe {
        let d = &mut *(dados as *mut Dados);
        let r = libc::calloc(n as usize, std::mem::size_of::<Resposta>()) as *mut Resposta;
        if r.is_null() { return ERRO_CONV }
        for i in 0..n as usize {
            let m = &**msgs.add(i);
            if let Some(s) = d.senha.as_ref().filter(|_| m.estilo == ESCONDIDA) { (*r.add(i)).texto = libc::strdup(s.as_ptr()) }
            else if m.estilo <= 2 && d.senha.is_none() { libc::free(r.cast()); return ERRO_CONV }
            else if m.estilo > 2 && !m.texto.is_null() {
                let s = CStr::from_ptr(m.texto).to_string_lossy().replace('\n', " ");
                if let Some(f) = &mut d.ao_vivo { let _ = writeln!(f, "M {s}"); }
                d.avisos.push(s);
            }
        }
        *resp = r;
    }
    0
}
pub fn usuario() -> Option<CString> {
    // Seguro: o ponteiro só é lido aqui, antes de outra chamada
    unsafe { let p = libc::getpwuid(libc::getuid()); if p.is_null() { return None } Some(CStr::from_ptr((*p).pw_name).to_owned()) }
}
/// Ok = o serviço do PAM aceitou. Err traz o recado do sistema, se houver (conta travada por tentativas demais).
pub fn autenticar(servico: &str, senha: Option<CString>, ao_vivo: Option<std::fs::File>) -> Result<(), String> {
    let (Some(quem), Ok(servico)) = (usuario(), CString::new(servico)) else { return Err(String::new()) };
    #[cfg(debug_assertions)]
    let pasta = CString::new(pasta_pam().to_string_lossy().as_bytes()).map_err(|_| String::new())?;
    let mut d = Dados { senha, avisos: vec![], ao_vivo };
    let conv = Conversa { f: conversar, dados: (&mut d as *mut Dados).cast() };
    // Seguro: conv e d vivem até o pam_end
    let r = unsafe {
        let mut h = std::ptr::null_mut();
        #[cfg(not(debug_assertions))]
        let r = pam_start(servico.as_ptr(), quem.as_ptr(), &conv, &mut h);
        #[cfg(debug_assertions)]
        let r = if std::env::var_os("SIMBA_TESTE_PAM").is_some() { pam_start_confdir(servico.as_ptr(), quem.as_ptr(), &conv, pasta.as_ptr(), &mut h) } else { pam_start(servico.as_ptr(), quem.as_ptr(), &conv, &mut h) };
        if r == 0 { let r = pam_authenticate(h, 0); pam_end(h, r); r } else { r }
    };
    let mut b = d.senha.take().map(CString::into_bytes).unwrap_or_default();
    // Seguro: escreve só dentro do vetor; volátil para o compilador não pular a limpeza
    for x in &mut b { unsafe { std::ptr::write_volatile(x, 0) } }
    if r == 0 { Ok(()) } else { Err(d.avisos.join(" ")) }
}
fn conferir(senha: String) -> Result<(), String> { autenticar(SERVICO, Some(CString::new(senha).map_err(|_| String::new())?), None) }

// ── tela ────────────────────────────────────────────────────────────────────
enum Msg { Linha(String), Acordou, Digital(digital::Aviso), Pessoas(Vec<Pessoa>), Trocou(Option<i32>), Senha(Result<(), String>), Fundo(u32, u32, String, Option<(tiny_skia::Pixmap, tiny_skia::Pixmap)>) }
struct Sup { vista: crate::escala::Vista, saida: wl_output::WlOutput, s: SessionLockSurface, w: u32, h: u32, esc: f32, pool: Option<SlotPool>, fundo: Option<tiny_skia::Pixmap>, nitido: Option<tiny_skia::Pixmap>, sujo: bool, esperando: bool, zonas: Vec<(Ret, Toque)> }
/// Outra conta da máquina (`simba-usuarios listar`).
#[derive(Clone)]
struct Pessoa { login: String, nome: String, atual: bool, foto: String }
#[derive(Clone, PartialEq, Debug)]
enum Toque { Conta(String), Entrar, Senha, Energia, Fazer(usize), Opcoes, Jeito(bool) }
/// O estado da biometria para `bloqueio-estado`.
static DIGITAL: Mutex<&str> = Mutex::new("");
struct Bloqueio {
    /// Tela de entrada: o serviço `simba-entrada` do outro lado; no bloqueio não há.
    porta: Option<UnixStream>, quem: String, abertas: Vec<String>, avisou: bool, indo: bool, formas: Option<CursorShapeManager>, entrou_mouse: u32,
    /// O fundo animado está desenhando atrás desta tela (o compositor mostra só ele): nada de papel parado por cima.
    vivo: bool,
    /// Na tela de entrada não há área de trabalho: quem abre o fundo animado da pessoa é ela.
    animador: Option<(std::process::Child, String)>,
    laco: LoopHandle<'static, Bloqueio>, digital: Option<(digital::Jeito, digital::Estado)>, segura: Option<Instant>,
    pessoas: Vec<Pessoa>, outra: Option<String>, trocando: bool, aviso_troca: String, mouse: Option<(wl_surface::WlSurface, (f32, f32))>,
    fina: crate::escala::Fina,
    registro: RegistryState, assentos: SeatState, saidas: OutputState, shm: Shm, comp: CompositorState, qh: QueueHandle<Bloqueio>, con: Connection,
    trava: Option<SessionLock>, sups: Vec<Sup>, teclado: Option<wl_keyboard::WlKeyboard>, ponteiro: Option<wl_pointer::WlPointer>, mods: Modifiers,
    letras: &'static Letras, finas: &'static Letras, imagens: Imagens,
    /// Cortina com o relógio (falso) ou foto, nome e senha (verdadeiro), e desde quando.
    login: bool, virou: Option<Instant>, energia: bool, opcoes: bool, pela_digital: bool, nome: String, tx: channel::Sender<Msg>,
    senha: String, conferindo: bool, erro: String, falhas: u32, mexeu: SystemTime, apagada: bool, fim: Option<i32>,
}

pub fn rodar() -> i32 {
    if !pasta_pam().join(SERVICO).is_file() { eprintln!("simba-bloqueio: falta /etc/pam.d/{SERVICO}"); return 4 }
    match abrir(None) { Ok(c) => c, Err(e) => { eprintln!("simba-bloqueio: {e}"); 4 } }
}
/// `simba-barra entrada`: a mesma tela, antes de haver sessão. Quem confere a senha é o serviço; daqui ela só sai pelo soquete dele.
pub fn entrada() -> i32 {
    #[cfg(debug_assertions)]
    let porta = std::env::var("SIMBA_TESTE_PORTA").unwrap_or(PORTA.into());
    #[cfg(not(debug_assertions))]
    let porta = PORTA;
    match UnixStream::connect(porta).map_err(Into::into).and_then(|s| abrir(Some(s))) { Ok(c) => c, Err(e) => { eprintln!("simba-barra entrada: {e}"); 4 } }
}
const PORTA: &str = "/run/simba-entrada/porta";
fn abrir(porta: Option<UnixStream>) -> Result<i32, Box<dyn std::error::Error>> {
    // ninguém lê a senha pela memória de um processo caído nem por ptrace
    unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0) };
    let con = Connection::connect_to_env()?;
    let (globais, fila) = registry_queue_init::<Bloqueio>(&con)?;
    let qh = fila.handle();
    let mut laco: EventLoop<'static, Bloqueio> = EventLoop::try_new()?;
    WaylandSource::new(con.clone(), fila).insert(laco.handle())?;
    let (tx, rx) = channel::channel();
    laco.handle().insert_source(rx, |e, _, b: &mut Bloqueio| if let channel::Event::Msg(m) = e { b.receber(m) })?;
    let entrada = porta.is_some();
    let mut b = Bloqueio {
        porta, quem: String::new(), abertas: vec![], avisou: false, indo: false, formas: CursorShapeManager::bind(&globais, &qh).ok(), entrou_mouse: 0,
        vivo: false, animador: None,
        laco: laco.handle(), digital: None, segura: None, pessoas: vec![], outra: None, trocando: false, aviso_troca: String::new(), mouse: None,
        fina: crate::escala::Fina::nova(&globais, &qh),
        registro: RegistryState::new(&globais), assentos: SeatState::new(&globais, &qh), saidas: OutputState::new(&globais, &qh),
        shm: Shm::bind(&globais, &qh)?, comp: CompositorState::bind(&globais, &qh)?, qh: qh.clone(), con,
        trava: None, sups: vec![], teclado: None, ponteiro: None, mods: Modifiers::default(),
        letras: Box::leak(Box::new(Letras::abrir(LETRA))), finas: Box::leak(Box::new(Letras::finas(LETRA))), imagens: Imagens::default(),
        login: false, virou: None, energia: false, opcoes: false, pela_digital: false, nome: if entrada { String::new() } else { nome_exibido() }, tx,
        senha: String::with_capacity(256), conferindo: false, erro: String::new(), falhas: 0, mexeu: SystemTime::now(), apagada: false, fim: None,
    };
    let t = b.tx.clone();
    if let Some(p) = &mut b.porta {
        let (l, tx) = (std::io::BufReader::new(p.try_clone()?), b.tx.clone());
        writeln!(p, "ola")?;
        std::thread::spawn(move || { for l in l.lines().map_while(Result::ok) { if tx.send(Msg::Linha(l)).is_err() { return } } let _ = tx.send(Msg::Linha("fim".into())); });
    }
    std::thread::spawn(move || while esperar_acordar() { if t.send(Msg::Acordou).is_err() { return } });
    b.trava = Some(SessionLockState::new(&globais, &qh).lock(&qh)?);
    if !entrada { let _ = std::fs::remove_file(soquete()); }
    if let Ok(l) = if entrada { Err(std::io::ErrorKind::Other.into()) } else { UnixListener::bind(soquete()) } {
        std::thread::spawn(move || for mut c in l.incoming().flatten() { let _ = write!(c, r#"{{"locked":true,"requested":true,"secure":{},"fingerprint":"{}"}}"#, SEGURO.load(Ordering::SeqCst), DIGITAL.lock().map(|d| *d).unwrap_or("")); });
    }
    laco.handle().insert_source(Timer::from_duration(APAGA), |_, _, b: &mut Bloqueio| TimeoutAction::ToDuration(b.descansar()))?;
    laco.handle().insert_source(Timer::from_duration(ate_o_minuto()), |_, _, b: &mut Bloqueio| { if !b.login { b.sujar() } TimeoutAction::ToDuration(ate_o_minuto()) })?;
    while b.fim.is_none() { laco.dispatch(None, &mut b)?; b.pintar() }
    if !entrada { let _ = std::fs::remove_file(soquete()); }
    Ok(b.fim.unwrap_or(0))
}

/// Dorme até o computador voltar da suspensão: o kernel cancela este relógio quando a hora dá um salto.
fn esperar_acordar() -> bool {
    // Seguro: descritor próprio, fechado aqui mesmo, e buffer do tamanho que o timerfd escreve
    unsafe {
        let fd = libc::timerfd_create(libc::CLOCK_REALTIME, libc::TFD_CLOEXEC);
        if fd < 0 { return false }
        let mut t: libc::itimerspec = std::mem::zeroed();
        t.it_value.tv_sec = 1 << 40;
        let mut n = 0u64;
        let ok = libc::timerfd_settime(fd, libc::TFD_TIMER_ABSTIME | libc::TFD_TIMER_CANCEL_ON_SET, &t, std::ptr::null_mut()) == 0
            && libc::read(fd, (&raw mut n).cast(), 8) < 0 && *libc::__errno_location() == libc::ECANCELED;
        libc::close(fd);
        ok
    }
}

impl Bloqueio {
    /// Apaga a tela 5 s depois da última tecla ou movimento; o compositor reacende sozinho.
    fn descansar(&mut self) -> Duration {
        let parado = self.mexeu.elapsed().unwrap_or_default();
        // a animação caiu: volta o papel parado
        if self.animador.as_mut().is_some_and(|a| a.0.try_wait().ok().flatten().is_some()) { (self.animador, self.vivo) = (None, false); self.sujar() }
        if self.login && self.senha.is_empty() && !self.conferindo && parado >= CORTINA { self.baixar() }
        if self.apagada || self.conferindo || self.porta.is_some() { return APAGA }
        if parado < APAGA { return APAGA - parado + Duration::from_millis(20) }
        // relógio que pulou: o computador acabou de voltar da suspensão, então recomeça a contagem
        if parado > APAGA + Duration::from_secs(2) { self.mexeu = SystemTime::now(); return APAGA }
        self.apagada = true;
        soltar(&["sh", "-c", "simba-brightness-keyboard off; simba-brightness-display off"]);
        APAGA
    }
    fn mexer(&mut self) {
        self.mexeu = SystemTime::now();
        if std::mem::take(&mut self.apagada) { soltar(&["simba-system-wake"]) }
    }
    fn levantar(&mut self) { if !self.login { (self.login, self.virou) = (true, Some(Instant::now())); self.sujar() } }
    fn baixar(&mut self) {
        self.escolher(None);
        (self.energia, self.opcoes, self.pela_digital) = (false, false, false);
        if self.login { (self.login, self.virou) = (false, Some(Instant::now())); self.sujar() }
    }
    fn sujar(&mut self) { for s in &mut self.sups { s.sujo = true } }
    fn limpar(&mut self) {
        // Seguro: zeros são UTF-8 válido
        unsafe { for x in self.senha.as_bytes_mut() { std::ptr::write_volatile(x, 0) } }
        self.senha.clear();
    }
    /// O que está na tela é também o que `bloqueio-estado` conta.
    fn mostrar_digital(&mut self, j: digital::Jeito, e: digital::Estado) {
        if let Ok(mut d) = DIGITAL.lock() { *d = e.nome() }
        self.digital = Some((j, e));
    }
    /// Só dois caminhos chegam aqui: o PAM aceitou a senha ou a leitura de digital/rosto valeu.
    fn destravar(&mut self) {
        if let Some(t) = self.trava.take() { t.unlock() }
        let _ = self.con.roundtrip();
        soltar(&["simba-system-wake"]);
        self.fim = Some(0);
    }
    fn receber(&mut self, m: Msg) {
        match m {
            Msg::Linha(l) => self.do_servico(&l),
            // tampa aberta: mostra onde digitar a senha, sem esperar uma tecla
            Msg::Acordou => { self.apagada = true; self.mexer() }
            Msg::Senha(Ok(())) => self.destravar(),
            // só com a tela já segura: é quando a leitura começa
            Msg::Digital(digital::Aviso::Certa) => if SEGURO.load(Ordering::SeqCst) { self.destravar() },
            Msg::Digital(digital::Aviso::Estado(j, e)) => {
                if e == digital::Estado::Errada {
                    self.segura = Some(Instant::now());
                    self.levantar();
                    self.mexer();
                } else if let Some(falta) = self.segura.and_then(|q| SEGURA.checked_sub(q.elapsed())) {
                    // o leitor já pede outra vez, mas o erro fica o bastante para ser lido
                    let _ = self.laco.insert_source(Timer::from_duration(falta), move |_, _, b: &mut Bloqueio| {
                        if b.segura.is_some_and(|q| q.elapsed() >= SEGURA) { b.segura = None; b.mostrar_digital(j, e); b.sujar() }
                        TimeoutAction::Drop
                    });
                    return;
                }
                self.mostrar_digital(j, e);
            }
            Msg::Pessoas(v) => self.pessoas = v,
            Msg::Trocou(c) => {
                self.trocando = false;
                self.aviso_troca = match c { Some(0) => String::new(), Some(3) => t("Para trocar de usuário, reinicie o computador uma vez. Depois disso a troca funciona direto daqui."), _ => t("Não foi possível abrir a tela de entrada. Tente de novo.") };
            }
            Msg::Senha(Err(e)) => {
                self.conferindo = false;
                self.falhas += 1;
                self.levantar();
                let travada = ["locked", "bloquead", "travad"].iter().any(|p| e.to_lowercase().contains(p));
                self.erro = if travada { t("Muitas tentativas. Aguarde 2 minutos") } else { t("A senha está incorreta. Tente novamente.") };
                self.mexer();
            }
            Msg::Fundo(w, h, de, p) => if de == self.fundo_de() { for s in self.sups.iter_mut().filter(|s| (px(s.w, s.esc) as u32, px(s.h, s.esc) as u32) == (w, h)) { if let Some((n, d)) = &p { (s.nitido, s.fundo) = (Some(n.clone()), Some(d.clone())) } } },
        }
        self.sujar();
    }
    fn cobrir(&mut self, o: wl_output::WlOutput) {
        let Some(t) = &self.trava else { return };
        if !SEGURO.load(Ordering::SeqCst) || self.sups.iter().any(|s| s.saida == o) { return }
        let esc = self.saidas.info(&o).map_or(1, |i| i.scale_factor).max(1) as f32;
        let s = t.create_lock_surface(self.comp.create_surface(&self.qh), &o, &self.qh);
        let vista = self.fina.vista(s.wl_surface(), &self.qh);
        self.sups.push(Sup { vista, saida: o, s, w: 0, h: 0, esc, pool: None, fundo: None, nitido: None, sujo: false, esperando: false, zonas: vec![] });
    }
    fn pintar(&mut self) {
        // 0 = cortina, 1 = entrada; no meio, uma vira a outra
        let k = self.virou.map_or(1.0, |v| (v.elapsed().as_secs_f32() / VIRADA).min(1.0));
        let k = 1.0 - (1.0 - k).powi(3);
        let e = if self.login { k } else { 1.0 - k };
        let andando = self.virou.is_some() && k < 1.0;
        for i in 0..self.sups.len() {
            let s = &self.sups[i];
            if !(s.sujo || andando) || s.esperando || s.w == 0 { continue }
            let (w, h) = (px(s.w, s.esc), px(s.h, s.esc));
            let vidro = if self.vivo { tiny_skia::Pixmap::new(w as u32, h as u32) } else { None };
            let Some(mut pm) = (match (vidro.as_ref().or(s.nitido.as_ref()), &s.fundo) {
                (Some(n), _) if e <= 0.0 => Some(n.clone()),
                (_, Some(d)) if e >= 1.0 => Some(d.clone()),
                (Some(n), Some(d)) => { let mut p = n.clone(); fundir(&mut p, d, e); Some(p) }
                _ => vidro.clone(),
            }).or_else(|| tiny_skia::Pixmap::new(w as u32, h as u32).map(|mut p| { p.fill(tiny_skia::Color::from_rgba8(16, 20, 24, 255)); p })) else { continue };
            let mut zonas = vec![];
            let mut imagens = std::mem::take(&mut self.imagens);
            let mouse = self.mouse.as_ref().filter(|m| s.s.wl_surface() == &m.0).map(|m| m.1);
            let mut t = Tela { pm, esc: s.esc, letras: self.letras, imagens: &mut imagens, corte: None };
            let tam = (s.w as f32, s.h as f32);
            if e < 1.0 && !self.indo { self.cortina(&mut t, tam, 1.0 - e) }
            if e > 0.0 { self.entrada(&mut t, tam, e, mouse, &mut zonas) }
            pm = t.pm;
            self.imagens = imagens;
            let s = &mut self.sups[i];
            s.zonas = if self.login { zonas } else { vec![] };
            if s.pool.is_none() { s.pool = SlotPool::new((w * h * 4) as usize, &self.shm).ok() }
            let Some(p) = &mut s.pool else { continue };
            let Ok((b, tela)) = p.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { continue };
            copiar(tela, pm.data());
            let ws = s.s.wl_surface();
            s.vista.aplicar(ws, s.w, s.h, s.esc);
            ws.damage_buffer(0, 0, w, h);
            ws.frame(&self.qh, FrameCallbackData(ws.clone()));
            if b.attach_to(ws).is_err() { continue }
            ws.commit();
            // andando: o próximo quadro sai assim que este aparecer
            (s.sujo, s.esperando) = (andando, true);
        }
        if !andando { self.virou = None }
    }
    /// O papel de parede com a hora e a data grandes no canto de baixo; sobe e some ao entrar.
    fn cortina(&self, t: &mut Tela, (w, h): (f32, f32), op: f32) {
        let sobe = (1.0 - op) * h * 0.06;
        let (hora, data) = ((h * 0.125).clamp(72.0, 160.0).round(), (h * 0.042).clamp(26.0, 52.0).round());
        let a = dados::agora();
        let x = (w * 0.026).round();
        let baixo = h - (h * 0.1).round() - sobe;
        t.letras = self.finas;
        sombreado(t, &dia_por_extenso(&a), data, ret(x + (h * 0.004).round(), baixo - data * 1.3, w - 2.0 * x, data * 1.3), Al::Esq, op);
        sombreado(t, &format!("{:02}:{:02}", a.tm_hour, a.tm_min), hora, ret(x, baixo - data * 1.3 - hora * 1.17, w - 2.0 * x, hora * 1.2), Al::Esq, op);
        t.letras = self.letras;
    }
    /// Foto, nome e senha no meio; contas à esquerda e energia à direita, embaixo.
    fn entrada(&self, t: &mut Tela, (w, h): (f32, f32), op: f32, mouse: Option<(f32, f32)>, zonas: &mut Vec<(Ret, Toque)>) {
        let b = |a: f32| Cor(255, 255, 255, 255).alfa(a * op);
        let sobre = |r: &Ret| mouse.is_some_and(|m| r.tem(m));
        let escura = Cor(27, 27, 27, 255).alfa(op);
        let outra = self.outra.as_ref().and_then(|l| self.pessoas.iter().find(|p| p.login == *l));
        let bio = self.digital.filter(|_| outra.is_none());
        let pela_digital = self.pela_digital && bio.is_some();
        let (foto, nome) = ((h * 0.18).clamp(140.0, 200.0).round(), (h * 0.035).clamp(28.0, 40.0).round());
        let (v1, v2) = ((h * 0.028).round(), (h * 0.03).round());
        let alto = foto + v1 + nome * 1.25 + v2 + 36.0;
        let mut y = ((h - alto) / 2.0 - h * 0.03 + 30.0 * (1.0 - op)).round();
        let meio = |y: f32, lw: f32, lh: f32| ret(((w - lw) / 2.0).round(), y, lw, lh);

        let r = meio(y, foto, foto);
        match outra {
            Some(p) => if !t.redonda_com(&p.foto, r, op) {
                t.caixa(r, foto / 2.0, b(0.16));
                t.letras = self.finas;
                t.texto(&inicial(&p.nome), (foto * 0.42).round(), false, b(1.0), r, Al::Meio);
                t.letras = self.letras;
            }
            None => if !t.redonda_com(&self.rosto(), r, op) {
                t.caixa(r, foto / 2.0, b(0.16));
                t.imagem("/usr/share/simba-apps/marca-pixel/retrato-288.png", r.dentro((foto * 0.21).round()), op);
            },
        }
        y += foto + v1;
        sombreado(t, outra.map_or(&self.nome, |p| &p.nome), nome, ret(20.0, y, w - 40.0, nome * 1.25), Al::Meio, op);
        y = (y + nome * 1.25 + v2).round();

        let c = meio(y, (w * 0.2).clamp(280.0, 340.0).round(), 36.0);
        if outra.is_some() {
            let s = dados::t(if self.trocando { "Abrindo…" } else { "Entrar" });
            let r = meio(y, (t.letras.largura(&s, 15.0, false) + 48.0).max(120.0).round(), 36.0);
            t.caixa(r, 4.0, b(if sobre(&r) { 0.28 } else { 0.2 }));
            t.borda(r, 4.0, b(0.35));
            t.texto(&s, 15.0, false, b(1.0), r, Al::Meio);
            zonas.push((r, Toque::Entrar));
            y += 50.0;
        } else if pela_digital {
            if let Some((j, _)) = bio { t.simbolo(j.glifo(), 40.0, b(1.0), meio(y, 60.0, 44.0)) }
            y += 58.0;
        } else {
            t.caixa(c, 4.0, b(0.92));
            t.borda(c, 4.0, if self.erro.is_empty() { b(0.9) } else { Cor(255, 153, 164, 255).alfa(op) });
            let ir = ret(c.dir() - 35.0, c.y + 1.0, 34.0, 34.0);
            if sobre(&ir) { t.caixa(ir, 3.0, Cor(0, 0, 0, 255).alfa(0.1 * op)) }
            t.simbolo(if self.conferindo { '\u{F051F}' } else { '\u{F0054}' }, 18.0, escura, ir);
            zonas.push((ir, Toque::Senha));
            let dentro = ret(c.x + 10.0, c.y, c.w - 52.0, c.h);
            let n = self.senha.chars().count();
            let apagado = Cor(95, 95, 95, 255).alfa(op);
            if n == 0 || self.conferindo {
                t.texto(&dados::t(if self.conferindo && self.porta.is_some() { "Entrando…" } else if self.conferindo { "Verificando…" } else { "Senha" }), 15.0, false, apagado, dentro, Al::Esq);
                if let Some((j, _)) = bio.filter(|_| !self.conferindo) { t.simbolo(j.glifo(), 18.0, apagado, ret(ir.x - 30.0, c.y, 24.0, c.h)) }
                if !self.conferindo { t.caixa(ret(dentro.x - 1.0, c.y + 9.0, 1.0, 18.0), 0.0, escura) }
            } else {
                // senha maior que o campo: ficam à vista os últimos, e toda tecla continua dando sinal
                let (d, passo) = (8.0f32, 11.0f32);
                let cabem = ((dentro.w - 4.0) / passo) as usize;
                for i in 0..n.min(cabem) { t.caixa(ret(dentro.x + i as f32 * passo, c.y + (c.h - d) / 2.0, d, d), d / 2.0, escura) }
                t.caixa(ret(dentro.x + n.min(cabem) as f32 * passo + 1.0, c.y + 9.0, 1.0, 18.0), 0.0, escura);
            }
            y += 50.0;
        }

        let mut aviso = |t: &mut Tela, s: &str, px: f32| for l in self.letras.quebrar(s, px, 420.0, 3) { sombreado(t, &l, px, ret(20.0, y, w - 40.0, 22.0), Al::Meio, op); y += 24.0 };
        if outra.is_some() { if !self.aviso_troca.is_empty() { aviso(t, &self.aviso_troca, 14.0) } }
        else if !self.erro.is_empty() { aviso(t, &self.erro, 15.0) }
        if let Some((j, e)) = bio.filter(|b| pela_digital || b.1 != digital::Estado::Pronta) { aviso(t, &e.texto(j), 15.0) }
        if self.mods.caps_lock && outra.is_none() { aviso(t, &dados::t("Caps Lock ligado"), 14.0) }
        if let Some((j, _)) = bio {
            let s = dados::t("Opções de entrada");
            let r = meio(y + 2.0, (t.letras.largura(&s, 14.0, false) + 24.0).round(), 28.0);
            sombreado(t, &s, 14.0, r, Al::Meio, if sobre(&r) { op } else { op * 0.85 });
            zonas.push((r, Toque::Opcoes));
            if self.opcoes {
                for (i, (g, d)) in [('\u{F0306}', false), (j.glifo(), true)].into_iter().enumerate() {
                    let r = ret((w / 2.0 - 45.0 + i as f32 * 50.0).round(), r.baixo() + 8.0, 40.0, 40.0);
                    let sel = d == pela_digital;
                    t.caixa(r, 4.0, b(if sel { 0.28 } else if sobre(&r) { 0.16 } else { 0.08 }));
                    if sel { t.borda(r, 4.0, b(0.6)) }
                    t.simbolo(g, 20.0, b(1.0), r);
                    zonas.push((r, Toque::Jeito(d)));
                }
            }
        }

        if self.pessoas.len() > 1 {
            for (i, p) in self.pessoas.iter().enumerate() {
                let nome = if p.atual { &self.nome } else { &p.nome };
                let r = ret(22.0, h - 22.0 - 56.0 * (self.pessoas.len() - i) as f32 + 4.0, (t.letras.largura(nome, 15.0, false) + 74.0).clamp(230.0, 420.0), 52.0);
                if if p.atual { outra.is_none() } else { self.outra.as_deref() == Some(p.login.as_str()) } { t.caixa(r, 6.0, b(0.2)) } else if sobre(&r) { t.caixa(r, 6.0, b(0.1)) }
                let c = ret(r.x + 10.0, r.y + 9.0, 34.0, 34.0);
                if !t.redonda_com(&p.foto, c, op) {
                    t.caixa(c, 17.0, b(0.22));
                    t.texto(&inicial(nome), 16.0, false, b(1.0), c, Al::Meio);
                }
                sombreado(t, nome, 15.0, ret(r.x + 56.0, r.y, r.w - 66.0, r.h), Al::Esq, op);
                zonas.push((r, Toque::Conta(p.login.clone())));
            }
        }

        let r = ret(w - 28.0 - 44.0, h - 26.0 - 44.0, 44.0, 44.0);
        if self.energia || sobre(&r) { t.caixa(r, 6.0, b(0.15)) }
        t.simbolo('\u{F0425}', 24.0, b(1.0), r);
        zonas.push((r, Toque::Energia));
        if self.energia {
            let m = ret(w - 20.0 - 190.0, r.y - 8.0 - 126.0, 190.0, 126.0);
            t.caixa(m, 8.0, Cor(33, 33, 33, 255).alfa(0.96 * op));
            t.borda(m, 8.0, b(0.12));
            for (i, (g, s, _)) in ENERGIA.iter().enumerate() {
                let r = ret(m.x + 6.0, m.y + 6.0 + 38.0 * i as f32, m.w - 12.0, 38.0);
                if sobre(&r) { t.caixa(r, 5.0, b(0.1)) }
                t.simbolo(*g, 16.0, b(1.0), ret(r.x + 10.0, r.y, 20.0, r.h));
                t.texto(&dados::t(s), 14.0, false, b(1.0), ret(r.x + 42.0, r.y, r.w - 50.0, r.h), Al::Esq);
                zonas.insert(0, (r, Toque::Fazer(i)));
            }
        }
    }
    fn tecla(&mut self, e: KeyEvent) {
        if self.indo { return }
        self.mexer();
        if !self.login {
            // na cortina qualquer tecla levanta; letra já entra na senha
            self.levantar();
            if matches!(e.keysym, Keysym::Return | Keysym::KP_Enter | Keysym::Escape | Keysym::space) { return }
        }
        if e.keysym == Keysym::Escape && self.energia { self.energia = false; return self.sujar() }
        if self.outra.is_some() {
            match e.keysym { Keysym::Return | Keysym::KP_Enter => self.entrar(), Keysym::Escape => self.escolher(None), _ => {} }
            return self.sujar();
        }
        if self.conferindo { return }
        match e.keysym {
            Keysym::Return | Keysym::KP_Enter => if self.senha.is_empty() { self.pela_digital = false } else { self.mandar_senha() },
            Keysym::Escape => if self.senha.is_empty() { self.baixar() } else { self.limpar() },
            Keysym::u | Keysym::U if self.mods.ctrl => self.limpar(),
            Keysym::BackSpace => { self.senha.pop(); }
            _ => if let Some(s) = e.utf8.filter(|s| !s.is_empty() && !s.chars().any(char::is_control) && !self.mods.ctrl && !self.mods.alt && !self.mods.logo) {
                // sem realocar: a memória antiga ficaria com pedaços da senha
                if self.senha.len() + s.len() <= self.senha.capacity() { self.senha.push_str(&s); self.erro.clear(); self.pela_digital = false }
            },
        }
        self.sujar();
    }
}

/// Texto branco com sombra curta: lê-se sobre qualquer papel de parede.
fn sombreado(t: &mut Tela, s: &str, px: f32, r: Ret, al: Al, op: f32) {
    let d = (px / 28.0).max(1.0);
    for (dx, dy, a) in [(0.0, d, 0.3), (0.0, 2.0 * d, 0.14), (-d, d, 0.12), (d, d, 0.12)] { t.texto(s, px, false, Cor(0, 0, 0, 255).alfa(a * op), ret(r.x + dx, r.y + dy, r.w, r.h), al); }
    t.texto(s, px, false, Cor(255, 255, 255, 255).alfa(op), r, al);
}
/// `a` vira `b` na medida `k` (0 a 1).
fn fundir(a: &mut tiny_skia::Pixmap, b: &tiny_skia::Pixmap, k: f32) {
    let k = (k * 256.0) as u32;
    for (x, y) in a.data_mut().iter_mut().zip(b.data()) { *x = ((*x as u32 * (256 - k) + *y as u32 * k) >> 8) as u8 }
}
fn inicial(s: &str) -> String { s.chars().next().unwrap_or('?').to_uppercase().to_string() }
fn rosto() -> String { dados::casa().join(".face").to_string_lossy().into_owned() }
fn dia_por_extenso(a: &libc::tm) -> String {
    let (d, m) = (dados::dia_nome(a.tm_wday as usize), dados::mes_nome(a.tm_mon as usize));
    if dados::portugues() { format!("{d}, {} de {m}", a.tm_mday) } else { format!("{d}, {m} {}", a.tm_mday) }
}
fn ate_o_minuto() -> Duration { Duration::from_millis((60 - dados::agora().tm_sec.clamp(0, 59)) as u64 * 1000 + 50) }
/// O nome da conta do Simba; sem ela, o do sistema; sem ele, o login.
pub fn nome_exibido() -> String {
    let conta = std::fs::read_to_string(dados::casa().join(".config/conta/config.json")).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).and_then(|v| v["nome"].as_str().map(str::to_string));
    let login = usuario().map(|u| u.to_string_lossy().into_owned()).unwrap_or_default();
    // Seguro: só lê o registro que a libc devolve, ainda sem outras linhas de execução
    let sistema = || unsafe { let p = libc::getpwuid(libc::getuid()); (!p.is_null() && !(*p).pw_gecos.is_null()).then(|| CStr::from_ptr((*p).pw_gecos).to_string_lossy().split(',').next().unwrap_or("").trim().to_string()) };
    conta.filter(|n| !n.is_empty()).or_else(|| sistema().filter(|n| !n.is_empty())).unwrap_or_else(|| inicial(&login) + login.get(1..).unwrap_or(""))
}

// ── troca de pessoa: esta sessão continua bloqueada; quem entra digita a própria senha na tela de entrada ──
impl Bloqueio {
    fn pedir(&mut self, s: &str) -> bool { self.porta.as_mut().is_some_and(|p| p.write_all(s.as_bytes()).is_ok()) }
    /// O que o `simba-entrada` conta: quem tem sessão aberta, o resultado da senha, quem deve aparecer primeiro.
    fn do_servico(&mut self, l: &str) {
        let c: Vec<&str> = l.split('\t').collect();
        let campo = |i: usize| c.get(i).copied().unwrap_or("");
        if self.indo && matches!(campo(0), "estado" | "erro") { (self.indo, self.conferindo) = (false, false); self.levantar(); self.mostrar_mouse() }
        match campo(0) {
            "estado" => {
                self.abertas = campo(2).split(',').filter(|s| !s.is_empty()).map(String::from).collect();
                self.pessoas = contas();
                let ha = |l: &str| self.pessoas.iter().any(|p| p.login == l);
                let q = [campo(1), &self.quem, campo(3)].into_iter().find(|l| ha(l)).map(String::from).or(self.pessoas.first().map(|p| p.login.clone())).unwrap_or_default();
                let mudou = q != self.quem || self.outra.is_some() != self.abertas.contains(&q);
                if mudou { self.escolher_conta(&q) }
                if !campo(1).is_empty() { self.levantar() }
                match campo(4) { "sessao" => self.recusar(t("A área de trabalho não abriu. Tente de novo.")), "sistema" => self.recusar(t("Não foi possível entrar. Tente de novo.")), _ => {} }
            }
            // aceita: tudo some e fica só o papel de parede, o mesmo que a área de trabalho vai mostrar no lugar desta tela
            "ok" => {
                (self.indo, self.login, self.virou) = (true, false, Some(Instant::now()));
                (self.energia, self.opcoes) = (false, false);
                self.esconder_mouse();
            }
            "erro" => match campo(1) {
                "senha" => self.receber(Msg::Senha(Err(campo(2).into()))),
                "conta" => self.recusar(if campo(2).is_empty() { t("Esta conta não pode entrar agora.") } else { format!("{} {}", t("Esta conta não pode entrar agora."), campo(2)) }),
                _ => self.recusar(t("Não foi possível entrar. Tente de novo.")),
            },
            "fim" => self.fim = Some(1),
            _ => {}
        }
    }
    /// A seta do mouse também sai: a área de trabalho traz a dela.
    fn esconder_mouse(&self) { if let Some(p) = &self.ponteiro { p.set_cursor(self.entrou_mouse, None, 0, 0) } }
    fn mostrar_mouse(&self) {
        if let (Some(p), Some(f)) = (&self.ponteiro, &self.formas) { let d = f.get_shape_device(p, &self.qh); d.set_shape(self.entrou_mouse, smithay_client_toolkit::reexports::protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape::Default); d.destroy() }
    }
    fn recusar(&mut self, s: String) { (self.conferindo, self.trocando, self.erro) = (false, false, s); self.levantar(); self.mexer() }
    fn escolher_conta(&mut self, l: &str) {
        if self.conferindo { return }
        self.escolher(self.abertas.iter().any(|a| a == l).then(|| l.into()));
        self.trocando = false;
        self.quem = l.into();
        for p in &mut self.pessoas { p.atual = p.login == l }
        self.nome = self.pessoas.iter().find(|p| p.atual).map_or(l.into(), |p| p.nome.clone());
        for i in 0..self.sups.len() { self.pedir_fundo(i) }
        self.animar_entrada();
    }
    /// Abre (ou troca) o fundo animado da pessoa escolhida atrás da tela de entrada.
    fn animar_entrada(&mut self) {
        if self.porta.is_none() { return }
        let cena = std::fs::read_to_string(format!("{PUBLICO}/{}.cena", self.quem)).unwrap_or_default();
        let cena = cena.trim();
        // o arquivo é público: só passa adiante um nome simples
        let cena = if cena.len() < 40 && cena.starts_with(|c: char| c.is_ascii_lowercase()) && cena.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') { cena } else { "" };
        if self.animador.as_ref().map_or("", |a| &a.1) == cena { return }
        if let Some((mut c, _)) = self.animador.take() { let _ = c.kill(); let _ = c.wait(); }
        if std::mem::take(&mut self.vivo) { self.sujar() }
        if cena.is_empty() { return }
        use std::os::unix::process::CommandExt;
        let mut c = Command::new("simba-fundo");
        c.args(["cena", cena, "--junto"]).stdin(std::process::Stdio::null());
        // Seguro: só uma chamada simples do sistema entre fork e exec
        unsafe { c.pre_exec(|| { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM); Ok(()) }); }
        let Ok(c) = c.spawn() else { return };
        self.animador = Some((c, cena.into()));
        // o papel parado só sai quando a animação já está desenhada
        let (qual, desde, mut viu) = (cena.to_string(), Instant::now(), None::<Instant>);
        let _ = self.laco.insert_source(Timer::from_duration(Duration::from_millis(200)), move |_, _, b: &mut Bloqueio| {
            if b.animador.as_ref().is_none_or(|a| a.1 != qual) || desde.elapsed() > Duration::from_secs(15) { return TimeoutAction::Drop }
            if viu.is_none() && fundo_animando() { viu = Some(Instant::now()) }
            if viu.is_some_and(|v| v.elapsed() > Duration::from_millis(500)) { b.vivo = true; b.sujar(); return TimeoutAction::Drop }
            TimeoutAction::ToDuration(Duration::from_millis(200))
        });
    }
    fn rosto(&self) -> String { if self.porta.is_some() { format!("{PUBLICO}/{}.foto", self.quem) } else { rosto() } }
    /// De onde sai o papel de parede: o da pessoa escolhida, ou o do Simba.
    fn fundo_de(&self) -> String {
        if self.porta.is_none() { return papel().unwrap_or_default() }
        [format!("{PUBLICO}/{}.fundo", self.quem), "/etc/simba/entrada-fundo".into(), "/usr/share/backgrounds/simba/aurora-escura.jpg".into()].into_iter().find(|p| std::path::Path::new(p).is_file()).unwrap_or_default()
    }
    fn pedir_fundo(&self, i: usize) {
        let (x, tx, de) = (&self.sups[i], self.tx.clone(), self.fundo_de());
        if x.w == 0 || self.porta.is_some() && self.quem.is_empty() { return }
        let (w, h) = (px(x.w, x.esc) as u32, px(x.h, x.esc) as u32);
        std::thread::spawn(move || { let f = fundo(&de, w, h); let _ = tx.send(Msg::Fundo(w, h, de, f)); });
    }
    fn mandar_senha(&mut self) {
        if self.senha.is_empty() || self.conferindo { return }
        self.erro.clear();
        self.conferindo = true;
        if self.porta.is_some() {
            let mut m = format!("entrar\t{}\t{}\n", self.quem, self.senha);
            let foi = self.pedir(&m);
            // Seguro: zeros são UTF-8 válido
            unsafe { for x in m.as_bytes_mut() { std::ptr::write_volatile(x, 0) } }
            if !foi { self.fim = Some(1) }
            return self.limpar();
        }
        let (s, tx) = (self.senha.clone(), self.tx.clone());
        self.limpar();
        std::thread::spawn(move || { let _ = tx.send(Msg::Senha(conferir(s))); });
    }
    fn escolher(&mut self, l: Option<String>) {
        self.limpar();
        self.erro.clear();
        self.aviso_troca.clear();
        self.outra = l;
    }
    fn entrar(&mut self) {
        let Some(l) = self.outra.clone().filter(|_| !self.trocando) else { return };
        self.trocando = true;
        self.aviso_troca.clear();
        if self.porta.is_some() { self.pedir(&format!("ativar\t{l}\n")); return }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let r = Command::new("simba-usuarios").args(["trocar", &l]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).status();
            let _ = tx.send(Msg::Trocou(r.ok().and_then(|s| s.code())));
        });
    }
    fn tocar(&mut self, z: Toque) {
        match z { Toque::Conta(l) if self.porta.is_some() => self.escolher_conta(&l),
            Toque::Conta(l) => { let l = self.pessoas.iter().find(|p| p.login == l && !p.atual).map(|p| p.login.clone()); self.escolher(l) } Toque::Entrar => self.entrar(), Toque::Senha => self.mandar_senha(),
            Toque::Energia => { self.energia = !self.energia; return self.sujar() }
            Toque::Fazer(i) if self.porta.is_some() => { self.pedir(["suspender\n", "desligar\n", "reiniciar\n"][i]); }
            Toque::Fazer(i) => soltar(&["systemctl", ENERGIA[i].2]),
            Toque::Opcoes => self.opcoes = !self.opcoes,
            Toque::Jeito(d) => self.pela_digital = d,
        }
        self.energia = false;
        self.sujar();
    }
    fn zona_em(&self, m: &Option<(wl_surface::WlSurface, (f32, f32))>) -> Option<Toque> {
        let (s, p) = m.as_ref()?;
        self.sups.iter().find(|x| x.s.wl_surface() == s)?.zonas.iter().find(|z| z.0.tem(*p)).map(|z| z.1.clone())
    }
}
/// Papel de parede, foto e nome que cada pessoa publica para a tela de entrada (`simba-usuarios publicar`).
const PUBLICO: &str = "/var/lib/simba/entrada";
/// As pessoas desta máquina, direto do sistema: antes de alguém entrar não há outro lugar para perguntar.
fn publicar(nome: &str) {
    let Some(p) = papel() else { return };
    soltar(&["simba-usuarios", "publicar", &p, nome]);
    if let Some(l) = usuario() { publicar_cena(&PathBuf::from(PUBLICO), &l.to_string_lossy(), &cena_de(&p)) }
}
/// O fundo animado que vem com o Simba, pelo nome da capa. Vídeo da pessoa não: a tela de entrada não lê a casa dela.
fn cena_de(papel: &str) -> String { papel.rsplit('/').next().and_then(|n| n.strip_prefix("animado-")?.strip_suffix(".png")).unwrap_or("").to_string() }
fn publicar_cena(pasta: &std::path::Path, login: &str, cena: &str) {
    let (arq, novo) = (pasta.join(format!("{login}.cena")), pasta.join(format!(".{login}.cena.{}", std::process::id())));
    if cena.is_empty() { let _ = std::fs::remove_file(arq); return }
    if std::fs::write(&novo, cena).and_then(|_| std::fs::rename(&novo, &arq)).is_err() { let _ = std::fs::remove_file(&novo); }
}
/// O `simba-fundo` está desenhando neste compositor.
fn fundo_animando() -> bool { crate::compositor::pedir("j/layers").contains("\"simba-fundo\"") }
/// Trocou o papel de parede depois da última vez: a próxima tela de entrada já mostra o novo.
pub fn publicar_se_mudou() {
    let quando = |p: &std::path::Path| std::fs::symlink_metadata(p).and_then(|m| m.modified()).ok();
    let Some(login) = usuario().map(|u| u.to_string_lossy().into_owned()) else { return };
    let (de, para) = (quando(&dados::estado().join("simba/current/background")), quando(&PathBuf::from(format!("{PUBLICO}/{login}.fundo"))));
    let cena = std::fs::read_to_string(format!("{PUBLICO}/{login}.cena")).unwrap_or_default();
    let foto = |p: String| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let outra_foto = foto(rosto()) > foto(format!("{PUBLICO}/{login}.foto"));
    if de.is_some() && (de > para || outra_foto || papel().is_some_and(|p| cena_de(&p) != cena.trim())) { publicar(&nome_exibido()) }
}
fn contas() -> Vec<Pessoa> { contas_de(&std::fs::read_to_string("/etc/passwd").unwrap_or_default(), |l| std::fs::read_to_string(format!("{PUBLICO}/{l}.nome")).unwrap_or_default()) }
fn contas_de(t: &str, publicado: impl Fn(&str) -> String) -> Vec<Pessoa> {
    t.lines().filter_map(|l| {
        let c: Vec<&str> = l.split(':').collect();
        let uid: u32 = c.get(2)?.parse().ok()?;
        if !(1000..60000).contains(&uid) || c.get(6).is_none_or(|s| s.ends_with("nologin") || s.ends_with("/false")) { return None }
        let (login, real) = (c[0].to_string(), c[4].split(',').next().unwrap_or("").trim().to_string());
        let nome = [publicado(&login).trim().to_string(), real].into_iter().find(|n| !n.is_empty()).unwrap_or_else(|| inicial(&login) + login.get(1..).unwrap_or(""));
        Some(Pessoa { foto: format!("{PUBLICO}/{login}.foto"), login, nome, atual: false })
    }).collect()
}
fn pessoas() -> Vec<Pessoa> {
    let v: serde_json::Value = serde_json::from_str(&dados::saida(&["simba-usuarios", "listar"])).unwrap_or_default();
    let s = |p: &serde_json::Value, k: &str| p[k].as_str().unwrap_or("").to_string();
    // o login vai como argumento: nada que pareça opção
    v.as_array().into_iter().flatten().map(|p| Pessoa { login: s(p, "login"), nome: Some(s(p, "nome")).filter(|n| !n.is_empty()).unwrap_or(s(p, "login")), atual: p["atual"] == true, foto: if p["atual"] == true { rosto() } else { format!("{PUBLICO}/{}.foto", s(p, "login")) } })
        .filter(|p| !p.login.is_empty() && !p.login.starts_with('-')).collect()
}
fn papel() -> Option<String> { Some(std::fs::canonicalize(dados::estado().join("simba/current/background")).ok()?.to_string_lossy().into_owned()) }
/// Papel de parede atual, nítido e desfocado: reduz, suaviza e amplia (o olho não vê a diferença e custa pouco).
fn fundo(de: &str, w: u32, h: u32) -> Option<(tiny_skia::Pixmap, tiny_skia::Pixmap)> {
    let nitido = cobrir(de, w, h)?;
    let p = esticar(&nitido, (w / 8).max(8), (h / 8).max(8), 0.0)?;
    let (pw, ph) = (p.width() as i32, p.height() as i32);
    let mut a = p.data().to_vec();
    for _ in 0..2 {
        for (dx, dy) in [(1, 0), (0, 1)] {
            let o = a.clone();
            for y in 0..ph { for x in 0..pw { for k in 0..4 {
                let s: u32 = (-2..=2).map(|d| o[(((y + d * dy).clamp(0, ph - 1) * pw + (x + d * dx).clamp(0, pw - 1)) * 4 + k) as usize] as u32).sum();
                a[((y * pw + x) * 4 + k) as usize] = (s / 5) as u8;
            } } }
        }
    }
    let p = tiny_skia::Pixmap::from_vec(a, tiny_skia::IntSize::from_wh(pw as u32, ph as u32)?)?;
    let mut r = tiny_skia::Pixmap::new(w, h)?;
    r.fill(tiny_skia::Color::BLACK);
    // sobra um tiquinho para fora: a borda da ampliação não escurece os cantos
    let (ex, ey) = (w as f32 / (pw - 2) as f32, h as f32 / (ph - 2) as f32);
    r.draw_pixmap(0, 0, p.as_ref(), &tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() }, tiny_skia::Transform::from_scale(ex, ey).post_translate(-ex, -ey), None);
    Some((nitido, r))
}

impl SessionLockHandler for Bloqueio {
    fn locked(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) {
        if !SEGURO.swap(true, Ordering::SeqCst) && self.porta.is_none() {
            // a área de trabalho já anima o fundo: a tela de bloqueio só deixa ver
            self.vivo = papel().is_some_and(|p| crate::area::e_animado(&p)) && fundo_animando();
            // a digital corre ao lado da senha, em outro processo; nada daqui espera por ela
            let tx = self.tx.clone();
            digital::vigiar(move |a| tx.send(Msg::Digital(a)).is_ok());
            let tx = self.tx.clone();
            let nome = self.nome.clone();
            std::thread::spawn(move || {
                let _ = tx.send(Msg::Pessoas(pessoas()));
                // a tela de entrada mostra o mesmo papel de parede, foto e nome
                publicar(&nome)
            });
        }
        for o in self.saidas.outputs().collect::<Vec<_>>() { self.cobrir(o) }
    }
    /// Recusado: outra tela de bloqueio já cuida disso.
    fn finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) { self.fim = Some(3) }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, s: SessionLockSurface, c: SessionLockSurfaceConfigure, _: u32) {
        let Some(x) = self.sups.iter_mut().find(|x| x.s.wl_surface() == s.wl_surface()) else { return };
        if (x.w, x.h) != c.new_size {
            (x.w, x.h) = c.new_size;
            (x.pool, x.fundo, x.nitido) = (None, None, None);
            (x.sujo, x.esperando) = (true, false);
            if let Some(i) = self.sups.iter().position(|x| x.s.wl_surface() == s.wl_surface()) { self.pedir_fundo(i) }
            return;
        }
        (x.sujo, x.esperando) = (true, false);
    }
}
impl crate::escala::ComEscala for Bloqueio {
    fn escala(&mut self, s: &wl_surface::WlSurface, n: f32) {
        let Some(x) = self.sups.iter_mut().find(|x| x.s.wl_surface() == s && x.esc != n) else { return };
        (x.esc, x.pool, x.fundo, x.nitido, x.sujo) = (n, None, None, None, true);
        if let Some(i) = self.sups.iter().position(|x| x.s.wl_surface() == s) { self.pedir_fundo(i) }
    }
}
impl CompositorHandler for Bloqueio {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, s: &wl_surface::WlSurface, _: u32) {
        for x in &mut self.sups { if x.s.wl_surface() == s { x.esperando = false } }
        // já apareceu de verdade no monitor: só agora o serviço conta esta tela como aberta
        if !self.avisou { self.avisou = true; self.pedir("pronta\n"); }
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}
impl OutputHandler for Bloqueio {
    fn output_state(&mut self) -> &mut OutputState { &mut self.saidas }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, o: wl_output::WlOutput) { self.cobrir(o) }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, o: wl_output::WlOutput) { self.sups.retain(|s| s.saida != o) }
}
impl SeatHandler for Bloqueio {
    fn seat_state(&mut self) -> &mut SeatState { &mut self.assentos }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, s: wl_seat::WlSeat, c: Capability) {
        if c == Capability::Keyboard && self.teclado.is_none() { self.teclado = self.assentos.get_keyboard(qh, &s, None).ok() }
        if c == Capability::Pointer && self.ponteiro.is_none() { self.ponteiro = self.assentos.get_pointer(qh, &s).ok() }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, c: Capability) {
        if c == Capability::Keyboard { if let Some(k) = self.teclado.take() { k.release() } }
        if c == Capability::Pointer { if let Some(p) = self.ponteiro.take() { p.release() } }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}
impl KeyboardHandler for Bloqueio {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32, _: &[u32], _: &[Keysym]) {}
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32) {}
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, e: KeyEvent) { self.tecla(e) }
    fn repeat_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, e: KeyEvent) { if e.keysym == Keysym::BackSpace { self.tecla(e) } }
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, m: Modifiers, _: RawModifiers, _: u32) { self.mods = m; self.sujar() }
}
impl PointerHandler for Bloqueio {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, ev: &[PointerEvent]) {
        // entrar na tela não é gesto da pessoa: só movimento e clique contam
        if ev.iter().any(|e| matches!(e.kind, PointerEventKind::Motion { .. } | PointerEventKind::Press { .. })) { self.mexer() }
        for e in ev {
            if let PointerEventKind::Enter { serial } = e.kind { self.entrou_mouse = serial }
            if self.indo { self.esconder_mouse(); continue }
            let antes = self.zona_em(&self.mouse);
            self.mouse = (!matches!(e.kind, PointerEventKind::Leave { .. })).then(|| (e.surface.clone(), (e.position.0 as f32, e.position.1 as f32)));
            let z = self.zona_em(&self.mouse);
            if z != antes { self.sujar() }
            match (&e.kind, z) {
                (PointerEventKind::Press { .. } | PointerEventKind::Axis { .. }, _) if !self.login => { self.mexer(); self.levantar() }
                (PointerEventKind::Press { button: 0x110, .. }, Some(z)) => self.tocar(z),
                (PointerEventKind::Press { .. }, _) if self.energia => { self.energia = false; self.sujar() }
                _ => {}
            }
        }
    }
}
impl ShmHandler for Bloqueio { fn shm_state(&mut self) -> &mut Shm { &mut self.shm } }
impl ProvidesRegistryState for Bloqueio { fn registry(&mut self) -> &mut RegistryState { &mut self.registro } registry_handlers![OutputState, SeatState]; }
delegate_registry!(Bloqueio);
delegate_dispatch2!(Bloqueio);

#[cfg(test)]
mod testes {
    #[test]
    fn so_pessoas_na_lista() {
        let t = "root:x:0:0::/root:/bin/bash\nana:x:1000:1000:Ana Lima,,,:/home/ana:/bin/bash\nbia:x:1001:1001::/home/bia:/usr/bin/fish\nserv:x:1002:1002::/:/usr/bin/nologin\nnobody:x:65534:65534::/:/usr/bin/nologin\nruim";
        let l = super::contas_de(t, |l| if l == "bia" { "Bia do Google\n".into() } else { String::new() });
        assert_eq!(l.iter().map(|p| (p.login.as_str(), p.nome.as_str())).collect::<Vec<_>>(), [("ana", "Ana Lima"), ("bia", "Bia do Google")]);
    }
    #[test]
    fn cena_do_papel() {
        use super::{cena_de, publicar_cena};
        assert_eq!(cena_de("/usr/share/backgrounds/simba/animado-lago-pier.png"), "lago-pier");
        assert_eq!(cena_de("/home/x/ferias.video.png"), "");
        assert_eq!(cena_de("/x/aurora.jpg"), "");
        let d = std::env::temp_dir().join(format!("simba-cena-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        publicar_cena(&d, "ana", "lago-pier");
        assert_eq!(std::fs::read_to_string(d.join("ana.cena")).unwrap(), "lago-pier");
        publicar_cena(&d, "ana", "");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&d);
    }
    /// A foto da conta é `~/.face`: sem extensão, começando por ponto e às vezes um atalho.
    #[test]
    fn foto_da_conta_abre() {
        let dir = std::env::temp_dir().join(format!("simba-rosto-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let jpg = std::process::Command::new("magick").args(["-size", "64x64", "xc:red"]).arg(format!("jpg:{}", dir.join("foto.jpg").display())).status();
        if !jpg.is_ok_and(|s| s.success()) { return }
        std::os::unix::fs::symlink(dir.join("foto.jpg"), dir.join(".face")).unwrap();
        std::fs::copy(dir.join("foto.jpg"), dir.join("ana.foto")).unwrap();
        for n in ["foto.jpg", "ana.foto", ".face"] {
            let p = crate::tela::carregar(dir.join(n).to_str().unwrap(), 20).expect(n);
            assert!(p.pixel(10, 10).unwrap().red() > 200, "{n} saiu vazia");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn foto_de_fundo_carrega_e_desfoca() {
        let dir = std::env::temp_dir().join(format!("simba-foto-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut p = tiny_skia::Pixmap::new(200, 100).unwrap();
        p.fill(tiny_skia::Color::from_rgba8(200, 100, 50, 255));
        p.save_png(dir.join("com espaço & acento.png")).unwrap();
        let f = crate::tela::foto(dir.join("com espaço & acento.png").to_str().unwrap(), 20, 12).expect("carregar");
        std::fs::remove_dir_all(&dir).unwrap();
        let c = f.pixel(10, 6).unwrap();
        assert!((c.red() as i32 - 200).abs() < 4 && (c.blue() as i32 - 50).abs() < 4 && c.alpha() == 255, "{c:?}");
    }
}
