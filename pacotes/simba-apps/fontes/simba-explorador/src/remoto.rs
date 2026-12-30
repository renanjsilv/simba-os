//! Simba Remoto: os aparelhos da rede como pastas. Quem trabalha é o serviço simba-remoto-arquivos,
//! que deixa em $XDG_RUNTIME_DIR/simba-remoto a lista de aparelhos e o endereço da API local.
use crate::{idioma::t, ops, tf, util as u};
use gtk::{gio, glib, prelude::*};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    fs,
    io::{Read, Write},
    net::TcpStream,
    path::PathBuf,
    rc::Rc,
    sync::{LazyLock, atomic::Ordering},
    time::Duration,
};

pub const ICONE: &str = "com.simba.Remoto";
static BASE: LazyLock<PathBuf> = LazyLock::new(|| glib::user_runtime_dir().join("simba-remoto"));

pub fn raiz() -> String {
    BASE.join("rede").to_string_lossy().into()
}
pub fn lista_arq() -> PathBuf {
    BASE.join("aparelhos.json")
}
pub fn ligado() -> bool {
    BASE.join("arquivos.json").exists()
}
pub fn instalado() -> bool {
    fs::exists("/usr/lib/systemd/user/simba-remoto-arquivos.service").unwrap_or(false)
}
pub fn icone(so: &str) -> &'static str {
    if so == "android" || so == "ios" { "phone-symbolic" } else { "computer-symbolic" }
}
pub fn so(s: &str) -> &str {
    match s {
        "android" => "Android",
        "windows" => "Windows",
        "simba" => "Simba OS",
        "linux" => "Linux",
        x => x,
    }
}
pub fn dentro(p: &str) -> bool {
    p.strip_prefix(&raiz()).is_some_and(|r| r.starts_with('/'))
}

#[derive(Clone, PartialEq)]
pub struct Aparelho {
    pub id: String,
    pub nome: String,
    pub so: String,
    pub pasta: String,
    pub perto: bool,
    pub liberado: bool,
    pub gravar: bool,
}
pub fn aparelho(v: &Value) -> Aparelho {
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let b = |k: &str| v[k].as_bool().unwrap_or(false);
    Aparelho { id: s("id"), nome: s("nome"), so: s("so"), pasta: s("pasta"), perto: b("perto"), liberado: b("liberado"), gravar: b("gravar") }
}
pub fn aparelhos() -> Vec<Aparelho> {
    let v: Value = fs::read_to_string(lista_arq()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
    v.as_array().map(|a| a.iter().map(aparelho).collect()).unwrap_or_default()
}
/// Aparelho e a pasta dentro dele, a partir de um caminho da rede ou de "remoto:<id>".
pub fn aparelho_de(p: &str) -> Option<(Aparelho, String)> {
    aparelhos().into_iter().find_map(|a| {
        if p == format!("remoto:{}", a.id) {
            return Some((a, String::new()));
        }
        (!a.pasta.is_empty() && u::dentro_de(p, &a.pasta)).then(|| (a.clone(), p[a.pasta.len()..].to_string()))
    })
}

pub struct Falha(pub String);
fn mudo() -> Falha {
    Falha(t("O Simba Remoto não está respondendo"))
}
fn acesso() -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(BASE.join("arquivos.json")).ok()?).ok()
}
/// O serviço instalado sabe dar a lista inteira e as miniaturas? (Simba Remoto 1.19)
pub fn rapido() -> bool {
    acesso().is_some_and(|v| v["lista"].as_bool().unwrap_or(false) || v["lista"].as_u64().is_some_and(|x| x > 0))
}
fn http(acao: &str, dados: Option<Value>, prazo: u64) -> Option<(u16, Vec<u8>)> {
    let a = acesso()?;
    let mut s = TcpStream::connect(("127.0.0.1", a["porta"].as_u64()? as u16)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(prazo))).ok()?;
    let senha = glib::base64_encode(format!("simba:{}", a["senha"].as_str()?).as_bytes());
    let corpo = dados.as_ref().map(|d| d.to_string()).unwrap_or_default();
    // HTTP/1.0: a resposta vem inteira, sem pedaços, e a conexão fecha no fim
    let cab = format!("{} /api/{acao} HTTP/1.0\r\nHost: 127.0.0.1\r\nAuthorization: Basic {senha}\r\nContent-Length: {}\r\n\r\n{corpo}", if dados.is_some() { "POST" } else { "GET" }, corpo.len());
    s.write_all(cab.as_bytes()).ok()?;
    let mut v = vec![];
    s.read_to_end(&mut v).ok()?;
    let f = v.windows(4).position(|w| w == b"\r\n\r\n")?;
    let st = std::str::from_utf8(&v[..f]).ok()?.split(' ').nth(1)?.parse().ok()?;
    Some((st, v.split_off(f + 4)))
}
pub fn api(acao: &str, dados: Option<Value>) -> Result<Value, Falha> {
    let (st, b) = http(acao, dados, 100).ok_or_else(mudo)?;
    let d: Value = serde_json::from_slice(&b).map_err(|_| mudo())?;
    if st >= 400 { Err(Falha(d["motivo"].as_str().unwrap_or("").into())) } else { Ok(d) }
}
/// Prévia feita no próprio aparelho; Ok(None) se ele não sabe fazer desta.
pub fn miniatura(p: &str, lado: i32) -> Result<Option<Vec<u8>>, Falha> {
    let (a, c) = aparelho_de(p).ok_or_else(mudo)?;
    match http("mini", Some(json!({"id": a.id, "c": c, "lado": lado})), 40) {
        Some((200, b)) => Ok(Some(b)),
        Some((404 | 415, _)) => Ok(None),
        _ => Err(mudo()),
    }
}

/// Envia mostrando o andamento na barra de operações (com Cancelar).
pub fn enviar(id: String, cams: Vec<String>, destino: String) {
    ops::rodar(t("Enviando…"), move || {
        let r = |x: Result<Value, Falha>| x.map_err(|f| ops::Falha::Erro(f.0));
        let tid = r(api("enviar", Some(json!({"id": id, "arquivos": cams, "destino": destino}))))?["tid"].clone();
        loop {
            if ops::CANCELAR.load(Ordering::Relaxed) {
                let _ = api("cancelar", Some(json!({"tid": tid})));
                return Err(ops::Falha::Cancelado);
            }
            let e = r(api("estado", None))?;
            let Some(x) = e["transferencias"].as_array().and_then(|a| a.iter().find(|x| x["tid"] == tid)) else { return Ok(String::new()) };
            let nome = x["nome"].as_str().unwrap_or("");
            match x["estado"].as_str().unwrap_or("") {
                "pronto" => return Ok(tf!("Enviado para %1", nome)),
                "erro" => return Err(ops::Falha::Erro(x["motivo"].as_str().unwrap_or("").into())),
                "esperando" => ops::progresso(tf!("Esperando a permissão de %1", nome), -1.0),
                "enviando" => {
                    let (f, n) = (x["feito"].as_u64().unwrap_or(0), x["tam"].as_u64().unwrap_or(0));
                    ops::progresso(tf!("Enviando para %1, %2 de %3", nome, u::tamanho(f), u::tamanho(n)), if n > 0 { f as f64 / n as f64 } else { -1.0 });
                }
                _ => {}
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    });
}

// ── conteúdo das pastas dos aparelhos ───────────────────────────────────────
// Direto do serviço: pela montagem seria uma pergunta por arquivo.
fn info(pasta: &gio::File, i: &Value) -> gio::FileInfo {
    thread_local!(static IC: RefCell<HashMap<String, (gio::Icon, gio::Icon)>> = RefCell::default());
    let (n, dir) = (i["n"].as_str().unwrap_or(""), i["d"].as_bool().unwrap_or_else(|| i["d"].as_i64().unwrap_or(0) != 0));
    let ct = if dir { "inode/directory".to_string() } else { gio::content_type_guess(Some(n), None::<&[u8]>).0.to_string() };
    let (a, b) = IC.with_borrow_mut(|m| m.entry(ct.clone()).or_insert_with(|| (gio::content_type_get_icon(&ct), gio::content_type_get_symbolic_icon(&ct))).clone());
    let f = gio::FileInfo::new();
    f.set_name(n);
    f.set_display_name(n);
    f.set_edit_name(n);
    f.set_file_type(if dir { gio::FileType::Directory } else { gio::FileType::Regular });
    f.set_size(i["t"].as_i64().or_else(|| i["t"].as_f64().map(|x| x as i64)).unwrap_or(0));
    f.set_icon(&a);
    f.set_symbolic_icon(&b);
    f.set_is_hidden(false);
    f.set_is_symlink(false);
    f.set_attribute_boolean("standard::is-backup", n.ends_with('~'));
    f.set_attribute_string("standard::fast-content-type", &ct);
    f.set_attribute_uint64("time::modified", i["m"].as_f64().unwrap_or(0.0).max(0.0) as u64);
    f.set_attribute_uint32("unix::mode", if dir { 0o40500 } else { 0o100400 });
    for (k, v) in [("read", true), ("write", false), ("execute", dir), ("trash", false), ("delete", false), ("rename", false)] {
        f.set_attribute_boolean(&format!("access::can-{k}"), v);
    }
    f.set_attribute_object("standard::file", &pasta.child(n));
    f
}
thread_local!(static VISTAS: RefCell<Vec<(String, Value)>> = const { RefCell::new(Vec::new()) });

/// Faz o papel do gtk::DirectoryList para a pasta de um aparelho.
pub struct Lista {
    gfile: gio::File,
    pub loja: gio::ListStore,
    pub carregando: Cell<bool>,
    pub erro: RefCell<Option<String>>,
    vez: Cell<u64>,
    itens: RefCell<Option<Value>>,
    pub mudou: RefCell<Option<Box<dyn Fn()>>>,
}
impl Lista {
    pub fn nova(gfile: &gio::File) -> Rc<Self> {
        Rc::new(Lista {
            gfile: gfile.clone(), loja: gio::ListStore::new::<gio::FileInfo>(), carregando: Cell::new(false), erro: RefCell::default(),
            vez: Cell::new(0), itens: RefCell::default(), mudou: RefCell::default(),
        })
    }
    fn avisa(&self) {
        if let Some(f) = &*self.mudou.borrow() {
            f();
        }
    }
    fn mostrar(&self, v: Value) {
        if self.itens.borrow().as_ref() == Some(&v) {
            return;
        }
        let i: Vec<_> = v.as_array().into_iter().flatten().map(|x| info(&self.gfile, x)).collect();
        self.loja.splice(0, self.loja.n_items(), &i);
        *self.itens.borrow_mut() = Some(v);
    }
    pub fn recarregar(self: &Rc<Self>) {
        let vez = self.vez.get() + 1;
        self.vez.set(vez);
        self.erro.take();
        self.carregando.set(true);
        self.avisa();
        let cam = u::texto(self.gfile.path()).unwrap_or_default();
        // reabrir uma pasta é na hora: mostra a lista da última vez enquanto a nova não chega
        if self.itens.borrow().is_none() && let Some(v) = VISTAS.with_borrow(|l| l.iter().find(|x| x.0 == cam).map(|x| x.1.clone())) {
            self.mostrar(v);
        }
        let (c, l) = (cam.clone(), Rc::downgrade(self));
        u::fundo(
            move || {
                let (a, d) = aparelho_de(&c).ok_or_else(|| Falha(t("O aparelho saiu da rede")))?;
                api("lista", Some(json!({"id": a.id, "c": if d.is_empty() { "/".into() } else { d }}))).map(|mut v| v["itens"].take())
            },
            move |r| {
                let Some(l) = l.upgrade().filter(|l| l.vez.get() == vez) else { return };
                VISTAS.with_borrow_mut(|v| v.retain(|x| x.0 != cam));
                l.carregando.set(false);
                match r {
                    Ok(v) => {
                        VISTAS.with_borrow_mut(|l| {
                            l.push((cam, v.clone()));
                            if l.len() > 12 {
                                l.remove(0);
                            }
                        });
                        l.mostrar(v);
                    }
                    Err(f) => {
                        // saiu da rede ou tiraram a permissão: a lista guardada não vale mais
                        l.itens.take();
                        l.loja.remove_all();
                        *l.erro.borrow_mut() = Some(if f.0.is_empty() { mudo().0 } else { f.0 });
                    }
                }
                l.avisa();
            },
        );
    }
}
