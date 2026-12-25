//! simba-portal: responde aos apps (navegador, OBS, chamadas) pelo xdg-desktop-portal:
//! compartilhar tela/janela, foto da tela, conta-gotas e atalhos globais.

mod atalhos;
mod sessao;
mod tela;
mod wl;

use sessao::{Escolha, Res};
use std::{collections::HashMap, process::Command, sync::{Arc, Mutex}};
use zbus::{interface, object_server::SignalEmitter, zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Structure, Value}, ObjectServer};

type Dados = HashMap<String, OwnedValue>;
type Volta = (u32, Dados);
const OBJ: &str = "/org/freedesktop/portal/desktop";
const NOME: &str = "org.freedesktop.impl.portal.desktop.simba_tela";
const CANCELOU: u32 = 1;
const ERRO: u32 = 2;

fn dono<'a>(v: impl Into<Value<'a>>) -> OwnedValue { v.into().try_to_owned().expect("valor sem descritor") }
fn num(o: &Dados, k: &str) -> Option<u32> { o.get(k)?.downcast_ref::<u32>().ok() }
fn sim(o: &Dados, k: &str) -> bool { o.get(k).and_then(|v| v.downcast_ref::<bool>().ok()).unwrap_or(false) }

#[derive(Default)]
struct Uma { tipos: u32, cursor: u32, lembrar: u32, lembranca: Option<String>, no_ar: Option<tela::Transmissao> }
type Sessoes = Arc<Mutex<HashMap<OwnedObjectPath, Uma>>>;

struct Sessao { caminho: OwnedObjectPath, todas: Sessoes }
#[interface(name = "org.freedesktop.impl.portal.Session")]
impl Sessao {
    async fn close(&self, #[zbus(object_server)] s: &ObjectServer) {
        if let Some(t) = self.todas.lock().unwrap().remove(&self.caminho).and_then(|u| u.no_ar) { t.parar() }
        let _ = s.remove::<Sessao, _>(&self.caminho).await;
    }
    #[zbus(signal)]
    async fn closed(e: &SignalEmitter<'_>) -> zbus::Result<()>;
    #[zbus(property)]
    fn version(&self) -> u32 { 1 }
}

struct Compartilhar { todas: Sessoes, con: Arc<Mutex<Option<zbus::blocking::Connection>>> }
#[interface(name = "org.freedesktop.impl.portal.ScreenCast")]
impl Compartilhar {
    async fn create_session(&self, _pedido: ObjectPath<'_>, sessao: OwnedObjectPath, _app: String, _o: Dados, #[zbus(object_server)] s: &ObjectServer) -> Volta {
        self.todas.lock().unwrap().insert(sessao.clone(), Uma::default());
        let ok = s.at(sessao.clone(), Sessao { caminho: sessao, todas: self.todas.clone() }).await.unwrap_or(false);
        (if ok { 0 } else { ERRO }, Dados::new())
    }
    async fn select_sources(&self, _pedido: ObjectPath<'_>, sessao: OwnedObjectPath, _app: String, o: Dados) -> Volta {
        let mut t = self.todas.lock().unwrap();
        let Some(u) = t.get_mut(&sessao) else { return (ERRO, Dados::new()) };
        u.tipos = num(&o, "types").unwrap_or(1);
        u.cursor = num(&o, "cursor_mode").unwrap_or(1);
        u.lembrar = num(&o, "persist_mode").unwrap_or(0);
        // (quem guardou, versão, dados): só o que é nosso
        u.lembranca = o.get("restore_data").and_then(|v| v.downcast_ref::<Structure>().ok()).and_then(|s| match s.fields() {
            [Value::Str(q), Value::U32(1), Value::Value(d)] if q.as_str() == "simba" => match &**d { Value::Str(d) => Some(d.to_string()), _ => None },
            _ => None,
        });
        (0, Dados::new())
    }
    async fn start(&self, _pedido: ObjectPath<'_>, sessao: OwnedObjectPath, app: String, _janela: String, _o: Dados) -> Volta {
        let Some((tipos, cursor, lembrar, guardada)) = self.todas.lock().unwrap().get(&sessao).map(|u| (u.tipos, u.cursor, u.lembrar, u.lembranca.clone())) else { return (ERRO, Dados::new()) };
        let (todas, con, s2) = (self.todas.clone(), self.con.clone(), sessao.clone());
        // a pergunta pode demorar o quanto a pessoa quiser: fora da linha que atende os outros apps
        fora(move || {
            let pronta = guardada.as_deref().and_then(sessao::lembrar);
            let Some((e, pode)) = pronta.map(|e| (e, true)).or_else(|| sessao::perguntar(&app, tipos)) else { return (CANCELOU, Dados::new()) };
            if !todas.lock().unwrap().contains_key(&s2) { return (CANCELOU, Dados::new()) } // o app desistiu enquanto isso
            let (t2, s3) = (todas.clone(), s2.clone());
            let fim = move || {
                if t2.lock().unwrap().remove(&s3).is_none() { return }
                if let Some(c) = &*con.lock().unwrap() {
                    let _ = c.emit_signal(None::<&str>, &s3, "org.freedesktop.impl.portal.Session", "Closed", &());
                    let _ = c.object_server().remove::<Sessao, _>(&s3);
                }
            };
            let t = match tela::abrir(e.clone(), cursor == 2, fim) { Ok(t) => t, Err(x) => { eprintln!("simba-portal: {x}"); return (ERRO, Dados::new()) } };
            let mut p: HashMap<&str, Value> = HashMap::from([("size", Value::from(t.tam)), ("source_type", Value::U32(e.tipo()))]);
            // o Simba Remoto só tenta codificar direto da placa quando isto vem dito
            if t.ladrilho { p.insert("simba_ladrilho", Value::from(true)); }
            if e.tipo() == 1 { p.insert("position", Value::from(t.lugar)); }
            let mut r = Dados::from([("streams".into(), dono(vec![(t.no, p)]))]);
            if lembrar > 0 && pode {
                r.insert("persist_mode".into(), dono(lembrar));
                r.insert("restore_data".into(), dono(("simba", 1u32, Value::from(sessao::lembranca(&e)))));
            }
            if let Some(u) = todas.lock().unwrap().get_mut(&s2) { u.no_ar = Some(t) } else { t.parar() }
            (0, r)
        }).await
    }
    #[zbus(property)]
    fn available_source_types(&self) -> u32 { 1 | 2 }
    #[zbus(property)]
    fn available_cursor_modes(&self) -> u32 { 1 | 2 }
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 { 5 }
}

struct Foto;
#[interface(name = "org.freedesktop.impl.portal.Screenshot")]
impl Foto {
    async fn screenshot(&self, _pedido: ObjectPath<'_>, app: String, _janela: String, o: Dados) -> Volta {
        let escolher = sim(&o, "interactive");
        fora(move || {
            let e = if escolher { sessao::perguntar(&app, 3).map(|x| x.0) } else { tela_ativa().map(Escolha::Tela) };
            let Some(e) = e else { return (CANCELOU, Dados::new()) };
            match fotografar(e) { Ok(u) => (0, Dados::from([("uri".into(), dono(u))])), Err(x) => { eprintln!("simba-portal: foto: {x}"); (ERRO, Dados::new()) } }
        }).await
    }
    async fn pick_color(&self, _pedido: ObjectPath<'_>, _app: String, _janela: String, _o: Dados) -> Volta {
        fora(|| {
            let s = Command::new(std::env::var("SIMBA_CONTA_GOTAS").unwrap_or("simba-pipeta".into())).stdin(std::process::Stdio::null()).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
            match cor(&s) { Some(c) => (0, Dados::from([("color".into(), dono(c))])), None => (CANCELOU, Dados::new()) }
        }).await
    }
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 { 2 }
}

fn cor(s: &str) -> Option<(f64, f64, f64)> {
    let n = u32::from_str_radix(s.trim().strip_prefix('#')?.get(..6)?, 16).ok()?;
    let f = |d: u32| (n >> d & 255) as f64 / 255.0;
    Some((f(16), f(8), f(0)))
}
fn tela_ativa() -> Option<String> {
    let l: Vec<serde_json::Value> = serde_json::from_str(&sessao::compositor("j/monitors").ok()?).ok()?;
    l.iter().find(|m| m["focused"] == true).or(l.first())?["name"].as_str().map(String::from)
}
fn fotografar(e: Escolha) -> Res<String> {
    let (w, h, px) = wl::foto(e)?;
    let d = std::path::PathBuf::from(std::env::var("XDG_RUNTIME_DIR")?).join("simba-portal");
    std::fs::create_dir_all(&d)?;
    // as antigas não se acumulam na memória
    for f in std::fs::read_dir(&d)?.flatten() { if f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|t| t.as_secs() > 600)) { let _ = std::fs::remove_file(f.path()); } }
    let p = d.join(format!("foto-{}.png", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_micros()));
    let mut c = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(&p)?), w, h);
    c.set_color(png::ColorType::Rgb);
    c.set_compression(png::Compression::Fast);
    c.write_header()?.write_image_data(&px)?;
    Ok(format!("file://{}", p.display()))
}

/// Roda numa linha própria e espera sem prender o barramento.
async fn fora(f: impl FnOnce() -> Volta + Send + 'static) -> Volta {
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || { let _ = tx.send_blocking(f()); });
    rx.recv().await.unwrap_or((ERRO, Dados::new()))
}

fn main() {
    if let Err(e) = rodar() { eprintln!("simba-portal: {e}"); std::process::exit(1) }
}
fn rodar() -> Res<()> {
    pipewire::init();
    let globais = atalhos::Todas::default();
    let (todas, con) = (Sessoes::default(), Arc::new(Mutex::new(None)));
    let c = zbus::blocking::connection::Builder::session()?
        .serve_at(OBJ, Compartilhar { todas, con: con.clone() })?.serve_at(OBJ, Foto)?.serve_at(OBJ, atalhos::Atalhos { todas: globais.clone() })?.name(NOME)?.build()?;
    *con.lock().unwrap() = Some(c.clone());
    // sai junto com a sessão: sem compositor não há o que mostrar
    let s = std::os::unix::net::UnixStream::connect(format!("{}/compositor/{}/.socket2.sock", std::env::var("XDG_RUNTIME_DIR")?, std::env::var("SIMBA_INSTANCIA")?))?;
    let mut s = std::io::BufReader::new(s);
    let mut b = vec![];
    while std::io::BufRead::read_until(&mut s, b'\n', &mut b)? > 0 {
        if let Err(e) = atalhos::evento(&c, &globais, String::from_utf8_lossy(&b).trim_end()) { eprintln!("simba-portal: atalhos: {e}") }
        b.clear();
    }
    Ok(())
}

#[cfg(test)]
mod testes {
    #[test]
    fn le_a_cor() { assert_eq!(super::cor("#ff0000\n"), Some((1.0, 0.0, 0.0))); assert_eq!(super::cor(""), None) }
}
