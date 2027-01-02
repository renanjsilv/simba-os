//! Ícone da sincronização da Conta (era /usr/bin/simba-sync-tray em Python + GTK 3/Ayatana).
//! Lê `conta status --rapido` a cada 3 s e mostra o estado no ícone e no menu. O clique
//! esquerdo é tratado pela própria barra (id "simba-sync-tray" → painel da sincronização).

use std::fs::OpenOptions;
use std::os::fd::AsRawFd;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ksni::blocking::TrayMethods;
use ksni::menu::{MenuItem, StandardItem};
use serde_json::Value;

use crate::{abrir, rodar, runtime_dir, Resultado};

extern "C" {
    fn flock(fd: i32, op: i32) -> i32;
}
const LOCK_EX: i32 = 2;
const LOCK_NB: i32 = 4;

#[derive(Default)]
struct Sync {
    st: Value,
    lido: bool,
    /// tema claro: o ícone de erro (colorido, não recolorido pela barra) usa a nuvem escura
    claro: bool,
    /// pedido de reler o estado logo (depois de pausar/retomar)
    reler: Arc<Mutex<bool>>,
}

fn txt(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

pub(crate) fn sim(v: &Value, k: &str) -> bool {
    match v.get(k) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Null) | None => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0) != 0.0,
        Some(_) => true,
    }
}

impl Sync {
    fn conectado(&self) -> bool {
        sim(&self.st, "conectado")
    }

    /// (ícone, texto do estado) — mesma ordem de prioridade da versão em Python
    fn estado(&self) -> (&'static str, String) {
        let st = &self.st;
        if !self.conectado() {
            return ("simba-sync-offline-symbolic", "● Desconectado".into());
        }
        if sim(st, "conflito") || sim(st, "precisa_decidir") {
            let e = txt(st, "erro");
            ("simba-sync-alert-symbolic", format!("● {}", if e.is_empty() { "Precisa de você".into() } else { e }))
        } else if sim(st, "pausado") {
            ("simba-sync-paused-symbolic", "● Pausado".into())
        } else if sim(st, "rodando") || sim(st, "sincronizando") {
            let p = txt(st, "progresso");
            ("simba-sync-syncing-symbolic", format!("● {}", if p.is_empty() { "Sincronizando…".into() } else { p }))
        } else if sim(st, "drive_cheio") || txt(st, "resultado") == "erro" {
            let e = txt(st, "erro");
            (
                if self.claro {
                    "/usr/share/icons/hicolor/scalable/status/simba-sync-error-claro.svg"
                } else {
                    "/usr/share/icons/hicolor/scalable/status/simba-sync-error.svg"
                },
                format!("● {}", if e.is_empty() { "Erro na sincronização".into() } else { e }),
            )
        } else {
            ("simba-sync-ok-symbolic", "● Tudo em dia".into())
        }
    }
}

impl ksni::Tray for Sync {
    fn id(&self) -> String {
        "simba-sync-tray".into()
    }
    fn title(&self) -> String {
        "Sincronização".into()
    }
    fn category(&self) -> ksni::Category {
        ksni::Category::ApplicationStatus
    }
    fn status(&self) -> ksni::Status {
        // antes da 1ª leitura fica escondido (Ayatana: PASSIVE), como antes
        if self.lido { ksni::Status::Active } else { ksni::Status::Passive }
    }
    fn icon_name(&self) -> String {
        self.estado().0.into()
    }
    fn secondary_activate(&mut self, _x: i32, _y: i32) {
        abrir(&["configuracoes", "contas"]);
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        let (conta, status, pausar) = if !self.conectado() {
            ("Sincronização · Não conectado".to_string(), "● Desconectado".to_string(), "Pausar sincronização")
        } else {
            (
                format!("Sincronização · {}", txt(&self.st, "email")),
                self.estado().1,
                if sim(&self.st, "pausado") { "Retomar sincronização" } else { "Pausar sincronização" },
            )
        };
        let status = if self.lido { status } else { "Verificando…".into() };
        vec![
            StandardItem { label: conta, enabled: false, ..Default::default() }.into(),
            StandardItem { label: status, enabled: false, ..Default::default() }.into(),
            MenuItem::Separator,
            StandardItem {
                label: "Abrir pasta no computador".into(),
                // ~/Simba Conta: atalhos para tudo o que é sincronizado (como a pasta do OneDrive)
                activate: Box::new(|_: &mut Self| abrir(&["conta", "abrir-pasta"])),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Ver no Google Drive".into(),
                activate: Box::new(|_: &mut Self| abrir(&["xdg-open", "https://drive.google.com"])),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: pausar.into(),
                activate: Box::new(|s: &mut Self| {
                    if sim(&s.st, "pausado") {
                        rodar(&["conta", "retomar"]);
                    } else {
                        rodar(&["conta", "pausar", "24"]);
                    }
                    *s.reler.lock().unwrap() = true;
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Configurações de Contas…".into(),
                activate: Box::new(|_: &mut Self| abrir(&["configuracoes", "contas"])),
                ..Default::default()
            }
            .into(),
        ]
    }
}

/// Estado lido direto dos arquivos do `conta` (microssegundos), no lugar de abrir
/// `conta status --rapido` a cada 3 s (Python + rclone + nmcli: ~0,6 s de CPU cada, ~23% de um
/// núcleo o tempo todo). Devolve None quando não dá para ler sozinho (configuração do rclone
/// cifrada, CONTA_REMOTO de testes): aí vale o comando, mais espaçado.
fn status_nativo() -> Option<Value> {
    use serde_json::json;
    if std::env::var_os("CONTA_REMOTO").is_some() || std::env::var_os("CONTA_HOME").is_some() {
        return None;
    }
    let home = crate::home();
    let ler = |p: std::path::PathBuf| -> Value {
        std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null)
    };
    let cfg = ler(home.join(".config/conta/config.json"));
    let e = ler(home.join(".local/state/conta/estado.json"));
    let conectado = conectado_rclone()?;
    let rodando = trava_ocupada(&runtime_dir().join("conta.lock"));
    let pausado = e.get("pausado_ate").and_then(Value::as_str).and_then(iso_para_unix).map(|ate| ate > agora_unix()).unwrap_or(false);
    let campo = |k: &str| e.get(k).cloned().unwrap_or(Value::Null);
    Some(json!({
        "conectado": conectado,
        "email": cfg.get("email").cloned().unwrap_or(Value::Null),
        "nome": cfg.get("nome").cloned().unwrap_or(Value::Null),
        "foto": if conectado && home.join(".local/state/conta/foto.jpg").exists() {
            json!(home.join(".local/state/conta/foto.jpg").to_string_lossy())
        } else {
            json!("")
        },
        "conflito": campo("conflito"),
        "precisa_decidir": campo("precisa_decidir"),
        "erro": campo("erro"),
        "resultado": campo("resultado"),
        "drive_cheio": campo("drive_cheio"),
        "progresso": campo("progresso"),
        "rodando": rodando,
        "sincronizando": rodando || sim(&e, "sincronizando"),
        "pausado": pausado,
    }))
}

/// Mesmo critério do conta.conectado(): remoto conta-gdrive com token gravado (o rclone grava
/// o remoto assim que o login começa, antes de o Google autorizar).
pub(crate) fn conectado_rclone() -> Option<bool> {
    if !std::path::Path::new("/usr/bin/rclone").exists() {
        return Some(false);
    }
    let conf = std::env::var_os("RCLONE_CONFIG")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| crate::config_dir().join("rclone/rclone.conf"));
    let texto = match std::fs::read_to_string(conf) {
        Ok(t) => t,
        Err(_) => return Some(false),
    };
    if texto.starts_with("# Encrypted rclone configuration") {
        return None;
    }
    let mut na_secao = false;
    for linha in texto.lines() {
        let l = linha.trim();
        if l.starts_with('[') {
            na_secao = l == "[conta-gdrive]";
        } else if na_secao {
            if let Some(v) = l.strip_prefix("token").map(str::trim_start).and_then(|r| r.strip_prefix('=')) {
                let tok: Value = serde_json::from_str(v.trim()).unwrap_or(Value::Null);
                return Some(sim(&tok, "access_token") || sim(&tok, "refresh_token"));
            }
        }
    }
    Some(false)
}

/// flock exclusivo sem esperar; a trava vale enquanto o arquivo estiver aberto.
pub(crate) fn travar(f: &std::fs::File) -> bool {
    unsafe { flock(f.as_raw_fd(), LOCK_EX | LOCK_NB) == 0 }
}

/// A sincronização segura conta.lock (flock) enquanto roda.
fn trava_ocupada(p: &std::path::Path) -> bool {
    let Ok(f) = std::fs::File::open(p) else { return false };
    let fd = f.as_raw_fd();
    if unsafe { flock(fd, LOCK_EX | LOCK_NB) } != 0 {
        return true;
    }
    unsafe { flock(fd, 8) }; // LOCK_UN
    false
}

pub(crate) fn agora_unix() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// "2026-12-18T14:05:00+00:00" (isoformat do Python) → segundos Unix
pub(crate) fn iso_para_unix(s: &str) -> Option<i64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (ano, mes, dia) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let (h, mi) = (n(11, 13)?, n(14, 16)?);
    let seg = n(17, 19).unwrap_or(0);
    let mut resto = s.get(19..).unwrap_or("");
    if let Some(r) = resto.strip_prefix('.') {
        resto = r.trim_start_matches(|c: char| c.is_ascii_digit());
    }
    let fuso = match resto {
        "" | "Z" => 0, // sem fuso: o conta sempre grava em UTC
        r => {
            let sinal = if r.starts_with('-') { -1 } else { 1 };
            let hh: i64 = r.get(1..3)?.parse().ok()?;
            let mm: i64 = r.get(4..6).and_then(|x| x.parse().ok()).unwrap_or(0);
            sinal * (hh * 3600 + mm * 60)
        }
    };
    // dias desde 1970-01-01 (algoritmo de Howard Hinnant)
    let (a, m) = if mes <= 2 { (ano - 1, mes + 9) } else { (ano, mes - 3) };
    let era = a.div_euclid(400);
    let yoe = a - era * 400;
    let doy = (153 * m + 2) / 5 + dia - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let dias = era * 146097 + doe - 719468;
    Some(dias * 86400 + h * 3600 + mi * 60 + seg - fuso)
}

fn ler_status() -> Value {
    // --rapido: sem varrer as pastas (a completa levava segundos e o ícone sumia)
    let filho = Command::new("conta")
        .args(["status", "--rapido"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut filho) = filho else { return Value::Null };
    // prazo de 10 s, como o timeout=10 do Python
    for _ in 0..100 {
        match filho.try_wait() {
            Ok(Some(s)) => {
                if !s.success() {
                    return Value::Null;
                }
                let mut saida = String::new();
                use std::io::Read;
                if let Some(mut o) = filho.stdout.take() {
                    let _ = o.read_to_string(&mut saida);
                }
                return serde_json::from_str(&saida).unwrap_or(Value::Null);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(_) => return Value::Null,
        }
    }
    let _ = filho.kill();
    let _ = filho.wait();
    Value::Null
}

pub fn imprimir() -> Resultado {
    println!("{}", status_nativo().unwrap_or_else(ler_status));
    Ok(())
}

/// O tema atual é claro? (luminância do `background` do colors.toml do tema)
fn tema_claro() -> bool {
    let home = std::env::var("HOME").unwrap_or_default();
    let Ok(t) = std::fs::read_to_string(format!("{home}/.local/state/simba/current/theme/colors.toml")) else {
        return false;
    };
    for l in t.lines() {
        let l = l.trim();
        if !l.starts_with("background") || !l[10..].trim_start().starts_with('=') {
            continue;
        }
        let Some(i) = l.find('#') else { continue };
        let h = l.get(i + 1..i + 7).unwrap_or("");
        let c = |a: usize| u8::from_str_radix(h.get(a..a + 2).unwrap_or("00"), 16).unwrap_or(0) as f32 / 255.0;
        return 0.2126 * c(0) + 0.7152 * c(2) + 0.0722 * c(4) > 0.5;
    }
    false
}

pub fn main() -> Resultado {
    // uma cópia por sessão
    let trava = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(runtime_dir().join("simba-sync-tray.lock"))?;
    if unsafe { flock(trava.as_raw_fd(), LOCK_EX | LOCK_NB) } != 0 {
        return Ok(());
    }

    let reler = Arc::new(Mutex::new(false));
    let tray = Sync { reler: reler.clone(), ..Default::default() };
    let h = tray.assume_sni_available(true).spawn()?;
    // arquivo novo ou alterado nas pastas da Conta: sincroniza na hora
    std::thread::spawn(crate::vigia::vigiar);
    let mut ultimo_comando = std::time::Instant::now() - Duration::from_secs(60);
    loop {
        let st = match status_nativo() {
            Some(v) => v,
            // sem leitura direta: o comando, no máximo a cada 15 s (como a barra)
            None if ultimo_comando.elapsed() >= Duration::from_secs(15) => {
                ultimo_comando = std::time::Instant::now();
                ler_status()
            }
            None => h.update(|t| t.st.clone()).unwrap_or(Value::Null),
        };
        let claro = tema_claro();
        if h.update(|t| {
            t.st = st;
            t.claro = claro;
            t.lido = true;
        })
        .is_none()
        {
            return Ok(());
        }
        for _ in 0..30 {
            std::thread::sleep(Duration::from_millis(100));
            let mut r = reler.lock().unwrap();
            if *r {
                *r = false;
                break;
            }
        }
    }
}

#[cfg(test)]
mod testes {
    use super::iso_para_unix;

    #[test]
    fn datas() {
        assert_eq!(iso_para_unix("1970-01-01T00:00:00+00:00"), Some(0));
        assert_eq!(iso_para_unix("2026-12-18T14:05:00+00:00"), Some(1797602700));
        assert_eq!(iso_para_unix("2026-12-18T11:05:00-03:00"), Some(1797602700));
        assert_eq!(iso_para_unix("2026-12-18T14:05:00.123456+00:00"), Some(1797602700));
        assert_eq!(iso_para_unix("lixo"), None);
    }
}
