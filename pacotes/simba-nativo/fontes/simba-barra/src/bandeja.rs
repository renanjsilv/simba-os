//! Ícones de programas em segundo plano (StatusNotifierItem) e os menus deles (dbusmenu).

use std::{collections::HashMap, sync::{Arc, Mutex}};
use tiny_skia::Pixmap;
use zbus::{blocking::{connection::Builder, fdo::DBusProxy, Connection, MessageIterator, Proxy}, message::{Header, Type}, names::BusName, object_server::SignalEmitter, zvariant::{OwnedValue, Structure, Value}, MatchRule};

const VIGIA: &str = "org.kde.StatusNotifierWatcher";
const CAMINHO: &str = "/StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";

#[derive(Clone)]
pub struct Icone { pub dono: String, pub caminho: String, pub id: String, pub titulo: String, pub icone: String, pub pasta: String, pub imagem: Option<Pixmap>, pub uma_cor: bool, pub menu: String, pub so_menu: bool, pub passivo: bool }
#[derive(Clone, Debug, PartialEq)]
pub struct Opcao { pub id: i32, pub rotulo: String, pub ativo: bool, pub separa: bool, pub marcado: Option<bool>, pub filhos: Vec<Opcao> }

type Lista = Arc<Mutex<Vec<String>>>;
struct Vigia(Lista);
#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Vigia {
    async fn register_status_notifier_item(&self, service: String, #[zbus(header)] h: Header<'_>, #[zbus(signal_emitter)] s: SignalEmitter<'_>) {
        // uns mandam o caminho do objeto, outros o nome no barramento
        let dono = h.sender().map(|s| s.to_string()).unwrap_or_default();
        let n = if service.starts_with('/') { format!("{dono}{service}") } else if service.contains('/') { service } else { format!("{service}/StatusNotifierItem") };
        { let mut l = self.0.lock().unwrap(); if l.contains(&n) { return } l.push(n.clone()); }
        let _ = Self::status_notifier_item_registered(&s, &n).await;
    }
    fn register_status_notifier_host(&self, _service: String) {}
    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> { self.0.lock().unwrap().clone() }
    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool { true }
    #[zbus(property)]
    fn protocol_version(&self) -> i32 { 0 }
    #[zbus(signal)]
    async fn status_notifier_item_registered(s: &SignalEmitter<'_>, service: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn status_notifier_item_unregistered(s: &SignalEmitter<'_>, service: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn status_notifier_host_registered(s: &SignalEmitter<'_>) -> zbus::Result<()>;
}

fn partes(n: &str) -> (String, String) { n.find('/').map(|i| (n[..i].into(), n[i..].into())).unwrap_or((n.into(), "/StatusNotifierItem".into())) }
fn texto(v: Option<&OwnedValue>) -> String {
    match v.map(|v| &**v) { Some(Value::Str(s)) => s.to_string(), Some(Value::ObjectPath(s)) => s.to_string(), _ => String::new() }
}
/// Imagem crua (ARGB, ordem de rede) → pixmap; fica a maior até 64 px.
fn imagem(v: Option<&OwnedValue>) -> Option<Pixmap> {
    let Value::Array(a) = &**v? else { return None };
    let mut l: Vec<(i32, i32, Vec<u8>)> = a.iter().filter_map(|x| <(i32, i32, Vec<u8>)>::try_from(x.try_clone().ok()?).ok()).filter(|x| x.0 > 0 && x.1 > 0 && x.2.len() >= (x.0 * x.1 * 4) as usize).collect();
    l.sort_by_key(|x| if x.0 <= 64 { -x.0 } else { x.0 });
    let (w, h, b) = l.into_iter().next()?;
    let mut p = Pixmap::new(w as u32, h as u32)?;
    for (d, s) in p.data_mut().chunks_exact_mut(4).zip(b.chunks_exact(4)) {
        let m = |c: u8| (c as u16 * s[0] as u16 / 255) as u8;
        d.copy_from_slice(&[m(s[1]), m(s[2]), m(s[3]), s[0]]);
    }
    Some(p)
}
/// Desenho só em branco, preto ou um cinza, com fundo vazado (Hydra): pode acompanhar a cor do texto.
fn uma_cor(p: &Pixmap) -> bool {
    let (mut menor, mut maior, mut vazados) = (255u8, 0u8, 0usize);
    for q in p.pixels() {
        if q.alpha() < 16 { vazados += 1; continue }
        if q.alpha() < 128 { continue }
        let c = q.demultiply();
        let (x, y) = (c.red().min(c.green()).min(c.blue()), c.red().max(c.green()).max(c.blue()));
        if y - x > 24 { return false }
        // na borda suave o tom não conta: há programas que já mandam a cor escurecida pela transparência
        if q.alpha() >= 240 { menor = menor.min(x); maior = maior.max(y) }
    }
    menor <= maior && maior - menor <= 24 && vazados * 10 >= p.pixels().len()
}
fn ler(c: &Connection, n: &str) -> Option<Icone> {
    let (dono, caminho) = partes(n);
    let p = Proxy::new(c, dono.as_str(), caminho.as_str(), "org.freedesktop.DBus.Properties").ok()?;
    let m: HashMap<String, OwnedValue> = p.call("GetAll", &(ITEM,)).ok()?;
    let sim = |k: &str| matches!(m.get(k).map(|v| &**v), Some(Value::Bool(true)));
    let s = |k: &str| texto(m.get(k));
    drop(p);
    let urgente = s("Status") == "NeedsAttention" && !s("AttentionIconName").is_empty();
    // título da dica: (ícone, imagens, título, texto)
    let dica = m.get("ToolTip").and_then(|v| if let Value::Structure(e) = &**v { e.fields().get(2).and_then(|f| if let Value::Str(s) = f { Some(s.to_string()) } else { None }) } else { None }).filter(|s| !s.is_empty());
    let imagem = imagem(m.get("IconPixmap"));
    Some(Icone { id: s("Id"), titulo: dica.or(Some(s("Title"))).filter(|s| !s.is_empty()).unwrap_or(s("Id")), icone: s(if urgente { "AttentionIconName" } else { "IconName" }), pasta: s("IconThemePath"),
        uma_cor: imagem.as_ref().is_some_and(uma_cor), imagem, menu: s("Menu"), so_menu: sim("ItemIsMenu"), passivo: s("Status") == "Passive", dono, caminho })
}

/// Fica de olho na bandeja; `avisar` recebe a lista inteira a cada mudança.
pub fn iniciar(avisar: impl Fn(Vec<Icone>) + Send + 'static) -> Option<Connection> {
    let l: Lista = Default::default();
    let c = Builder::session().ok()?.serve_at(CAMINHO, Vigia(l.clone())).ok()?.build().ok()?;
    let bus = DBusProxy::new(&c).ok()?;
    for r in [
        MatchRule::builder().msg_type(Type::Signal).interface(ITEM).ok()?.build(),
        MatchRule::builder().msg_type(Type::Signal).interface(VIGIA).ok()?.build(),
        MatchRule::builder().msg_type(Type::Signal).interface("org.freedesktop.DBus").ok()?.member("NameOwnerChanged").ok()?.build(),
    ] { bus.add_match_rule(r).ok()?; }
    let fila = MessageIterator::from(&c);
    // se outra barra já é a vigia, só pergunta a ela; se ela sair, o nome passa para cá
    let sou = c.request_name_with_flags(VIGIA, Default::default()).is_ok_and(|r| matches!(r, zbus::fdo::RequestNameReply::PrimaryOwner | zbus::fdo::RequestNameReply::AlreadyOwner));
    let c2 = c.clone();
    std::thread::spawn(move || {
        let mut sou = sou;
        let mut lidos: Vec<(String, Icone)> = vec![];
        let nomes = |sou: bool| -> Vec<String> {
            if sou { return l.lock().unwrap().clone() }
            Proxy::new(&c2, VIGIA, CAMINHO, VIGIA).and_then(|p| p.get_property("RegisteredStatusNotifierItems")).unwrap_or_default()
        };
        let mostrar = |v: &Vec<(String, Icone)>| avisar(v.iter().map(|x| x.1.clone()).collect());
        for n in nomes(sou) { if let Some(i) = ler(&c2, &n) { lidos.push((n, i)) } }
        mostrar(&lidos);
        for m in fila.map_while(Result::ok) {
            if m.message_type() != Type::Signal { continue }
            let h = m.header();
            let membro = h.member().map(|x| x.to_string()).unwrap_or_default();
            match membro.as_str() {
                "StatusNotifierItemRegistered" => {
                    let Ok(n) = m.body().deserialize::<String>() else { continue };
                    if let Some(i) = ler(&c2, &n) { lidos.retain(|x| x.0 != n); lidos.push((n, i)); mostrar(&lidos) }
                }
                "StatusNotifierItemUnregistered" => { if let Ok(n) = m.body().deserialize::<String>() { lidos.retain(|x| x.0 != n); mostrar(&lidos) } }
                "NameOwnerChanged" => {
                    let Ok((nome, _, novo)) = m.body().deserialize::<(String, String, String)>() else { continue };
                    if nome == VIGIA { sou = c2.unique_name().is_some_and(|u| *u == novo.as_str()); continue }
                    if !novo.is_empty() { continue }
                    if sou { l.lock().unwrap().retain(|n| partes(n).0 != nome) }
                    let antes = lidos.len();
                    lidos.retain(|x| partes(&x.0).0 != nome);
                    if lidos.len() != antes { mostrar(&lidos) }
                }
                k if k.starts_with("New") => {
                    let (de, cam) = (h.sender().map(|s| s.to_string()).unwrap_or_default(), h.path().map(|p| p.to_string()).unwrap_or_default());
                    let mut mudou = false;
                    for (n, i) in &mut lidos {
                        let mesmo = i.caminho == cam && (i.dono == de || bus.get_name_owner(BusName::try_from(i.dono.as_str()).unwrap()).is_ok_and(|o| o.as_str() == de));
                        if mesmo { if let Some(x) = ler(&c2, n) { *i = x; mudou = true } }
                    }
                    if mudou { mostrar(&lidos) }
                }
                _ => {}
            }
        }
    });
    Some(c)
}

/// Clique no ícone; devolve false se o programa só oferece menu.
pub fn clicar(c: &Connection, i: &Icone, meio: bool) -> bool {
    Proxy::new(c, i.dono.as_str(), i.caminho.as_str(), ITEM).and_then(|p| p.call_method(if meio { "SecondaryActivate" } else { "Activate" }, &(0i32, 0i32))).is_ok()
}
fn opcao(v: &Value) -> Option<Opcao> {
    let v = if let Value::Value(b) = v { &**b } else { v };
    let Value::Structure(s) = v else { return None };
    da_estrutura(s)
}
fn da_estrutura(s: &Structure) -> Option<Opcao> {
    let [Value::I32(id), Value::Dict(d), Value::Array(f)] = s.fields() else { return None };
    let pega = |k: &str| d.iter().find(|(c, _)| matches!(c, Value::Str(s) if s.as_str() == k)).map(|(_, v)| if let Value::Value(b) = v { &**b } else { v });
    let t = |k: &str| if let Some(Value::Str(s)) = pega(k) { s.to_string() } else { String::new() };
    if matches!(pega("visible"), Some(Value::Bool(false))) { return None }
    let marcado = (!t("toggle-type").is_empty()).then(|| matches!(pega("toggle-state"), Some(Value::I32(1))));
    // "_" marca a tecla de atalho; "__" é o próprio sublinhado
    let rotulo = t("label").replace("__", "\u{1}").replace('_', "").replace('\u{1}', "_");
    Some(Opcao { id: *id, rotulo, ativo: !matches!(pega("enabled"), Some(Value::Bool(false))), separa: t("type") == "separator", marcado, filhos: f.iter().filter_map(opcao).collect() })
}
pub fn menu(c: &Connection, i: &Icone) -> Option<Vec<Opcao>> {
    if i.menu.is_empty() || i.menu == "/" { return None }
    let p = Proxy::new(c, i.dono.as_str(), i.menu.as_str(), "com.canonical.dbusmenu").ok()?;
    let _: Result<bool, _> = p.call("AboutToShow", &(0i32,));
    let r = p.call_method("GetLayout", &(0i32, -1i32, Vec::<&str>::new())).ok()?;
    let corpo = r.body();
    let s: Structure = corpo.deserialize().ok()?;
    if let Some(Value::Structure(raiz)) = s.fields().get(1) { return da_estrutura(raiz).map(|o| o.filhos) }
    None
}
pub fn escolher(c: &Connection, i: &Icone, id: i32) {
    if let Ok(p) = Proxy::new(c, i.dono.as_str(), i.menu.as_str(), "com.canonical.dbusmenu") { let _ = p.call_method("Event", &(id, "clicked", Value::from(0i32), 0u32)); }
}
