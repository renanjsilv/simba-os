//! `simba-central estado` nativo: o JSON da Central de controle (Wi-Fi, Bluetooth, som, brilho,
//! bateria, tema…), que a barra lê a cada 6 s (1,5 s com a Central aberta). A versão em bash
//! abria ~25 processos por leitura (nmcli, bluetoothctl, pactl ×4, jq ×3, awk…): ~0,22 s de CPU.
//! Aqui: D-Bus direto (NetworkManager, BlueZ, power-profiles), /sys (brilho, bateria), arquivos
//! (tema, não perturbe), libpulse (som) e o socket do hyprsunset: nenhum processo filho
//! (sem o servidor de som, cai no `pactl -f json`).
//! A saída tem os mesmos campos e a mesma ordem do bash (`simba-central estado` usa este
//! binário quando ele existe).

use std::collections::HashMap;
use std::process::{Command, Stdio};

use serde_json::{json, Value};
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use crate::{home, Resultado};

fn saida(cmd: &[&str]) -> Option<String> {
    let o = Command::new(cmd[0]).args(&cmd[1..]).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}

fn prop<T>(con: &Connection, dest: &str, caminho: &str, iface: &str, nome: &str) -> Option<T>
where
    T: TryFrom<OwnedValue>,
    T::Error: Into<zbus::Error>,
{
    let p = Proxy::new(con, dest, caminho, iface).ok()?;
    p.get_property::<T>(nome).ok()
}

/// (wifi ligado, ssid conectado, ssid conectando) — como `nmcli connection show --active`
fn rede(sis: Option<&Connection>) -> (bool, String, String) {
    let Some(con) = sis else { return (false, String::new(), String::new()) };
    const NM: &str = "org.freedesktop.NetworkManager";
    let wifi = prop::<bool>(con, NM, "/org/freedesktop/NetworkManager", NM, "WirelessEnabled").unwrap_or(false);
    let ativas: Vec<OwnedObjectPath> =
        prop(con, NM, "/org/freedesktop/NetworkManager", NM, "ActiveConnections").unwrap_or_default();
    let (mut ssid, mut conectando) = (String::new(), String::new());
    for a in ativas {
        let iface = "org.freedesktop.NetworkManager.Connection.Active";
        let tipo: String = prop(con, NM, a.as_str(), iface, "Type").unwrap_or_default();
        if tipo != "802-11-wireless" {
            continue;
        }
        let nome: String = prop(con, NM, a.as_str(), iface, "Id").unwrap_or_default();
        match prop::<u32>(con, NM, a.as_str(), iface, "State").unwrap_or(0) {
            2 if ssid.is_empty() => ssid = nome,       // NM_ACTIVE_CONNECTION_STATE_ACTIVATED
            1 if conectando.is_empty() => conectando = nome, // ACTIVATING
            _ => {}
        }
    }
    (wifi, ssid, conectando)
}

/// Algum adaptador Bluetooth ligado (bluetoothctl show → "Powered: yes")
fn bluetooth(sis: Option<&Connection>) -> bool {
    let Some(con) = sis else { return false };
    type Objetos = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;
    let Ok(p) = Proxy::new(con, "org.bluez", "/", "org.freedesktop.DBus.ObjectManager") else { return false };
    let Ok(objs): Result<Objetos, _> = p.call("GetManagedObjects", &()) else { return false };
    // bluetoothctl show usa o adaptador padrão (o primeiro)
    let mut caminhos: Vec<_> = objs.iter().filter_map(|(c, i)| i.get("org.bluez.Adapter1").map(|a| (c.as_str().to_string(), a))).collect();
    caminhos.sort_by(|a, b| a.0.cmp(&b.0));
    caminhos.first().and_then(|(_, a)| a.get("Powered")).and_then(|v| bool::try_from(v).ok()).unwrap_or(false)
}

fn perfil(sis: Option<&Connection>) -> String {
    sis.and_then(|c| {
        prop::<String>(c, "net.hadess.PowerProfiles", "/net/hadess/PowerProfiles", "net.hadess.PowerProfiles", "ActiveProfile")
    })
    .or_else(|| saida(&["powerprofilesctl", "get"]).map(|s| s.trim().to_string()))
    .unwrap_or_default()
}

fn nao_perturbe() -> bool {
    std::fs::read_to_string(home().join(".local/state/simba/notifications.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.get("dnd").and_then(Value::as_bool))
        .unwrap_or(false)
}

/// Claro/escuro pela luminância do `background = "#rrggbb"` do tema
fn tema_claro() -> bool {
    let Ok(t) = std::fs::read_to_string(home().join(".local/state/simba/current/theme/colors.toml")) else { return false };
    for l in t.lines() {
        let l = l.trim_start();
        let Some(r) = l.strip_prefix("background") else { continue };
        let r = r.trim_start();
        let Some(r) = r.strip_prefix('=') else { continue };
        let r = r.trim_start().trim_start_matches(['"', '\'']);
        let Some(h) = r.strip_prefix('#') else { continue };
        let Some(h) = h.get(0..6).filter(|h| h.chars().all(|c| c.is_ascii_hexdigit())) else { continue };
        let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0) as f64 / 255.0;
        return 0.2126 * c(0) + 0.7152 * c(2) + 0.0722 * c(4) > 0.5;
    }
    false
}

/// hyprsunset abaixo de 6000 K = luz noturna ligada. Fala direto com o socket dele (o mesmo
/// que o `hyprctl hyprsunset temperature` usa): manda "temperature", recebe "4500".
fn luz_noturna() -> bool {
    use std::io::{Read, Write};
    let Some(sig) = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE") else { return false };
    let caminho = crate::runtime_dir().join("hypr").join(sig).join(".hyprsunset.sock");
    let Ok(mut s) = std::os::unix::net::UnixStream::connect(caminho) else { return false }; // desligado
    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(2)));
    let mut r = String::new();
    if s.write_all(b"temperature").is_err() || s.read_to_string(&mut r).is_err() {
        return false;
    }
    r.trim().parse::<u32>().is_ok_and(|t| t < 6000)
}

/// Brilho em % do 1º dispositivo de /sys/class/backlight (como `brightnessctl -m | head -1`)
fn brilho() -> Value {
    let mut devs: Vec<_> = std::fs::read_dir("/sys/class/backlight").into_iter().flatten().flatten().map(|e| e.path()).collect();
    devs.sort();
    let ler = |p: std::path::PathBuf| std::fs::read_to_string(p).ok()?.trim().parse::<f64>().ok();
    for d in devs {
        if let (Some(b), Some(m)) = (ler(d.join("brightness")), ler(d.join("max_brightness"))) {
            if m > 0.0 {
                return json!((b * 100.0 / m).round() as i64);
            }
        }
    }
    json!(0)
}

/// (capacidade, carregando) da 1ª bateria
fn bateria() -> (Value, bool) {
    let mut bats: Vec<_> = std::fs::read_dir("/sys/class/power_supply")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("BAT")))
        .collect();
    bats.sort();
    let cap = bats
        .iter()
        .find_map(|b| std::fs::read_to_string(b.join("capacity")).ok()?.trim().parse::<i64>().ok())
        .map(|c| json!(c))
        .unwrap_or(Value::Null);
    let carregando = bats.iter().any(|b| {
        matches!(std::fs::read_to_string(b.join("status")).map(|s| s.trim().to_string()).as_deref(), Ok("Charging") | Ok("Full"))
    });
    (cap, carregando)
}

/// Saídas (sink) ou entradas (source) de áudio, com a mesma classificação do jq do bash
fn audio(tipo: &str, lista: &Value, padrao: &str) -> Value {
    let mut v = vec![];
    for d in lista.as_array().into_iter().flatten() {
        let nome = d.get("name").and_then(Value::as_str).unwrap_or("");
        if tipo == "source" && nome.contains(".monitor") {
            continue;
        }
        let props = d.get("properties").cloned().unwrap_or(Value::Null);
        let p = |k: &str| props.get(k).and_then(Value::as_str).unwrap_or("").to_lowercase();
        let desc = d.get("description").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(nome);
        let id = props.get("object.id").and_then(|o| o.as_str().and_then(|s| s.parse::<i64>().ok()).or(o.as_i64())).unwrap_or(0);
        let bus = p("device.bus");
        let mut t = format!("{nome} {desc} {bus}");
        if tipo == "sink" {
            t = format!("{t} {}", p("device.form_factor"));
        }
        let t = t.to_lowercase();
        let tem = |ps: &[&str]| ps.iter().any(|x| t.contains(x));
        let classe = if bus.contains("bluetooth") || t.contains("bluez") {
            "bluetooth"
        } else if tipo == "sink" && tem(&["headphone", "headset", "fone"]) {
            "headphones"
        } else if tipo == "sink" && tem(&["hdmi", "displayport"]) {
            "hdmi"
        } else if tipo == "sink" {
            "speaker"
        } else if tem(&["headset", "headphone", "fone"]) {
            "headset"
        } else {
            "mic"
        };
        v.push(json!({"id": id, "nome": nome, "descricao": desc, "tipo": classe, "padrao": nome == padrao}));
    }
    Value::Array(v)
}

/// (volume %, mudo) da saída padrão, como `wpctl get-volume @DEFAULT_AUDIO_SINK@`
fn volume(sinks: &Value, padrao: &str) -> (i64, bool) {
    let Some(s) = sinks.as_array().into_iter().flatten().find(|s| s.get("name").and_then(Value::as_str) == Some(padrao)) else {
        return (0, false);
    };
    let mudo = s.get("mute").and_then(Value::as_bool).unwrap_or(false);
    // wpctl mostra o volume do 1º canal (linear) com 2 casas; o bash arredonda ×100
    let vol = s
        .get("volume")
        .and_then(Value::as_object)
        .and_then(|o| o.values().next())
        .and_then(|c| c.get("value"))
        .and_then(Value::as_f64)
        .map(|v| ((v / 65536.0 * 100.0) + 0.5).floor() as i64)
        .unwrap_or(0);
    (vol, mudo)
}

fn json_cmd(cmd: &[&str]) -> Value {
    saida(cmd).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null)
}

pub fn estado() -> Resultado {
    let sis = Connection::system().ok();
    // os dois pactl rodam em paralelo com as consultas ao D-Bus
    // áudio pela libpulse numa thread, em paralelo com as consultas ao D-Bus (sem processos)
    let som = std::thread::spawn(|| match crate::pulse::ler() {
        Some(a) => (a.padrao_sink, a.padrao_source, Value::Array(a.sinks), Value::Array(a.sources)),
        None => {
            let info = json_cmd(&["pactl", "-f", "json", "info"]);
            let t = |k: &str| info.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            (t("default_sink_name"), t("default_source_name"), json_cmd(&["pactl", "-f", "json", "list", "sinks"]), json_cmd(&["pactl", "-f", "json", "list", "sources"]))
        }
    });

    let (wifi, ssid, conectando) = rede(sis.as_ref());
    let bt = bluetooth(sis.as_ref());
    let perfil = perfil(sis.as_ref());
    let (bat, carregando) = bateria();
    let (padrao_sink, padrao_source, sinks, sources) = som.join().unwrap_or_default();
    let (vol, mudo) = volume(&sinks, &padrao_sink);

    // mesma ordem de campos do jq do bash (serde_json com preserve_order)
    let mut m = serde_json::Map::new();
    m.insert("wifi".into(), json!(wifi));
    m.insert("ssid".into(), json!(ssid));
    m.insert("conectando".into(), json!(conectando));
    m.insert("bluetooth".into(), json!(bt));
    m.insert("naoperturbe".into(), json!(nao_perturbe()));
    m.insert("claro".into(), json!(tema_claro()));
    m.insert("luznoturna".into(), json!(luz_noturna()));
    m.insert("economia".into(), json!(perfil == "power-saver"));
    m.insert("perfil".into(), json!(perfil));
    m.insert("volume".into(), json!(vol));
    m.insert("mudo".into(), json!(mudo));
    m.insert("brilho".into(), brilho());
    m.insert("bateria".into(), bat);
    m.insert("carregando".into(), json!(carregando));
    m.insert("saidas_audio".into(), audio("sink", &sinks, &padrao_sink));
    m.insert("entradas_audio".into(), audio("source", &sources, &padrao_source));
    println!("{}", Value::Object(m));
    Ok(())
}
