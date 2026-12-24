//! Música pelo MPRIS: as teclas de mídia (`simba-barra midia next…`, o antigo `simba-shell media …`), a troca
//! de fonte e o módulo `simba.media` da barra. A central lê o que toca em `ligacoes::midia`.

use crate::{dados::t, ligacoes};
use serde_json::{json, Value as Json};
use std::{collections::HashMap, io::Write, os::unix::net::UnixStream, path::PathBuf, sync::Mutex, time::Duration};
use zbus::{blocking::{fdo::DBusProxy, Connection, MessageIterator, Proxy}, zvariant::{OwnedValue, Value}};

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Tocador { pub nome: String, pub app: String, atalho: String, pub titulo: String, pub artista: String, album: String, capa: String, pub toca: bool, vai: bool, volta: bool, play: bool, pausa: bool }
impl Tocador {
    /// O `playerctld` só repete os outros: fica por último.
    fn repetidor(&self) -> bool { self.nome.contains("playerctld") }
    fn tem(&self) -> bool { !(self.titulo.is_empty() && self.artista.is_empty() && self.app.is_empty() && self.atalho.is_empty()) }
    fn faz(&self, a: &str) -> bool { match a { "next" => self.vai, "previous" => self.volta, "play" => self.play, "pause" => self.pausa, _ => self.play || self.pausa } }
    pub fn rotulo(&self) -> String {
        let l = [&self.titulo, &self.app, &self.atalho].into_iter().find(|s| !s.is_empty()).cloned().unwrap_or_default();
        if self.artista.is_empty() { l } else { format!("{l} - {}", self.artista) }
    }
}
fn texto(v: &Value) -> String {
    match v { Value::Str(s) => s.to_string(), Value::Value(b) => texto(b), Value::Array(a) => a.iter().map(texto).collect::<Vec<_>>().join(", "), _ => String::new() }
}
fn tocadores(c: &Connection) -> Vec<Tocador> {
    let nomes = DBusProxy::new(c).and_then(|p| Ok(p.list_names()?)).unwrap_or_default();
    nomes.iter().filter(|n| n.starts_with("org.mpris.MediaPlayer2.")).filter_map(|n| {
        let p = Proxy::new(c, n.as_str(), "/org/mpris/MediaPlayer2", "org.freedesktop.DBus.Properties").ok()?;
        let m: HashMap<String, OwnedValue> = p.call("GetAll", &("org.mpris.MediaPlayer2.Player",)).ok()?;
        let r: HashMap<String, OwnedValue> = p.call("GetAll", &("org.mpris.MediaPlayer2",)).unwrap_or_default();
        let s = |m: &HashMap<String, OwnedValue>, k: &str| m.get(k).map(|v| texto(v)).unwrap_or_default();
        // sem a propriedade, vale que dá: é pior a tecla não fazer nada
        let b = |k: &str| m.get(k).is_none_or(|v| !matches!(&**v, Value::Bool(false)));
        let campo = |k: &str| match m.get("Metadata").map(|v| &**v) { Some(Value::Dict(d)) => d.iter().find(|(c, _)| matches!(c, Value::Str(s) if s.as_str() == k)).map(|(_, v)| texto(v)).unwrap_or_default(), _ => String::new() };
        let controla = b("CanControl");
        Some(Tocador { nome: n.to_string(), app: s(&r, "Identity"), atalho: s(&r, "DesktopEntry"), titulo: campo("xesam:title"), artista: campo("xesam:artist"), album: campo("xesam:album"), capa: campo("mpris:artUrl"),
            toca: s(&m, "PlaybackStatus") == "Playing", vai: controla && b("CanGoNext"), volta: controla && b("CanGoPrevious"), play: controla && b("CanPlay"), pausa: controla && b("CanPause") })
    }).collect()
}

// o tocador escolhido por último, para a pausa e a volta irem ao mesmo
fn guardado() -> PathBuf { PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or("/tmp".into())).join("simba-midia") }
fn preferido() -> String { std::fs::read_to_string(guardado()).unwrap_or_default() }
/// O que está no comando agora: tocando > preferido > com música > qualquer um.
pub fn ativo(l: &[Tocador], pref: &str) -> Option<usize> {
    let nota = |p: &Tocador| (p.toca, p.nome == pref && p.tem(), !p.repetidor(), !p.titulo.is_empty(), p.play || p.pausa);
    // no empate vale o primeiro
    (0..l.len()).rev().max_by_key(|i| nota(&l[*i]))
}
fn osd(icone: &str, msg: &str) {
    let s = guardado().with_file_name("simba-osd.sock");
    if let Ok(mut s) = UnixStream::connect(s) { let _ = writeln!(s, "{}", json!({ "icon": icone, "message": msg })); }
}
fn json_de(l: &[Tocador]) -> Json {
    let p = ativo(l, &preferido()).map(|i| l[i].clone());
    let (tem, p) = (p.is_some(), p.unwrap_or_default());
    json!({ "hasPlayer": tem, "hasMedia": !p.titulo.is_empty() || !p.artista.is_empty(), "playing": p.toca, "identity": p.app, "desktopEntry": p.atalho, "title": p.titulo, "artist": p.artista,
        "album": p.album, "artUrl": p.capa, "canGoNext": p.vai, "canGoPrevious": p.volta, "canTogglePlaying": p.play || p.pausa })
}

/// `simba-barra midia <ação>`: as mesmas ações e respostas do serviço antigo.
pub fn pedido(a: &str) -> i32 {
    let Ok(c) = Connection::session() else { println!("unhandled"); return 1 };
    let l = tocadores(&c);
    let feito = match a {
        "ping" => true,
        "status" => { println!("{}", json_de(&l)); return 0 }
        "sourceNext" | "sourcePrevious" | "sourceSwitch" | "sourceSwitchPrevious" => trocar(&c, &l, if a.ends_with("Previous") { -1 } else { 1 }, a.starts_with("sourceSwitch")),
        "next" | "previous" | "play" | "pause" | "playPause" => agir(&c, &l, a, true),
        _ => return 1,
    };
    println!("{}", if feito { "ok" } else { "unhandled" });
    0
}
fn agir(c: &Connection, l: &[Tocador], a: &str, mostrar: bool) -> bool {
    let i = ativo(l, &preferido());
    let i = i.filter(|i| l[*i].faz(a)).or_else(|| l.iter().position(|p| p.faz(a))).or(i);
    let Some(p) = i.map(|i| &l[i]) else { if mostrar { osd("media", &t("Nada tocando")) } return false };
    let (cmd, icone) = match a {
        "next" => ("Next", "media-next"), "previous" => ("Previous", "media-previous"), "play" => ("Play", "media-play"), "pause" => ("Pause", "media-pause"),
        _ => ("PlayPause", if p.toca { "media-pause" } else { "media-play" }),
    };
    let ok = p.faz(a);
    if ok { ligacoes::mandar(c, &p.nome, cmd); let _ = std::fs::write(guardado(), &p.nome); }
    if !mostrar { return ok }
    let mut agora = p.clone();
    // na troca de faixa o aviso espera o nome da nova (até 1,2 s)
    if ok && (a == "next" || a == "previous") {
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(120));
            let Some(n) = tocadores(c).into_iter().find(|q| q.nome == p.nome) else { break };
            let mudou = (&n.titulo, &n.artista) != (&p.titulo, &p.artista);
            agora = n;
            if mudou { break }
        }
    }
    osd(icone, &agora.rotulo());
    ok
}
fn trocar(c: &Connection, l: &[Tocador], passo: isize, levar: bool) -> bool {
    let mut f: Vec<&Tocador> = l.iter().filter(|p| p.tem() && (p.toca || p.play)).collect();
    if f.is_empty() { return false }
    f.sort_by_key(|p| (p.repetidor(), p.rotulo().to_lowercase()));
    let atual = ativo(l, &preferido()).map(|i| l[i].clone()).unwrap_or_default();
    let i = f.iter().position(|p| p.nome == atual.nome).unwrap_or(0) as isize;
    let novo = f[(i + passo).rem_euclid(f.len() as isize) as usize];
    let _ = std::fs::write(guardado(), &novo.nome);
    if levar && atual.toca && novo.nome != atual.nome {
        if !novo.toca { ligacoes::mandar(c, &novo.nome, "Play") }
        ligacoes::mandar(c, &atual.nome, "Pause");
    }
    osd("media-source", &novo.rotulo());
    true
}

// ── módulo da barra ─────────────────────────────────────────────────────────
static AGORA: Mutex<Option<Tocador>> = Mutex::new(None);
/// Acompanha os tocadores pelos avisos do D-Bus, sem perguntar de tempos em tempos.
pub fn vigiar(mudou: impl Fn() + Send + Sync + 'static) {
    static UMA: std::sync::Once = std::sync::Once::new();
    UMA.call_once(|| {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        for regra in ["type='signal',path='/org/mpris/MediaPlayer2',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged'",
            "type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0namespace='org.mpris.MediaPlayer2'"] {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let Ok(c) = Connection::session() else { return };
                let Ok(i) = MessageIterator::for_match_rule(regra, &c, None) else { return };
                let _ = tx.send(());
                for m in i { if m.is_err() || tx.send(()).is_err() { return } }
            });
        }
        drop(tx);
        std::thread::spawn(move || {
            let Ok(c) = Connection::session() else { return };
            while rx.recv().is_ok() {
                while rx.recv_timeout(Duration::from_millis(80)).is_ok() {}
                let l = tocadores(&c);
                let n = ativo(&l, &preferido()).map(|i| l[i].clone());
                let Ok(mut a) = AGORA.lock() else { return };
                if *a != n { *a = n; drop(a); mudou() }
            }
        });
    });
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn quem_esta_no_comando() {
        let p = |n: &str, t: &str, toca| Tocador { nome: n.into(), titulo: t.into(), toca, play: true, ..Default::default() };
        let l = [p("playerctld", "a", false), p("vlc", "", false), p("web", "b", false), p("spotify", "c", false)];
        assert_eq!(ativo(&l, ""), Some(2));
        assert_eq!(ativo(&l, "spotify"), Some(3));
        let mut l = l; l[1].toca = true;
        assert_eq!(ativo(&l, "spotify"), Some(1));
        l[0].toca = true;
        assert_eq!(ativo(&l, ""), Some(1));
        assert_eq!(ativo(&[], ""), None);
    }
}
