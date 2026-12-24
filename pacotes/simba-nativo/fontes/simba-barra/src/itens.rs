//! Itens do Simba que podem ir para a barra ou para a setinha (clima, teclado, microfone, mídia, Tailscale…).
//! Cada um só é consultado se estiver na barra, e de longe em longe; sem nenhum deles, a linha de execução dorme.

use crate::{barra::Modelo, dados::{self, soltar, t}, compositor, ligacoes, paineis::{self, Central}, ui::*, Barra, Msg, Tipo, DIR, ESQ, MEIO};
use serde_json::{json, Value};
use smithay_client_toolkit::reexports::{calloop::channel, client::protocol::wl_output::WlOutput};
use std::{collections::HashMap, sync::mpsc, time::{Duration, Instant}};

pub const INDICADORES: [&str; 6] = ["Dictation", "ScreenRecording", "Reminder", "NightLight", "Dnd", "StayAwake"];
const CONHECIDOS: [&str; 12] = ["simba.agents", "simba.monitor", "simba.weather", "simba.keyboard-layout", "simba.microphone", "simba.media", "simba.tailscale", "simba.dropbox",
    "simba.audio", "simba.bluetooth", "simba.network", "simba.power"];
pub fn conhecido(id: &str) -> Option<&'static str> { CONHECIDOS.into_iter().find(|x| *x == id) }

// ── consultas ───────────────────────────────────────────────────────────────
pub enum Quero { Lista(Vec<String>), Ja(&'static str) }
/// (item, de quanto em quanto tempo)
const CONSULTAS: [(&str, u64); 9] = [("simba.weather", 1800), ("simba.keyboard-layout", 10), ("simba.microphone", 8), ("simba.media", 3600), ("simba.tailscale", 30), ("simba.dropbox", 60),
    ("gravando", 10), ("lembretes", 60), ("ditado", 3600)];
fn tem(cmd: &str) -> bool { std::env::var("PATH").unwrap_or_default().split(':').any(|p| std::path::Path::new(p).join(cmd).exists()) }
/// Algum processo com este nome (o núcleo guarda os 15 primeiros caracteres)?
fn rodando(nome: &str) -> bool {
    let n = &nome[..nome.len().min(15)];
    std::fs::read_dir("/proc").into_iter().flatten().flatten().any(|e| e.file_name().as_encoded_bytes()[0].is_ascii_digit() && std::fs::read_to_string(e.path().join("comm")).is_ok_and(|c| c.trim_end() == n))
}
fn consultar(k: &str, bus: &mut Option<zbus::blocking::Connection>) -> Value {
    match k {
        "simba.weather" => json!(dados::saida(&["simba-weather-icon"]).trim()),
        "simba.keyboard-layout" => {
            let v: Value = serde_json::from_str(&compositor::pedir("j/devices")).unwrap_or_default();
            // teclados de verdade; os botões de ligar e afins também aparecem como teclado
            let l = v["keyboards"].as_array().cloned().unwrap_or_default();
            let serve = |x: &&Value| !["button", "power", "video-bus", "wmi", "hotkey", "virtual"].iter().any(|p| x["name"].as_str().unwrap_or("").contains(p));
            let q = l.iter().find(|x| x["main"] == true).filter(serve).or(l.iter().find(serve)).cloned().unwrap_or_default();
            json!({ "nome": q["name"], "mapa": q["active_keymap"], "varios": q["layout"].as_str().is_some_and(|l| l.contains(',')) })
        }
        "simba.microphone" => {
            let s = dados::saida(&["wpctl", "get-volume", "@DEFAULT_AUDIO_SOURCE@"]);
            s.split_whitespace().nth(1).and_then(|v| v.parse::<f64>().ok()).map_or(Value::Null, |v| json!({ "volume": (v * 100.0).round() as i64, "mudo": s.contains("MUTED") }))
        }
        "simba.media" => { if bus.is_none() { *bus = zbus::blocking::Connection::session().ok() } bus.as_ref().map_or(Value::Null, ligacoes::midia) }
        "simba.tailscale" => if !tem("tailscale") { Value::Null } else {
            json!({ "ativo": serde_json::from_str::<Value>(&dados::saida(&["tailscale", "status", "--json"])).unwrap_or_default()["BackendState"] == "Running" })
        },
        "simba.dropbox" => if !tem("dropbox-cli") && !tem("dropbox") { Value::Null } else { json!({ "ativo": rodando("dropbox") }) },
        "gravando" => json!({ "gravando": rodando("gpu-screen-recorder"), "acordado": dados::estado().join("simba/indicators/stay-awake").exists() }),
        "lembretes" => serde_json::from_str(&dados::saida(&["simba-reminder", "show", "--json"])).unwrap_or_default(),
        "ditado" => json!(tem("voxtype")),
        _ => Value::Null,
    }
}
pub fn vigiar(tx: channel::Sender<Msg>) -> mpsc::Sender<Quero> {
    let (t, rx) = mpsc::channel::<Quero>();
    let avisa = std::sync::Mutex::new(t.clone());
    std::thread::spawn(move || {
        let mut avisa = Some(avisa);
        let (mut lista, mut antes, mut bus): (HashMap<&'static str, Instant>, HashMap<&str, Value>, _) = (HashMap::new(), HashMap::new(), None);
        loop {
            let agora = Instant::now();
            let vez: Vec<&'static str> = lista.iter().filter(|x| *x.1 <= agora).map(|x| *x.0).collect();
            for k in vez {
                let v = consultar(k, &mut bus);
                let mut seg = CONSULTAS.iter().find(|c| c.0 == k).map_or(60, |c| c.1);
                if k == "simba.weather" && v == "" { seg = 300 }   // sem internet: tenta antes
                lista.insert(k, Instant::now() + Duration::from_secs(seg));
                if antes.get(k) != Some(&v) { antes.insert(k, v.clone()); if tx.send(Msg::Item(k, v)).is_err() { return } }
            }
            let q = match lista.values().min() {
                None => rx.recv().ok(),
                Some(i) => match rx.recv_timeout(i.saturating_duration_since(Instant::now())) { Ok(q) => Some(q), Err(mpsc::RecvTimeoutError::Timeout) => continue, _ => None },
            };
            match q {
                Some(Quero::Lista(l)) => {
                    let quer = |k: &str| l.iter().any(|x| x == k) || (["gravando", "lembretes", "ditado"].contains(&k) && l.iter().any(|x| x == "simba.indicators"));
                    lista.retain(|k, _| quer(k));
                    for (k, _) in CONSULTAS { if quer(k) { lista.entry(k).or_insert(Instant::now()); } }
                    // música: os tocadores avisam pelo D-Bus quando mudam; não precisa ficar perguntando
                    if !lista.contains_key("simba.media") { bus = None }
                    else if let Some(a) = avisa.take() { crate::midia::vigiar(move || if let Ok(a) = a.lock() { let _ = a.send(Quero::Ja("simba.media")); }) }
                }
                Some(Quero::Ja(k)) => { std::thread::sleep(Duration::from_millis(150)); if let Some(i) = lista.get_mut(k) { *i = Instant::now() } }
                None => return,
            }
        }
    });
    t
}

// ── aparência ───────────────────────────────────────────────────────────────
/// Sigla do layout ("Portuguese (Brazil)" → "BR", "English (US)" → "US").
pub fn sigla(mapa: &str) -> String {
    let dentro = mapa.split_once('(').and_then(|x| x.1.split([')', ',']).next()).unwrap_or("").trim();
    let pais = [("Brazil", "BR"), ("US", "US"), ("UK", "GB"), ("Portuguese", "PT"), ("English", "EN"), ("Spanish", "ES"), ("German", "DE"), ("French", "FR"), ("Italian", "IT"), ("Japanese", "JP"), ("Russian", "RU"), ("Ukrainian", "UA"), ("Polish", "PL"), ("Turkish", "TR")];
    let fora = mapa.split('(').next().unwrap_or("").trim();
    pais.iter().find(|p| p.0 == dentro).or(pais.iter().find(|p| p.0 == fora)).map(|p| p.1.into()).unwrap_or(fora.chars().take(2).collect::<String>().to_uppercase())
}
impl Modelo {
    fn extra(&self, k: &str) -> &Value { self.extras.get(k).unwrap_or(&Value::Null) }
    /// Símbolo do item, ou None se não tem o que mostrar (programa não instalado, sem microfone, nada tocando…).
    pub fn glifo_do_item(&self, id: &str) -> Option<char> {
        let (v, e) = (&self.central, self.extra(id));
        Some(match id {
            "simba.agents" => '\u{F06A9}',
            "simba.monitor" => if self.mundo.monitores.len() > 1 { '\u{F037A}' } else { '\u{F0379}' },
            "simba.weather" => return e.as_str().and_then(|s| s.chars().next()),
            "simba.keyboard-layout" => return (e["varios"] == true).then_some('\u{F030C}'),
            "simba.microphone" => return e.is_object().then_some(if e["mudo"] == true { '\u{F036D}' } else { '\u{F036C}' }),
            "simba.media" => return e.is_object().then_some(if e["toca"] == true { '\u{F03E4}' } else { '\u{F040A}' }),
            "simba.tailscale" => return e.is_object().then_some('\u{F0483}'),
            "simba.dropbox" => return e.is_object().then_some('\u{F01E3}'),
            "simba.audio" => paineis::g_volume(v),
            "simba.bluetooth" => if v["bluetooth"] == false { '\u{F00B2}' } else { '\u{F00AF}' },
            "simba.network" => paineis::g_wifi(v),
            "simba.power" => return v["bateria"].is_number().then(|| paineis::g_bateria(v)),
            _ => return None,
        })
    }
    pub fn item_apagado(&self, id: &str) -> bool {
        match id { "simba.tailscale" | "simba.dropbox" => self.extra(id)["ativo"] != true, "simba.bluetooth" => self.central["bluetooth"] == false, _ => false }
    }
    /// Texto ao lado (ou no lugar) do símbolo.
    pub fn texto_do_item(&self, id: &str) -> String {
        let e = self.extra(id);
        match id {
            "simba.keyboard-layout" => sigla(e["mapa"].as_str().unwrap_or("")),
            "simba.media" if !self.cfg.lado.vertical() => { let s = |k: &str| e[k].as_str().unwrap_or(""); if s("artista").is_empty() { s("titulo").into() } else { format!("{}  ·  {}", s("titulo"), s("artista")) } }
            _ => String::new(),
        }
    }
    pub fn dica_do_item(&self, id: &str) -> String {
        let e = self.extra(id);
        let sn = |sim: &str, nao: &str| t(if e["ativo"] == true { sim } else { nao });
        match id {
            "simba.agents" => t("Agentes de IA"), "simba.monitor" => t("Tela"), "simba.weather" => t("Clima"), "simba.keyboard-layout" => e["mapa"].as_str().unwrap_or("").into(),
            "simba.microphone" => if e["mudo"] == true { t("Microfone mudo") } else { format!("{} · {}%", t("Microfone ligado"), e["volume"]) },
            "simba.media" => { let s = |k: &str| e[k].as_str().unwrap_or(""); [s("titulo"), s("artista"), s("app")].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" · ") }
            "simba.tailscale" => sn("Tailscale ligado", "Tailscale desligado"), "simba.dropbox" => sn("Dropbox em dia", "Dropbox parado"),
            "simba.audio" => format!("{} {}%", t("Volume"), self.central["volume"].as_i64().unwrap_or(0)), "simba.bluetooth" => "Bluetooth".into(),
            "simba.network" => self.central["ssid"].as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or(t("Sem Wi-Fi")),
            "simba.power" => format!("{} {}%", t("Bateria"), self.central["bateria"].as_i64().unwrap_or(0)),
            _ => String::new(),
        }
    }
    /// Indicadores à mostra: os ativos; com o mouse por perto (ou `alwaysShow`), todos.
    pub fn indicadores(&self, o: &Value) -> Vec<(&'static str, char, bool)> {
        let escolha = ["items", "indicators"].iter().find_map(|k| o[*k].as_array().filter(|a| !a.is_empty()));
        let l: Vec<&'static str> = escolha.map_or(INDICADORES.to_vec(), |a| a.iter().filter_map(|x| { let s = x.as_str().or(x["id"].as_str())?; INDICADORES.into_iter().find(|i| *i == s) }).collect());
        let g = self.extra("gravando");
        let todos = self.revela || o["alwaysShow"] == true;
        l.into_iter().filter_map(|i| {
            let (g, ativo) = match i {
                "Dictation" => { if *self.extra("ditado") != true { return None } ('\u{F036C}', false) }
                "ScreenRecording" => ('\u{F0EC2}', g["gravando"] == true), "Reminder" => ('\u{F088C}', self.extra("lembretes")["count"].as_i64().unwrap_or(0) > 0),
                "NightLight" => ('\u{F050E}', self.central["luznoturna"] == true), "Dnd" => ('\u{F009B}', self.central["naoperturbe"] == true),
                _ => ('\u{F0176}', g["acordado"] == true),
            };
            (ativo || todos).then_some((i, g, ativo))
        }).collect()
    }
    pub fn dica_do_indicador(&self, i: &str) -> String {
        let g = self.extra("gravando");
        let s = |a: bool, x: &str, y: &str| t(if a { x } else { y });
        match i {
            "Dictation" => t("Ditar"), "ScreenRecording" => s(g["gravando"] == true, "Parar gravação", "Gravar tela"),
            "Reminder" => self.extra("lembretes")["tooltip"].as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or(t("Lembretes")),
            "NightLight" => s(self.central["luznoturna"] == true, "Luz do dia", "Luz noturna"), "Dnd" => s(self.central["naoperturbe"] == true, "Permitir notificações", "Silenciar notificações"),
            _ => s(g["acordado"] == true, "Permitir bloqueio e proteção de tela", "Manter acordado"),
        }
    }
}

// ── cliques ─────────────────────────────────────────────────────────────────
impl Barra {
    /// Diz à linha de consultas o que está na barra (ou na setinha) agora.
    pub fn pedir_itens(&mut self) {
        let c = &self.m.cfg;
        let mut l: Vec<String> = vec![];
        for o in c.esquerda.iter().chain(&c.centro).chain(&c.direita) {
            l.extend(o["id"].as_str().map(String::from));
            l.extend(o["ocultos"].as_array().into_iter().flatten().filter_map(|x| x["id"].as_str().or(x.as_str()).map(String::from)));
        }
        let _ = self.tx_itens.send(Quero::Lista(l));
        // barra quase transparente: branco ou preto, o que der para ler sobre o papel de parede
        if !c.vidro { self.m.cor_vidro = None; return }
        let hex = |c: crate::tela::Cor| format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2);
        let lado = match c.lado { dados::Lado::Cima => "top", dados::Lado::Baixo => "bottom", dados::Lado::Esq => "left", dados::Lado::Dir => "right" };
        let (tx, a) = (self.tx.clone(), ["simba-bar-text-color".into(), lado.into(), (c.altura as i32).to_string(), hex(c.tema.barra_texto), hex(c.tema.fundo)]);
        std::thread::spawn(move || { let _ = tx.send(Msg::Item("cor", json!(dados::saida(&a.each_ref().map(String::as_str)).trim()))); });
    }
    pub fn receber_item(&mut self, k: &'static str, v: Value) {
        if k == "cor" { self.m.cor_vidro = v.as_str().filter(|_| self.m.cfg.vidro).and_then(crate::tela::Cor::hex) } else { self.m.extras.insert(k, v); }
        self.sujar();
    }
    pub fn agir_item(&mut self, id: &'static str, botao: u32, saida: Option<WlOutput>) {
        let ja = |b: &Barra, k: &'static str| { let _ = b.tx_itens.send(Quero::Ja(k)); };
        // painéis que ainda são do simba-shell; sem ele o comando só não faz nada
        let painel = |b: &mut Barra| { b.fechar(); soltar(&["simba-shell", "shell", "toggle", id]) };
        let central = |b: &mut Barra, f: Folha| b.abrir("central".into(), Tipo::Central(Box::new(Central::nova(f))), saida.clone());
        match (id, botao) {
            ("simba.weather", DIR) => soltar(&["sh", "-c", "simba-notification-send \"$(simba-weather-status)\""]),
            ("simba.weather", MEIO) => ja(self, id),
            ("simba.keyboard-layout", _) => {
                let n = self.m.extras.get(id).and_then(|e| e["nome"].as_str()).unwrap_or("").to_string();
                if !n.is_empty() { compositor::pedir(&format!("switchxkblayout {n} next")); ja(self, id) }
            }
            ("simba.microphone", MEIO) => central(self, Folha::Som),
            ("simba.microphone", _) => {
                if let Some(e) = self.m.extras.get_mut(id) { e["mudo"] = (e["mudo"] != true).into() }
                soltar(&["wpctl", "set-mute", "@DEFAULT_AUDIO_SOURCE@", "toggle"]);
                self.sujar();
                ja(self, id)
            }
            ("simba.media", ESQ) => painel(self),
            ("simba.media", _) => {
                let n = self.m.extras.get(id).and_then(|e| e["nome"].as_str()).unwrap_or("").to_string();
                std::thread::spawn(move || if let Ok(c) = zbus::blocking::Connection::session() { ligacoes::mandar(&c, &n, if botao == MEIO { "PlayPause" } else { "Next" }) });
                ja(self, id)
            }
            ("simba.tailscale", DIR) => { let on = self.m.extras.get(id).is_some_and(|e| e["ativo"] == true); soltar(&["tailscale", if on { "down" } else { "up" }]); ja(self, id) }
            ("simba.tailscale" | "simba.dropbox", MEIO) | ("simba.dropbox", DIR) => ja(self, id),
            ("simba.audio", MEIO) => self.mudo(),
            ("simba.audio", _) => central(self, Folha::Som),
            ("simba.bluetooth", _) => central(self, Folha::Bt),
            ("simba.network", _) => central(self, Folha::Wifi),
            ("simba.power", DIR) => soltar(&["configuracoes", "energia"]),
            ("simba.power", _) => central(self, Folha::Geral),
            _ => painel(self),
        }
    }
    pub fn agir_indicador(&mut self, i: &'static str) {
        let ja = |b: &Barra, k: &'static str| { let _ = b.tx_itens.send(Quero::Ja(k)); };
        match i {
            "Dictation" => soltar(&["simba-voxtype-config"]),
            "ScreenRecording" => {
                let on = self.m.extras.get("gravando").is_some_and(|e| e["gravando"] == true);
                if on { soltar(&["simba-capture-screenrecording", "--stop-recording"]) } else { soltar(&["simba-menu", "toggle", "trigger.capture.screenrecord"]) }
                ja(self, "gravando")
            }
            "Reminder" => { let n = self.m.extras.get("lembretes").and_then(|e| e["count"].as_i64()).unwrap_or(0); soltar(&["simba-reminder", if n > 0 { "show" } else { "-i" }]); ja(self, "lembretes") }
            "NightLight" => self.agir(Acao::Ligar("luznoturna"), Default::default(), ESQ),
            "Dnd" => self.alternar_silencio(),
            _ => { soltar(&["simba-toggle-idle"]); ja(self, "gravando") }
        }
    }
    /// Arrastar para a setinha guarda o ícone; arrastar de dentro dela para fora traz de volta.
    pub fn guardar_na_setinha(&mut self, a: &Acao, guardar: bool) {
        let v = if guardar { "ocultar" } else { "mostrar" };
        match a {
            Acao::Icone(i) => if let Some(i) = self.m.icones.get(*i) { soltar(&["barra-tarefas", "bandeja", &format!("app-{v}"), &i.id]) },
            Acao::Item(id) => soltar(&["barra-tarefas", "bandeja", v, id]),
            _ => return,
        }
        if !guardar { self.fechar() }
    }
    /// Roda do mouse num item: verdadeiro se ele usou.
    pub fn rolar_item(&mut self, id: &str, n: i64) -> bool {
        match id {
            "simba.monitor" => { let q = self.m.central["brilho"].as_i64().unwrap_or(0); self.nivel("brilho", (q - n * 5).clamp(1, 100)) }
            "simba.microphone" => { soltar(&["wpctl", "set-volume", "-l", "1", "@DEFAULT_AUDIO_SOURCE@", if n < 0 { "5%+" } else { "5%-" }]); let _ = self.tx_itens.send(Quero::Ja("simba.microphone")); }
            "simba.audio" => { let q = self.m.central["volume"].as_i64().unwrap_or(0); self.nivel("volume", (q - n * 5).clamp(0, 100)); soltar(&["simba-som-volume"]) }
            _ => return false,
        }
        true
    }
}
pub fn atualizacao_de_layout() -> Quero { Quero::Ja("simba.keyboard-layout") }

#[cfg(test)]
mod testes {
    #[test]
    fn siglas_de_teclado() {
        for (m, s) in [("Portuguese (Brazil)", "BR"), ("English (US)", "US"), ("Portuguese (Brazil, Nativo)", "BR"), ("Portuguese", "PT"), ("German (Neo 2)", "DE"), ("Klingon", "KL")] { assert_eq!(super::sigla(m), s) }
    }
}
