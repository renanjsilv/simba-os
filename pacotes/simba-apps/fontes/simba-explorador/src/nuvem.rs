//! Nuvens (rclone). Cada conta é um "remote" montado em ~/Nuvem/<nome> pelo serviço do usuário
//! explorador-nuvem@<nome>.service: aparece como uma pasta comum para qualquer programa.
use crate::{idioma::t, ponte, util as u};
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

pub struct Protocolo {
    pub nome: &'static str,
    pub tipo: &'static str,
    pub porta: &'static str,
    pub params: &'static [&'static str],
    pub dica: &'static str,
}
pub struct Provedor {
    pub id: &'static str,
    pub nome: &'static str,
    pub tipo: &'static str,
    pub oauth: bool,
    /// (chave, rótulo, é senha)
    pub campos: &'static [(&'static str, &'static str, bool)],
    pub protocolos: &'static [Protocolo],
}
const fn o(id: &'static str, nome: &'static str, tipo: &'static str) -> Provedor {
    Provedor { id, nome, tipo, oauth: true, campos: &[], protocolos: &[] }
}
const fn c(id: &'static str, nome: &'static str, tipo: &'static str, campos: &'static [(&'static str, &'static str, bool)]) -> Provedor {
    Provedor { id, nome, tipo, oauth: false, campos, protocolos: &[] }
}
pub static PROVEDORES: &[Provedor] = &[
    o("gdrive", "Google Drive", "drive"),
    o("onedrive", "OneDrive", "onedrive"),
    o("dropbox", "Dropbox", "dropbox"),
    o("box", "Box", "box"),
    o("pcloud", "pCloud", "pcloud"),
    c("mega", "MEGA", "mega", &[("user", "E-mail", false), ("pass", "Senha", true)]),
    c("proton", "Proton Drive", "protondrive", &[("username", "E-mail ou usuário", false), ("password", "Senha", true), ("2fa", "Código 2FA (se usar)", false)]),
    c("icloud", "iCloud Drive", "iclouddrive", &[("apple_id", "Apple ID", false), ("password", "Senha", true)]),
    c("nextcloud", "Nextcloud / WebDAV", "webdav", &[("url", "Endereço (https://…/remote.php/dav/files/USUÁRIO)", false), ("user", "Usuário", false), ("pass", "Senha ou senha de app", true)]),
    Provedor {
        id: "sftp",
        nome: "Servidor SFTP / FTP",
        tipo: "sftp",
        oauth: false,
        campos: &[("host", "Servidor", false), ("user", "Usuário", false), ("pass", "Senha (vazio = chave SSH)", true), ("port", "Porta", false)],
        protocolos: &[
            Protocolo { nome: "SFTP (SSH)", tipo: "sftp", porta: "22", params: &[], dica: "Conexão criptografada pelo SSH" },
            Protocolo { nome: "FTP", tipo: "ftp", porta: "21", params: &[], dica: "Sem criptografia: a senha e os arquivos passam abertos pela rede" },
            Protocolo { nome: "FTPS (TLS explícito)", tipo: "ftp", porta: "21", params: &["explicit_tls=true"], dica: "FTP com criptografia, o tipo mais comum" },
            Protocolo { nome: "FTPS (TLS implícito)", tipo: "ftp", porta: "990", params: &["tls=true"], dica: "FTP com criptografia desde o início, em porta própria" },
        ],
    },
];
pub fn rotulo(p: &Protocolo, chave: &str, padrao: &str) -> String {
    match (p.tipo, chave) {
        ("ftp", "user") => t("Usuário (vazio = anônimo)"),
        ("ftp", "pass") => t("Senha"),
        _ => t(padrao),
    }
}

/// Provedores que avisam das mudanças: a lista de pastas pode ficar em cache por muito tempo.
const COM_AVISO: [&str; 8] = ["drive", "onedrive", "dropbox", "box", "pcloud", "mega", "jottacloud", "putio"];
/// Remotes do backup da conta (Configurações › Contas): não aparecem aqui.
const INTERNOS: [&str; 2] = ["conta-gdrive", "conta-cripto"];
const SERVICO: &str = "[Unit]
Description=Nuvem %i (Explorador de Arquivos)
After=network-online.target
Wants=network-online.target

[Service]
Type=notify
ExecStartPre=/usr/bin/mkdir -p %h/Nuvem/%i
EnvironmentFile=-%h/.config/explorador/nuvem/%i.env
ExecStart=/usr/bin/rclone mount %i: %h/Nuvem/%i $OPCOES --volname %i
ExecStop=/usr/bin/fusermount3 -uz %h/Nuvem/%i
Restart=on-failure
RestartSec=15

[Install]
WantedBy=default.target
";
const COMANDO: &str = "/usr/bin/rclone mount %i: %h/Nuvem/%i $OPCOES --volname %i";

fn opcoes(tipo: &str) -> String {
    let mut s = String::from("--vfs-cache-mode full --vfs-cache-max-age 168h --vfs-cache-max-size 20G --vfs-read-chunk-size 16M --vfs-read-chunk-size-limit 512M --buffer-size 32M --vfs-read-ahead 128M --vfs-fast-fingerprint --attr-timeout 10s --transfers 8 --checkers 16 --umask 022 --links");
    s += if COM_AVISO.contains(&tipo) { " --dir-cache-time 1000h --poll-interval 1m --vfs-refresh" } else { " --dir-cache-time 5m" };
    s += match tipo {
        "ftp" => " --transfers 2 --checkers 2", // muitos servidores FTP só aceitam umas poucas conexões
        "onedrive" => " --exclude=/Cofre?Pessoal/** --exclude=/Personal?Vault/**", // o Cofre não pode ser listado pela API
        "drive" => " --drive-pacer-min-sleep 10ms --drive-pacer-burst 200 --drive-chunk-size 64M",
        _ => "",
    };
    s
}

pub fn raiz() -> PathBuf {
    u::HOME.join("Nuvem")
}
fn registro_arq() -> PathBuf {
    u::HOME.join(".config/explorador/nuvens.json")
}
fn unidade() -> PathBuf {
    u::HOME.join(".config/systemd/user/explorador-nuvem@.service")
}
fn ajuste(nome: &str) -> PathBuf {
    u::HOME.join(format!(".config/systemd/user/explorador-nuvem@{nome}.service.d/ponte.conf"))
}
pub fn conf_rclone() -> PathBuf {
    std::env::var_os("RCLONE_CONFIG").map(PathBuf::from).unwrap_or_else(|| u::HOME.join(".config/rclone/rclone.conf"))
}
fn servico(nome: &str) -> String {
    format!("explorador-nuvem@{nome}.service")
}

/// Logotipo do provedor (embutido no programa).
pub fn icone(id: &str) -> Option<gtk::gio::BytesIcon> {
    let b: &'static [u8] = match id {
        "gdrive" => include_bytes!("../dados/nuvens/gdrive.svg"),
        "onedrive" => include_bytes!("../dados/nuvens/onedrive.svg"),
        "dropbox" => include_bytes!("../dados/nuvens/dropbox.svg"),
        "box" => include_bytes!("../dados/nuvens/box.svg"),
        "pcloud" => include_bytes!("../dados/nuvens/pcloud.svg"),
        "mega" => include_bytes!("../dados/nuvens/mega.svg"),
        "proton" => include_bytes!("../dados/nuvens/proton.svg"),
        "icloud" => include_bytes!("../dados/nuvens/icloud.svg"),
        "nextcloud" => include_bytes!("../dados/nuvens/nextcloud.svg"),
        "sftp" => include_bytes!("../dados/nuvens/sftp.svg"),
        _ => return None,
    };
    Some(gtk::gio::BytesIcon::new(&gtk::glib::Bytes::from_static(b)))
}

struct Saida {
    ok: bool,
    out: String,
    err: String,
}
/// Roda um comando com prazo; None se o prazo acabou ou ele não existe.
fn cmd(c: &str, args: &[&str], entrada: Option<&str>, prazo: u64) -> Option<Saida> {
    let mut p = Command::new(c).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().ok()?;
    let mut i = p.stdin.take()?;
    if let Some(e) = entrada {
        let _ = i.write_all(e.as_bytes());
    }
    drop(i);
    let ler = |mut r: Box<dyn Read + Send>| std::thread::spawn(move || { let mut v = vec![]; let _ = r.read_to_end(&mut v); String::from_utf8_lossy(&v).into_owned() });
    let (a, b) = (ler(Box::new(p.stdout.take()?)), ler(Box::new(p.stderr.take()?)));
    let ate = Instant::now() + Duration::from_secs(prazo);
    loop {
        if let Ok(Some(s)) = p.try_wait() {
            return Some(Saida { ok: s.success(), out: a.join().ok()?, err: b.join().ok()? });
        }
        if Instant::now() > ate {
            let _ = p.kill();
            let _ = p.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}
fn rc(args: &[&str], entrada: Option<&str>, prazo: u64) -> Option<Saida> {
    cmd("rclone", args, entrada, prazo)
}
fn systemctl(args: &[&str]) -> bool {
    let mut v = vec!["--user"];
    v.extend(args);
    cmd("systemctl", &v, None, 90).is_some_and(|s| s.ok)
}

fn registro() -> Map<String, Value> {
    fs::read_to_string(registro_arq()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}
fn gravar_registro(r: &Map<String, Value>) {
    let a = registro_arq();
    let _ = fs::create_dir_all(a.parent().unwrap());
    let _ = fs::write(a, serde_json::to_string_pretty(r).unwrap_or_default());
}
/// Seções do rclone.conf, lidas direto (a lateral chama isto: nada de abrir o rclone).
fn remotes() -> Vec<(String, HashMap<String, String>)> {
    let mut v: Vec<(String, HashMap<String, String>)> = vec![];
    for l in fs::read_to_string(conf_rclone()).unwrap_or_default().lines().map(str::trim) {
        if let Some(n) = l.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
            v.push((n.into(), HashMap::new()));
        } else if let (Some((k, x)), Some(s)) = (l.split_once('='), v.last_mut()) {
            s.1.insert(k.trim().into(), x.trim().into());
        }
    }
    v
}
fn montados() -> Vec<String> {
    u::montagens().into_iter().filter(|m| m.2.starts_with("fuse.rclone")).map(|m| m.1).collect()
}

#[derive(Clone)]
pub struct Conta {
    pub nome: String,
    pub provedor: String,
    pub titulo: String,
    pub pasta: String,
    pub ativo: bool,
}
pub fn listar() -> Vec<Conta> {
    let (reg, m) = (registro(), montados());
    remotes().into_iter().filter(|r| !INTERNOS.contains(&r.0.as_str())).map(|(nome, s)| {
        let tipo = s.get("type").cloned().unwrap_or_default();
        let r = &reg.get(&nome).cloned().unwrap_or(Value::Null);
        let pasta = raiz().join(&nome).to_string_lossy().to_string();
        let por_tipo = || PROVEDORES.iter().find(|p| p.tipo == tipo || p.protocolos.iter().any(|x| x.tipo == tipo)).map(|p| p.id).unwrap_or("");
        Conta {
            provedor: r["provedor"].as_str().unwrap_or_else(por_tipo).into(),
            titulo: r["titulo"].as_str().unwrap_or(&nome).into(),
            ativo: m.contains(&pasta),
            pasta,
            nome,
        }
    }).collect()
}

/// (usado, total). Guardado por 10 min: cada consulta vai à API.
pub fn espaco(nome: &str) -> Option<(u64, u64)> {
    static C: LazyLock<Mutex<HashMap<String, (Instant, Option<(u64, u64)>)>>> = LazyLock::new(Default::default);
    if let Some((q, r)) = C.lock().unwrap().get(nome) && q.elapsed() < Duration::from_secs(600) {
        return *r;
    }
    let r = rc(&["about", &format!("{nome}:"), "--json"], None, 30).and_then(|s| serde_json::from_str::<Value>(&s.out).ok()).and_then(|d| {
        let n = |k: &str| d[k].as_u64().unwrap_or(0);
        d["total"].as_u64().filter(|t| *t > 0).map(|t| (n("used") + n("trashed"), t))
    });
    C.lock().unwrap().insert(nome.into(), (Instant::now(), r));
    r
}

fn resposta_padrao(op: &Value) -> String {
    if op["Name"] == "config_type" {
        return "onedrive".into();
    }
    let txt = |v: &Value| match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    };
    let d = txt(&op["Default"]);
    if d.is_empty() { txt(&op["Examples"][0]["Value"]) } else { d }
}

/// Aceita o endereço colado inteiro (ftp://usuario@servidor:2121/) e o FTP anônimo.
fn campos_servidor(c: &mut HashMap<String, String>, p: &Protocolo) -> Result<(), String> {
    for (k, v) in c.iter_mut() {
        if k != "pass" {
            *v = v.trim().into();
        }
    }
    let pega = |c: &HashMap<String, String>, k: &str| c.get(k).cloned().unwrap_or_default();
    let ruim = || t("confira o endereço do servidor (sem a pasta no final)");
    let e = pega(c, "host");
    let e = e.split_once("://").map(|x| x.1).unwrap_or(&e).trim_end_matches('/').to_string();
    let (usuario, e) = e.rsplit_once('@').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((String::new(), e));
    let (host, porta) = match e.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') || h.ends_with(']') => (h.to_string(), p.to_string()),
        _ => (e, String::new()),
    };
    if host.is_empty() || host.contains(['/', ' ']) || (host.contains(':') && !host.starts_with('[')) {
        return Err(ruim());
    }
    let ou = |a: String, b: String| if a.is_empty() { b } else { a };
    let (us, po) = (ou(pega(c, "user"), usuario), ou(pega(c, "port"), porta));
    if !po.chars().all(|x| x.is_ascii_digit()) {
        return Err(t("a porta precisa ser um número"));
    }
    c.insert("host".into(), host);
    c.insert("port".into(), po);
    if p.tipo == "ftp" && us.is_empty() {
        c.insert("user".into(), "anonymous".into());
        c.insert("pass".into(), ou(pega(c, "pass"), "anonymous".into()));
    } else {
        c.insert("user".into(), us);
    }
    Ok(())
}
fn nome_seguro(n: &str) -> String {
    let mut s = String::new();
    for c in n.trim().chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' { s.push(c) } else if !s.ends_with('-') { s.push('-') }
    }
    let s = s.trim_matches('-');
    if s.is_empty() { "Nuvem".into() } else { s.into() }
}
/// Tira "2026/12/29 10:00:00 ERROR : " do começo da mensagem do rclone.
fn limpa_erro(e: &str) -> String {
    let e = ["ERROR", "CRITICAL", "NOTICE"].iter().find_map(|k| e.split_once(k).map(|x| x.1.trim_start_matches([' ', ':']))).unwrap_or(e);
    e.chars().take(300).collect()
}

/// Cria o remote (login no navegador, se OAuth), monta e liga na inicialização. Devolve o nome dele.
pub fn conectar(p: &'static Provedor, titulo: &str, mut campos: HashMap<String, String>, protocolo: Option<usize>, link: impl Fn(String) + Send + 'static) -> Result<String, String> {
    let prot = protocolo.and_then(|i| p.protocolos.get(i));
    if let Some(x) = prot {
        campos_servidor(&mut campos, x)?;
    }
    let ja: Vec<_> = remotes().into_iter().map(|r| r.0).collect();
    let b = nome_seguro(titulo);
    let nome = std::iter::once(b.clone()).chain((2..).map(|n| format!("{b}-{n}"))).find(|n| !ja.contains(n)).unwrap();
    let mut a: Vec<String> = vec!["config".into(), "create".into(), nome.clone(), prot.map_or(p.tipo, |x| x.tipo).into()];
    if p.id == "gdrive" {
        a.push("scope=drive".into());
    }
    a.extend(prot.into_iter().flat_map(|x| x.params.iter().map(|s| s.to_string())));
    if p.id == "nextcloud" {
        let url = campos.get("url").cloned().unwrap_or_default();
        a.push(format!("vendor={}", if url.contains("/remote.php/dav") { "nextcloud" } else if url.contains("/remote.php/webdav") { "owncloud" } else { "other" }));
    }
    for (k, v) in campos.iter().filter(|x| !x.1.is_empty()) {
        let v = if k == "pass" || k == "password" { rc(&["obscure", "-"], Some(v), 30).map(|s| s.out.trim().to_string()).unwrap_or_default() } else { v.clone() };
        a.push(format!("{k}={v}"));
    }
    if p.oauth {
        a.push("config_is_local=true".into());
    }
    a.push("--non-interactive".into());
    let mut pr = Command::new("rclone").args(&a).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let err = pr.stderr.take().unwrap();
    std::thread::spawn(move || for l in BufReader::new(err).lines().map_while(Result::ok) {
        // o navegador abre sozinho; o link é para quem fechou a página
        if let Some(i) = l.find("http://127.0.0.1:") {
            link(l[i..].split_whitespace().next().unwrap_or("").into());
        }
    });
    let mut o = pr.stdout.take().unwrap();
    let ler = std::thread::spawn(move || { let mut s = String::new(); let _ = o.read_to_string(&mut s); s });
    let ate = Instant::now() + Duration::from_secs(600);
    while pr.try_wait().map_err(|e| e.to_string())?.is_none() {
        if Instant::now() > ate {
            let _ = pr.kill();
            let _ = pr.wait();
            return Err(t("o login não foi concluído"));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let mut saida = ler.join().unwrap_or_default();
    // perguntas que sobraram (ex.: qual OneDrive): responde o padrão
    for _ in 0..12 {
        let e: Value = serde_json::from_str(&saida).unwrap_or(Value::Null);
        let Some(st) = e["State"].as_str().filter(|s| !s.is_empty()) else {
            if let Some(x) = e["Error"].as_str().filter(|x| !x.is_empty()) {
                return Err(x.into());
            }
            break;
        };
        saida = rc(&["config", "update", &nome, "--continue", "--state", st, "--result", &resposta_padrao(&e["Option"]), "--non-interactive"], None, 300).map(|s| s.out).unwrap_or_default();
    }
    if !remotes().iter().any(|r| r.0 == nome) {
        return Err(t("o login não foi concluído"));
    }
    if prot.is_some() {
        // testa antes de montar: com protocolo ou porta errados o servidor só fica mudo
        let mudo = t("o servidor não respondeu; confira a porta e o protocolo");
        let r = rc(&["lsd", &format!("{nome}:"), "--contimeout", "15s", "--timeout", "15s", "--retries", "1", "--low-level-retries", "1"], None, 25);
        let e = match r {
            Some(s) if s.ok => None,
            Some(s) => Some(s.err.trim().lines().last().unwrap_or("").to_string()),
            None => Some(mudo.clone()),
        };
        if let Some(e) = e {
            rc(&["config", "delete", &nome], None, 30);
            return Err(if e.contains("i/o timeout") { mudo } else if e.contains("x509:") {
                t("o certificado do servidor não é reconhecido (autoassinado, vencido ou de outro endereço)")
            } else { limpa_erro(&e) });
        }
    }
    let mut reg = registro();
    reg.insert(nome.clone(), json!({"provedor": p.id, "titulo": titulo}));
    gravar_registro(&reg);
    montar(&nome);
    let pasta = raiz().join(&nome).to_string_lossy().to_string();
    for _ in 0..40 {
        if montados().contains(&pasta) {
            return Ok(nome);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let log = cmd("journalctl", &["--user", "-u", &servico(&nome), "-n", "20", "-o", "cat"], None, 10).map(|s| s.out).unwrap_or_default();
    let e = log.lines().rev().find(|l| l.contains("ERROR") || l.contains("Failed to create")).map(limpa_erro).unwrap_or_else(|| t("a pasta não montou"));
    desconectar(&nome);
    Err(e)
}

fn conferir_unidade() -> bool {
    let a = unidade();
    if fs::read_to_string(&a).is_ok_and(|s| s == SERVICO) {
        return false;
    }
    let _ = fs::create_dir_all(a.parent().unwrap());
    let _ = fs::write(a, SERVICO);
    systemctl(&["daemon-reload"]);
    true
}
fn gravar_opcoes(nome: &str) -> bool {
    let d = u::HOME.join(".config/explorador/nuvem");
    let _ = fs::create_dir_all(&d);
    let a = d.join(format!("{nome}.env"));
    let tipo = remotes().into_iter().find(|r| r.0 == nome).and_then(|r| r.1.get("type").cloned()).unwrap_or_default();
    let novo = format!("OPCOES=\"{}\"\n", opcoes(&tipo));
    if fs::read_to_string(&a).is_ok_and(|s| s == novo) {
        return false;
    }
    fs::write(a, novo).is_ok()
}
/// Ao abrir: contas montadas com opções antigas reiniciam com as novas.
pub fn atualizar_montagens() {
    let contas = listar();
    if contas.is_empty() {
        return;
    }
    let mudou = conferir_unidade();
    for c in contas {
        let velha = fs::read_to_string(ajuste(&c.nome)).is_ok_and(|s| s.contains("ftp_ponte.py") && !s.split_whitespace().any(|p| p.ends_with("ftp_ponte.py") && fs::exists(p).unwrap_or(false)));
        if velha {
            let _ = fs::remove_file(ajuste(&c.nome)); // a ponte antiga (Python) não existe mais: refaz com a daqui
            preparar_ponte(&c.nome);
        }
        if (gravar_opcoes(&c.nome) || mudou || velha) && (c.ativo || velha) {
            systemctl(&["restart", &servico(&c.nome)]);
        }
    }
}
/// FTP comum: descobre (uma vez) se o servidor precisa da ponte e ajusta o serviço.
fn preparar_ponte(nome: &str) {
    let Some((_, s)) = remotes().into_iter().find(|r| r.0 == nome) else { return };
    let g = |k: &str| s.get(k).cloned().unwrap_or_default();
    if g("type") != "ftp" || g("tls") == "true" || g("explicit_tls") == "true" {
        return;
    }
    let (host, porta) = (g("host"), g("port").parse::<u16>().unwrap_or(21));
    let mut reg = registro();
    let usar = match reg.get(nome).and_then(|r| r["ponte"].as_bool()) {
        Some(x) => x,
        None => {
            let senha = if g("pass").is_empty() { String::new() } else { rc(&["reveal", &g("pass")], None, 15).map(|s| s.out.trim_end_matches('\n').to_string()).unwrap_or_default() };
            let us = if g("user").is_empty() { "anonymous".into() } else { g("user") };
            let Ok(Some(x)) = ponte::precisa(&host, porta, &us, &senha) else { return };
            if let Some(r) = reg.entry(nome).or_insert_with(|| json!({})).as_object_mut() {
                r.insert("ponte".into(), x.into());
            }
            gravar_registro(&reg);
            x
        }
    };
    let a = ajuste(nome);
    if usar && !a.exists() {
        let eu = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| "/usr/bin/simba-explorador".into());
        let _ = fs::create_dir_all(a.parent().unwrap());
        let _ = fs::write(a, format!("[Service]\nNotifyAccess=all\nExecStart=\nExecStart={eu} --ponte-ftp {host} {porta} {COMANDO}\n"));
        systemctl(&["daemon-reload"]);
    }
}
pub fn montar(nome: &str) -> bool {
    conferir_unidade();
    gravar_opcoes(nome);
    preparar_ponte(nome);
    let _ = fs::create_dir_all(raiz().join(nome));
    systemctl(&["enable", "--now", &servico(nome)])
}
pub fn desconectar(nome: &str) {
    systemctl(&["disable", "--now", &servico(nome)]);
    rc(&["config", "delete", nome], None, 30);
    let a = ajuste(nome);
    if fs::remove_file(&a).is_ok() {
        let _ = fs::remove_dir(a.parent().unwrap());
        systemctl(&["daemon-reload"]);
    }
    let _ = fs::remove_dir(raiz().join(nome)); // só se vazia: montada ou com arquivos, fica
    let mut reg = registro();
    reg.remove(nome);
    gravar_registro(&reg);
}

#[cfg(test)]
mod testes {
    use super::*;
    fn servidor(h: &str, i: usize) -> Result<HashMap<String, String>, String> {
        let mut c = HashMap::from([("host".to_string(), h.to_string())]);
        campos_servidor(&mut c, &PROVEDORES[9].protocolos[i]).map(|_| c)
    }
    #[test]
    fn enderecos() {
        let c = servidor("ftp://ana@casa.local:2121/", 1).unwrap();
        assert_eq!((c["host"].as_str(), c["port"].as_str(), c["user"].as_str()), ("casa.local", "2121", "ana"));
        assert_eq!(servidor("192.168.0.2", 1).unwrap()["user"], "anonymous");
        assert_eq!(servidor("192.168.0.2", 0).unwrap()["user"], "");
        assert_eq!(servidor("[fe80::1]:22", 0).unwrap()["host"], "[fe80::1]");
        assert!(servidor("casa/pasta", 0).is_err() && servidor("casa:x1", 0).is_err() && servidor("", 0).is_err());
        assert_eq!(nome_seguro(" Meu Drive! "), "Meu-Drive");
        assert_eq!(limpa_erro("2026/12/29 10:00:00 ERROR : falhou"), "falhou");
    }
}
