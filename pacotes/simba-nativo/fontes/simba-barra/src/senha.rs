//! Pedido de senha do sistema (polkit): "Autorizar a execução de …".
//! O agente mora na barra e só escuta o polkit; a cada pedido abre `simba-barra senha-janela`,
//! um processo curto que desenha o cartão e conversa com o auxiliar do polkit. A senha
//! nunca passa pela barra nem fica num processo que continua vivo.

use crate::{dados::{self, t}, digital::{self, Estado, Jeito}, janela::*, tela::*, ui::*};
use smithay_client_toolkit::{
    reexports::{
        calloop::{channel, timer::{TimeoutAction, Timer}, EventLoop},
        calloop_wayland_source::WaylandSource,
        client::{globals::registry_queue_init, protocol::{wl_output, wl_surface}, Connection},
    },
    seat::{keyboard::{KeyEvent, Keysym}, pointer::PointerEvent},
    shell::{wlr_layer::{Anchor, KeyboardInteractivity, Layer}, WaylandSurface},
};
use std::{collections::HashMap, io::{BufRead, BufReader, Read, Write}, os::unix::net::UnixStream, sync::{Arc, Mutex}, time::{Duration, Instant}};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

const CAMINHO: &str = "/org/simba/PolkitAgent";
const POLKIT: &str = "org.freedesktop.PolicyKit1";

/// Testes (só no programa de depuração): pasta com o barramento falso e o auxiliar falso.
fn teste() -> Option<std::path::PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(p) = std::env::var_os("SIMBA_TESTE_POLKIT") { return Some(p.into()) }
    None
}
fn auxiliar() -> std::path::PathBuf { teste().map_or("/run/polkit/agent-helper.socket".into(), |p| p.join("auxiliar.sock")) }

/// O polkit pede digital ou rosto antes da senha? (com a tampa fechada o leitor não está ao alcance)
fn biometria() -> Option<Jeito> {
    let p = teste().map_or("/etc/pam.d/polkit-1".into(), |p| p.join("polkit-1"));
    let tampa = || std::fs::read_dir("/proc/acpi/button/lid").into_iter().flatten().flatten().any(|d| std::fs::read_to_string(d.path().join("state")).is_ok_and(|s| s.contains("closed")));
    let j = biometria_no_pam(&std::fs::read_to_string(p).unwrap_or_default())?;
    (teste().is_some() || !tampa()).then_some(j)
}
fn biometria_no_pam(s: &str) -> Option<Jeito> {
    s.lines().map(str::trim).filter(|l| l.trim_start_matches('-').starts_with("auth")).find_map(|l| if l.contains("pam_howdy.so") || l.contains("howdy/pam.py") { Some(Jeito::Rosto) } else { l.contains("pam_fprintd.so").then_some(Jeito::Dedo) })
}

// ── agente ──────────────────────────────────────────────────────────────────
struct Agente { pedidos: Arc<Mutex<HashMap<String, u32>>> }

#[zbus::interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl Agente {
    #[allow(clippy::too_many_arguments)]
    async fn begin_authentication(&self, #[zbus(header)] h: zbus::message::Header<'_>, #[zbus(connection)] c: &zbus::Connection,
        _action_id: String, message: String, _icon_name: String, _details: HashMap<String, String>, cookie: String,
        identities: Vec<(String, HashMap<String, OwnedValue>)>) -> zbus::fdo::Result<()> {
        // só o próprio polkit pode pedir a senha de alguém
        let dono = zbus::fdo::DBusProxy::new(c).await?.get_name_owner(POLKIT.try_into().map_err(|_| zbus::fdo::Error::Failed("nome".into()))?).await?;
        if h.sender().map(|s| s.as_str()) != Some(dono.as_str()) { return Err(zbus::fdo::Error::AccessDenied("só o polkit".into())) }
        let uids: Vec<u32> = identities.iter().filter(|(k, _)| k == "unix-user").filter_map(|(_, m)| m.get("uid").and_then(|v| u32::try_from(v).ok())).collect();
        let eu = unsafe { libc::getuid() };
        let uid = if uids.contains(&eu) { eu } else { *uids.first().ok_or(zbus::fdo::Error::Failed("ninguém para autenticar".into()))? };
        let usuario = nome_de(uid).ok_or(zbus::fdo::Error::Failed("usuário".into()))?;
        let eu_mesmo = std::env::current_exe().map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        let mut f = std::process::Command::new(eu_mesmo).arg("senha-janela").stdin(std::process::Stdio::piped()).spawn().map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        let pedido = serde_json::json!({ "mensagem": message, "usuario": usuario, "cookie": cookie, "outro": uid != eu });
        if let Some(mut e) = f.stdin.take() { let _ = e.write_all(pedido.to_string().as_bytes()); }
        self.pedidos.lock().unwrap().insert(cookie.clone(), f.id());
        let r = loop {
            if let Ok(Some(s)) = f.try_wait() { break s.code() }
            async_io::Timer::after(Duration::from_millis(80)).await;
        };
        self.pedidos.lock().unwrap().remove(&cookie);
        if r == Some(0) { Ok(()) } else { Err(zbus::fdo::Error::Failed("cancelado".into())) }
    }
    async fn cancel_authentication(&self, cookie: String) {
        if let Some(p) = self.pedidos.lock().unwrap().get(&cookie) { unsafe { libc::kill(*p as i32, libc::SIGTERM); } }
    }
}

fn nome_de(uid: u32) -> Option<String> {
    // Seguro: o ponteiro só é lido aqui, antes de outra chamada
    unsafe { let p = libc::getpwuid(uid); if p.is_null() { return None } Some(std::ffi::CStr::from_ptr((*p).pw_name).to_string_lossy().into_owned()) }
}

/// A sessão de login: a do processo, ou a tela da pessoa (os serviços do usuário não têm sessão).
fn sessao(sis: &zbus::blocking::Connection) -> Option<String> {
    if teste().is_some() { return Some("teste".into()) }
    if let Some(s) = std::env::var("XDG_SESSION_ID").ok().filter(|s| !s.is_empty()) { return Some(s) }
    let m = zbus::blocking::Proxy::new(sis, "org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager").ok()?;
    let id = |p: OwnedObjectPath| zbus::blocking::Proxy::new(sis, "org.freedesktop.login1", p, "org.freedesktop.login1.Session").ok()?.get_property::<String>("Id").ok();
    if let Some(s) = m.call::<_, _, OwnedObjectPath>("GetSessionByPID", &(std::process::id(),)).ok().and_then(id) { return Some(s) }
    let u: OwnedObjectPath = m.call("GetUser", &(unsafe { libc::getuid() },)).ok()?;
    let (s, _): (String, OwnedObjectPath) = zbus::blocking::Proxy::new(sis, "org.freedesktop.login1", u, "org.freedesktop.login1.User").ok()?.get_property("Display").ok()?;
    (!s.is_empty()).then_some(s)
}

/// Registra o agente e fica de pé enquanto a barra viver. Se outro agente já estiver
/// registrado na sessão, tenta de novo de tempos em tempos.
pub fn agente() {
    // testes: só com o barramento falso
    if std::env::var_os("SIMBA_SEM_SENHA").is_some() && teste().is_none() { return }
    std::thread::spawn(|| loop {
        if let Err(e) = registrar() { eprintln!("simba-barra: pedido de senha: {e}") }
        std::thread::sleep(Duration::from_secs(20));
    });
}
fn registrar() -> Result<(), Box<dyn std::error::Error>> {
    let c = if teste().is_some() { zbus::blocking::Connection::session()? } else { zbus::blocking::Connection::system()? };
    let id = sessao(&c).ok_or("sem sessão")?;
    c.object_server().at(CAMINHO, Agente { pedidos: Default::default() })?;
    let a = zbus::blocking::Proxy::new(&c, POLKIT, "/org/freedesktop/PolicyKit1/Authority", "org.freedesktop.PolicyKit1.Authority")?;
    let sujeito = ("unix-session", HashMap::from([("session-id", Value::from(id.as_str()))]));
    let idioma = std::env::var("LANG").unwrap_or("pt_BR.UTF-8".into());
    a.call::<_, _, ()>("RegisterAuthenticationAgent", &(sujeito, idioma.as_str(), CAMINHO))?;
    eprintln!("simba-barra: pedido de senha pronto (sessão {id})");
    // vigia o polkit: se ele reiniciar, o registro some e é preciso refazer
    let d = zbus::blocking::fdo::DBusProxy::new(&c)?;
    let dono = d.get_name_owner(POLKIT.try_into()?)?;
    loop {
        std::thread::sleep(Duration::from_secs(5));
        if d.get_name_owner(POLKIT.try_into()?).ok().as_ref() != Some(&dono) { return Err("o polkit reiniciou".into()) }
    }
}

/// "Authentication is needed to run `x` as …" → "Autorizar a execução de 'x'".
pub fn rotulo(m: &str) -> String {
    for p in ["Authentication is needed to run `", "Authentication is required to run `", "Authentication is needed to run '", "Authentication is required to run '"] {
        if let Some(r) = m.strip_prefix(p) { if let Some(i) = r.find(['`', '\'']) { return format!("{} '{}'", t("Autorizar a execução de"), &r[..i]) } }
    }
    m.to_string()
}

// ── janela ──────────────────────────────────────────────────────────────────
#[derive(PartialEq, Clone, Copy)]
enum Fase { Esperando, Digitando, Conferindo, Errou }
enum Msg { Linha(String), Caiu(u32) }
struct Janela {
    b: Base<Janela>, sups: Vec<(wl_output::WlOutput, Sup)>, letras: &'static Letras, imagens: Imagens, tema: dados::Tema, cores: Cores,
    rotulo: String, usuario: String, cookie: String, outro: bool, fase: Fase, senha: String, recado: String, ao_aux: Option<UnixStream>,
    /// `pediu`: o PAM está esperando uma senha agora; antes disso quem vale é a digital (ou o rosto).
    bio: Option<(Jeito, Estado)>, pediu: bool, bio_erro: Option<Instant>, conversa: u32,
    errou_em: Option<Instant>, fim: Option<i32>, tx: channel::Sender<Msg>,
}
struct Cores { fundo: Cor, texto: Cor, erro: Cor, borda: Cor, borda_erro: Cor, escurecer: Cor }
fn cores(c: &dados::Tema) -> Cores {
    let b = dados::toml_tema("shell.toml");
    let cor = |k: &str, p: Cor| b.get(k).and_then(|v| Cor::hex(v)).unwrap_or(p);
    let a = |k: &str, p: f32| b.get(k).and_then(|v| v.parse().ok()).unwrap_or(p);
    let ba = a("polkit.border-alpha", 1.0);
    Cores { fundo: cor("polkit.background", c.fundo).alfa(a("polkit.background-alpha", 1.0)), texto: cor("polkit.text", c.texto), erro: cor("polkit.text-error", c.aviso),
        borda: cor("polkit.border", c.acento).alfa(ba), borda_erro: cor("polkit.border-error", c.aviso).alfa(ba), escurecer: cor("polkit.scrim", c.fundo).alfa(a("polkit.scrim-alpha", 0.5)) }
}

pub fn janela() -> i32 {
    // ninguém lê a senha pela memória de um processo caído nem por ptrace
    unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0) };
    let mut s = String::new();
    let _ = std::io::stdin().take(64 * 1024).read_to_string(&mut s);
    let v: serde_json::Value = serde_json::from_str(&s).unwrap_or_default();
    match abrir(&v) { Ok(c) => c, Err(e) => { eprintln!("simba-barra senha: {e}"); 2 } }
}
fn abrir(v: &serde_json::Value) -> Result<i32, Box<dyn std::error::Error>> {
    let con = Connection::connect_to_env()?;
    let (globais, fila) = registry_queue_init::<Janela>(&con)?;
    let qh = fila.handle();
    let mut laco: EventLoop<'static, Janela> = EventLoop::try_new()?;
    WaylandSource::new(con, fila).insert(laco.handle())?;
    let (tx, rx) = channel::channel();
    laco.handle().insert_source(rx, |e, _, j: &mut Janela| if let channel::Event::Msg(m) = e { j.receber(m) })?;
    laco.handle().insert_source(Timer::from_duration(Duration::from_millis(30)), |_, _, j: &mut Janela| {
        if j.errou_em.is_some_and(|q| q.elapsed() > Duration::from_millis(1200)) { j.errou_em = None; if j.fase == Fase::Errou { j.fase = if j.pediu { Fase::Digitando } else { Fase::Esperando } } }
        if j.errou_em.is_some() { j.sujar() }
        if j.bio_erro.is_some_and(|q| q.elapsed() > Duration::from_millis(1800)) { j.bio_erro = None; j.sujar() }
        TimeoutAction::ToDuration(Duration::from_millis(30))
    })?;
    let tema = dados::Config::ler().tema;
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let mut j = Janela {
        b: crate::base!(&globais, &qh), sups: vec![], letras: Box::leak(Box::new(Letras::abrir("monospace"))), imagens: Imagens::default(), cores: cores(&tema), tema,
        rotulo: rotulo(&s("mensagem")), usuario: s("usuario"), cookie: s("cookie"), outro: v["outro"] == true, fase: Fase::Esperando,
        senha: String::with_capacity(512), recado: String::new(), ao_aux: None, bio: None, pediu: false, bio_erro: None, conversa: 0, errou_em: None, fim: None, tx,
    };
    if j.usuario.is_empty() || j.cookie.is_empty() { return Ok(2) }
    j.conversar();
    while j.fim.is_none() { laco.dispatch(None, &mut j)?; j.pintar() }
    j.limpar();
    Ok(j.fim.unwrap_or(1))
}

impl Janela {
    fn sujar(&mut self) { for (_, s) in &mut self.sups { s.sujo = true } }
    fn limpar(&mut self) {
        // Seguro: zeros são UTF-8 válido
        unsafe { for x in self.senha.as_bytes_mut() { std::ptr::write_volatile(x, 0) } }
        self.senha.clear();
    }
    /// Uma conversa com o auxiliar do polkit (de novo a cada senha errada, com o mesmo pedido).
    fn conversar(&mut self) {
        self.fase = Fase::Esperando;
        self.conversa += 1;
        let vez = self.conversa;
        (self.pediu, self.bio) = (false, biometria().map(|j| (j, Estado::Pronta)));
        let Ok(mut s) = UnixStream::connect(auxiliar()) else { self.recado = t("Não foi possível pedir a senha"); self.fase = Fase::Errou; return };
        if write!(s, "{}\n{}\n", self.usuario, self.cookie).is_err() { self.recado = t("Não foi possível pedir a senha"); return }
        let (Ok(l), tx) = (s.try_clone(), self.tx.clone()) else { return };
        self.ao_aux = Some(s);
        std::thread::spawn(move || {
            for l in BufReader::new(l).lines().map_while(Result::ok) { if tx.send(Msg::Linha(l)).is_err() { return } }
            let _ = tx.send(Msg::Caiu(vez));
        });
    }
    fn receber(&mut self, m: Msg) {
        match m {
            Msg::Linha(l) if l.starts_with("PAM_PROMPT_ECHO_OFF") || l.starts_with("PAM_PROMPT_ECHO_ON") => { self.pediu = true; if self.fase != Fase::Errou { self.fase = Fase::Digitando } }
            Msg::Linha(l) if l.starts_with("PAM_ERROR_MSG") || l.starts_with("PAM_TEXT_INFO") => {
                let r = l.split_once(' ').map_or("", |x| x.1).trim();
                if let Some((j, e)) = digital::entender(r) {
                    if e == Estado::Errada { self.bio_erro = Some(Instant::now()) }
                    self.bio = Some((j, e));
                } else if !r.is_empty() { self.recado = if ["locked", "bloquead", "travad"].iter().any(|p| r.to_lowercase().contains(p)) { t("Muitas tentativas. Aguarde 2 minutos") } else { r.into() } }
            }
            Msg::Linha(l) if l == "SUCCESS" => self.fim = Some(0),
            Msg::Linha(l) if l == "FAILURE" => {
                self.ao_aux = None;
                self.fase = Fase::Errou;
                self.errou_em = Some(Instant::now());
                self.conversar();
                self.fase = Fase::Errou;
            }
            Msg::Linha(_) => {}
            // o leitor sumiu ou o auxiliar caiu sem responder: começa de novo, sem pressa, e nunca autoriza
            Msg::Caiu(v) if v != self.conversa => {}   // era a conversa anterior, já trocada
            Msg::Caiu(_) if self.fim.is_none() && self.fase == Fase::Esperando => { self.recado = t("Não foi possível pedir a senha"); self.fase = Fase::Errou }
            Msg::Caiu(_) => if self.fim.is_none() && self.fase == Fase::Conferindo { self.fase = Fase::Errou; self.errou_em = Some(Instant::now()); self.conversar(); self.fase = Fase::Errou },
        }
        self.sujar();
    }
    fn pintar(&mut self) {
        let (c, k) = (&self.tema, &self.cores);
        let errou = self.fase == Fase::Errou;
        // treme ao errar: ida e volta em 140 ms
        let treme = self.errou_em.map_or(0.0, |q| { let x = q.elapsed().as_secs_f32() / 0.14; if x < 1.0 { (x * std::f32::consts::TAU).sin() * 8.0 * (1.0 - x) } else { 0.0 } });
        let fase_bio = self.fase == Fase::Esperando && !self.pediu;
        for (_, s) in &mut self.sups {
            let (w, h) = (s.w as f32, s.h as f32);
            let bio = self.bio.filter(|_| fase_bio).map(|(j, e)| (j, if self.bio_erro.is_some() { Estado::Errada } else if e == Estado::Errada { Estado::Pronta } else { e }));
            // a digital falhou e o PAM já pediu a senha: o motivo aparece um instante
            let recusada = self.bio.filter(|_| !fase_bio && self.bio_erro.is_some()).map(|(j, _)| j);
            let (fase, n, rot, rec, outro, usu) = (self.fase, self.senha.chars().count(), &self.rotulo, &self.recado, self.outro, &self.usuario);
            quadro(s, &self.b.shm, &self.b.qh, self.letras, &mut self.imagens, c, None, false, |ui| {
                ui.t.caixa(ret(0.0, 0.0, w, h), 0.0, k.escurecer);
                ui.zona(ret(0.0, 0.0, w, h), Acao::Nada);
                // esperando o dedo ou o rosto: um quadrado só com o símbolo, como sempre foi
                let cw = if bio.is_some() { 66.0 } else { 312.0f32.min(w - 40.0) };
                let r = ret(((w - cw) / 2.0 + treme).round(), ((h - 66.0) / 2.0).round(), cw, 66.0);
                ui.t.caixa(r, 10.0, k.fundo);
                for i in 0..2 { ui.t.borda(r.dentro(i as f32), 10.0 - i as f32, if errou { k.borda_erro } else { k.borda }) }
                if let Some(s) = bio.map(|(j, e)| e.texto(j)).or(recusada.map(|j| Estado::Errada.texto(j))) {
                    let sw = (ui.t.letras.largura(&s, 12.0, false) + 24.0).min(w - 40.0).round();
                    let q = ret(((w - sw) / 2.0).round(), r.baixo() + 10.0, sw, 28.0);
                    ui.t.caixa(q, 8.0, k.fundo);
                    ui.t.texto(&s, 12.0, false, if recusada.is_some() || bio.is_some_and(|b| b.1 == Estado::Errada) { k.erro } else { k.texto }, q.dentro(4.0), Al::Meio);
                }
                if let Some((j, e)) = bio { ui.t.simbolo(j.glifo(), 30.0, if e == Estado::Errada { k.erro } else { c.realce() }, r) } else {
                ui.t.simbolo('\u{F033E}', 20.0, if errou { k.erro } else { c.realce() }, ret(r.x + 14.0, r.y, 26.0, r.h));
                let campo = ret(r.x + 54.0, r.y, r.w - 68.0, r.h);
                if n > 0 && fase == Fase::Digitando {
                    let (d, passo) = (9.0f32, (14.0f32).min((campo.w - 10.0) / n as f32));
                    for i in 0..n { ui.t.caixa(ret(campo.x + i as f32 * passo, r.y + (r.h - d) / 2.0, d.min(passo * 0.8), d.min(passo * 0.8)), d / 2.0, k.texto) }
                } else {
                    let (s, cor) = match fase {
                        Fase::Conferindo | Fase::Esperando => (t("Verificando..."), k.texto.alfa(0.5)),
                        Fase::Errou => (if rec.is_empty() { t("Senha incorreta") } else { rec.clone() }, k.erro),
                        Fase::Digitando => (t("Digite a senha"), k.texto.alfa(0.36)),
                    };
                    ui.t.texto(&s, 16.0, false, cor, campo, Al::Esq);
                    if fase == Fase::Digitando { ui.t.caixa(ret(campo.x - 2.0, r.y + 21.0, 1.5, 24.0), 0.0, k.texto) }
                }
                }
                // o motivo, acima do cartão; quem vai autorizar, se não for a própria pessoa
                let motivo = if outro { format!("{rot} · {usu}") } else { rot.clone() };
                let mw = (ui.t.letras.largura(&motivo, 12.0, false) + 24.0).min(w - 40.0);
                let m = ret(((w - mw) / 2.0).round(), r.y - 38.0, mw.round(), 28.0);
                ui.t.caixa(m, 8.0, k.fundo);
                ui.t.texto(&motivo, 12.0, false, k.texto, m.dentro(4.0), Al::Meio);
            });
        }
    }
    fn mandar(&mut self) {
        if self.senha.is_empty() || self.fase != Fase::Digitando { return }
        let Some(s) = &mut self.ao_aux else { return };
        let mut b = std::mem::take(&mut self.senha).into_bytes();
        b.push(b'\n');
        let ok = s.write_all(&b).is_ok();
        self.pediu = false;
        for x in &mut b { unsafe { std::ptr::write_volatile(x, 0) } }
        self.senha = String::with_capacity(512);
        self.recado.clear();
        self.fase = if ok { Fase::Conferindo } else { Fase::Errou };
    }
}

impl Cliente for Janela {
    fn base(&mut self) -> &mut Base<Self> { &mut self.b }
    fn sup(&mut self, s: &wl_surface::WlSurface) -> Option<&mut Sup> { self.sups.iter_mut().map(|x| &mut x.1).find(|x| x.e(s)) }
    fn nova_saida(&mut self, o: wl_output::WlOutput) {
        let esc = self.b.saidas.info(&o).map_or(1, |i| i.scale_factor).max(1) as f32;
        let c = self.b.camadas.create_layer_surface(&self.b.qh, self.b.comp.create_surface(&self.b.qh), Layer::Overlay, Some("simba-polkit"), Some(&o));
        c.set_anchor(Anchor::all());
        c.set_exclusive_zone(-1);
        // o teclado vai para a tela onde a pessoa está; uma só fica com ele
        c.set_keyboard_interactivity(if self.sups.is_empty() { KeyboardInteractivity::Exclusive } else { KeyboardInteractivity::None });
        c.commit();
        let v = self.b.fina.vista(c.wl_surface(), &self.b.qh);
        self.sups.push((o, Sup::nova(c, v, esc)));
    }
    fn saida_foi(&mut self, o: wl_output::WlOutput) { self.sups.retain(|s| s.0 != o) }
    fn fechada(&mut self, _: &wl_surface::WlSurface) { self.fim = Some(1) }
    fn tecla(&mut self, e: KeyEvent, repetida: bool) {
        if repetida && e.keysym != Keysym::BackSpace { return }
        match e.keysym {
            Keysym::Escape => self.fim = Some(1),
            Keysym::Return | Keysym::KP_Enter if self.fase == Fase::Errou && self.errou_em.is_none() && !self.pediu => self.conversar(),
            Keysym::Return | Keysym::KP_Enter => self.mandar(),
            Keysym::BackSpace => { self.senha.pop(); }
            Keysym::u | Keysym::U if self.b.mods.ctrl => self.limpar(),
            _ => if let Some(s) = e.utf8.filter(|s| !s.is_empty() && !s.chars().any(char::is_control) && !self.b.mods.ctrl && !self.b.mods.alt && !self.b.mods.logo) {
                if self.fase == Fase::Errou && self.errou_em.is_none() && self.pediu { self.fase = Fase::Digitando }
                // sem realocar: a memória antiga ficaria com pedaços da senha
                if self.fase == Fase::Digitando && self.senha.len() + s.len() <= self.senha.capacity() { self.senha.push_str(&s) }
            },
        }
        self.sujar();
    }
    fn mouse(&mut self, _: &PointerEvent) {}
}
crate::cliente!(Janela);

#[cfg(test)]
mod testes {
    #[test]
    fn biometria_vem_do_pam() {
        use super::{biometria_no_pam, Jeito};
        assert_eq!(biometria_no_pam("#%PAM-1.0\n# auth sufficient pam_fprintd.so\nauth required pam_unix.so\npassword x pam_fprintd.so"), None);
        assert_eq!(biometria_no_pam("auth [success=1 default=ignore] pam_exec.so quiet /usr/bin/simba-hw-laptop-closed\nauth sufficient pam_fprintd.so\n"), Some(Jeito::Dedo));
        assert_eq!(biometria_no_pam("auth sufficient pam_howdy.so\nauth sufficient pam_fprintd.so\n"), Some(Jeito::Rosto));
    }
    #[test]
    fn rotulo_do_pedido() {
        if crate::dados::portugues() {
            assert_eq!(super::rotulo("Authentication is needed to run `/usr/bin/true' as the super user"), "Autorizar a execução de '/usr/bin/true'");
        }
        assert_eq!(super::rotulo("Outra coisa"), "Outra coisa");
    }
}
