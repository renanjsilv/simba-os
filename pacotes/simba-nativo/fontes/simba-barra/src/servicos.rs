//! Serviços sem tela : a contagem de inatividade (proteção de tela e bloqueio),
//! o aviso de bateria fraca com a troca do perfil de energia, e a gravação do que é copiado.
//! Processo próprio (`simba-barra servicos`), filho da barra: cai junto com ela.

use crate::{dados, compositor};
use serde_json::Value;
use smithay_client_toolkit::reexports::{
    calloop::{channel, timer::{TimeoutAction, Timer}, EventLoop, LoopHandle, RegistrationToken},
    calloop_wayland_source::WaylandSource,
    client::{globals::{registry_queue_init, GlobalListContents}, protocol::{wl_registry, wl_seat}, Connection, Dispatch, QueueHandle},
    protocols::ext::idle_notify::v1::client::{ext_idle_notification_v1 as notif, ext_idle_notifier_v1 as notificador},
};
use std::{collections::HashSet, io::BufRead, path::PathBuf, time::{Duration, Instant}};

const CLASSE_PROTECAO: &str = "org.simba.screensaver";

// ── inatividade ─────────────────────────────────────────────────────────────
/// Segundos de shell.json → `idle` (0 = desligado). Sem a chave, os padrões de sempre.
pub fn tempos(v: &Value) -> (u64, u64) {
    let s = |k: &str, p: u64| match &v["idle"][k] { Value::Null => p, x => x.as_f64().filter(|n| n.is_finite() && *n >= 0.0).map_or(p, |n| n as u64) };
    (s("screensaver", 150), s("lock", 300))
}
fn ler_tempos() -> (u64, u64) {
    let u = dados::json(dados::config().join("simba/shell.json"));
    let base = std::env::var_os("SIMBA_PATH").map(PathBuf::from).unwrap_or("/usr/share/simba".into());
    tempos(&if u.is_object() { u } else { dados::json(base.join("config/simba/shell.json")) })
}
fn acordado() -> bool { dados::estado().join("simba/indicators/stay-awake").exists() }

/// A contagem em si, sem Wayland: quem chama diz quando ficou ocioso/voltou e o que passou.
#[derive(Default, Debug)]
pub struct Contagem { pub protecao: u64, pub bloqueio: u64, pub ciclo: bool, pub protecao_iniciada: bool, pub janelas: HashSet<String>, pub ocioso: bool }
#[derive(PartialEq, Debug)]
pub enum Passo { Protecao(Duration), Bloqueio(Duration), Graca, Parar, Acordar }
impl Contagem {
    pub fn primeiro(&self) -> u64 { [self.protecao, self.bloqueio].into_iter().filter(|&s| s > 0).min().unwrap_or(0) }
    /// Ficou ocioso pelo `primeiro()` tempo: o que agendar.
    pub fn ociou(&mut self) -> Vec<Passo> {
        self.ocioso = true;
        if self.ciclo { return vec![] }
        (self.ciclo, self.protecao_iniciada) = (true, false);
        self.janelas.clear();
        let p = self.primeiro();
        let mut l = vec![];
        if self.protecao > 0 { l.push(Passo::Protecao(Duration::from_secs(self.protecao - p))) }
        if self.bloqueio > 0 { l.push(Passo::Bloqueio(Duration::from_secs(self.bloqueio - p))) }
        l
    }
    /// Voltou a mexer. A própria proteção de tela pode contar como atividade: com ela aberta (ou abrindo), segue.
    pub fn voltou(&mut self, graca: bool) -> Vec<Passo> {
        self.ocioso = false;
        if !self.ciclo || (self.protecao_iniciada && (!self.janelas.is_empty() || graca)) { return vec![] }
        self.cancelar()
    }
    pub fn cancelar(&mut self) -> Vec<Passo> {
        let estava = self.ciclo;
        (self.ciclo, self.protecao_iniciada) = (false, false);
        self.janelas.clear();
        if estava { vec![Passo::Parar, Passo::Acordar] } else { vec![Passo::Parar] }
    }
    pub fn fim_da_graca(&mut self) -> Vec<Passo> {
        if self.ciclo && self.protecao_iniciada && self.janelas.is_empty() && !self.ocioso { self.cancelar() } else { vec![] }
    }
    pub fn janela(&mut self, end: &str, aberta: bool) -> Vec<Passo> {
        if aberta { self.janelas.insert(end.into()); return vec![] }
        if !self.janelas.remove(end) { return vec![] }
        // fechou a proteção antes do bloqueio: vale como atividade
        if self.ciclo && self.protecao_iniciada && self.janelas.is_empty() { self.cancelar() } else { vec![] }
    }
}

struct Servicos {
    conta: Contagem, notificador: Option<notificador::ExtIdleNotifierV1>, assento: Option<wl_seat::WlSeat>, aviso: Option<notif::ExtIdleNotificationV1>,
    ligado: bool, timers: Vec<RegistrationToken>, graca: Option<(RegistrationToken, Instant)>, lh: LoopHandle<'static, Servicos>, qh: QueueHandle<Servicos>,
}
enum Msg { Reler, Janela(String, bool) }

fn rodar_bash(c: &str) { dados::soltar(&["bash", "-lc", c]) }

impl Servicos {
    /// Relê tempos e "Manter acordado"; recria o aviso do compositor se mudou.
    fn reler(&mut self) {
        let (p, b) = ler_tempos();
        let ligado = !acordado() && (p > 0 || b > 0);
        let mudou = (p, b, ligado) != (self.conta.protecao, self.conta.bloqueio, self.ligado);
        if !mudou && (self.aviso.is_some() || !ligado) { return }
        // prazos do ciclo em curso ficam como estão; o próximo usa os novos
        (self.conta.protecao, self.conta.bloqueio, self.ligado) = (p, b, ligado);
        if let Some(a) = self.aviso.take() { a.destroy() }
        if !ligado { let l = self.conta.cancelar(); return self.fazer(l) }
        if let (Some(n), Some(s)) = (&self.notificador, &self.assento) {
            self.aviso = Some(n.get_idle_notification((self.conta.primeiro().max(1) * 1000) as u32, s, &self.qh, ()));
        }
    }
    fn depois(&mut self, d: Duration, f: impl FnOnce(&mut Servicos) + 'static) -> Option<RegistrationToken> {
        let mut f = Some(f);
        self.lh.insert_source(Timer::from_duration(d), move |_, _, s| { if let Some(f) = f.take() { f(s) } TimeoutAction::Drop }).ok()
    }
    fn fazer(&mut self, l: Vec<Passo>) {
        for p in l {
            match p {
                Passo::Parar => { for t in self.timers.drain(..) { self.lh.remove(t) } if let Some((t, _)) = self.graca.take() { self.lh.remove(t) } }
                Passo::Acordar => rodar_bash("simba-system-wake"),
                Passo::Protecao(d) => if let Some(t) = self.depois(d, |s| s.protecao()) { self.timers.push(t) },
                Passo::Bloqueio(d) => if let Some(t) = self.depois(d, |s| s.bloquear()) { self.timers.push(t) },
                Passo::Graca => if let Some(t) = self.depois(Duration::from_secs(3), |s| { s.graca = None; let l = s.conta.fim_da_graca(); s.fazer(l) }) { self.graca = Some((t, Instant::now())) },
            }
        }
    }
    fn protecao(&mut self) {
        if !self.ligado || !self.conta.ciclo { return }
        self.conta.protecao_iniciada = true;
        self.fazer(vec![Passo::Graca]);
        rodar_bash("[[ $(simba-shell lock isLocked 2>/dev/null) == \"true\" ]] || simba-launch-screensaver");
    }
    fn bloquear(&mut self) {
        if !self.ligado || !self.conta.ciclo { return }
        let _ = self.conta.cancelar();
        self.fazer(vec![Passo::Parar]);
        rodar_bash("simba-system-lock");
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Servicos {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<wl_seat::WlSeat, ()> for Servicos { fn event(_: &mut Self, _: &wl_seat::WlSeat, _: wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {} }
impl Dispatch<notificador::ExtIdleNotifierV1, ()> for Servicos { fn event(_: &mut Self, _: &notificador::ExtIdleNotifierV1, _: notificador::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {} }
impl Dispatch<notif::ExtIdleNotificationV1, ()> for Servicos {
    fn event(s: &mut Self, n: &notif::ExtIdleNotificationV1, e: notif::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if s.aviso.as_ref() != Some(n) || !s.ligado { return }
        let l = match e {
            notif::Event::Idled => s.conta.ociou(),
            notif::Event::Resumed => { let g = s.graca.is_some(); s.conta.voltou(g) }
            _ => vec![],
        };
        s.fazer(l);
    }
}

// ── bateria ─────────────────────────────────────────────────────────────────
fn pasta_energia() -> PathBuf { std::env::var_os("SIMBA_ENERGIA_DIR").map(PathBuf::from).unwrap_or("/sys/class/power_supply".into()) }
/// (na tomada?, nível e descarregando) lidos do kernel.
pub fn energia(p: &std::path::Path) -> (Option<bool>, Option<(i64, bool)>) {
    let mut tomada = None;
    let (mut soma, mut n, mut desc) = (0, 0, false);
    for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
        let l = |k: &str| std::fs::read_to_string(e.path().join(k)).unwrap_or_default().trim().to_string();
        match l("type").as_str() {
            "Mains" => tomada = Some(tomada.unwrap_or(false) || l("online") == "1"),
            "Battery" if l("scope") != "Device" => if let Ok(c) = l("capacity").parse::<i64>() { soma += c; n += 1; desc |= l("status") == "Discharging" },
            _ => {}
        }
    }
    (tomada, (n > 0).then(|| (soma / n, desc)))
}
/// 1 = baixa (≤15), 2 = crítica (≤5), 3 = esgotada (≤2): avisa só ao subir de faixa.
pub fn faixa(nivel: i64, descarregando: bool) -> u8 {
    if !descarregando || nivel > 20 { 0 } else if nivel <= 2 { 3 } else if nivel <= 5 { 2 } else if nivel <= 15 { 1 } else { 0 }
}
fn bateria() {
    std::thread::spawn(|| {
        let (mut antes, mut avisada, mut n) = (None, 0u8, 0u32);
        loop {
            let (tomada, bat) = energia(&pasta_energia());
            if let (Some(a), Some(t)) = (antes, tomada) { if a != t { dados::soltar(&["simba-powerprofiles-set", if t { "ac" } else { "battery" }]) } }
            if tomada.is_some() { antes = tomada }
            if n % 6 == 0 {
                match bat.map(|(v, d)| (v, d, faixa(v, d))) {
                    Some((v, d, f)) if d && v <= 20 => { if f > avisada { dados::soltar(&["simba-battery-low", &v.to_string()]) } avisada = avisada.max(f) }
                    _ => avisada = 0,
                }
            }
            n += 1;
            std::thread::sleep(Duration::from_secs(5));
        }
    });
}

// ── cópias ──────────────────────────────────────────────────────────────────
fn historico() -> PathBuf { dados::estado().join("simba/clipboard-history.json") }
fn normal(v: &Value) -> Option<Value> {
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(serde_json::json!({"type": "text", "text": s})),
        Value::Object(o) => match o.get("type").or(o.get("kind")).and_then(Value::as_str) {
            Some("text") => o.get("text").and_then(Value::as_str).filter(|t| !t.trim().is_empty()).map(|t| serde_json::json!({"type": "text", "text": t})),
            Some("image") => {
                let p = o.get("path").and_then(Value::as_str).filter(|p| !p.is_empty())?;
                let mut e = serde_json::json!({"type": "image", "path": p, "mime": o.get("mime").and_then(Value::as_str).unwrap_or("image/png")});
                if let Some(c) = o.get("capturedAt").filter(|c| !c.is_null()) { e["capturedAt"] = c.as_str().map_or_else(|| c.to_string(), String::from).into() }
                Some(e)
            }
            _ => None,
        },
        _ => None,
    }
}
fn chave(e: &Value) -> String { if e["type"] == "image" { format!("image:{}", e["path"].as_str().unwrap_or("")) } else { format!("text:{}", e["text"].as_str().unwrap_or("")) } }
/// Põe no topo, tira o repetido, guarda no máximo `max`.
pub fn juntar(hist: &[Value], novo: &Value, max: usize) -> Option<Vec<Value>> {
    let n = normal(novo)?;
    let k = chave(&n);
    Some(std::iter::once(n).chain(hist.iter().filter_map(normal).filter(|e| chave(e) != k)).take(max).collect())
}
static GRAVANDO: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn guardar(linha: &str) {
    let Ok(v) = serde_json::from_str::<Value>(linha.trim()) else { return };
    let _g = GRAVANDO.lock();
    let h = dados::json(historico()).as_array().cloned().unwrap_or_default();
    let Some(n) = juntar(&h, &v, 300) else { return };
    let (a, tmp) = (historico(), historico().with_extension("json.novo"));
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    // pode ter senha copiada: só o dono lê
    let ok = serde_json::to_vec_pretty(&n).ok().and_then(|mut b| { b.push(b'\n'); std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp).and_then(|mut f| f.write_all(&b)).ok() });
    if ok.is_some() { let _ = std::fs::rename(tmp, a); }
}
fn copias() {
    let base = std::env::var_os("SIMBA_PATH").map(PathBuf::from).unwrap_or("/usr/share/simba".into());
    let script = base.join("ajudantes/capturar-copia.sh");
    if !script.exists() { return }
    let filho = |args: &[&str]| {
        use std::os::unix::process::CommandExt;
        let mut c = std::process::Command::new(args[0]);
        c.args(&args[1..]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
        // Seguro: só uma chamada simples do sistema entre fork e exec. Morre junto com este processo.
        unsafe { c.pre_exec(|| { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM); Ok(()) }); }
        c.spawn().ok()
    };
    let s = script.to_string_lossy().to_string();
    // o que já estava copiado ao entrar
    if let Some(mut f) = filho(&[&s]) { if let Some(o) = f.stdout.take() { for l in std::io::BufReader::new(o).lines().map_while(Result::ok) { guardar(&l) } } let _ = f.wait(); }
    for tipo in ["text", "image/png"] {
        let s = s.clone();
        std::thread::spawn(move || for _ in 0..20 {
            let t = Instant::now();
            let Some(mut f) = filho(&["wl-paste", "--type", tipo, "--watch", &s, tipo]) else { return };
            if let Some(o) = f.stdout.take() { for l in std::io::BufReader::new(o).lines().map_while(Result::ok) { guardar(&l) } }
            let _ = f.wait();
            // vigia que cai leva o histórico junto, em silêncio: volta
            std::thread::sleep(if t.elapsed() < Duration::from_secs(30) { Duration::from_secs(3) } else { Duration::from_millis(300) });
        });
    }
}

// ── processo ────────────────────────────────────────────────────────────────
pub fn rodar() -> i32 {
    // um só por sessão
    let trava = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or("/tmp".into())).join("simba-servicos.trava");
    let Ok(f) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&trava) else { return 1 };
    use std::os::fd::AsRawFd;
    // Seguro: descritor aberto acima, vivo até o fim do processo
    if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 { return 3 }
    bateria();
    std::thread::spawn(copias);
    crate::projetar::vigiar();
    crate::luz::vigiar();
    match inatividade() { Ok(()) => 0, Err(e) => { eprintln!("simba-barra servicos: {e}"); 1 } }
}
fn inatividade() -> Result<(), Box<dyn std::error::Error>> {
    let con = Connection::connect_to_env()?;
    let (globais, fila) = registry_queue_init::<Servicos>(&con)?;
    let qh = fila.handle();
    let mut laco: EventLoop<'static, Servicos> = EventLoop::try_new()?;
    let lh = laco.handle();
    WaylandSource::new(con, fila).insert(lh.clone())?;
    let mut s = Servicos {
        conta: Contagem::default(), notificador: globais.bind(&qh, 1..=1, ()).ok(), assento: globais.bind(&qh, 1..=1, ()).ok(), aviso: None,
        ligado: false, timers: vec![], graca: None, lh: lh.clone(), qh,
    };
    if s.notificador.is_none() { eprintln!("simba-barra servicos: o compositor não avisa inatividade") }
    let (tx, rx) = channel::channel::<Msg>();
    lh.insert_source(rx, |e, _, s: &mut Servicos| if let channel::Event::Msg(m) = e {
        match m {
            Msg::Reler => s.reler(),
            Msg::Janela(a, aberta) => { let l = s.conta.janela(&a, aberta); if aberta { if let Some((t, _)) = s.graca.take() { s.lh.remove(t) } } s.fazer(l) }
        }
    })?;
    let t = tx.clone();
    let ind = dados::estado().join("simba/indicators");
    let _ = std::fs::create_dir_all(&ind);
    dados::vigiar(vec![dados::config().join("simba"), ind], move |_, n| if n == "shell.json" || n == "stay-awake" { let _ = t.send(Msg::Reler); });
    // a proteção de tela é uma janela; abrir/fechar diz se ela ainda está lá
    std::thread::spawn(move || compositor::ouvir_linhas(|l| {
        let (e, d) = l.split_once(">>").unwrap_or((l, ""));
        let p: Vec<&str> = d.splitn(4, ',').collect();
        match e {
            "openwindow" if p.get(2) == Some(&CLASSE_PROTECAO) => { let _ = tx.send(Msg::Janela(p[0].into(), true)); }
            "closewindow" => { let _ = tx.send(Msg::Janela(p[0].into(), false)); }
            _ => {}
        }
    }));
    s.reler();
    loop { laco.dispatch(None, &mut s)? }
}

#[cfg(test)]
mod testes {
    use super::*;
    use serde_json::json;
    #[test]
    fn tempos_do_shell_json() {
        assert_eq!(tempos(&json!({})), (150, 300));
        assert_eq!(tempos(&json!({"idle": {"screensaver": 0, "lock": 60}})), (0, 60));
        assert_eq!(tempos(&json!({"idle": {"screensaver": -3, "lock": "x"}})), (150, 300));
    }
    #[test]
    fn ciclo_de_inatividade() {
        let mut c = Contagem { protecao: 150, bloqueio: 300, ..Default::default() };
        assert_eq!(c.primeiro(), 150);
        assert_eq!(c.ociou(), [Passo::Protecao(Duration::ZERO), Passo::Bloqueio(Duration::from_secs(150))]);
        c.protecao_iniciada = true;
        // a proteção abrindo conta como atividade: segue armado
        assert_eq!(c.voltou(true), []);
        assert_eq!(c.janela("0x1", true), []);
        assert_eq!(c.voltou(false), []);
        // fechou a proteção: acorda e cancela o bloqueio
        assert_eq!(c.janela("0x1", false), [Passo::Parar, Passo::Acordar]);
        assert!(!c.ciclo);
        // sem proteção: mexer cancela
        let mut c = Contagem { protecao: 0, bloqueio: 60, ..Default::default() };
        assert_eq!(c.ociou(), [Passo::Bloqueio(Duration::ZERO)]);
        assert_eq!(c.voltou(false), [Passo::Parar, Passo::Acordar]);
        // proteção que não abriu: a graça acaba e, já mexendo, cancela
        let mut c = Contagem { protecao: 10, bloqueio: 0, ..Default::default() };
        c.ociou(); c.protecao_iniciada = true; c.ocioso = false;
        assert_eq!(c.fim_da_graca(), [Passo::Parar, Passo::Acordar]);
    }
    #[test]
    fn bateria_por_faixas() {
        assert_eq!([faixa(50, true), faixa(18, true), faixa(15, true), faixa(5, true), faixa(2, true), faixa(2, false)], [0, 0, 1, 2, 3, 0]);
        let d = std::env::temp_dir().join(format!("simba-energia-{}", std::process::id()));
        for (n, a) in [("AC", vec![("type", "Mains"), ("online", "0")]), ("BAT0", vec![("type", "Battery"), ("capacity", "14"), ("status", "Discharging")])] {
            std::fs::create_dir_all(d.join(n)).unwrap();
            for (k, v) in a { std::fs::write(d.join(n).join(k), format!("{v}\n")).unwrap() }
        }
        assert_eq!(energia(&d), (Some(false), Some((14, true))));
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn historico_de_copias() {
        let h = vec![json!({"type": "text", "text": "a"}), json!("b"), json!({"type": "nada"})];
        let n = juntar(&h, &json!({"type": "text", "text": "b"}), 300).unwrap();
        assert_eq!(n, [json!({"type": "text", "text": "b"}), json!({"type": "text", "text": "a"})]);
        assert!(juntar(&h, &json!({"type": "text", "text": "  "}), 300).is_none());
        assert_eq!(juntar(&h, &json!({"type": "image", "path": "/x.png"}), 2).unwrap().len(), 2);
    }
}
