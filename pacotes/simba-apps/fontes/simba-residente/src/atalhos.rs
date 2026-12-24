//! Atalhos de teclado instantâneos (volume, brilho, OSD, alternar janela). Os scripts em bash
//! abriam bash + pactl/simbactl/jq várias vezes: a tecla
//! de volume levava ~110 ms. Aqui: libpulse, socket do compositor, logind e o socket do OSD.
//! Tudo que foge do caso comum (som com DSP/EasyEffects, monitor externo/Apple, opções) devolve
//! "não tratei" e o script em bash segue como antes.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::time::Duration;

use libpulse_binding::context::{Context, FlagSet, State};
use libpulse_binding::mainloop::standard::{IterateResult, Mainloop};
use libpulse_binding::volume::{ChannelVolumes, Volume};
use serde_json::{json, Value};

use crate::Resultado;

/// Código de saída "não tratei aqui": o script em bash faz do jeito antigo.
const LENTO: i32 = 3;

// ── Simba ────────────────────────────────────────────────────────────────

/// Pedido ao socket do compositor (o que o simbactl manda: "j/clients", "/dispatch …").
pub fn compositor(pedido: &str) -> Option<String> {
    let sig = std::env::var_os("SIMBA_INSTANCIA")?;
    let mut s = UnixStream::connect(crate::runtime_dir().join("compositor").join(sig).join(".socket.sock")).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    s.write_all(pedido.as_bytes()).ok()?;
    let mut r = String::new();
    s.read_to_string(&mut r).ok()?;
    Some(r)
}

fn compositor_json(pedido: &str) -> Option<Value> {
    serde_json::from_str(&compositor(pedido)?).ok()
}

// ── OSD ─────────────────────────────────────────────────────────────────────

/// Mostra o OSD pelo socket do shell; sem ele, pelo simba-osd de sempre.
fn mostrar_osd(icone: &str, msg: &str, valor: &str, duracao: &str) {
    let progresso = if valor.is_empty() { String::new() } else { format!("{valor}%") };
    let p = json!({"icon": icone, "message": msg, "value": valor, "progressText": progresso, "max": "100", "duration": duracao});
    let caminho = crate::runtime_dir().join("simba-osd.sock");
    if let Ok(mut s) = UnixStream::connect(caminho) {
        if s.write_all(format!("{p}\n").as_bytes()).is_ok() {
            return;
        }
    }
    let mut c = Command::new("simba-osd");
    c.env("SIMBA_OSD_LENTO", "1");
    for (f, v) in [("-i", icone), ("-m", msg), ("-p", valor), ("-d", duracao)] {
        if !v.is_empty() {
            c.args([f, v]);
        }
    }
    let _ = c.stdin(Stdio::null()).status();
}

/// `osd [-i ícone] [-m texto] [-p 0-100] [-d ms]` (mesmas opções do simba-osd)
pub fn osd() -> Resultado {
    let a: Vec<String> = std::env::args().skip(2).collect();
    let (mut i, mut m, mut p, mut d) = (String::new(), String::new(), String::new(), String::new());
    let mut it = a.iter();
    while let Some(f) = it.next() {
        let v = it.next().cloned().unwrap_or_default();
        match f.as_str() {
            "-i" | "--icon" => i = v,
            "-m" | "--message" => m = v,
            "-p" | "--progress" => p = v,
            "-d" | "--duration" => d = v,
            _ => return Err(format!("opção desconhecida: {f}").into()),
        }
    }
    mostrar_osd(&i, &m, &p, &d);
    Ok(())
}

// ── Volume ──────────────────────────────────────────────────────────────────

// ctx antes de ml: os campos caem na ordem declarada, e o contexto não pode sobreviver ao laço
struct Pulse {
    ctx: Context,
    ml: Mainloop,
}

impl Drop for Pulse {
    fn drop(&mut self) {
        self.ctx.disconnect();
    }
}

impl Pulse {
    fn novo() -> Option<Pulse> {
        let ml = Mainloop::new()?;
        let ctx = Context::new(&ml, "simba-volume")?;
        let mut p = Pulse { ctx, ml };
        p.ctx.connect(None, FlagSet::NOAUTOSPAWN, None).ok()?;
        loop {
            if !matches!(p.ml.iterate(true), IterateResult::Success(_)) {
                return None;
            }
            match p.ctx.get_state() {
                State::Ready => return Some(p),
                State::Failed | State::Terminated => return None,
                _ => {}
            }
        }
    }

    /// roda o laço até `pronto` virar true
    fn esperar(&mut self, pronto: &std::rc::Rc<std::cell::Cell<bool>>) -> bool {
        while !pronto.get() {
            if !matches!(self.ml.iterate(true), IterateResult::Success(_)) {
                return false;
            }
        }
        true
    }

    fn sink_padrao(&mut self) -> Option<String> {
        let r = std::rc::Rc::new(std::cell::RefCell::new(None));
        let ok = std::rc::Rc::new(std::cell::Cell::new(false));
        let (r2, ok2) = (r.clone(), ok.clone());
        self.ctx.introspect().get_server_info(move |i| {
            *r2.borrow_mut() = i.default_sink_name.as_deref().map(str::to_string);
            ok2.set(true);
        });
        self.esperar(&ok).then(|| r.borrow_mut().take()).flatten()
    }

    /// (volumes por canal, mudo)
    fn ler(&mut self, sink: &str) -> Option<(ChannelVolumes, bool)> {
        use libpulse_binding::callbacks::ListResult;
        let r = std::rc::Rc::new(std::cell::RefCell::new(None));
        let ok = std::rc::Rc::new(std::cell::Cell::new(false));
        let (r2, ok2) = (r.clone(), ok.clone());
        self.ctx.introspect().get_sink_info_by_name(sink, move |l| match l {
            ListResult::Item(s) => *r2.borrow_mut() = Some((s.volume, s.mute)),
            _ => ok2.set(true),
        });
        self.esperar(&ok).then(|| r.borrow_mut().take()).flatten()
    }

    fn mudo(&mut self, sink: &str, mudo: bool) -> bool {
        let ok = std::rc::Rc::new(std::cell::Cell::new(false));
        let ok2 = ok.clone();
        self.ctx.introspect().set_sink_mute_by_name(sink, mudo, Some(Box::new(move |_| ok2.set(true))));
        self.esperar(&ok)
    }

    fn volume(&mut self, sink: &str, cv: &ChannelVolumes) -> bool {
        let ok = std::rc::Rc::new(std::cell::Cell::new(false));
        let ok2 = ok.clone();
        self.ctx.introspect().set_sink_volume_by_name(sink, cv, Some(Box::new(move |_| ok2.set(true))));
        self.esperar(&ok)
    }
}

/// % como o pactl mostra (1º canal, arredondado)
fn pct(cv: &ChannelVolumes) -> i64 {
    let v = cv.get().first().map_or(0, |v| v.0) as f64;
    (v * 100.0 / Volume::NORMAL.0 as f64).round() as i64
}

fn volume_nativo(acao: &str) -> Option<i32> {
    let acao = match acao {
        "raise" => "+5",
        "lower" => "-5",
        a => a,
    };
    let passo: Option<i64> = if acao == "mute-toggle" {
        None
    } else {
        let (sinal, n) = acao.split_at(1);
        let n: i64 = n.parse().ok().filter(|_| n.bytes().all(|b| b.is_ascii_digit()))?;
        match sinal {
            "+" => Some(n),
            "-" => Some(-n),
            _ => return None,
        }
    };
    let mut p = Pulse::novo()?;
    let sink = p.sink_padrao()?;
    // saída com DSP (afinação, EasyEffects): o bash segue até o alto-falante de verdade
    if !(sink.starts_with("alsa_output.") || sink.starts_with("bluez_output.")) {
        return None;
    }
    let (mut cv, mudo) = p.ler(&sink)?;
    match passo {
        None => {
            // tecla de mudo repetida pelo hardware: ignora toques a menos de 250 ms
            let arq = crate::runtime_dir().join("simba-audio-output-volume-mute-toggle.last");
            let agora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
            let ultimo: i64 = std::fs::read_to_string(&arq).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0);
            if agora - ultimo < 250 {
                return Some(0);
            }
            let _ = std::fs::write(&arq, format!("{agora}\n"));
            p.mudo(&sink, !mudo);
        }
        Some(d) => {
            let alvo = (pct(&cv) + d).clamp(0, 100);
            let v = Volume((alvo as f64 * Volume::NORMAL.0 as f64 / 100.0).round() as u32);
            let n = cv.len();
            cv.set(n, v);
            p.mudo(&sink, false);
            p.volume(&sink, &cv);
        }
    }
    let (cv, mudo) = p.ler(&sink)?;
    let n = pct(&cv);
    mostrar_osd(if mudo || n == 0 { "volume-muted" } else { "volume-high" }, "", &n.to_string(), "");
    // "plim" no volume novo (simba-som-volume): sem esperar
    if passo.is_some() {
        crate::abrir(&["simba-som-volume"]);
    }
    Some(0)
}

/// `volume raise|lower|mute-toggle|+N|-N` — sai 3 quando o bash deve fazer (ver LENTO)
pub fn volume() -> Resultado {
    let acao = std::env::args().nth(2).unwrap_or_default();
    std::process::exit(volume_nativo(&acao).unwrap_or(LENTO));
}

// ── Brilho ──────────────────────────────────────────────────────────────────

/// Mesma escolha do simba-hw-display
fn backlight() -> Option<String> {
    let base = std::env::var("SIMBA_BACKLIGHT_PATH").unwrap_or_else(|_| "/sys/class/backlight".into());
    let mut nomes: Vec<String> = std::fs::read_dir(&base).ok()?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    nomes.sort();
    for pref in ["gmux_backlight", "amdgpu_bl", "intel_backlight", "acpi_video"] {
        if let Some(n) = nomes.iter().find(|n| if pref.ends_with("_bl") || pref == "acpi_video" { n.starts_with(pref) } else { *n == pref }) {
            return Some(n.clone());
        }
    }
    nomes.into_iter().find(|n| n != "appletb_backlight")
}

fn brilho_nativo(passo: &str) -> Option<i32> {
    // só a tela interna (o bash cuida de monitor externo por DDC e de Apple)
    if let Some(mons) = compositor_json("j/monitors") {
        let foco = mons.as_array()?.iter().find(|m| m.get("focused").and_then(Value::as_bool) == Some(true));
        let nome = foco.and_then(|m| m.get("name")).and_then(Value::as_str).unwrap_or("");
        if !nome.is_empty() && !["eDP-", "LVDS-", "DSI-"].iter().any(|p| nome.starts_with(p)) {
            return None;
        }
    }
    let (rel, n) = if let Some(n) = passo.strip_prefix('+').and_then(|r| r.strip_suffix('%')) {
        (1, n)
    } else if let Some(n) = passo.strip_suffix("%-") {
        (-1, n)
    } else {
        (0, passo.strip_suffix('%')?)
    };
    let n: i64 = n.parse().ok()?;
    // teclas seguradas não se atropelam (mesma trava do bash)
    let trava = std::fs::File::create(crate::runtime_dir().join("simba-brightness-display.lock")).ok()?;
    if !crate::sync::travar(&trava) {
        return Some(0);
    }
    let dev = backlight()?;
    let base = std::path::Path::new("/sys/class/backlight").join(&dev);
    let ler = |a: &str| std::fs::read_to_string(base.join(a)).ok()?.trim().parse::<f64>().ok();
    let (cur, max) = (ler("brightness")?, ler("max_brightness")?);
    if max <= 0.0 {
        return None;
    }
    let atual = (cur * 100.0 / max).round() as i64;
    // passos de 1% até 5% (igual ao bash), senão 5%
    let alvo = match (rel, n) {
        (1, 5) => (atual + if atual < 5 { 1 } else { 5 }).min(100),
        (-1, 5) => (atual - if atual <= 5 { 1 } else { 5 }).max(1),
        (1, n) => (atual + n).min(100),
        (-1, n) => (atual - n).max(0),
        (_, n) => n.clamp(0, 100),
    };
    let valor = (alvo as f64 * max / 100.0).round() as u32;
    let sessao = zbus::blocking::Connection::system().ok()?;
    sessao
        .call_method(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1/session/auto",
            Some("org.freedesktop.login1.Session"),
            "SetBrightness",
            &("backlight", dev.as_str(), valor),
        )
        .ok()?;
    let lido = ler("brightness").map_or(alvo, |c| (c * 100.0 / max).round() as i64);
    mostrar_osd("brightness", "", &lido.to_string(), "");
    Some(0)
}

/// `brilho +N%|N%-|N%` — sai 3 quando o bash deve fazer
pub fn brilho() -> Resultado {
    let passo = std::env::args().nth(2).unwrap_or_default();
    std::process::exit(brilho_nativo(&passo).unwrap_or(LENTO));
}

// ── Alternar janela (simba-agentes --toggle) ────────────────────────────────

/// `janela <classe> alternar|trazer [área escondida]`: 0 = feito, 1 = não há janela, 3 = sem Simba
pub fn janela() -> Resultado {
    let a: Vec<String> = std::env::args().skip(2).collect();
    let (Some(classe), Some(modo)) = (a.first(), a.get(1)) else { std::process::exit(2) };
    let Some(clientes) = compositor_json("j/clients") else { std::process::exit(LENTO) };
    let Some(c) = clientes.as_array().into_iter().flatten().find(|c| c.get("class").and_then(Value::as_str) == Some(classe)) else {
        std::process::exit(1)
    };
    let addr = c.get("address").and_then(Value::as_str).unwrap_or("").to_string();
    let ws = c.pointer("/workspace/name").and_then(Value::as_str).unwrap_or("").to_string();
    let fs = c.get("fullscreen").and_then(Value::as_i64).unwrap_or(0);
    if modo == "alternar" {
        let focado = compositor_json("j/activewindow").and_then(|v| v.get("address").and_then(Value::as_str).map(str::to_string));
        if focado.as_deref() == Some(addr.as_str()) {
            let esc = a.get(2).map_or("special:escondida", String::as_str);
            compositor(&format!("/dispatch movetoworkspacesilent {esc},address:{addr}"));
            std::process::exit(0);
        }
    }
    let atual = compositor_json("j/activeworkspace").and_then(|v| v.get("name").and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
    if !atual.is_empty() && ws != atual {
        compositor(&format!("/dispatch simba.dsp.window.move({{ workspace = \"{atual}\", follow = false, window = \"address:{addr}\" }})"));
    }
    if fs == 0 {
        compositor(&format!("/dispatch janelas.maximizar(\"{addr}\")"));
    }
    compositor(&format!("/dispatch foco.janela(\"{addr}\")"));
    std::process::exit(0);
}

// ── Pasta do terminal em foco (simba-cmd-terminal-cwd) ──────────────────────

/// `terminal-cwd`: imprime a pasta do shell do terminal em foco (ou $HOME), como o
/// simba-cmd-terminal-cwd, sem simbactl/awk/pgrep/readlink (~40 ms → ~2 ms no Super+Enter).
/// Sai 3 (o bash faz) sem o socket do compositor ou quando o terminal é kitty com socket.
pub fn terminal_cwd() -> Resultado {
    // `terminal-cwd <pid>`: mesmo cálculo para um PID dado (testes), sem perguntar ao compositor
    let pid = match std::env::args().nth(2) {
        Some(p) => p.parse::<i64>().ok(),
        None => {
            let Some(janela) = compositor_json("j/activewindow") else { std::process::exit(LENTO) };
            janela.get("pid").and_then(Value::as_i64)
        }
    }
    .filter(|p| *p > 0);
    let mut pasta: Option<std::path::PathBuf> = None;
    if let Some(pid) = pid {
        use std::os::unix::fs::FileTypeExt;
        let kitty = std::fs::metadata(crate::runtime_dir().join(format!("simba-kitty-{pid}")));
        if kitty.is_ok_and(|m| m.file_type().is_socket()) {
            std::process::exit(LENTO); // kitty: pergunta ao kitten (bash)
        }
        // pgrep -P <pid> | tail -n1 → o filho de maior PID
        let mut filho: Option<u32> = None;
        if let Ok(tarefas) = std::fs::read_dir(format!("/proc/{pid}/task")) {
            for t in tarefas.flatten() {
                if let Ok(txt) = std::fs::read_to_string(t.path().join("children")) {
                    for f in txt.split_whitespace().filter_map(|f| f.parse::<u32>().ok()) {
                        filho = Some(filho.map_or(f, |m| m.max(f)));
                    }
                }
            }
        }
        if let Some(f) = filho {
            let cwd = std::fs::canonicalize(format!("/proc/{f}/cwd")).ok();
            let exe = std::fs::canonicalize(format!("/proc/{f}/exe")).ok();
            let shells = std::fs::read_to_string("/etc/shells").unwrap_or_default();
            let e_shell = exe.as_ref().and_then(|e| e.to_str()).is_some_and(|e| shells.lines().any(|l| l == e));
            if e_shell {
                pasta = cwd;
            }
        }
    }
    let pasta = pasta.filter(|p| p.is_dir()).unwrap_or_else(crate::home);
    use std::os::unix::ffi::OsStrExt;
    let mut saida = std::io::stdout().lock();
    saida.write_all(pasta.as_os_str().as_bytes())?;
    saida.write_all(b"\n")?;
    Ok(())
}
