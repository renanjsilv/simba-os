//! Operações de arquivo em segundo plano: copiar, mover, lixeira, excluir, compactar e extrair,
//! com progresso, cancelar, pergunta de conflito e desfazer (Ctrl+Z). Uma por vez, para todas as janelas.
use crate::{idioma::t, janela, tf, util as u};
use gtk::{gio, glib, prelude::*};
use std::{
    cell::Cell,
    collections::HashSet,
    fs,
    io::{Read, Write},
    os::{fd::AsRawFd, unix::fs::symlink},
    path::Path,
    process::{Command, Stdio},
    sync::{Mutex, atomic::{AtomicBool, Ordering}, mpsc},
    time::Duration,
};

pub static CANCELAR: AtomicBool = AtomicBool::new(false);
static PILHA: Mutex<Vec<Desfazer>> = Mutex::new(Vec::new());
thread_local!(static OCUPADO: Cell<bool> = const { Cell::new(false) });

enum Desfazer {
    /// (novo, antigo)
    Voltar(Vec<(String, String)>),
    Apagar(Vec<String>),
    Lixeira(Vec<String>),
}
pub enum Falha {
    Cancelado,
    Erro(String),
}
impl<E: std::fmt::Display> From<E> for Falha {
    fn from(e: E) -> Self {
        Falha::Erro(e.to_string())
    }
}
pub type R<T = String> = Result<T, Falha>;
#[derive(Clone, Copy, PartialEq)]
pub enum Resposta {
    Substituir,
    Ambos,
    Pular,
}

fn guarda(d: Desfazer) {
    PILHA.lock().unwrap().push(d);
}
pub fn conferir() -> R<()> {
    if CANCELAR.load(Ordering::Relaxed) { Err(Falha::Cancelado) } else { Ok(()) }
}
pub fn progresso(texto: String, frac: f64) {
    // no máximo ~20 avisos por segundo: arquivos pequenos aos milhares afogariam a janela
    static ULTIMO: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut m = ULTIMO.lock().unwrap();
    if m.is_some_and(|x| x.elapsed() < Duration::from_millis(50)) {
        return;
    }
    *m = Some(std::time::Instant::now());
    glib::idle_add_once(move || if OCUPADO.get() { janela::todas().iter().for_each(|j| j.progresso(&texto, frac)) });
}
pub fn rodar(titulo: String, f: impl FnOnce() -> R + Send + 'static) {
    if OCUPADO.replace(true) {
        janela::avisar(&t("Aguarde a operação em andamento terminar"), 3);
        return;
    }
    CANCELAR.store(false, Ordering::Relaxed);
    janela::todas().iter().for_each(|j| j.progresso(&titulo, -1.0));
    u::fundo(
        move || std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err(Falha::Erro("?".into()))),
        |r| {
            OCUPADO.set(false);
            let (msg, ok) = match r {
                Ok(m) => (m, true),
                Err(Falha::Cancelado) => (t("Operação cancelada"), false),
                Err(Falha::Erro(e)) => (tf!("Erro: %1", e), false),
            };
            janela::todas().iter().for_each(|j| j.terminou(ok));
            if !msg.is_empty() {
                janela::avisar(&msg, if ok { 2 } else { 5 });
            }
        },
    );
}

fn perguntar(nome: &str) -> R<(Resposta, bool)> {
    let (tx, rx) = mpsc::channel();
    let nome = nome.to_string();
    glib::idle_add_once(move || match janela::ativa() {
        Some(j) => j.conflito(&nome, tx),
        None => drop(tx.send((Resposta::Pular, false))),
    });
    loop {
        match rx.recv_timeout(Duration::from_millis(300)) {
            Ok(r) => return Ok(r),
            Err(mpsc::RecvTimeoutError::Timeout) => conferir()?, // o Cancelar continua valendo
            Err(_) => return Ok((Resposta::Pular, false)),
        }
    }
}

// ── copiar / mover ──────────────────────────────────────────────────────────
fn eh_dir(p: &str) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}
fn existe(p: &str) -> bool {
    fs::symlink_metadata(p).is_ok()
}
fn total(p: &str) -> u64 {
    match fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => fs::read_dir(p).into_iter().flatten().flatten().map(|e| total(&e.path().to_string_lossy())).sum(),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}
fn apagar(p: &str) -> std::io::Result<()> {
    if eh_dir(p) { fs::remove_dir_all(p) } else { fs::remove_file(p) }
}

struct Transferencia {
    mover: bool,
    politica: Option<Resposta>,
    feitos: Vec<(String, String)>,
    total: u64,
    feito: u64,
}
impl Transferencia {
    fn avancar(&mut self, n: u64, nome: &str) -> R<()> {
        conferir()?;
        self.feito += n;
        let verbo = if self.mover { t("Movendo") } else { t("Copiando") };
        progresso(tf!("%1 “%2”, %3 de %4", verbo, nome, u::tamanho(self.feito), u::tamanho(self.total)), (self.feito as f64 / self.total as f64).min(1.0));
        Ok(())
    }
    fn tratar(&mut self, orig: &str, destino: &str) -> R<()> {
        conferir()?;
        let orig = if orig.len() > 1 { orig.trim_end_matches('/') } else { orig };
        let nome = u::base(orig);
        let mut alvo = Path::new(destino).join(&nome).to_string_lossy().to_string();
        let mut troca = false;
        if orig == alvo {
            if self.mover {
                return Ok(());
            }
            alvo = u::nome_livre(destino, &nome); // colar na mesma pasta: "nome (2)"
        } else if u::dentro_de(destino, orig) && eh_dir(orig) {
            return Err(Falha::Erro(tf!("não dá para colocar “%1” dentro dela mesma", nome)));
        } else if existe(&alvo) {
            if eh_dir(orig) && eh_dir(&alvo) {
                // pastas de mesmo nome se juntam; só os arquivos repetidos perguntam
                let mut n: Vec<_> = fs::read_dir(orig)?.flatten().map(|e| e.path().to_string_lossy().to_string()).collect();
                n.sort();
                for e in n {
                    self.tratar(&e, &alvo)?;
                }
                if self.mover {
                    let _ = fs::remove_dir(orig); // só some se ficou vazia (nada pulado)
                }
                return Ok(());
            }
            let r = match self.politica {
                Some(r) => r,
                None => {
                    let (r, todos) = perguntar(&nome)?;
                    if todos {
                        self.politica = Some(r);
                    }
                    r
                }
            };
            match r {
                Resposta::Pular => return self.avancar(total(orig), &nome),
                Resposta::Ambos => alvo = u::nome_livre(destino, &nome),
                Resposta::Substituir => troca = true,
            }
        }
        if troca && (eh_dir(&alvo) || eh_dir(orig)) {
            apagar(&alvo)?;
        }
        if self.mover {
            let n = total(orig);
            if fs::rename(orig, &alvo).is_ok() {
                self.feitos.push((alvo, orig.into())); // mesmo disco: instantâneo
                return self.avancar(n, &nome);
            }
        }
        // o arquivo substituído só some quando o novo está inteiro no lugar
        let escrita = if troca { u::nome_livre(destino, &format!(".{nome}.parcial")) } else { alvo.clone() };
        if let Err(e) = self.copiar(orig, &escrita) {
            let _ = apagar(&escrita); // nada pela metade fica para trás
            return Err(e);
        }
        if troca {
            fs::rename(&escrita, &alvo)?;
        }
        if self.mover {
            apagar(orig)?;
        }
        self.feitos.push((alvo, orig.into()));
        Ok(())
    }
    fn copiar(&mut self, orig: &str, alvo: &str) -> R<()> {
        let m = fs::symlink_metadata(orig)?;
        if m.is_symlink() {
            return Ok(symlink(fs::read_link(orig)?, alvo)?);
        }
        if m.is_dir() {
            fs::create_dir_all(alvo)?;
            for e in fs::read_dir(orig)? {
                let e = e?;
                self.copiar(&e.path().to_string_lossy(), &Path::new(alvo).join(e.file_name()).to_string_lossy())?;
            }
        } else if !m.is_file() {
            return Ok(()); // soquete, fila: não há o que copiar
        } else {
            let nome = u::base(orig);
            let (mut a, mut b) = (fs::File::open(orig)?, fs::File::create(alvo)?);
            // btrfs/xfs: cópia instantânea que divide os mesmos blocos no disco
            if unsafe { libc::ioctl(b.as_raw_fd(), 0x40049409, a.as_raw_fd()) } == 0 {
                self.avancar(m.len(), &nome)?;
            } else {
                let mut buf = vec![0u8; 1 << 20];
                loop {
                    let n = a.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    b.write_all(&buf[..n])?;
                    self.avancar(n as u64, &nome)?;
                }
            }
        }
        let _ = gio::File::for_path(orig).copy_attributes(&gio::File::for_path(alvo), gio::FileCopyFlags::ALL_METADATA | gio::FileCopyFlags::NOFOLLOW_SYMLINKS, gio::Cancellable::NONE);
        Ok(())
    }
}
pub fn transferir(origens: Vec<String>, destino: String, mover: bool) {
    rodar(if mover { t("Movendo…") } else { t("Copiando…") }, move || {
        let mut tr = Transferencia { mover, politica: None, feitos: vec![], total: origens.iter().map(|o| total(o)).sum::<u64>().max(1), feito: 0 };
        let r = origens.iter().try_for_each(|o| tr.tratar(o, &destino));
        let n = tr.feitos.len();
        if n > 0 {
            guarda(if mover { Desfazer::Voltar(tr.feitos) } else { Desfazer::Apagar(tr.feitos.into_iter().map(|x| x.0).collect()) });
        }
        r?;
        Ok(match (n, mover) {
            (0, _) => String::new(),
            (1, true) => t("1 item movido"),
            (1, false) => t("1 item copiado"),
            (n, true) => tf!("%1 itens movidos", n),
            (n, false) => tf!("%1 itens copiados", n),
        })
    });
}

// ── lixeira / excluir ───────────────────────────────────────────────────────
pub fn lixeira(cams: Vec<String>) {
    rodar(t("Movendo para a Lixeira…"), move || {
        let mut feitos = vec![];
        let n = cams.len();
        let r = cams.into_iter().enumerate().try_for_each(|(i, p)| -> R<()> {
            conferir()?;
            progresso(tf!("Movendo para a Lixeira: %1", u::base(&p)), i as f64 / n as f64);
            gio::File::for_path(&p).trash(gio::Cancellable::NONE)?;
            feitos.push(p);
            Ok(())
        });
        let n = feitos.len();
        if n > 0 {
            guarda(Desfazer::Lixeira(feitos));
        }
        r?;
        Ok(if n == 1 { t("1 item movido para a Lixeira") } else { tf!("%1 itens movidos para a Lixeira", n) })
    });
}
fn apagar_gio(f: &gio::File) -> R<()> {
    let nof = gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS;
    if f.query_file_type(nof, gio::Cancellable::NONE) == gio::FileType::Directory && let Ok(e) = f.enumerate_children("standard::name", nof, gio::Cancellable::NONE) {
        for i in e.flatten() {
            // dentro da Lixeira os filhos saem junto com a pasta; nas outras é um a um
            let _ = apagar_gio(&f.child(i.name()));
        }
    }
    f.delete(gio::Cancellable::NONE)?;
    Ok(())
}
/// De vez: caminhos locais ou URIs (trash:///…).
pub fn excluir(alvos: Vec<String>) {
    rodar(t("Excluindo…"), move || {
        let n = alvos.len();
        for (i, a) in alvos.iter().enumerate() {
            conferir()?;
            progresso(tf!("Excluindo %1", u::base(a)), i as f64 / n as f64);
            if a.contains("://") { apagar_gio(&gio::File::for_uri(a))? } else { apagar(a)? }
        }
        Ok(if n == 1 { t("1 item excluído permanentemente") } else { tf!("%1 itens excluídos permanentemente", n) })
    });
}
fn na_lixeira() -> R<Vec<(gio::File, String)>> {
    let l = gio::File::for_uri("trash:///");
    let e = l.enumerate_children("standard::name,trash::orig-path,trash::deletion-date", gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS, gio::Cancellable::NONE)?;
    let mut v: Vec<_> = e.flatten().map(|i| {
        let s = |k: &str| i.attribute_as_string(k).map(|x| x.to_string()).unwrap_or_default();
        (s("trash::deletion-date"), l.child(i.name()), i.attribute_byte_string("trash::orig-path").map(|x| x.to_string()).unwrap_or_default())
    }).collect();
    v.sort_by(|a, b| b.0.cmp(&a.0)); // a exclusão mais nova primeiro: é ela que o Desfazer traz de volta
    Ok(v.into_iter().map(|x| (x.1, x.2)).collect())
}
pub fn esvaziar() {
    rodar(t("Esvaziando a Lixeira…"), || {
        let l = na_lixeira()?;
        let n = l.len();
        for (f, _) in l {
            conferir()?;
            apagar_gio(&f)?;
        }
        Ok(tf!("Lixeira esvaziada (%1)", u::itens(n)))
    });
}
fn devolver(f: &gio::File, orig: &str) -> R<()> {
    let p = u::pai(orig);
    fs::create_dir_all(&p)?;
    f.move_(&gio::File::for_path(u::nome_livre(&p, &u::base(orig))), gio::FileCopyFlags::NONE, gio::Cancellable::NONE, None)?;
    Ok(())
}
pub fn restaurar(uris: Vec<String>) {
    rodar(t("Restaurando…"), move || {
        let mut n = 0;
        for x in &uris {
            conferir()?;
            let f = gio::File::for_uri(x);
            let i = f.query_info("trash::orig-path", gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE)?;
            if let Some(o) = i.attribute_byte_string("trash::orig-path") {
                devolver(&f, &o)?;
                n += 1;
            }
        }
        Ok(if n == 1 { t("1 item restaurado") } else { tf!("%1 itens restaurados", n) })
    });
}

// ── compactar / extrair ─────────────────────────────────────────────────────
fn esperar(c: &mut Command) -> R<(bool, String)> {
    let mut p = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn()?;
    let mut e = p.stderr.take().unwrap();
    let ler = std::thread::spawn(move || { let mut v = Vec::new(); let _ = e.read_to_end(&mut v); String::from_utf8_lossy(&v).into_owned() });
    loop {
        if let Some(s) = p.try_wait()? {
            return Ok((s.success(), ler.join().unwrap_or_default()));
        }
        if CANCELAR.load(Ordering::Relaxed) {
            let _ = p.kill();
            let _ = p.wait();
            return Err(Falha::Cancelado);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
pub fn compactar(cams: Vec<String>, zip: String) {
    rodar(t("Compactando…"), move || {
        let b = u::pai(&cams[0]);
        let nomes = cams.iter().map(|c| Path::new(c).strip_prefix(&b).map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|_| c.clone()));
        let r = esperar(Command::new("zip").args(["-r", "-q", "-y", &zip, "--"]).args(nomes).current_dir(&b));
        if !matches!(r, Ok((true, _))) {
            let _ = fs::remove_file(&zip);
        }
        if !r?.0 {
            return Err(Falha::Erro(t("o zip falhou")));
        }
        guarda(Desfazer::Apagar(vec![zip.clone()]));
        Ok(tf!("Compactado em %1", u::base(&zip)))
    });
}
pub fn extrair(arq: String, pasta: String) {
    rodar(t("Extraindo…"), move || {
        fs::create_dir_all(&pasta)?;
        let r = esperar(Command::new("bsdtar").args(["-xf", &arq, "-C", &pasta]));
        guarda(Desfazer::Apagar(vec![pasta.clone()]));
        let (ok, e) = r?;
        if !ok {
            let _ = fs::remove_dir(&pasta); // só some se nada saiu
            let e = if e.trim().is_empty() { t("não foi possível extrair") } else { e.trim().chars().take(200).collect() };
            return Err(Falha::Erro(e));
        }
        Ok(tf!("Extraído em %1", u::base(&pasta)))
    });
}

// ── criar / renomear (na hora) ──────────────────────────────────────────────
pub fn nova_pasta(pasta: &str) -> std::io::Result<String> {
    let a = u::nome_livre(pasta, &t("Nova pasta"));
    fs::create_dir(&a)?;
    guarda(Desfazer::Apagar(vec![a.clone()]));
    Ok(a)
}
pub fn novo_arquivo(pasta: &str, nome: &str, conteudo: &[u8]) -> std::io::Result<String> {
    let a = u::nome_livre(pasta, nome);
    fs::write(&a, conteudo)?;
    guarda(Desfazer::Apagar(vec![a.clone()]));
    Ok(a)
}
/// Um ou vários de uma vez (um só Desfazer).
pub fn renomear(pares: Vec<(String, String)>) -> Result<(), String> {
    let mut feitos = vec![];
    let r = pares.into_iter().try_for_each(|(p, novo)| {
        let alvo = Path::new(&u::pai(&p)).join(&novo).to_string_lossy().to_string();
        if alvo == p {
            return Ok(());
        }
        if existe(&alvo) {
            return Err(tf!("já existe “%1” nesta pasta", novo));
        }
        fs::rename(&p, &alvo).map_err(|e| e.to_string())?;
        feitos.push((alvo, p));
        Ok(())
    });
    if !feitos.is_empty() {
        guarda(Desfazer::Voltar(feitos));
    }
    r
}

pub fn desfazer() {
    if OCUPADO.get() {
        return janela::avisar(&t("Aguarde a operação em andamento terminar"), 3);
    }
    let Some(d) = PILHA.lock().unwrap().pop() else { return janela::avisar(&t("Nada para desfazer"), 3) };
    rodar(t("Desfazendo…"), move || {
        match d {
            Desfazer::Voltar(v) => {
                for (novo, antigo) in v.iter().rev() {
                    if existe(novo) && !existe(antigo) {
                        let _ = fs::create_dir_all(u::pai(antigo));
                        if fs::rename(novo, antigo).is_err() {
                            gio::File::for_path(novo).move_(&gio::File::for_path(antigo), gio::FileCopyFlags::NOFOLLOW_SYMLINKS, gio::Cancellable::NONE, None)?;
                        }
                    }
                }
            }
            Desfazer::Apagar(v) => {
                for p in v.iter().filter(|p| existe(p)) {
                    gio::File::for_path(p).trash(gio::Cancellable::NONE)?;
                }
            }
            Desfazer::Lixeira(v) => {
                let mut quero: HashSet<_> = v.into_iter().collect();
                for (f, orig) in na_lixeira()? {
                    if quero.remove(&orig) {
                        devolver(&f, &orig)?;
                    }
                }
            }
        }
        Ok(t("Desfeito"))
    });
}
