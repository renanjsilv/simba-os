//! Miniaturas no padrão freedesktop (~/.cache/thumbnails), geradas em segundo plano.
use crate::{remoto, util as u};
use gdk_pixbuf::{Pixbuf, PixbufLoader, prelude::*};
use gtk::{gdk, gio, glib};
use md5::{Digest, Md5};
use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Arc, Condvar, LazyLock, Mutex, Once, atomic::{AtomicU64, Ordering}},
    time::{Duration, Instant},
};

const APK: &str = "application/vnd.android.package-archive";
const MAX_INTEIRO: i64 = 8 << 20;

pub fn serve(ct: &str) -> bool {
    (ct.starts_with("image/") || ct.starts_with("video/") || ct == "application/pdf" || ct == APK) && ct != "image/x-icon"
}
/// Foto e vídeo preenchem o quadro; página de PDF e ícone de app aparecem inteiros.
pub fn preenche(ct: &str) -> bool {
    ct.starts_with("image/") || ct.starts_with("video/")
}

struct Pedido {
    senha: u64,
    uri: String,
    ct: String,
    mtime: u64,
    grande: bool,
    pronta: Option<String>,
    origem: String,
    distante: Option<i64>,
    vez: u64,
    atual: Arc<AtomicU64>,
}
struct Fila(Mutex<VecDeque<Pedido>>, Condvar);
static AQUI: Fila = Fila(Mutex::new(VecDeque::new()), Condvar::new());
static LONGE: Fila = Fila(Mutex::new(VecDeque::new()), Condvar::new());
static FALHAS: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

fn trabalhar(f: &'static Fila) {
    loop {
        let mut q = f.0.lock().unwrap();
        while q.is_empty() {
            q = f.1.wait(q).unwrap();
        }
        let p = q.pop_front().unwrap();
        drop(q);
        // rolando rápido, o que já saiu da tela não atrasa o que está nela
        let r = if p.atual.load(Ordering::Relaxed) == p.vez { gerar(&p) } else { None };
        u::entregar(p.senha, r);
    }
}

/// `atual` é o número da vez do item (muda quando a linha é reciclada): pedido velho é descartado.
pub fn pedir(i: &gio::FileInfo, grande: bool, atual: &Arc<AtomicU64>, pronto: impl FnOnce(gdk::Texture) + 'static) {
    let ct = u::tipo(i);
    let Some(f) = u::arquivo_de(i).filter(|_| serve(&ct)) else { return };
    let Some(p) = u::texto(f.path()) else { return };
    let mut origem = p.clone();
    if u::em_nuvem(&p) {
        // gerar baixaria o arquivo da nuvem: só se já estiver inteiro no cache
        match u::copia_em_cache(&p, i.size()) {
            Some(c) => origem = c,
            None => return,
        }
    }
    let longe = remoto::dentro(&p) && remoto::rapido();
    static INICIO: Once = Once::new();
    INICIO.call_once(|| {
        (0..3).for_each(|_| { std::thread::spawn(|| trabalhar(&AQUI)); });
        (0..6).for_each(|_| { std::thread::spawn(|| trabalhar(&LONGE)); });
    });
    let vez = atual.load(Ordering::Relaxed);
    let (a, uri) = (atual.clone(), f.uri().to_string());
    let senha = u::esperar(move |t: Option<gdk::Texture>| if let Some(t) = t && a.load(Ordering::Relaxed) == vez { pronto(t) });
    let pronta = (!grande).then(|| i.attribute_byte_string("thumbnail::path").map(|x| x.to_string())).flatten();
    let q = if longe { &LONGE } else { &AQUI };
    q.0.lock().unwrap().push_back(Pedido {
        senha, uri, ct, mtime: u::modificado(i), grande, pronta, origem, distante: longe.then(|| i.size()), vez, atual: atual.clone(),
    });
    q.1.notify_one();
}

pub fn textura(pb: &Pixbuf) -> gdk::Texture {
    let f = if pb.has_alpha() { gdk::MemoryFormat::R8g8b8a8 } else { gdk::MemoryFormat::R8g8b8 };
    gdk::MemoryTexture::new(pb.width(), pb.height(), f, &pb.read_pixel_bytes(), pb.rowstride() as usize).into()
}
fn da_memoria(b: &[u8]) -> Option<Pixbuf> {
    let l = PixbufLoader::new();
    let ok = l.write(b).is_ok();
    (l.close().is_ok() && ok).then(|| l.pixbuf()).flatten()
}
pub fn escalada(p: &str, l: i32, a: i32) -> Option<Pixbuf> {
    let pb = Pixbuf::from_file_at_scale(p, l, a, true).ok()?;
    pb.apply_embedded_orientation().or(Some(pb))
}
fn saida(c: &mut Command, prazo: Duration) -> Option<Vec<u8>> {
    let mut p = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut o = p.stdout.take()?;
    let ler = std::thread::spawn(move || { let mut v = Vec::new(); let _ = std::io::Read::read_to_end(&mut o, &mut v); v });
    let ate = Instant::now() + prazo;
    while p.try_wait().ok()?.is_none() {
        if Instant::now() > ate {
            let _ = p.kill();
            let _ = p.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    ler.join().ok()
}

fn gerar(p: &Pedido) -> Option<gdk::Texture> {
    if let Some(pb) = p.pronta.as_ref().and_then(|c| Pixbuf::from_file(c).ok()) {
        return Some(textura(&pb));
    }
    let nome: String = Md5::digest(p.uri.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    let pasta: PathBuf = u::HOME.join(".cache/thumbnails").join(if p.grande { "x-large" } else { "large" });
    let destino = pasta.join(format!("{nome}.png"));
    let mt = p.mtime.to_string();
    if let Some(pb) = Pixbuf::from_file(&destino).ok().filter(|b| b.option("tEXt::Thumb::MTime").as_deref() == Some(&mt)) {
        return Some(textura(&pb));
    }
    if FALHAS.lock().unwrap().contains(&p.uri) {
        return None;
    }
    let lado = if p.grande { 512 } else { 256 };
    let _ = std::fs::create_dir_all(&pasta);
    let tmp = pasta.join(format!("{nome}.{}.{}.png", std::process::id(), p.senha));
    let ts = tmp.to_string_lossy().to_string();
    let pb = if let Some(tam) = p.distante {
        match remoto::miniatura(&p.origem, lado) {
            Ok(Some(b)) => da_memoria(&b),
            Ok(None) if p.ct.starts_with("image/") && tam <= MAX_INTEIRO => escalada(&p.origem, lado, lado),
            Ok(None) => None,
            Err(_) => return None, // a rede caiu: vale tentar de novo depois
        }
    } else if p.ct == APK {
        // o leitor de APK é o do simba-apk (o mesmo que instala os apps Android)
        let py = "import sys; sys.path.insert(0,'/usr/share/simba-apps/apk'); import apk_info; sys.stdout.buffer.write(apk_info.icone_png(sys.argv[1], int(sys.argv[2])) or b'')";
        saida(Command::new("python3").args(["-c", py, &p.origem, &lado.to_string()]), Duration::from_secs(25)).and_then(|b| da_memoria(&b))
    } else if p.ct.starts_with("image/") {
        escalada(&p.origem, lado, lado)
    } else {
        let l = lado.to_string();
        if p.ct.starts_with("video/") {
            saida(Command::new("ffmpegthumbnailer").args(["-i", &p.origem, "-o", &ts, "-s", &l, "-c", "png", "-t", "15%"]), Duration::from_secs(25));
        } else {
            saida(Command::new("pdftoppm").args(["-png", "-singlefile", "-scale-to", &l, "-f", "1", "-l", "1", &p.origem, &ts[..ts.len() - 4]]), Duration::from_secs(25));
        }
        Pixbuf::from_file(&tmp).ok()
    };
    let Some(pb) = pb else {
        let _ = std::fs::remove_file(&tmp);
        FALHAS.lock().unwrap().insert(p.uri.clone());
        return None;
    };
    let salvo: Result<(), glib::Error> = pb.savev(&tmp, "png", &[("tEXt::Thumb::URI", &p.uri), ("tEXt::Thumb::MTime", &mt), ("compression", "1")]);
    if salvo.is_err() || std::fs::rename(&tmp, &destino).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    Some(textura(&pb))
}
