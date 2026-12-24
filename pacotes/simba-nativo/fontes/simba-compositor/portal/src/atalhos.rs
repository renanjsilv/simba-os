//! Atalhos globais: o app pede (GlobalShortcuts), a pessoa aprova e escolhe as teclas numa janela,
//! o compositor captura a combinação e avisa pelos eventos; daqui o aviso vai para o app.

use crate::{dono, fora, sessao::{compositor, Res}, Dados, Volta, CANCELOU, ERRO, OBJ};
use serde_json::{json, Value};
use std::{collections::HashMap, io::Write, path::PathBuf, process::{Command, Stdio}, sync::{Arc, Mutex}};
use zbus::{interface, object_server::SignalEmitter, zvariant::{ObjectPath, OwnedObjectPath, OwnedValue}, ObjectServer};

const IF: &str = "org.freedesktop.impl.portal.GlobalShortcuts";

#[derive(Clone, Default, PartialEq, Debug)]
struct Um { id: String, descricao: String, teclas: String }
#[derive(Default)]
struct Pedido { app: String, atalhos: Vec<Um> }
#[derive(Default)]
pub struct Estado { sessoes: HashMap<OwnedObjectPath, Pedido>, numeros: HashMap<String, (OwnedObjectPath, String)>, proximo: u64 }
pub type Todas = Arc<Mutex<Estado>>;

impl Estado {
    /// Manda ao compositor tudo o que está valendo, cada atalho com um número só dele.
    fn registrar(&mut self) {
        // cada atalho fica com o mesmo número enquanto a sessão existir: quem está apertado agora não se perde
        self.numeros.retain(|_, (s, _)| self.sessoes.contains_key(s));
        let mut l = vec![];
        for (s, p) in &self.sessoes {
            for a in p.atalhos.iter().filter(|a| !a.teclas.is_empty()) {
                let de = (s.clone(), a.id.clone());
                let n = self.numeros.iter().find(|x| *x.1 == de).map(|x| x.0.clone()).unwrap_or_else(|| { self.proximo += 1; self.proximo.to_string() });
                l.push((n.clone(), a.teclas.clone()));
                self.numeros.insert(n, de);
            }
        }
        let r = compositor(&format!("atalhos-globais {} {}", std::process::id(), json!(l)));
        if !r.as_ref().is_ok_and(|r| r == "ok") { eprintln!("simba-portal: atalhos: {r:?}") }
    }
}

// ── o que a pessoa já escolheu, por app ─────────────────────────────────────
fn arquivo() -> Option<PathBuf> {
    let c = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))?;
    Some(c.join("simba/atalhos-globais.json"))
}
fn guardados() -> Value { arquivo().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok()).filter(Value::is_object).unwrap_or_else(|| json!({})) }
fn guardar(app: &str, l: &[Um]) {
    let Some(p) = arquivo().filter(|_| !app.is_empty()) else { return };
    let mut g = guardados();
    if !g[app].is_object() { g[app] = json!({}) }
    for a in l { g[app][&a.id] = json!({ "descricao": a.descricao, "teclas": a.teclas }) }
    let t = p.with_extension("json.novo");
    let r = p.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&t, serde_json::to_string_pretty(&g).unwrap_or_default())).and_then(|_| std::fs::rename(&t, &p));
    if let Err(e) = r { eprintln!("simba-portal: atalhos: {e}") }
}

/// A janela "este app quer usar atalhos": recebe e devolve JSON. `None` = a pessoa não deixou.
fn perguntar(app: &str, l: &[Um]) -> Option<Vec<Um>> {
    let itens: Vec<Value> = l.iter().map(|a| json!({ "id": a.id, "descricao": a.descricao, "teclas": a.teclas })).collect();
    let (prog, arg) = match std::env::var("SIMBA_SELETOR_ATALHOS") { Ok(p) => (p, None), _ => ("simba-barra".into(), Some("atalhos-globais")) };
    let mut c = Command::new(prog).args(arg).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().ok()?;
    c.stdin.take()?.write_all(json!({ "app": app, "atalhos": itens }).to_string().as_bytes()).ok()?;
    let o = c.wait_with_output().ok().filter(|o| o.status.success())?;
    let r: Vec<Value> = serde_json::from_slice(&o.stdout).ok()?;
    let t = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    Some(l.iter().map(|a| Um { teclas: r.iter().find(|v| t(v, "id") == a.id).map(|v| t(v, "teclas")).unwrap_or_default(), ..a.clone() }).collect())
}

type Lista = Vec<(String, HashMap<String, OwnedValue>)>;
fn para_o_app(l: &[Um]) -> Lista {
    l.iter().map(|a| (a.id.clone(), HashMap::from([("description".to_string(), dono(a.descricao.as_str())), ("trigger_description".to_string(), dono(a.teclas.as_str()))]))).collect()
}
fn resposta(l: &[Um]) -> Dados { Dados::from([("shortcuts".into(), dono(para_o_app(l)))]) }

struct Sessao { caminho: OwnedObjectPath, todas: Todas }
#[interface(name = "org.freedesktop.impl.portal.Session")]
impl Sessao {
    async fn close(&self, #[zbus(object_server)] s: &ObjectServer) {
        { let mut t = self.todas.lock().unwrap(); t.sessoes.remove(&self.caminho); t.registrar(); }
        let _ = s.remove::<Sessao, _>(&self.caminho).await;
    }
    #[zbus(signal)]
    async fn closed(e: &SignalEmitter<'_>) -> zbus::Result<()>;
    #[zbus(property)]
    fn version(&self) -> u32 { 1 }
}

pub struct Atalhos { pub todas: Todas }
#[interface(name = "org.freedesktop.impl.portal.GlobalShortcuts")]
impl Atalhos {
    async fn create_session(&self, _pedido: ObjectPath<'_>, sessao: OwnedObjectPath, app: String, _o: Dados, #[zbus(object_server)] s: &ObjectServer) -> Volta {
        self.todas.lock().unwrap().sessoes.insert(sessao.clone(), Pedido { app, atalhos: vec![] });
        let ok = s.at(sessao.clone(), Sessao { caminho: sessao, todas: self.todas.clone() }).await.unwrap_or(false);
        (if ok { 0 } else { ERRO }, Dados::new())
    }
    async fn bind_shortcuts(&self, _pedido: ObjectPath<'_>, sessao: OwnedObjectPath, atalhos: Lista, _janela: String, _o: Dados) -> Volta {
        let Some(app) = self.todas.lock().unwrap().sessoes.get(&sessao).map(|p| p.app.clone()) else { return (ERRO, Dados::new()) };
        let todas = self.todas.clone();
        // a pergunta pode demorar: fora da linha que atende os outros apps
        fora(move || {
            let g = guardados();
            let mut sabidos = !app.is_empty();
            let l: Vec<Um> = atalhos.into_iter().map(|(id, o)| {
                let s = |k: &str| o.get(k).and_then(|v| v.downcast_ref::<String>().ok()).unwrap_or_default();
                let ja = g[&app][&id]["teclas"].as_str().filter(|_| !app.is_empty());
                sabidos &= ja.is_some();
                Um { teclas: ja.map_or_else(|| s("preferred_trigger"), String::from), descricao: s("description"), id }
            }).collect();
            if l.is_empty() { return (0, resposta(&l)) }
            let l = if sabidos { l } else { match perguntar(&app, &l) { Some(l) => { guardar(&app, &l); l } None => return (CANCELOU, Dados::new()) } };
            let mut t = todas.lock().unwrap();
            let Some(p) = t.sessoes.get_mut(&sessao) else { return (CANCELOU, Dados::new()) };   // o app desistiu enquanto isso
            p.atalhos = l.clone();
            t.registrar();
            (0, resposta(&l))
        }).await
    }
    async fn list_shortcuts(&self, _pedido: ObjectPath<'_>, sessao: OwnedObjectPath) -> Volta {
        self.todas.lock().unwrap().sessoes.get(&sessao).map_or((ERRO, Dados::new()), |p| (0, resposta(&p.atalhos)))
    }
    /// O app tem um botão "mudar atalhos": a mesma janela, com as teclas de agora.
    async fn configure_shortcuts(&self, sessao: OwnedObjectPath, _janela: String, _o: Dados, #[zbus(signal_emitter)] e: SignalEmitter<'_>) {
        let Some((app, l)) = self.todas.lock().unwrap().sessoes.get(&sessao).map(|p| (p.app.clone(), p.atalhos.clone())) else { return };
        let (todas, s2) = (self.todas.clone(), sessao.clone());
        let r = fora(move || {
            let Some(l) = perguntar(&app, &l) else { return (CANCELOU, Dados::new()) };
            guardar(&app, &l);
            let mut t = todas.lock().unwrap();
            if let Some(p) = t.sessoes.get_mut(&s2) { p.atalhos = l } else { return (CANCELOU, Dados::new()) }
            t.registrar();
            (0, Dados::new())
        }).await;
        if r.0 != 0 { return }
        let l = self.todas.lock().unwrap().sessoes.get(&sessao).map(|p| para_o_app(&p.atalhos)).unwrap_or_default();
        let _ = Self::shortcuts_changed(&e, sessao.into(), l).await;
    }
    #[zbus(signal)]
    async fn activated(e: &SignalEmitter<'_>, sessao: ObjectPath<'_>, id: &str, quando: u64, o: Dados) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn deactivated(e: &SignalEmitter<'_>, sessao: ObjectPath<'_>, id: &str, quando: u64, o: Dados) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn shortcuts_changed(e: &SignalEmitter<'_>, sessao: ObjectPath<'_>, atalhos: Lista) -> zbus::Result<()>;
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 { 2 }
}

/// Uma linha dos eventos do compositor: `atalhoglobal>>1,<número>` ao apertar, `0,<número>` ao soltar.
pub fn evento(c: &zbus::blocking::Connection, todas: &Todas, linha: &str) -> Res<()> {
    let Some((aperta, n)) = linha.strip_prefix("atalhoglobal>>").and_then(|d| d.split_once(',')) else { return Ok(()) };
    let Some((s, id)) = todas.lock().unwrap().numeros.get(n).cloned() else { return Ok(()) };
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as u64;
    c.emit_signal(None::<&str>, OBJ, IF, if aperta == "1" { "Activated" } else { "Deactivated" }, &(s, id, t, Dados::new()))?;
    Ok(())
}
