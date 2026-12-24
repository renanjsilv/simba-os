//! Pareamento Bluetooth com agente próprio (org.bluez.Agent1): o BlueZ pergunta o PIN ou pede para
//! conferir o código, e a página Bluetooth responde. O agente só existe enquanto o pareamento dura.
use super::kit::acordar;
use std::{collections::HashMap, future::poll_fn, sync::{Arc, Mutex}, task::{Poll, Waker}};
use zbus::{blocking::{Connection, Proxy}, zvariant::{ObjectPath, OwnedObjectPath, OwnedValue}};

const BLUEZ: &str = "org.bluez";
const CAMINHO: &str = "/com/simba/pareamento";

#[derive(Clone, PartialEq, Debug)]
pub enum Pedido {
    /// digitar o PIN do aparelho; `true` = só números, até 6
    Digitar(bool),
    /// a pessoa digita este código no próprio aparelho (quantas teclas já foram)
    Mostrar(String, u16),
    /// conferir se o aparelho mostra o mesmo código (vazio: só autorizar)
    Confirmar(String),
}
#[derive(Default)]
struct Estado { pedido: Option<Pedido>, resposta: Option<Option<String>>, espera: Option<Waker>, cancelado: bool, con: Option<(Connection, OwnedObjectPath)>, fim: Option<Result<(), String>> }
type Comum = Arc<Mutex<Estado>>;

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.bluez.Error")]
enum Recusa { #[zbus(error)] ZBus(zbus::Error), Rejected(String), Canceled(String) }

struct Agente { e: Comum, disp: OwnedObjectPath }
impl Agente {
    /// Só o próprio BlueZ, e só para o aparelho que a pessoa escolheu.
    async fn conferir(&self, h: &zbus::message::Header<'_>, c: &zbus::Connection, d: &ObjectPath<'_>) -> Result<(), Recusa> {
        let nao = || Recusa::Rejected("não foi este o pedido".into());
        let dono = zbus::fdo::DBusProxy::new(c).await?.get_name_owner(BLUEZ.try_into().map_err(|_| nao())?).await.map_err(|_| nao())?;
        if h.sender().map(|s| s.as_str()) != Some(dono.as_str()) || d.as_str() != self.disp.as_str() { return Err(nao()) }
        Ok(())
    }
    async fn perguntar(&self, p: Pedido) -> Result<String, Recusa> {
        { let mut e = self.e.lock().unwrap(); if e.cancelado { return Err(Recusa::Canceled("cancelado".into())) } e.pedido = Some(p); e.resposta = None; }
        acordar();
        let r = poll_fn(|cx| { let mut e = self.e.lock().unwrap(); match e.resposta.take() { Some(r) => Poll::Ready(r), None => { e.espera = Some(cx.waker().clone()); Poll::Pending } } }).await;
        r.ok_or(Recusa::Rejected("recusado".into()))
    }
    fn mostrar(&self, p: Pedido) { self.e.lock().unwrap().pedido = Some(p); acordar() }
}
#[zbus::interface(name = "org.bluez.Agent1")]
impl Agente {
    async fn request_pin_code(&self, #[zbus(header)] h: zbus::message::Header<'_>, #[zbus(connection)] c: &zbus::Connection, d: ObjectPath<'_>) -> Result<String, Recusa> {
        self.conferir(&h, c, &d).await?; self.perguntar(Pedido::Digitar(false)).await
    }
    async fn request_passkey(&self, #[zbus(header)] h: zbus::message::Header<'_>, #[zbus(connection)] c: &zbus::Connection, d: ObjectPath<'_>) -> Result<u32, Recusa> {
        self.conferir(&h, c, &d).await?; self.perguntar(Pedido::Digitar(true)).await?.parse().map_err(|_| Recusa::Rejected("código".into()))
    }
    async fn display_pin_code(&self, #[zbus(header)] h: zbus::message::Header<'_>, #[zbus(connection)] c: &zbus::Connection, d: ObjectPath<'_>, pin: String) -> Result<(), Recusa> {
        self.conferir(&h, c, &d).await?; self.mostrar(Pedido::Mostrar(pin, 0)); Ok(())
    }
    async fn display_passkey(&self, #[zbus(header)] h: zbus::message::Header<'_>, #[zbus(connection)] c: &zbus::Connection, d: ObjectPath<'_>, codigo: u32, teclas: u16) -> Result<(), Recusa> {
        self.conferir(&h, c, &d).await?; self.mostrar(Pedido::Mostrar(format!("{codigo:06}"), teclas)); Ok(())
    }
    async fn request_confirmation(&self, #[zbus(header)] h: zbus::message::Header<'_>, #[zbus(connection)] c: &zbus::Connection, d: ObjectPath<'_>, codigo: u32) -> Result<(), Recusa> {
        self.conferir(&h, c, &d).await?; self.perguntar(Pedido::Confirmar(format!("{codigo:06}"))).await.map(|_| ())
    }
    async fn request_authorization(&self, #[zbus(header)] h: zbus::message::Header<'_>, #[zbus(connection)] c: &zbus::Connection, d: ObjectPath<'_>) -> Result<(), Recusa> {
        self.conferir(&h, c, &d).await?; self.perguntar(Pedido::Confirmar(String::new())).await.map(|_| ())
    }
    async fn authorize_service(&self, #[zbus(header)] h: zbus::message::Header<'_>, #[zbus(connection)] c: &zbus::Connection, d: ObjectPath<'_>, _uuid: String) -> Result<(), Recusa> {
        self.conferir(&h, c, &d).await
    }
    fn cancel(&self) { responder(&self.e, None) }
    fn release(&self) { responder(&self.e, None) }
}

fn responder(e: &Comum, r: Option<String>) {
    let w = { let mut e = e.lock().unwrap(); e.pedido = None; e.resposta = Some(r); e.espera.take() };
    if let Some(w) = w { w.wake() }
    acordar();
}

type Objetos = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;
fn parear(mac: &str, e: &Comum) -> zbus::Result<()> {
    let c = Connection::system()?;
    let objs: Objetos = Proxy::new(&c, BLUEZ, "/", "org.freedesktop.DBus.ObjectManager")?.call("GetManagedObjects", &())?;
    let disp = objs.into_iter().find(|(_, i)| i.get("org.bluez.Device1").and_then(|d| d.get("Address")).and_then(|v| v.downcast_ref::<&str>().ok()).is_some_and(|a| a.eq_ignore_ascii_case(mac)))
        .map(|x| x.0).ok_or(zbus::Error::Failure("aparelho sumiu".into()))?;
    c.object_server().at(CAMINHO, Agente { e: e.clone(), disp: disp.clone() })?;
    let agentes = Proxy::new(&c, BLUEZ, "/org/bluez", "org.bluez.AgentManager1")?;
    let meu = ObjectPath::try_from(CAMINHO)?;
    agentes.call_method("RegisterAgent", &(&meu, "KeyboardDisplay"))?;
    let d = Proxy::new(&c, BLUEZ, disp.clone(), "org.bluez.Device1")?;
    { let mut g = e.lock().unwrap(); if g.cancelado { return Ok(()) } g.con = Some((c.clone(), disp)); }
    let r = d.call_method("Pair", &());
    let r = match r { Err(zbus::Error::MethodError(n, ..)) if n.as_str() == "org.bluez.Error.AlreadyExists" => Ok(()), r => r.map(|_| ()) };
    if r.is_ok() {
        // confiável: volta a conectar sozinho. Conectar pode falhar (o aparelho dorme) sem desfazer o pareamento
        let _ = d.set_property("Trusted", true);
        let _ = d.call_method("Connect", &());
    }
    let _ = agentes.call_method("UnregisterAgent", &(&meu,));
    r
}
fn explicar(e: &zbus::Error) -> String {
    let nome = match e { zbus::Error::MethodError(n, ..) => n.as_str().rsplit('.').next().unwrap_or("").to_string(), _ => String::new() };
    crate::dados::t(match nome.as_str() {
        "AuthenticationFailed" | "AuthenticationRejected" => "O código não foi aceito pelo aparelho. Tente de novo.",
        "AuthenticationTimeout" | "ConnectionAttemptFailed" | "NoReply" => "O aparelho não respondeu. Veja se ele está por perto e em modo de pareamento.",
        _ => "Não foi possível parear. Coloque o aparelho em modo de pareamento e tente de novo.",
    })
}

/// Um pareamento em andamento. Largar (sair da página) cancela.
pub struct Pareamento { pub mac: String, pub nome: String, e: Comum }
impl Pareamento {
    pub fn novo(mac: &str, nome: &str) -> Pareamento {
        let e = Comum::default();
        let (m, f) = (mac.to_string(), e.clone());
        std::thread::spawn(move || {
            let r = parear(&m, &f).map_err(|x| explicar(&x));
            let mut g = f.lock().unwrap();
            g.con = None; g.pedido = None; g.fim = Some(if g.cancelado { Ok(()) } else { r });
            drop(g);
            acordar();
        });
        Pareamento { mac: mac.into(), nome: nome.into(), e }
    }
    pub fn pedido(&self) -> Option<Pedido> { self.e.lock().unwrap().pedido.clone() }
    pub fn fim(&self) -> Option<Result<(), String>> { self.e.lock().unwrap().fim.clone() }
    pub fn responder(&self, r: String) { responder(&self.e, Some(r)) }
    pub fn cancelar(&self) {
        let con = { let mut e = self.e.lock().unwrap(); if e.cancelado { return } e.cancelado = true; e.con.clone() };
        responder(&self.e, None);
        // sem segurar a janela enquanto o BlueZ desiste
        if let Some((c, d)) = con { std::thread::spawn(move || { if let Ok(p) = Proxy::new(&c, BLUEZ, d, "org.bluez.Device1") { let _ = p.call_method("CancelPairing", &()); } }); }
    }
}
impl Drop for Pareamento { fn drop(&mut self) { self.cancelar() } }
