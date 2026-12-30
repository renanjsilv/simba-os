//! Pastas pessoais, formatação, atributos dos arquivos e estado de sincronização.
use crate::idioma::{DECIMAL, t};
use crate::tf;
use gtk::{gio, glib, prelude::*};
use serde_json::Value;
use std::{
    cell::RefCell,
    collections::HashMap,
    fs,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

pub static HOME: LazyLock<PathBuf> = LazyLock::new(glib::home_dir);

/// fast-content-type: só pelo nome (o content-type lê o começo do arquivo, o que numa nuvem é baixá-lo).
/// Sem filesystem::*: seria uma consulta à nuvem por arquivo.
pub const ATRIBUTOS: &str = "standard::name,standard::display-name,standard::type,standard::size,standard::icon,\
standard::symbolic-icon,standard::fast-content-type,standard::is-hidden,standard::is-backup,standard::is-symlink,\
standard::target-uri,standard::edit-name,time::modified,time::created,time::access,unix::mode,owner::user,\
access::can-read,access::can-write,access::can-execute,access::can-trash,access::can-delete,access::can-rename,\
thumbnail::path,thumbnail::failed,trash::orig-path,trash::deletion-date";

// ── segundo plano ───────────────────────────────────────────────────────────
/// Leva para outra thread (ou traz de volta) objetos GLib que só uma delas usa por vez.
pub struct Leva<T>(T);
unsafe impl<T> Send for Leva<T> {}
unsafe impl<T> Sync for Leva<T> {}
impl<T> Leva<T> {
    pub fn nova(x: T) -> Self {
        Leva(x)
    }
    pub fn tira(self) -> T {
        self.0
    }
    /// Só no laço do GTK. 
    pub fn ver(&self) -> &T {
        &self.0
    }
}

type Retorno = Box<dyn FnOnce(Box<dyn std::any::Any>)>;
thread_local! {
    static ESPERANDO: RefCell<(u64, HashMap<u64, Retorno>)> = RefCell::new((0, HashMap::new()));
}

/// Guarda `depois` no laço do GTK e devolve a senha para entregar o resultado de outra thread.
pub fn esperar<T: 'static>(depois: impl FnOnce(T) + 'static) -> u64 {
    ESPERANDO.with_borrow_mut(|(n, m)| {
        *n += 1;
        m.insert(*n, Box::new(move |x| if let Ok(x) = x.downcast::<T>() { depois(*x) }));
        *n
    })
}
pub fn entregar<T: 'static>(senha: u64, r: T) {
    let r = Leva::nova(r);
    glib::idle_add_once(move || {
        let r = r.tira();
        if let Some(f) = ESPERANDO.with_borrow_mut(|(_, m)| m.remove(&senha)) {
            f(Box::new(r));
        }
    });
}
/// f() numa thread; depois(resultado) de volta no GTK.
pub fn fundo<T: 'static>(f: impl FnOnce() -> T + Send + 'static, depois: impl FnOnce(T) + 'static) {
    let senha = esperar(depois);
    std::thread::spawn(move || entregar(senha, f()));
}
pub fn daqui(ms: u64, f: impl FnOnce() + 'static) {
    glib::timeout_add_local_once(Duration::from_millis(ms), f);
}

pub fn rodar(cmd: &str, args: &[String]) -> bool {
    let mut c = Command::new(cmd);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    unsafe { c.pre_exec(|| { libc::setsid(); Ok(()) }) };
    match c.spawn() {
        Ok(mut p) => {
            std::thread::spawn(move || p.wait()); // sem deixar zumbi: o programa fica residente
            true
        }
        Err(_) => false,
    }
}
pub fn existe_programa(n: &str) -> bool {
    glib::find_program_in_path(n).is_some()
}

// ── pastas pessoais ─────────────────────────────────────────────────────────
pub struct PastaPessoal {
    pub id: &'static str,
    pub nome: String,
    pub icone: &'static str,
    pub caminho: String,
}
pub fn pastas() -> &'static [PastaPessoal] {
    static P: LazyLock<Vec<PastaPessoal>> = LazyLock::new(|| {
        use glib::UserDirectory as D;
        [
            ("desktop", "Área de Trabalho", "user-desktop", D::Desktop, "Desktop"),
            ("downloads", "Downloads", "folder-download", D::Downloads, "Downloads"),
            ("documentos", "Documentos", "folder-documents", D::Documents, "Documents"),
            ("imagens", "Imagens", "folder-pictures", D::Pictures, "Pictures"),
            ("musicas", "Músicas", "folder-music", D::Music, "Music"),
            ("videos", "Vídeos", "folder-videos", D::Videos, "Videos"),
        ]
        .into_iter()
        .map(|(id, nome, icone, d, padrao)| PastaPessoal {
            id,
            nome: t(nome),
            icone,
            caminho: glib::user_special_dir(d).unwrap_or_else(|| HOME.join(padrao)).to_string_lossy().into(),
        })
        .collect()
    });
    &P
}
pub fn casa() -> String {
    HOME.to_string_lossy().into()
}
pub fn nome_pasta(p: &str) -> Option<String> {
    if p == casa() {
        let u = std::env::var("USER").unwrap_or_else(|_| t("Pasta pessoal"));
        let mut c = u.chars();
        return c.next().map(|x| x.to_uppercase().collect::<String>() + c.as_str());
    }
    pastas().iter().find(|x| x.caminho == p).map(|x| x.nome.clone())
}
pub fn icone_pasta(p: &str) -> Option<&'static str> {
    if p == casa() { Some("user-home") } else { pastas().iter().find(|x| x.caminho == p).map(|x| x.icone) }
}
pub fn curto(p: &str) -> String {
    p.strip_prefix(&casa()).map(|r| format!("~{r}")).unwrap_or_else(|| p.into())
}
pub fn base(p: &str) -> String {
    Path::new(p).file_name().map(|x| x.to_string_lossy().into()).unwrap_or_else(|| p.into())
}
pub fn pai(p: &str) -> String {
    Path::new(p).parent().map(|x| x.to_string_lossy().into()).unwrap_or_default()
}

// ── FileInfo ────────────────────────────────────────────────────────────────
pub fn texto(p: Option<PathBuf>) -> Option<String> {
    p.map(|p| p.to_string_lossy().into())
}
pub fn arquivo_de(i: &gio::FileInfo) -> Option<gio::File> {
    i.attribute_object("standard::file").and_downcast()
}
pub fn caminho_de(i: &gio::FileInfo) -> Option<String> {
    arquivo_de(i).and_then(|f| texto(f.path()))
}
pub fn eh_pasta(i: &gio::FileInfo) -> bool {
    matches!(i.file_type(), gio::FileType::Directory | gio::FileType::Mountable)
}
pub fn info_de(f: &gio::File) -> Option<gio::FileInfo> {
    let i = f.query_info(ATRIBUTOS, gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE).ok()?;
    i.set_attribute_object("standard::file", f);
    Some(i)
}
pub fn tipo(i: &gio::FileInfo) -> String {
    let a = if i.has_attribute("standard::content-type") { i.attribute_string("standard::content-type") } else { None };
    a.or_else(|| i.attribute_string("standard::fast-content-type")).map(Into::into).unwrap_or_default()
}
pub fn nome(i: &gio::FileInfo) -> String {
    i.display_name().into()
}
pub fn tipo_desc(i: &gio::FileInfo) -> String {
    if i.file_type() == gio::FileType::Directory {
        return t("Pasta de arquivos");
    }
    thread_local!(static D: RefCell<HashMap<String, String>> = RefCell::default());
    let ct = tipo(i);
    D.with_borrow_mut(|d| {
        d.entry(ct).or_insert_with_key(|ct| {
            let s = if ct == "application/x-desktop" { t("Atalho") } else if ct == "text/plain" { t("Documento de texto") } else if ct == "application/x-zerosize" { t("Arquivo vazio") } else if ct.is_empty() { String::new() } else { gio::content_type_get_description(ct).to_string() };
            let mut c = s.chars();
            c.next().map(|x| x.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_else(|| t("Arquivo"))
        })
        .clone()
    })
}
/// Atalho de programa ou de página (.desktop).
pub struct Atalho {
    pub caminho: String,
    pub icone: gio::Icon,
    pub comando: String,
    pub endereco: Option<String>,
    /// Só vale como atalho o que pode ser executado ou já é do sistema: um baixado da internet não
    /// ganha o ícone que pede nem abre sem perguntar.
    pub confiavel: bool,
    pub instalado: bool,
}
pub fn atalho_de(i: &gio::FileInfo) -> Option<Atalho> {
    use std::os::unix::fs::PermissionsExt;
    let caminho = caminho_de(i).filter(|p| tipo(i) == "application/x-desktop" && !em_nuvem(p) && !crate::remoto::dentro(p))?;
    let m = std::fs::metadata(&caminho).ok().filter(|m| m.is_file() && m.len() < 1 << 20)?;
    let k = glib::KeyFile::new();
    k.load_from_file(&caminho, glib::KeyFileFlags::NONE).ok()?;
    let v = |c: &str| k.string("Desktop Entry", c).map(String::from).ok().filter(|x| !x.is_empty());
    let tem = |p: &str| if p.contains('/') { std::path::Path::new(p).exists() } else { existe_programa(p) };
    let comando = v("Exec").unwrap_or_default();
    let programa = glib::shell_parse_argv(&comando).ok().and_then(|a| a.first().map(|x| x.to_string_lossy().into_owned()));
    let endereco = v("URL").filter(|_| v("Type").as_deref() == Some("Link"));
    // o tema prefere qualquer nome que ele mesmo tenha: o genérico só entra se o do programa não existir
    let achado = v("Icon").and_then(|p| if p.starts_with('/') {
        icone_de_arquivo(&p)
    } else {
        let n = [".png", ".svg", ".xpm"].iter().find_map(|e| p.strip_suffix(e)).unwrap_or(&p);
        gtk::IconTheme::for_display(&gtk::gdk::Display::default()?).has_icon(n).then(|| gio::ThemedIcon::new(n).upcast())
    });
    let icone = achado.unwrap_or_else(|| gio::ThemedIcon::new("application-x-executable").upcast());
    Some(Atalho {
        confiavel: m.permissions().mode() & 0o111 != 0 || caminho.starts_with("/usr/share/applications/") || dentro_de(&caminho, &HOME.join(".local/share/applications").to_string_lossy()),
        instalado: endereco.is_some() || (programa.is_some_and(|p| tem(&p)) && v("TryExec").is_none_or(|p| tem(&p))),
        caminho, icone, comando, endereco,
    })
}
/// Imagem de ícone num caminho qualquer. O GTK não desenha .ico (jogos e programas do Windows): vira PNG.
fn icone_de_arquivo(p: &str) -> Option<gio::Icon> {
    if ["png", "svg", "svgz"].iter().any(|e| p.to_lowercase().ends_with(&format!(".{e}"))) {
        return std::path::Path::new(p).is_file().then(|| gio::FileIcon::new(&gio::File::for_path(p)).upcast());
    }
    let b = gdk_pixbuf::Pixbuf::from_file(p).ok()?.save_to_bufferv("png", &[]).ok()?;
    Some(gio::BytesIcon::new(&glib::Bytes::from_owned(b)).upcast())
}
/// Ícone próprio de um atalho confiável.
pub fn icone_atalho(i: &gio::FileInfo) -> Option<gio::Icon> {
    atalho_de(i).filter(|a| a.confiavel).map(|a| a.icone)
}
/// Ícone de traço do tipo, sem cair num ícone colorido quando o tema não tem o do tipo.
pub fn simbolo(i: &gio::FileInfo) -> gio::Icon {
    let c = i.symbolic_icon();
    let Some(t) = c.as_ref().and_then(|c| c.downcast_ref::<gio::ThemedIcon>()) else { return c.unwrap_or_else(|| gio::ThemedIcon::new("text-x-generic-symbolic").upcast()) };
    let mut n: Vec<_> = t.names().into_iter().filter(|n| n.ends_with("-symbolic")).collect();
    n.push("text-x-generic-symbolic".into());
    gio::ThemedIcon::from_names(&n.iter().map(|x| x.as_str()).collect::<Vec<_>>()).upcast()
}
/// Data de criação ("time::created") ou de acesso ("time::access").
pub fn quando(i: &gio::FileInfo, k: &str) -> Option<glib::DateTime> {
    Some(i.attribute_uint64(k)).filter(|n| *n > 0).and_then(|n| glib::DateTime::from_unix_local(n as i64).ok())
}
pub fn modificado(i: &gio::FileInfo) -> u64 {
    i.attribute_uint64("time::modified")
}

/// Sem acentos e em minúsculas.
pub fn normalizar(s: &str) -> String {
    s.nfd().filter(|c| !is_combining_mark(*c)).flat_map(char::to_lowercase).collect()
}
/// Ordem natural: "foto 2" antes de "foto 10".
fn chave(s: &str) -> String {
    let (mut r, mut num) = (String::new(), String::new());
    let fecha = |r: &mut String, num: &mut String| {
        if !num.is_empty() {
            let n = num.trim_start_matches('0');
            r.push_str(&format!("{:03}{n}", n.len()));
            num.clear();
        }
    };
    for c in normalizar(s).chars() {
        if c.is_ascii_digit() {
            num.push(c);
        } else {
            fecha(&mut r, &mut num);
            r.push(c);
        }
    }
    fecha(&mut r, &mut num);
    r
}
fn guardado(i: &gio::FileInfo, k: &str, f: fn(&str) -> String) -> String {
    if let Some(v) = i.attribute_string(k) {
        return v.into();
    }
    let v = f(&i.display_name());
    i.set_attribute_string(k, &v);
    v
}
pub fn chave_nome(i: &gio::FileInfo) -> String {
    guardado(i, "simba::chave", chave)
}
pub fn nome_simples(i: &gio::FileInfo) -> String {
    guardado(i, "simba::norm", normalizar)
}

pub fn nome_livre(pasta: &str, nome: &str) -> String {
    let alvo = Path::new(pasta).join(nome);
    if fs::symlink_metadata(&alvo).is_err() {
        return alvo.to_string_lossy().into();
    }
    let (b, ext) = separa_ext(nome);
    let (b, ext) = match b.strip_suffix(".tar") {
        Some(x) => (x.to_string(), format!(".tar{ext}")),
        None => (b, ext),
    };
    (2..).map(|n| Path::new(pasta).join(format!("{b} ({n}){ext}"))).find(|p| fs::symlink_metadata(p).is_err()).unwrap().to_string_lossy().into()
}
/// ("foto", ".png"); nomes que começam com ponto não têm extensão.
pub fn separa_ext(n: &str) -> (String, String) {
    match n.rfind('.') {
        Some(k) if k > 0 && !n[..k].chars().all(|c| c == '.') => (n[..k].into(), n[k..].into()),
        _ => (n.into(), String::new()),
    }
}

// ── formatação ──────────────────────────────────────────────────────────────
pub fn tamanho(n: u64) -> String {
    if n == 1 {
        return t("1 byte");
    }
    if n < 1024 {
        return format!("{n} bytes");
    }
    let mut x = n as f64;
    for u in ["bytes", "KB", "MB", "GB", "TB"] {
        if x < 1024.0 || u == "TB" {
            return if x < 100.0 { format!("{x:.1} {u}").replace('.', *DECIMAL) } else { format!("{x:.0} {u}") };
        }
        x /= 1024.0;
    }
    String::new()
}
pub fn data(d: Option<glib::DateTime>) -> String {
    let (Some(d), Ok(agora)) = (d.and_then(|d| d.to_local().ok()), glib::DateTime::now_local()) else { return String::new() };
    let f = |s: &str| d.format(s).map(|x| x.to_string()).unwrap_or_default();
    let dia = |x: &glib::DateTime| (x.year(), x.day_of_year());
    if dia(&d) == dia(&agora) {
        return t("Hoje, ") + &f("%H:%M");
    }
    if agora.add_days(-1).is_ok_and(|o| dia(&d) == dia(&o)) {
        return t("Ontem, ") + &f("%H:%M");
    }
    f("%d/%m/%Y %H:%M")
}
pub fn itens(n: usize) -> String {
    if n == 1 { t("1 item") } else { tf!("%1 itens", n) }
}

// ── nuvem e sincronização ───────────────────────────────────────────────────
/// Campos de /proc/self/mounts: (dispositivo, ponto, tipo), com \040 etc. desfeitos.
pub fn montagens() -> Vec<(String, String, String)> {
    let solta = |s: &str| {
        let (b, mut out, mut i) = (s.as_bytes(), Vec::new(), 0);
        while i < b.len() {
            if b[i] == b'\\' && i + 3 < b.len() {
                if let Ok(x) = u8::from_str_radix(&s[i + 1..i + 4], 8) {
                    out.push(x);
                    i += 4;
                    continue;
                }
            }
            out.push(b[i]);
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    };
    fs::read("/proc/self/mounts")
        .map(|b| String::from_utf8_lossy(&b).lines().filter_map(|l| {
            let mut c = l.split(' ');
            Some((c.next()?.to_string(), solta(c.next()?), c.next()?.to_string()))
        }).collect())
        .unwrap_or_default()
}
pub fn dentro_de(p: &str, raiz: &str) -> bool {
    p == raiz || p.strip_prefix(raiz).is_some_and(|r| r.starts_with('/'))
}
pub fn em_nuvem(p: &str) -> bool {
    static C: Mutex<Option<(Instant, Vec<String>)>> = Mutex::new(None);
    let mut c = C.lock().unwrap();
    if c.as_ref().is_none_or(|(q, _)| q.elapsed() > Duration::from_secs(3)) {
        *c = Some((Instant::now(), montagens().into_iter().filter(|m| m.2.starts_with("fuse.rclone") && !m.1.contains("/simba-remoto/rede/")).map(|m| m.1).collect()));
    }
    c.as_ref().unwrap().1.iter().any(|r| dentro_de(p, r))
}
/// Arquivo inteiro no cache do rclone, se estiver lá (o cache é esparso: valem os metadados).
pub fn copia_em_cache(p: &str, tam: i64) -> Option<String> {
    let rel = p.strip_prefix(&format!("{}/", crate::nuvem::raiz().display()))?;
    let m: Value = serde_json::from_str(&fs::read_to_string(HOME.join(".cache/rclone/vfsMeta").join(rel)).ok()?).ok()?;
    let rs = m["Rs"].as_array()?;
    (tam > 0 && rs.len() == 1 && rs[0]["Pos"] == 0 && rs[0]["Size"] == tam && m["Size"] == tam)
        .then(|| HOME.join(".cache/rclone/vfs").join(rel).to_string_lossy().into())
}

#[derive(Default, Clone)]
struct Sinc {
    pastas: Vec<String>,
    sincronizando: bool,
    pausado: bool,
    erro: bool,
}
fn sinc() -> Sinc {
    thread_local!(static S: RefCell<Option<(Instant, Sinc)>> = const { RefCell::new(None) });
    S.with_borrow_mut(|s| {
        if s.as_ref().is_none_or(|x| x.0.elapsed() > Duration::from_secs(2)) {
            let ler = |p: &str| fs::read_to_string(HOME.join(p)).ok().and_then(|x| serde_json::from_str::<Value>(&x).ok());
            let mut n = Sinc::default();
            if let Some(c) = ler(".config/conta/config.json") {
                let mut mais = |x: &str| n.pastas.push(HOME.join(x).to_string_lossy().into());
                if c["categorias"]["documentos"].as_bool().unwrap_or(true) {
                    ["Documents", "Documentos"].into_iter().for_each(&mut mais);
                }
                if c["categorias"]["imagens"].as_bool().unwrap_or(true) {
                    ["Pictures", "Imagens"].into_iter().for_each(&mut mais);
                }
                ["Desktop", "Área de trabalho"].into_iter().for_each(&mut mais);
                c["pastas_personalizadas"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).for_each(mais);
            }
            if let Some(e) = ler(".local/state/conta/estado.json") {
                n.sincronizando = e["sincronizando"].as_bool().unwrap_or(false);
                n.pausado = e["pausado"].as_bool().unwrap_or(false);
                n.erro = e["resultado"] == "erro";
            }
            *s = Some((Instant::now(), n));
        }
        s.as_ref().unwrap().1.clone()
    })
}
/// (classe, ícone, dica) do estado na nuvem; None se o item não está em nenhuma.
pub fn status(i: &gio::FileInfo) -> Option<(&'static str, &'static str, String)> {
    let p = caminho_de(i)?;
    let ok = || Some(("ok", "simba-sync-ok-symbolic", t("Disponível neste dispositivo")));
    if em_nuvem(&p) {
        if eh_pasta(i) || copia_em_cache(&p, i.size()).is_some() {
            return ok();
        }
        return Some(("cloud", "simba-sync-offline-symbolic", t("Disponível quando conectado")));
    }
    let s = sinc();
    if !s.pastas.iter().any(|r| dentro_de(&p, r)) {
        return None;
    }
    if s.pausado {
        return Some(("paused", "simba-sync-paused-symbolic", t("Sincronização pausada")));
    }
    if s.erro {
        return Some(("error", "simba-sync-alert-symbolic", t("Erro de sincronização")));
    }
    let agora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    if s.sincronizando && agora.saturating_sub(modificado(i)) < 120 {
        return Some(("syncing", "simba-sync-syncing-symbolic", t("Sincronizando…")));
    }
    ok()
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn nomes() {
        assert!(chave("foto 2") < chave("foto 10"));
        assert!(chave("Água") < chave("banana"));
        assert_eq!(separa_ext("a.tar.gz"), ("a.tar".into(), ".gz".into()));
        assert_eq!(separa_ext(".bashrc"), (".bashrc".into(), "".into()));
        assert!(dentro_de("/a/b", "/a") && !dentro_de("/ab", "/a"));
        let d = std::env::temp_dir().join(format!("expl-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("a.tar.gz"), "").unwrap();
        assert!(nome_livre(d.to_str().unwrap(), "a.tar.gz").ends_with("a (2).tar.gz"));
        fs::remove_dir_all(d).unwrap();
    }
}
