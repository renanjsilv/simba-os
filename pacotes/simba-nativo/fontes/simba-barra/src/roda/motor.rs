//! Conversões e ferramentas da Roda de Arquivos, feitas pelos programas do sistema (ImageMagick, FFmpeg, suíte Craft…).
//! O original nunca é tocado: o resultado nasce numa pasta escondida ao lado dele e só aparece, com nome livre, quando está pronto.
//! Portado do FileWheel (MIT, © 2026 FileWheel Linux contributors; ver filewheel-MIT.txt).

use crate::dados::{self, t};
use std::{collections::{HashMap, HashSet}, ffi::{CString, OsStr, OsString}, fs, io::Read, os::unix::{ffi::OsStrExt, fs::DirBuilderExt, process::CommandExt}, path::{Path, PathBuf}, process::{Command, Stdio}, sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed}, time::{Duration, Instant}};

type R<T> = Result<T, String>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tipo { Imagem, Video, Audio, Documento, Pdf, Slides, Planilha, Legenda, Compactado, Outro, Pasta }
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Modo { Converter, Ferramentas, Acoes }
use {Modo::*, Tipo::*};

pub fn extensao(p: &Path) -> String { p.extension().unwrap_or_default().to_string_lossy().to_lowercase() }
/// "copia.tar.xz" → verdadeiro: um .xz solto não é um pacote de arquivos.
fn tem_tar(p: &Path) -> bool { p.file_stem().is_some_and(|s| Path::new(s).extension().is_some_and(|e| e.eq_ignore_ascii_case("tar"))) }
impl Tipo {
    pub fn de(p: &Path) -> Tipo {
        let e = extensao(p);
        if p.is_dir() && !matches!(&*e, "pages" | "rtfd") { return Pasta }
        match &*e {
            "png" | "jpg" | "jpeg" | "jfif" | "webp" | "heic" | "heif" | "tif" | "tiff" | "avif" | "bmp" | "svg" => Imagem,
            "mp4" | "mov" | "mkv" | "avi" | "wmv" | "webm" | "m4v" | "gif" | "mpg" | "mpeg" | "3gp" => Video,
            "mp3" | "m4a" | "wav" | "flac" | "ogg" | "opus" | "aif" | "aiff" | "wma" | "aac" => Audio,
            "txt" | "md" | "markdown" | "doc" | "docx" | "rtf" | "html" | "htm" | "odt" | "pages" | "epub" | "rtfd" | "textclipping" => Documento,
            "pdf" => Pdf,
            "ppt" | "pptx" | "odp" | "deckcraft" => Slides,
            "xls" | "xlsx" | "ods" | "csv" | "tsv" => Planilha,
            "srt" | "vtt" => Legenda,
            "zip" | "tar" | "gz" | "gzip" | "tgz" | "rar" | "7z" => Compactado,
            "xz" | "bz2" | "zst" if tem_tar(p) => Compactado,
            _ => Outro,
        }
    }
}

pub fn menu(tipo: Tipo, modo: Modo) -> &'static [&'static str] {
    match (modo, tipo) {
        (Acoes, _) => &["Copiar caminho", "Mostrar na pasta", "Abrir", "Pré-visualizar", "Excluir"],
        (Converter, Imagem) => &["JPG", "PNG", "WEBP", "HEIC", "TIFF", "AVIF", "BMP", "PDF"],
        (Converter, Video) => &["MP4", "MOV", "MKV", "WEBM", "AVI", "WMV", "GIF", "MP3"],
        (Converter, Audio) => &["MP3", "M4A", "WAV", "FLAC", "OGG", "OPUS", "AIFF", "WMA"],
        (Converter, Documento) => &["PDF", "DOCX", "MD", "TXT", "EPUB", "HTML"],
        (Converter, Pdf) => &["DOCX", "PPTX", "XLSX", "JPG", "PNG", "EPUB", "TXT", "MD"],
        (Converter, Slides) => &["PDF", "PPTX", "JPG", "PNG"],
        (Converter, Planilha) => &["XLSX", "ODS", "CSV", "TSV", "PDF"],
        (Converter, Legenda) => &["SRT", "VTT", "TXT"],
        (Converter, Compactado) | (_, Pasta) => &["ZIP", "TAR", "GZIP"],
        (Ferramentas, Imagem) => &["Reduzir para 1280", "Comprimir", "Tirar metadados", "Girar 90°", "Tons de cinza"],
        (Ferramentas, Video) => &["Comprimir", "Tirar metadados", "Tirar o som", "Primeiros 10 s", "Extrair quadro"],
        (Ferramentas, Audio) => &["Tirar metadados", "Normalizar", "Primeiros 30 s", "Mono", "Comprimir"],
        (Ferramentas, Documento) => &["Copiar texto", "Contar palavras", "ZIP"],
        (Ferramentas, Pdf) => &["ZIP", "Tirar metadados"],
        _ => &["ZIP", "SHA-256"],
    }
}
/// O que serve para todos os arquivos ao mesmo tempo; sem nada em comum, sobra compactar e conferir.
pub fn opcoes(arqs: &[PathBuf], modo: Modo) -> Vec<&'static str> {
    let Some(p) = arqs.first() else { return menu(Imagem, modo).to_vec() };
    let v: Vec<_> = menu(Tipo::de(p), modo).iter().copied().filter(|o| arqs.iter().all(|a| menu(Tipo::de(a), modo).contains(o))).collect();
    if !v.is_empty() { v } else if arqs.iter().all(|a| a.is_file()) { vec!["ZIP", "SHA-256"] } else { vec!["ZIP"] }
}

// ── o que está instalado ────────────────────────────────────────────────────
/// Por que uma opção não funciona agora e, se resolver, o pacote que falta.
#[derive(Clone, Debug, PartialEq)]
pub struct Falta { pub texto: String, pub pacote: Option<(&'static str, &'static str)> }
#[derive(Clone, Default)]
pub struct Motores { tem: HashSet<&'static str>, imagens: HashMap<String, (bool, bool)>, codecs: HashSet<String> }
// sem pacote: a suíte Craft vem com o Simba OS e se atualiza por fora do pacman
const PROGRAMAS: [(&str, &str, &str); 12] = [("wordcraft-cli", "", "WordCraft"), ("gridcraft-cli", "", "GridCraft"), ("deckcraft-cli", "", "DeckCraft"), ("pdfcraft-cli", "", "PdfCraft"),
    ("magick", "imagemagick", "ImageMagick"), ("ffmpeg", "ffmpeg", "FFmpeg"), ("libreoffice", "libreoffice-fresh", "LibreOffice"), ("pdftoppm", "poppler", "Poppler"),
    ("pdftotext", "poppler", "Poppler"), ("qpdf", "qpdf", "QPDF"), ("bsdtar", "libarchive", "libarchive"), ("python3", "python", "Python")];

impl Motores {
    pub fn achar() -> Motores {
        let pastas: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
        let tem: HashSet<_> = PROGRAMAS.iter().map(|p| p.0).filter(|n| pastas.iter().any(|d| d.join(n).is_file())).collect();
        let (a, b) = std::thread::scope(|s| {
            let a = s.spawn(|| if tem.contains("magick") { dados::saida(&["magick", "-list", "format"]) } else { String::new() });
            let b = if tem.contains("ffmpeg") { dados::saida(&["ffmpeg", "-hide_banner", "-encoders"]) } else { String::new() };
            (a.join().unwrap_or_default(), b)
        });
        Motores { tem, imagens: formatos(&a), codecs: codecs(&b) }
    }
    pub fn falta(&self, arq: &Path, modo: Modo, op: &str) -> Option<Falta> {
        if modo == Acoes || op == "SHA-256" { return None }
        let (tipo, ext) = (Tipo::de(arq), extensao(arq));
        for n in self.precisa(tipo, &ext, op) {
            if !self.tem.contains(n) {
                let p = PROGRAMAS.iter().find(|p| p.0 == n).unwrap();
                return Some(Falta { texto: format!("{} {}", t("Precisa do"), p.2), pacote: (!p.1.is_empty()).then_some((p.1, p.2)) });
            }
        }
        let so = |texto: String| Some(Falta { texto, pacote: None });
        if tipo == Imagem && op != "ZIP" {
            let (le, grava) = (formato(&ext), formato(&saida_imagem(modo, op, &ext)));
            if !self.imagens.get(&le).is_some_and(|x| x.0) { return so(format!("{} {le}", t("Este sistema não lê imagens"))) }
            if !self.imagens.get(&grava).is_some_and(|x| x.1) { return so(format!("{} {grava}", t("Este sistema não grava imagens"))) }
        }
        if matches!(tipo, Video | Audio) {
            let r = receita(tipo, modo, op, &ext).unwrap_or_default();
            if let Some(c) = r.windows(2).find(|a| matches!(a[0], "-c:v" | "-c:a") && a[1] != "copy" && !self.codecs.contains(a[1])) { return so(format!("{} {}", t("O FFmpeg instalado não tem o codificador"), c[1])) }
        }
        None
    }
    /// Quem converte de um formato de escritório para outro: a suíte Craft, que já vem no sistema; o LibreOffice fica para o que ela não faz.
    fn escritorio(&self, de: &str, para: &str) -> &'static str {
        let craft = match (de, para) {
            ("txt" | "md" | "markdown" | "doc" | "docx" | "rtf" | "html" | "htm" | "odt", "pdf" | "docx" | "md" | "txt" | "html") => "wordcraft-cli",
            ("xlsx" | "xls" | "ods" | "csv" | "tsv", "xlsx" | "csv" | "tsv" | "pdf") => "gridcraft-cli",
            ("pptx" | "ppt" | "deckcraft", "pdf" | "pptx") => "deckcraft-cli",
            ("pdf", "docx" | "pptx" | "md") => "pdfcraft-cli",
            _ => return "libreoffice",
        };
        // destes o GridCraft só traz os dados, sem cores nem gráficos
        let perde = matches!((de, para), ("xls" | "ods", "xlsx" | "pdf"));
        if de != "deckcraft" && (!self.tem.contains(craft) || perde && self.tem.contains("libreoffice")) { "libreoffice" } else { craft }
    }
    fn precisa(&self, tipo: Tipo, ext: &str, op: &str) -> Vec<&'static str> {
        // estes viram antes algo que qualquer um abre
        let de = match ext { "epub" => "html", "rtfd" => "rtf", "textclipping" => "txt", "csv" | "tsv" => "xlsx", e => e };
        let por = |para: &str| self.escritorio(de, para);
        let mut v = match (tipo, op) {
            (_, "ZIP" | "TAR" | "GZIP") => vec!["bsdtar"],
            (Imagem, _) => vec!["magick"],
            (Video | Audio, _) => vec!["ffmpeg"],
            (Pdf, "Tirar metadados") => vec!["qpdf"],
            (Pdf, "PNG" | "JPG") => vec!["pdftoppm"],
            (Pdf, "TXT" | "MD") => vec!["pdftotext"],
            (Pdf, "EPUB") => vec!["pdftotext", "python3"],
            (Pdf, "PPTX") => vec![por("pptx")],
            (Pdf, "XLSX") => vec!["pdftotext", "python3"],
            (Pdf, _) => vec!["pdftotext", por("docx")],
            (Slides, "PNG" | "JPG") => match por("pdf") { "deckcraft-cli" if op == "PNG" => vec!["deckcraft-cli"], "deckcraft-cli" => vec!["deckcraft-cli", "magick"], p => vec![p, "pdftoppm"] },
            (Documento, "Copiar texto" | "Contar palavras") if puro(ext) => vec![],
            (Documento, "Copiar texto" | "Contar palavras") => vec![por("txt")],
            (Documento, "EPUB") => vec![por("txt"), "python3"],
            (Documento | Slides | Planilha, _) => vec![por(&op.to_lowercase())],
            (Legenda, "SRT" | "VTT") => vec!["ffmpeg"],
            _ => vec![],
        };
        if op != "ZIP" && matches!(ext, "epub" | "textclipping" | "csv" | "tsv") || matches!(ext, "gz" | "gzip") && tipo == Compactado { v.push("python3") }
        v
    }
}
fn puro(ext: &str) -> bool { matches!(ext, "txt" | "md" | "markdown") }
/// `magick -list format`: nome → (lê, grava). O módulo no meio some nas versões novas.
fn formatos(s: &str) -> HashMap<String, (bool, bool)> {
    s.lines().filter_map(|l| {
        let c: Vec<&str> = l.split_whitespace().collect();
        let m = c.get(1..3)?.iter().find(|m| m.len() == 3 && m.bytes().all(|b| b"rw-+".contains(&b)))?;
        Some((c[0].trim_end_matches('*').into(), (m.starts_with('r'), m.as_bytes()[1] == b'w')))
    }).collect()
}
fn codecs(s: &str) -> HashSet<String> {
    s.lines().filter_map(|l| { let mut c = l.split_whitespace(); let (m, n) = (c.next()?, c.next()?); (m.len() == 6 && m.starts_with(['V', 'A', 'S']) && n != "=").then(|| n.to_string()) }).collect()
}
fn formato(ext: &str) -> String { match &*ext.to_uppercase() { "JPG" | "JPEG" | "JFIF" => "JPEG".into(), "TIF" => "TIFF".into(), "HEIF" => "HEIC".into(), o => o.into() } }
/// SVG só entra: girar ou reduzir um devolve PNG, porque o resultado já não é desenho vetorial.
fn saida_imagem(modo: Modo, op: &str, ext: &str) -> String { if modo == Converter { op.to_lowercase() } else if op == "Comprimir" { "jpg".into() } else if ext == "svg" { "png".into() } else { ext.into() } }

// ── pasta de trabalho, nome livre e processos ───────────────────────────────
struct Obra(PathBuf);
impl Obra {
    fn nova(em: &Path) -> R<Obra> {
        static N: AtomicU64 = AtomicU64::new(0);
        let p = em.join(format!(".simba-roda-{}-{}", std::process::id(), N.fetch_add(1, Relaxed)));
        match fs::DirBuilder::new().mode(0o700).create(&p) { Ok(()) => Ok(Obra(p)), Err(e) => Err(format!("{} {}: {e}", t("Não dá para gravar em"), em.display())) }
    }
    fn em(&self, n: impl AsRef<Path>) -> PathBuf { self.0.join(n) }
}
impl Drop for Obra { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

/// Tira de `pasta` as obras de quem caiu no meio (falta de luz, sessão encerrada).
pub fn limpar(pasta: &Path) {
    for e in fs::read_dir(pasta).into_iter().flatten().flatten() {
        let n = e.file_name();
        let Some(pid) = n.to_str().and_then(|n| n.strip_prefix(".simba-roda-")?.split_once('-')).and_then(|x| x.0.parse::<u32>().ok()) else { continue };
        if !Path::new("/proc").join(pid.to_string()).exists() { let _ = fs::remove_dir_all(e.path()); }
    }
}

/// Põe `pronto` ao lado do original com um nome que ninguém usa ("foto.png", "foto 2.png"…); nunca por cima de nada.
fn entregar(orig: &Path, sufixo: &str, ext: &str, pronto: &Path) -> R<Feito> {
    let vazio = if pronto.is_dir() { fs::read_dir(pronto).map_or(true, |mut d| d.next().is_none()) } else { fs::metadata(pronto).map_or(0, |m| m.len()) == 0 };
    if vazio { return Err(t("O conversor não produziu nada")) }
    let mut raiz = if orig.is_dir() { orig.file_name() } else { orig.file_stem() }.unwrap_or(OsStr::new("arquivo"));
    if !orig.is_dir() && tem_tar(orig) { raiz = Path::new(raiz).file_stem().unwrap_or(raiz) }
    let c = |p: &Path| CString::new(p.as_os_str().as_bytes()).map_err(|e| e.to_string());
    let de = c(pronto)?;
    for n in 1..100_000 {
        let mut nome = raiz.to_os_string();
        nome.push(sufixo);
        if n > 1 { nome.push(format!(" {n}")) }
        if !ext.is_empty() { nome.push("."); nome.push(ext) }
        let para = orig.with_file_name(nome);
        let pc = c(&para)?;
        // Seguro: dois caminhos terminados em zero, vivos até o fim da chamada
        if unsafe { libc::renameat2(libc::AT_FDCWD, de.as_ptr(), libc::AT_FDCWD, pc.as_ptr(), libc::RENAME_NOREPLACE) } == 0 { return Ok(Feito { saida: Some(para), copia: None }) }
        let e = std::io::Error::last_os_error();
        match e.raw_os_error() {
            Some(libc::EEXIST) => continue,
            // pendrive e pasta de rede podem não saber "só se não existir"
            Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP) => { if para.symlink_metadata().is_ok() { continue } fs::rename(pronto, &para).map_err(|e| e.to_string())?; return Ok(Feito { saida: Some(para), copia: None }) }
            _ => return Err(format!("{} {}: {e}", t("Não dá para gravar em"), para.display())),
        }
    }
    Err(t("Arquivos demais com este nome"))
}

pub const CANCELADO: &str = "cancelado";
/// Roda um programa até o fim. Cancelar derruba também tudo que ele abriu.
fn processo(prog: &str, args: &[&OsStr], obra: &Obra, cancela: &AtomicBool) -> R<String> {
    if cancela.load(Relaxed) { return Err(CANCELADO.into()) }
    let (so, se) = (obra.em("saida.log"), obra.em("erro.log"));
    let abrir = |p: &Path| fs::File::create(p).map_err(|e| e.to_string());
    let mut c = Command::new(prog);
    c.args(args).current_dir(&obra.0).env("LC_CTYPE", "C.UTF-8").stdin(Stdio::null()).stdout(abrir(&so)?).stderr(abrir(&se)?).process_group(0);
    // Seguro: só uma chamada simples do sistema entre fork e exec; converter não pode deixar a área de trabalho lenta
    unsafe { c.pre_exec(|| { libc::nice(10); Ok(()) }); }
    let mut f = c.spawn().map_err(|e| format!("{prog}: {e}"))?;
    let ini = Instant::now();
    let fim = loop {
        let parar = cancela.load(Relaxed);
        if parar || ini.elapsed() > Duration::from_secs(4 * 3600) {
            // Seguro: o filho é o líder do grupo e ainda não foi recolhido, então o número é dele
            unsafe { libc::kill(-(f.id() as i32), libc::SIGKILL); }
            let _ = f.wait();
            return Err(if parar { CANCELADO.into() } else { t("Demorou demais") });
        }
        match f.try_wait() { Ok(Some(s)) => break s, Ok(None) => std::thread::sleep(Duration::from_millis(30)), Err(e) => return Err(e.to_string()) }
    };
    let ler = |p: &Path| { let mut v = vec![]; let _ = fs::File::open(p).and_then(|f| f.take(4 << 20).read_to_end(&mut v)); String::from_utf8_lossy(&v).into_owned() };
    if fim.success() { return Ok(ler(&so)) }
    Err(explicar(prog, &ler(&se)))
}
/// O motivo em palavras comuns; o que não for conhecido sai como o programa disse.
fn explicar(prog: &str, e: &str) -> String {
    let tem = |l: &[&str]| l.iter().any(|x| e.contains(x));
    if tem(&["does not contain any stream", "matches no streams"]) { return t("Este arquivo não tem som") }
    if tem(&["Incorrect password", "invalid password", "protected by a password", "password-protected", "is encrypted"]) { return t("Este arquivo tem senha") }
    if tem(&["source file could not be loaded"]) { return t("O LibreOffice não conseguiu ler este arquivo") }
    if tem(&["No space left"]) { return t("O disco está cheio") }
    if tem(&["Invalid data found", "improper image header", "no decode delegate", "Couldn't find trailer", "Unrecognized archive format", "insufficient image data", "not a valid zip", "can read"]) { return t("O arquivo está danificado ou não é o que o nome diz") }
    // o FFmpeg diz a causa primeiro e as consequências depois
    let l: Vec<&str> = e.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    format!("{prog}: {}", if prog == "ffmpeg" { l.first() } else { l.last() }.copied().unwrap_or("?"))
}

// ── o serviço ───────────────────────────────────────────────────────────────
pub struct Feito { pub saida: Option<PathBuf>, pub copia: Option<String> }
struct Vez<'a> { orig: &'a Path, ext: String, obra: Obra, motores: &'a Motores, cancela: &'a AtomicBool }

pub fn fazer(orig: &Path, modo: Modo, op: &str, motores: &Motores, cancela: &AtomicBool) -> R<Feito> {
    let orig = std::path::absolute(orig).map_err(|e| e.to_string())?;
    if !orig.exists() { return Err(t("O arquivo não existe mais")) }
    let tipo = Tipo::de(&orig);
    if modo == Acoes || !menu(tipo, modo).contains(&op) && op != "ZIP" && !(op == "SHA-256" && orig.is_file()) { return Err(t("Esta opção não serve para este arquivo")) }
    if let Some(f) = motores.falta(&orig, modo, op) { return Err(f.texto) }
    // quem só copia texto não precisa poder gravar na pasta do original
    let so_copia = matches!(op, "SHA-256" | "Copiar texto" | "Contar palavras");
    let tmp = std::env::temp_dir();
    let v = Vez { orig: &orig, ext: extensao(&orig), obra: Obra::nova(if so_copia { &tmp } else { orig.parent().unwrap_or(&tmp) })?, motores, cancela };
    let copia = |s: String| Ok(Feito { saida: None, copia: Some(s) });
    match (tipo, op) {
        (_, "SHA-256") => { let s = v.rodar("sha256sum", &["--".as_ref(), orig.as_os_str()])?; copia(s.trim_start_matches('\\').chars().take(64).collect()) }
        (_, "ZIP" | "TAR" | "GZIP") => v.compactar(tipo, op),
        (Documento, "Copiar texto" | "Contar palavras") => {
            let s = if puro(&v.ext) { texto(&fs::read(&orig).map_err(|e| e.to_string())?) } else { let f = v.documento()?; texto(&fs::read(v.escritorio(&f, "txt")?).map_err(|e| e.to_string())?) };
            let s = s.trim_start_matches('\u{feff}');
            if s.trim().is_empty() { return Err(t("Não há texto neste arquivo")) }
            copia(if op == "Contar palavras" { s.split_whitespace().count().to_string() } else { s.into() })
        }
        (Pdf, _) => v.pdf(op),
        (Documento | Planilha | Slides, _) => {
            let f = v.documento()?;
            if tipo == Slides && matches!(op, "PNG" | "JPG") {
                if motores.escritorio(&v.ext, "pdf") == "deckcraft-cli" { return v.quadros(&f, op) }
                let p = v.escritorio(&f, "pdf")?; return v.paginas(&p, op);
            }
            if op == "EPUB" { let p = v.escritorio(&f, "txt")?; return v.epub(&p) }
            let ext = op.to_lowercase();
            // o CSV já chegou aqui como XLSX
            entregar(&orig, "", &ext, &if ext == "xlsx" && extensao(&orig) != ext && extensao(&f) == ext { f } else { v.escritorio(&f, &ext)? })
        }
        (Legenda, _) => v.legenda(op),
        (Imagem, _) => v.imagem(modo, op),
        _ => v.midia(tipo, modo, op),
    }
}
/// UTF-8 ou, se não for, o Latin-1 dos arquivos antigos.
fn texto(b: &[u8]) -> String { String::from_utf8(b.to_vec()).unwrap_or_else(|_| b.iter().map(|c| *c as char).collect()) }

impl Vez<'_> {
    fn rodar(&self, prog: &str, a: &[&OsStr]) -> R<String> { processo(prog, a, &self.obra, self.cancela) }
    /// O original com um nome simples dentro da obra: `[1]`, `%d`, `:` e `-` no nome não viram ordem para ninguém.
    fn entrada(&self) -> R<PathBuf> {
        let p = self.obra.em(format!("entrada.{}", self.ext));
        if p.symlink_metadata().is_err() { std::os::unix::fs::symlink(self.orig, &p).or_else(|_| fs::copy(self.orig, &p).map(|_| ())).map_err(|e| e.to_string())? }
        Ok(p)
    }
    fn auxiliar(&self, acao: &str, de: &Path, para: &Path) -> R<()> {
        let nome = self.orig.file_stem().unwrap_or_default();
        self.rodar("python3", &["-I".as_ref(), "-c".as_ref(), include_str!("formatos.py").as_ref(), acao.as_ref(), de.as_os_str(), para.as_os_str(), nome, dados::idioma().split('_').next().unwrap_or("pt").as_ref()]).map(|_| ())
    }
    fn imagem(&self, modo: Modo, op: &str) -> R<Feito> {
        let ext = saida_imagem(modo, op, &self.ext);
        let (mut de, para) = (self.entrada()?.into_os_string(), self.obra.em(format!("pronto.{ext}")));
        // de um arquivo com vários quadros sai o primeiro; só o PDF leva todos
        if op != "PDF" { de.push("[0]") }
        let mut a: Vec<&str> = vec![];
        // desenho vetorial sem fundo continua sem fundo
        if self.ext == "svg" { a.extend(["-background", "none"]) }
        let antes = a.len();
        // primeiro põe a foto em pé, senão girar parte do lado errado e tirar metadados a deixa deitada
        a.push("-auto-orient");
        let branco = ["-background", "white", "-alpha", "remove", "-alpha", "off"];
        match op {
            "JPG" | "BMP" | "PDF" => a.extend(branco),
            "WEBP" => a.extend(["-quality", "85"]),
            "Reduzir para 1280" => a.extend(["-resize", "1280x1280>"]),
            "Comprimir" => { a.extend(branco); a.extend(["-quality", "60"]) }
            "Tirar metadados" => a.push("-strip"),
            "Girar 90°" => a.extend(["-rotate", "90"]),
            "Tons de cinza" => a.extend(["-colorspace", "Gray"]),
            _ => {}
        }
        let mut v: Vec<&OsStr> = a[..antes].iter().map(|s| s.as_ref()).collect();
        v.push(&de);
        v.extend(a[antes..].iter().map(|s| -> &OsStr { s.as_ref() }));
        v.push(para.as_os_str());
        self.rodar("magick", &v)?;
        entregar(self.orig, &sufixo(modo, op), &ext, &para)
    }
    fn midia(&self, tipo: Tipo, modo: Modo, op: &str) -> R<Feito> {
        let ext = match (modo, op, tipo) { (Converter, ..) => op.to_lowercase(), (_, "Comprimir", Audio) => "mp3".into(), (_, "Comprimir", _) => "mp4".into(), (_, "Extrair quadro", _) => "png".into(), _ => self.ext.clone() };
        let (de, para) = (self.entrada()?, self.obra.em(format!("pronto.{ext}")));
        let mut v: Vec<&OsStr> = ["-nostdin", "-y", "-v", "error", "-i"].iter().map(|s| s.as_ref()).collect();
        v.push(de.as_os_str());
        let r = receita(tipo, modo, op, &self.ext)?;
        v.extend(r.iter().map(|s| -> &OsStr { s.as_ref() }));
        v.push(para.as_os_str());
        self.rodar("ffmpeg", &v)?;
        entregar(self.orig, &sufixo(modo, op), &ext, &para)
    }
    fn pdf(&self, op: &str) -> R<Feito> {
        let de = self.entrada()?;
        match op {
            "Tirar metadados" => {
                let para = self.obra.em("pronto.pdf");
                self.rodar("qpdf", &["--warning-exit-0".as_ref(), "--remove-info".as_ref(), "--remove-metadata".as_ref(), de.as_os_str(), para.as_os_str()])?;
                return entregar(self.orig, &sufixo(Ferramentas, op), "pdf", &para);
            }
            "PNG" | "JPG" => return self.paginas(&de, op),
            "PPTX" => return entregar(self.orig, "", "pptx", &self.escritorio(&de, "pptx")?),
            _ => {}
        }
        // com colunas alinhadas para texto e planilha; sem, para o que vira parágrafo
        let para = self.obra.em(if op == "XLSX" { "texto.csv" } else { "texto.txt" });
        let mut v: Vec<&OsStr> = if matches!(op, "TXT" | "XLSX") { vec!["-layout".as_ref()] } else { vec![] };
        v.extend([de.as_os_str(), para.as_os_str()]);
        self.rodar("pdftotext", &v)?;
        let s = texto(&fs::read(&para).map_err(|e| e.to_string())?);
        if s.trim().is_empty() { return Err(t("Este PDF é uma imagem, sem texto dentro. Converta para JPG ou PNG.")) }
        // o PdfCraft reconhece títulos, negrito e tabelas; sem ele vai o texto corrido
        let pdfcraft = self.motores.tem.contains("pdfcraft-cli");
        match op {
            "XLSX" => { fs::write(&para, linhas_em_celulas(&s)).map_err(|e| e.to_string())?; entregar(self.orig, "", "xlsx", &self.tabela(&para)?) }
            "EPUB" => self.epub(&para),
            "DOCX" => entregar(self.orig, "", "docx", &self.escritorio(if pdfcraft { &de } else { &para }, "docx")?),
            "MD" if pdfcraft => entregar(self.orig, "", "md", &self.escritorio(&de, "md")?),
            _ => entregar(self.orig, "", &op.to_lowercase(), &para),
        }
    }
    /// Uma imagem por página, numa pasta.
    fn paginas(&self, pdf: &Path, op: &str) -> R<Feito> {
        let p = self.obra.em("paginas");
        fs::create_dir(&p).map_err(|e| e.to_string())?;
        self.rodar("pdftoppm", &[if op == "PNG" { "-png" } else { "-jpeg" }.as_ref(), "-r".as_ref(), "300".as_ref(), pdf.as_os_str(), p.join(t("página")).as_os_str()])?;
        entregar(self.orig, &format!(" ({})", t("páginas")), "", &p)
    }
    /// Os slides desenhados pelo próprio DeckCraft, em 4K: dez vezes mais rápido que passar por PDF.
    fn quadros(&self, de: &Path, op: &str) -> R<Feito> {
        confere(de)?;
        let (png, jpg) = (self.obra.em("quadros"), self.obra.em("paginas"));
        for p in [&png, &jpg] { fs::create_dir(p).map_err(|e| e.to_string())? }
        self.rodar("deckcraft-cli", &["render".as_ref(), de.as_os_str(), "--all".as_ref(), "--scale".as_ref(), "4".as_ref(), png.as_os_str()])?;
        // caminho relativo à obra: o nome da pasta da pessoa pode ter colchetes, que aqui seriam um padrão
        if op == "JPG" { self.rodar("magick", &["mogrify", "-path", "paginas", "-format", "jpg", "-quality", "90", "quadros/*.png"].map(|s| s.as_ref()))? ; }
        entregar(self.orig, &format!(" ({})", t("páginas")), "", if op == "JPG" { &jpg } else { &png })
    }
    fn epub(&self, txt: &Path) -> R<Feito> { let p = self.obra.em("pronto.epub"); self.auxiliar("epub-novo", txt, &p)?; entregar(self.orig, "", "epub", &p) }
    /// Deixa o documento num formato que os programas de escritório abrem.
    fn documento(&self) -> R<PathBuf> {
        match &*self.ext {
            "rtfd" => fs::read_dir(self.orig).ok().into_iter().flatten().flatten().map(|e| e.path()).find(|p| extensao(p) == "rtf").ok_or_else(|| t("Não há texto neste arquivo")),
            "pages" if self.orig.is_dir() => { let p = self.obra.em("documento.pages"); self.rodar("bsdtar", &["--format=zip".as_ref(), "-cf".as_ref(), p.as_os_str(), "-C".as_ref(), self.orig.as_os_str(), ".".as_ref()])?; Ok(p) }
            "epub" => { let p = self.obra.em("documento.html"); self.auxiliar("epub", self.orig, &p)?; Ok(p) }
            "csv" | "tsv" => self.tabela(self.orig),
            "textclipping" => { let p = self.obra.em("documento.txt"); self.auxiliar("textclipping", self.orig, &p)?; Ok(p) }
            _ => self.entrada(),
        }
    }
    /// CSV ou TSV em XLSX feito por nós: abrindo direto, "1/2" vira data americana, "0012" perde os zeros e "1,5" fica como texto.
    fn tabela(&self, csv: &Path) -> R<PathBuf> {
        let s = texto(&fs::read(csv).map_err(|e| e.to_string())?);
        let s = s.trim_start_matches('\u{feff}');
        let (de, para) = (self.obra.em(format!("tabela.{}", match separador(s, &extensao(csv)) { ';' => "ponto", '\t' => "tab", _ => "virgula" })), self.obra.em("tabela.xlsx"));
        fs::write(&de, s).map_err(|e| e.to_string())?;
        self.auxiliar("tabela", &de, &para)?;
        Ok(para)
    }
    fn escritorio(&self, de: &Path, ext: &str) -> R<PathBuf> {
        let origem = extensao(de);
        confere(de)?;
        let prog = self.motores.escritorio(&origem, ext);
        if prog == "libreoffice" { return self.libreoffice(de, &origem, ext) }
        let para = self.obra.em(format!("pronto.{ext}"));
        if prog == "pdfcraft-cli" {
            let passos = self.obra.em("passos.json");
            fs::write(&passos, serde_json::json!([{"tool": "doc_open", "args": {"path": de.to_string_lossy()}}, {"tool": "doc_export_office", "args": {"doc": 1, "path": para.to_string_lossy()}}]).to_string()).map_err(|e| e.to_string())?;
            self.rodar(prog, &["run".as_ref(), "--script".as_ref(), passos.as_os_str()])?;
        } else {
            self.rodar(prog, &["convert".as_ref(), de.as_os_str(), para.as_os_str()])?;
        }
        if para.is_file() { Ok(para) } else { Err(t("O conversor não produziu nada")) }
    }
    fn libreoffice(&self, de: &Path, origem: &str, ext: &str) -> R<PathBuf> {
        let tipo = if origem == "pdf" { Slides } else { Tipo::de(de) };
        let csv = |sep: char| format!("Text - txt - csv (StarCalc):{},34,76,1,,0,false,true,false,false,false,0", sep as u32);
        let filtro = match ext {
            "txt" => "txt:Text (encoded):UTF8".into(), "md" => "md:Markdown".into(), "html" => "html:HTML (StarWriter)".into(), "docx" => "docx:Office Open XML Text".into(),
            "pptx" => "pptx:Impress MS PowerPoint 2007 XML".into(), "xlsx" => "xlsx:Calc Office Open XML".into(), "ods" => "ods:calc8".into(),
            "csv" => format!("csv:{}", csv(',')), "tsv" => format!("tsv:{}", csv('\t')),
            "pdf" => format!("pdf:{}_pdf_Export", match tipo { Slides => "impress", Planilha => "calc", _ => "writer" }),
            _ => return Err(t("Esta opção não serve para este arquivo")),
        };
        let entra = match origem {
            "pdf" => Some("impress_pdf_import"),
            "md" | "markdown" => Some("Markdown"),
            "txt" if fs::read(de).is_ok_and(|b| String::from_utf8(b).is_ok()) => Some("Text (encoded):UTF8"),
            "html" | "htm" => Some("HTML (StarWriter)"),
            _ => None,
        };
        let fora = self.obra.em("convertido");
        fs::create_dir_all(&fora).map_err(|e| e.to_string())?;
        // perfil só nosso: funciona com o LibreOffice da pessoa aberto, e guardado entre uma vez e outra abre mais rápido
        let perfil = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or(dados::casa().join(".cache")).join("simba/roda-escritorio");
        let perfil = format!("-env:UserInstallation={}", crate::area::uri(&perfil.to_string_lossy()));
        let entra = entra.map(|e| format!("--infilter={e}"));
        let mut v: Vec<&OsStr> = vec![perfil.as_ref(), "--headless".as_ref()];
        if let Some(e) = &entra { v.push(e.as_ref()) }
        v.extend(["--convert-to".as_ref(), filtro.as_ref(), "--outdir".as_ref(), fora.as_os_str(), de.as_os_str()]);
        self.rodar("libreoffice", &v)?;
        let p = fora.join(de.file_name().unwrap_or_default()).with_extension(ext);
        if p.is_file() { Ok(p) } else { Err(t("O LibreOffice não conseguiu ler este arquivo")) }
    }
    fn compactar(&self, tipo: Tipo, op: &str) -> R<Feito> {
        let ext = match op { "ZIP" => "zip", "TAR" => "tar", _ => "tar.gz" };
        let para = self.obra.em(format!("pronto.{ext}"));
        let (pasta, nome): (PathBuf, OsString);
        if tipo == Compactado {
            // um .gz solto (sem tar dentro) vira o arquivo que ele guarda; o resto é copiado de um pacote para o outro sem extrair
            let miolo = self.orig.file_stem().unwrap_or_default();
            let solto = self.obra.em("solto");
            fs::create_dir(&solto).map_err(|e| e.to_string())?;
            if matches!(&*self.ext, "gz" | "gzip") { self.auxiliar("gzip", self.orig, &solto.join(miolo))? }
            if solto.join(miolo).is_file() { (pasta, nome) = (solto, miolo.into()) }
            else { let mut n = OsString::from("@"); n.push(self.orig); (pasta, nome) = (self.obra.0.clone(), n) }
        } else {
            let n = self.orig.file_name().ok_or_else(|| t("Esta opção não serve para este arquivo"))?;
            // "@nome" quer dizer outra coisa para o bsdtar
            (pasta, nome) = (self.orig.parent().unwrap_or(Path::new("/")).into(), if n.as_bytes().starts_with(b"@") { Path::new(".").join(n).into() } else { n.into() });
        }
        self.rodar("bsdtar", &["-a".as_ref(), "-cf".as_ref(), para.as_os_str(), "-C".as_ref(), pasta.as_os_str(), "--".as_ref(), &nome])?;
        entregar(self.orig, "", ext, &para)
    }
    fn legenda(&self, op: &str) -> R<Feito> {
        let ext = op.to_lowercase();
        let para = self.obra.em(format!("pronto.{ext}"));
        if op == "TXT" {
            let s = falas(&texto(&fs::read(self.orig).map_err(|e| e.to_string())?));
            if s.is_empty() { return Err(t("Não há falas nesta legenda")) }
            fs::write(&para, s).map_err(|e| e.to_string())?;
        } else {
            // o FFmpeg só entende UTF-8
            let de = self.obra.em(format!("legenda.{}", self.ext));
            fs::write(&de, texto(&fs::read(self.orig).map_err(|e| e.to_string())?)).map_err(|e| e.to_string())?;
            self.rodar("ffmpeg", &["-nostdin".as_ref(), "-y".as_ref(), "-v".as_ref(), "error".as_ref(), "-i".as_ref(), de.as_os_str(), "-c:s".as_ref(), if op == "SRT" { "srt" } else { "webvtt" }.as_ref(), para.as_os_str()])?;
        }
        entregar(self.orig, "", &ext, &para)
    }
}
fn sufixo(modo: Modo, op: &str) -> String {
    if modo == Converter { return String::new() }
    let s = match op { "Reduzir para 1280" => "1280", "Comprimir" => "comprimido", "Tirar metadados" => "sem metadados", "Girar 90°" => "girado", "Tons de cinza" => "cinza", "Tirar o som" => "sem som",
        "Primeiros 10 s" => "10 s", "Primeiros 30 s" => "30 s", "Extrair quadro" => "quadro", "Normalizar" => "normalizado", _ => "mono" };
    format!(" ({})", t(s))
}
/// O que diz ser um documento moderno tem de ser um: há conversor que lê qualquer coisa como texto.
fn confere(de: &Path) -> R<()> {
    if !matches!(&*extensao(de), "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" | "deckcraft") { return Ok(()) }
    let mut b = vec![];
    fs::File::open(de).and_then(|f| f.take(4).read_to_end(&mut b)).map_err(|e| e.to_string())?;
    if b == [0xd0, 0xcf, 0x11, 0xe0] { Err(t("Este arquivo tem senha")) } else if b != *b"PK\x03\x04" { Err(t("O arquivo está danificado ou não é o que o nome diz")) } else { Ok(()) }
}
fn linhas_em_celulas(s: &str) -> String { s.lines().map(|l| format!("\"{}\"", l.trim_end_matches('\u{c}').replace('"', "\"\""))).collect::<Vec<_>>().join("\n") }
/// O separador mais usado fora das aspas nas primeiras linhas.
fn separador(s: &str, ext: &str) -> char {
    if ext == "tsv" { return '\t' }
    let (mut n, mut dentro) = ([0usize; 3], false);
    for c in s.lines().take(10).flat_map(str::chars) { match c { '"' => dentro = !dentro, ',' if !dentro => n[0] += 1, ';' if !dentro => n[1] += 1, '\t' if !dentro => n[2] += 1, _ => {} } }
    // "1,5;2,5" tem mais vírgulas que pontos e vírgulas: havendo ";" na primeira linha, é ele
    if s.lines().next().is_some_and(|l| l.contains(';') && !l.contains(',')) || n[1] > n[0] && n[1] >= n[2] { ';' } else if n[2] > n[0] { '\t' } else { ',' }
}
/// Só as falas de uma legenda, sem tempos, números nem cabeçalhos.
fn falas(s: &str) -> String {
    let (mut r, mut fala, mut bloco) = (String::new(), false, false);
    for l in s.trim_start_matches('\u{feff}').lines() {
        if l.trim().is_empty() { (fala, bloco) = (false, false); continue }
        if !fala && (l.starts_with("WEBVTT") || l == "NOTE" || l.starts_with("NOTE ") || l == "STYLE" || l == "REGION") { bloco = true }
        if bloco { continue }
        if l.contains("-->") { fala = true } else if fala { r += l; r.push('\n') }
    }
    r
}
fn receita(tipo: Tipo, modo: Modo, op: &str, ext: &str) -> R<Vec<&'static str>> {
    // o H.264 e o WMV só aceitam lados pares
    const PAR: &str = "scale=trunc(iw/2)*2:trunc(ih/2)*2";
    let x264 = |crf: &'static str| vec!["-c:v", "libx264", "-crf", crf, "-preset", "veryfast", "-pix_fmt", "yuv420p", "-vf", PAR, "-c:a", "aac"];
    // a capa do disco é um "vídeo" dentro do áudio: só estes formatos a levam sem reclamar
    let capa = |mut v: Vec<&'static str>| { v.extend(if matches!(ext, "mp3" | "m4a" | "flac") { ["-c:v", "copy"].iter() } else { ["-vn"].iter() }); v };
    Ok(match (modo, op) {
        (Converter, "MP4") => [x264("23"), vec!["-movflags", "+faststart"]].concat(),
        (Converter, "MOV" | "MKV") => x264("23"),
        (Converter, "WEBM") => vec!["-c:v", "libvpx-vp9", "-b:v", "0", "-crf", "34", "-row-mt", "1", "-cpu-used", "4", "-c:a", "libopus"],
        (Converter, "AVI") => vec!["-c:v", "mpeg4", "-q:v", "5", "-c:a", "libmp3lame"],
        (Converter, "WMV") => vec!["-c:v", "wmv2", "-q:v", "5", "-vf", PAR, "-c:a", "wmav2"],
        (Converter, "GIF") => vec!["-vf", "fps=12,scale=min(480\\,iw):-1:flags=lanczos,split[a][b];[a]palettegen[p];[b][p]paletteuse", "-an", "-c:v", "gif"],
        (Converter, "MP3") => vec!["-vn", "-c:a", "libmp3lame", "-q:a", "2"],
        (Converter, "M4A") => vec!["-vn", "-c:a", "aac", "-b:a", "192k"],
        (Converter, "WAV") => vec!["-vn", "-c:a", "pcm_s16le"],
        (Converter, "FLAC") => vec!["-vn", "-c:a", "flac"],
        (Converter, "OGG") => vec!["-vn", "-c:a", "libvorbis", "-q:a", "5"],
        (Converter, "OPUS") => vec!["-vn", "-c:a", "libopus", "-b:a", "128k"],
        (Converter, "AIFF") => vec!["-vn", "-c:a", "pcm_s16be"],
        (Converter, "WMA") => vec!["-vn", "-c:a", "wmav2", "-b:a", "192k"],
        (_, "Comprimir") if tipo == Video => [x264("28"), vec!["-b:a", "128k", "-movflags", "+faststart"]].concat(),
        (_, "Comprimir") => vec!["-vn", "-c:a", "libmp3lame", "-b:a", "96k"],
        (_, "Tirar metadados") if tipo == Audio => vec!["-map", "0:a", "-map_metadata", "-1", "-map_chapters", "-1", "-c", "copy"],
        // sem as trilhas de dados: as do iPhone e as de localização não se copiam (e são metadados)
        (_, "Tirar metadados") => vec!["-map", "0:v", "-map", "0:a?", "-map", "0:s?", "-map_metadata", "-1", "-map_chapters", "-1", "-c", "copy"],
        (_, "Tirar o som") => vec!["-an", "-c:v", "copy"],
        (_, "Primeiros 10 s") => vec!["-t", "10", "-c", "copy"],
        (_, "Extrair quadro") => vec!["-frames:v", "1", "-update", "1", "-c:v", "png"],
        // o normalizador devolve 192 kHz se ninguém disser outra coisa
        (_, "Normalizar") => capa(vec!["-af", "loudnorm,aresample=48000"]),
        // copiado sem refazer, o FLAC continuaria dizendo a duração antiga; refeito ele não perde nada
        (_, "Primeiros 30 s") => capa(vec!["-t", "30", "-c:a", if ext == "flac" { "flac" } else { "copy" }]),
        (_, "Mono") => capa(vec!["-ac", "1"]),
        _ => return Err(t("Esta opção não serve para este arquivo")),
    })
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn separa_csv_do_brasil() {
        assert_eq!(separador("Nome;Valor\nCafé;1,5\n", "csv"), ';');
        assert_eq!(separador("a,b\n\"x;y;z\",2\n", "csv"), ',');
        assert_eq!(separador("a\tb\n1,5\t2\n1\t2\n", "csv"), '\t');
        assert_eq!(separador("a;b\n", "tsv"), '\t');
    }
    #[test]
    fn fala_que_parece_cabecalho_fica() { assert_eq!(falas("WEBVTT\n\nNOTE x\ny\n\n1\n00:01 --> 00:02\nNOTE oi\nSTYLE\n\n2\n00:03 --> 00:04\n42\n"), "NOTE oi\nSTYLE\n42\n") }
    #[test]
    fn formatos_das_duas_versoes() {
        let f = formatos("   Format  Module    Mode  Description\n     JPEG* JPEG      rw-   x\n      SVG  rw+   y\n     HEIC  HEIC      r--   z\n");
        assert_eq!((f["JPEG"], f["SVG"], f["HEIC"]), ((true, true), (true, true), (true, false)));
    }
    #[test]
    fn mistura_so_o_que_serve_para_todos() {
        let p = |s: &[&str]| s.iter().map(PathBuf::from).collect::<Vec<_>>();
        assert_eq!(opcoes(&p(&["a.mp3", "b.mp4"]), Converter), ["MP3"]);
        assert_eq!(opcoes(&p(&["a.pptx", "b.pdf"]), Converter), ["PPTX", "JPG", "PNG"]);
        assert_eq!(Tipo::de(Path::new("x.tar.xz")), Compactado);
        assert_eq!(Tipo::de(Path::new("x.xz")), Outro);
    }
    #[test]
    fn craft_primeiro_libreoffice_depois() {
        let m = |p: &[&'static str]| Motores { tem: p.iter().copied().collect(), ..Default::default() };
        let (os_dois, craft, libre) = (m(&["libreoffice", "deckcraft-cli", "gridcraft-cli"]), m(&["deckcraft-cli", "gridcraft-cli"]), m(&["libreoffice"]));
        for (de, para, a, b) in [("pptx", "pdf", "deckcraft-cli", "deckcraft-cli"), ("odp", "pdf", "libreoffice", "libreoffice"), ("ods", "pdf", "libreoffice", "gridcraft-cli"), ("ods", "csv", "gridcraft-cli", "gridcraft-cli"), ("xlsx", "ods", "libreoffice", "libreoffice")] {
            assert_eq!((os_dois.escritorio(de, para), craft.escritorio(de, para), libre.escritorio(de, para)), (a, b, "libreoffice"), "{de} → {para}");
        }
        // só o DeckCraft lê o formato dele, e não há pacote do pacman para oferecer
        let f = libre.falta(Path::new("a.deckcraft"), Converter, "PDF").unwrap();
        assert!(f.texto.ends_with("DeckCraft") && f.pacote.is_none());
        assert_eq!(m(&[]).falta(Path::new("a.pptx"), Converter, "PDF").unwrap().pacote, Some(("libreoffice-fresh", "LibreOffice")));
    }
    #[test]
    fn nunca_por_cima() {
        let d = std::env::temp_dir().join(format!("roda-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let o = d.join("a.tar.gz");
        for (n, s) in [("a.tar.gz", "1"), ("a.zip", "2"), ("p", "novo")] { fs::write(d.join(n), s).unwrap() }
        let r = entregar(&o, "", "zip", &d.join("p")).unwrap().saida.unwrap();
        assert_eq!((r, fs::read_to_string(d.join("a.zip")).unwrap()), (d.join("a 2.zip"), "2".into()));
        fs::remove_dir_all(d).unwrap();
    }
}
