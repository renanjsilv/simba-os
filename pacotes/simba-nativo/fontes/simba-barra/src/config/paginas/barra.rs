//! Barra: aparência, áreas de trabalho, barra de tarefas, relógio e itens.
//! Lê `ajudante barra` e `barra-tarefas estado`; muda com simba-bar, simba-toggle-bar, barra-tarefas e simba-plugin-*.
use super::*;
use super::janelas::compositor;
use serde_json::{json, Value};

const AJUDANTE: &str = "/usr/share/simba-apps/configuracoes/ajudante";

pub fn nova() -> Box<dyn Pagina> {
    Box::new(Barra {
        b: Tarefa::nova(ler_b), tt: Tarefa::nova(ler_t), bv: Value::Null, tv: Value::Null, icones: Tarefa::vazia(), icones_v: Value::Null,
        apps: Tarefa::nova(|| crate::apps::Apps::ler(crate::dados::idioma()).lista.into_iter().map(|a| (a.id, a.nome)).collect()),
        info: Default::default(), opcoes: Tarefa::nova(compositor::ler), blur: false,
        papel: Tarefa::nova(|| { let p = crate::dados::estado().join("simba/current/background"); crate::tela::foto(&std::fs::canonicalize(&p).unwrap_or(p).to_string_lossy(), 1000, 230) }),
        cmd: Tarefa::vazia(), msg: String::new(), altura_arrasto: None, transp_arrasto: None, escolhendo: false, filtro: String::new(),
    })
}
struct Barra {
    b: Tarefa<Value>, tt: Tarefa<Value>, bv: Value, tv: Value, icones: Tarefa<Value>, icones_v: Value,
    apps: Tarefa<Vec<(String, String)>>, info: std::collections::HashMap<String, Info>, opcoes: Tarefa<serde_json::Map<String, Value>>, blur: bool,
    papel: Tarefa<Option<tiny_skia::Pixmap>>, cmd: Tarefa<(i32, String, String)>, msg: String,
    altura_arrasto: Option<f32>, transp_arrasto: Option<f32>, escolhendo: bool, filtro: String,
}
#[derive(Clone, Default)]
struct Info { nome: String, generico: String, glifo: char, achado: bool }

fn json_de(cmd: &[&str]) -> Value {
    std::process::Command::new(cmd[0]).args(&cmd[1..]).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output()
        .ok().and_then(|o| serde_json::from_slice(&o.stdout).ok()).unwrap_or(Value::Null)
}
fn ler_b() -> Value { json_de(&[AJUDANTE, "barra"]) }
fn ler_t() -> Value { json_de(&["barra-tarefas", "estado"]) }

/// Nome, nome genérico e glifo de um app fixado (lê o .desktop).
fn info_app(id: &str) -> Info {
    let idioma = crate::dados::idioma();
    let curto = idioma.split('_').next().unwrap_or("");
    let arq = crate::apps::pastas_dados().into_iter().map(|d| d.join("applications").join(format!("{id}.desktop"))).find(|p| p.is_file());
    let Some(txt) = arq.and_then(|p| std::fs::read_to_string(p).ok()) else { return Info { nome: id.into(), generico: String::new(), glifo: glifo_app(id, "", id, &[]), achado: false } };
    let mut m = std::collections::HashMap::new();
    let mut dentro = false;
    for l in txt.lines() {
        let l = l.trim();
        if l.starts_with('[') { if dentro { break } dentro = l == "[Desktop Entry]"; continue }
        if let Some((k, v)) = l.split_once('=').filter(|_| dentro) { m.entry(k.trim().to_string()).or_insert(v.trim().to_string()); }
    }
    let loc = |k: &str| m.get(&format!("{k}[{idioma}]")).or(m.get(&format!("{k}[{curto}]"))).or(m.get(k)).cloned().unwrap_or_default();
    let nome = loc("Name");
    let cats: Vec<String> = m.get("Categories").map(|c| c.split(';').filter(|x| !x.is_empty()).map(String::from).collect()).unwrap_or_default();
    let cats: Vec<&str> = cats.iter().map(String::as_str).collect();
    Info { glifo: glifo_app(id, "", &nome, &cats), nome: if nome.is_empty() { id.into() } else { nome }, generico: loc("GenericName"), achado: true }
}

/// Glifo monocromático de um app (tarefas-icones.js). Fichas: "=x" campo inteiro igual a x, "~x" palavra inteira, o resto é trecho.
pub(crate) fn glifo_app(id: &str, classe: &str, nome: &str, cats: &[&str]) -> char {
    let chave = [id, classe, nome].iter().map(|s| s.to_lowercase()).collect::<Vec<_>>().join("|");
    let palavra = |w: &str| chave.match_indices(w).any(|(i, _)| {
        let antes = chave[..i].chars().next_back(); let depois = chave[i + w.len()..].chars().next();
        !antes.is_some_and(|c| c.is_alphanumeric() || c == '_') && !depois.is_some_and(|c| c.is_alphanumeric() || c == '_')
    });
    let casa = |f: &str| if let Some(x) = f.strip_prefix('=') { chave.split('|').any(|p| p == x) } else if let Some(x) = f.strip_prefix('~') { palavra(x) } else { chave.contains(f) };
    const REGRAS: &[(&[&str], char)] = &[
        (&["org.simba.agent", "claude", "chatgpt", "antigravity", "agy", "copilot", "hermes", "openclaw", "~ai"], '\u{F06A9}'),
        (&["org.simba.", "foot", "alacritty", "ghostty", "kitty", "wezterm", "konsole", "terminal"], '\u{F018D}'),
        (&["whatsapp"], '\u{F05A3}'), (&["spotify", "spotifast"], '\u{F04C7}'), (&["steam"], '\u{F04D3}'),
        (&["discord", "vesktop", "webcord"], '\u{F066F}'), (&["youtube"], '\u{F05C3}'),
        (&["google photos", "photos.google", "google fotos"], '\u{F02F9}'), (&["google maps", "maps.google", "~maps"], '\u{F034D}'),
        (&["google messages", "messages.google", "signal", "element", "slack"], '\u{F0361}'), (&["telegram"], '\u{F048A}'),
        (&["contacts", "contatos"], '\u{F06CB}'), (&["=x", "twitter"], '\u{F0544}'),
        (&["=hey", "thunderbird", "geary", "evolution", "email", "e-mail", "gmail"], '\u{F01EE}'),
        (&["chromium", "chrome"], '\u{F02AF}'), (&["firefox", "librewolf", "zen-browser", "floorp"], '\u{F0239}'),
        (&["simba-web", "brave", "browser", "navegador", "epiphany", "qutebrowser"], '\u{F059F}'),
        (&["nautilus", "thunar", "dolphin", "nemo", "pcmanfm", "files", "arquivos"], '\u{F024B}'),
        (&["obsidian", "typora", "notes", "anota", "joplin", "logseq", "basecamp"], '\u{F082E}'),
        (&["libreoffice", "writer", "onlyoffice", "wps"], '\u{F0219}'),
        (&["configuracoes", "settings", "preferences", "control-center"], '\u{F0493}'),
        (&["=code", "vscode", "vscodium", "cursor", "zed", "neovim", "nvim"], '\u{F0A1E}'),
        (&["imv", "loupe", "eog", "gthumb", "shotwell", "image viewer"], '\u{F02E9}'),
        (&["zoom", "meet", "mpv", "vlc", "celluloid", "totem", "video", "kdenlive", "obs"], '\u{F0567}'),
        (&["docker", "lazydocker", "podman"], '\u{F0868}'),
        (&["hydra", "heroic", "lutris", "bottles"], '\u{F0297}'), (&["duckstation", "retroarch", "pcsx", "dolphin-emu", "ppsspp", "emulat"], '\u{F02B4}'),
        (&["transcrever", "voxtype", "audacity", "recorder"], '\u{F036C}'),
        (&["gerar-iso", "iso", "brasero"], '\u{F0025}'), (&["disk usage", "baobab", "gnome-disks", "gparted", "discos"], '\u{F01BC}'),
        (&["virt-manager", "qemu", "virtualbox", "boxes", "remmina"], '\u{F0379}'), (&["simba-remoto", "remoto", "anydesk", "rustdesk", "teamviewer"], '\u{F08B9}'),
        (&["calculator", "calculadora", "qalculate"], '\u{F00EC}'), (&["text-editor", "gedit", "kate", "mousepad", "editor de texto"], '\u{F0DC8}'),
        (&["btop", "htop", "system monitor", "monitor do sistema", "resources", "mission center"], '\u{F012A}'),
        (&["pdf", "evince", "papers", "okular", "zathura"], '\u{F0226}'), (&["1password", "keepass", "bitwarden", "seahorse", "senhas"], '\u{F033E}'),
        (&["localsend", "transmission", "qbittorrent", "download"], '\u{F01DA}'), (&["camera", "snapshot", "cheese"], '\u{F0100}'),
        (&["pinta", "gimp", "krita", "inkscape", "drawing"], '\u{F03EB}'), (&["github"], '\u{F02A4}'), (&["calendar", "calendário", "agenda"], '\u{F00ED}'),
        (&["rhythmbox", "lollypop", "music", "música", "tidal", "deezer"], '\u{F075A}'), (&["pavucontrol", "wiremix", "easyeffects", "helvum"], '\u{F02CB}'),
    ];
    if let Some(g) = REGRAS.iter().find(|r| r.0.iter().any(|f| casa(f))).map(|r| r.1) { return g }
    const CATS: &[(&str, char)] = &[
        ("WebBrowser", '\u{F059F}'), ("FileManager", '\u{F024B}'), ("TerminalEmulator", '\u{F018D}'), ("Game", '\u{F02B4}'),
        ("Music", '\u{F075A}'), ("Audio", '\u{F02CB}'), ("Video", '\u{F0567}'), ("AudioVideo", '\u{F0567}'), ("Graphics", '\u{F02E9}'),
        ("Office", '\u{F0219}'), ("Development", '\u{F0174}'), ("Email", '\u{F01EE}'), ("InstantMessaging", '\u{F0361}'),
        ("Chat", '\u{F0361}'), ("Network", '\u{F059F}'), ("Settings", '\u{F0493}'), ("System", '\u{F012A}'), ("Utility", '\u{F03D7}'),
    ];
    CATS.iter().find(|c| cats.contains(&c.0)).map_or('\u{F08C6}', |c| c.1)
}

fn nome_item(id: &str, b: &Value) -> String {
    let n = match id {
        "simba.active-window" => "Janela ativa", "simba.agents" => "Agentes de IA", "simba.audio" => "Áudio", "simba.bluetooth" => "Bluetooth",
        "simba.clock" => "Relógio", "simba.dropbox" => "Dropbox", "simba.indicators" => "Indicadores", "simba.keyboard-layout" => "Layout do teclado",
        "simba.media" => "Mídia", "simba.menu" => "Menu do Simba", "simba.microphone" => "Microfone", "simba.monitor" => "Tela", "simba.network" => "Rede",
        "simba.power" => "Energia e bateria", "simba.spacer" => "Espaçador", "simba.system-update" => "Atualizações", "simba.tailscale" => "Tailscale",
        "simba.tray" => "Bandeja do sistema", "simba.weather" => "Clima", "simba.workspaces" => "Áreas de trabalho", "tarefas" => "Barra de tarefas",
        "areas" => "Áreas de trabalho", "bandeja" => "Seta de ícones ocultos",
        // itens da barra nativa
        "botaoiniciar" => "Botão Iniciar", "atualizacoes" => "Atualizações", "central" => "Central de controle",
        _ => "",
    };
    if !n.is_empty() { return t(n) }
    b["catalogo"].as_array().into_iter().flatten().find(|c| c["id"] == id).and_then(|c| c["nome"].as_str()).unwrap_or(id).to_string()
}
fn glifo_item(id: &str) -> char {
    match id {
        "simba.active-window" => DOCK_WINDOW, "simba.agents" => ROBOT, "simba.audio" => VOLUME_HIGH, "simba.bluetooth" => BLUETOOTH, "simba.clock" => CLOCK_OUTLINE,
        "simba.dropbox" => FOLDER_OPEN, "simba.indicators" => BELL_RING, "simba.keyboard-layout" => KEYBOARD, "simba.media" => MUSIC, "simba.menu" | "botaoiniciar" => MENU,
        "simba.microphone" => MICROPHONE, "simba.monitor" => MONITOR, "simba.network" => WIFI, "simba.power" => BATTERY, "simba.spacer" => DOTS_HORIZONTAL,
        "simba.system-update" | "atualizacoes" => UPDATE, "simba.tailscale" => LAN, "simba.tray" | "tarefas" => APPS, "simba.weather" => WEATHER_SUNNY,
        "simba.workspaces" | "areas" => VIEW_GRID_OUTLINE, "bandeja" => CHEVRON_UP, "central" => TUNE, _ => WIDGETS,
    }
}
fn nome_altura(v: f32) -> String {
    t(if v <= 23.0 { "Compacta" } else if v <= 28.0 { "Normal" } else if v <= 35.0 { "Confortável" } else if v <= 44.0 { "Grande" } else { "Enorme" })
}
const DATAS: &[(&str, &str)] = &[("", "Sem data"), ("ddd", "Dia da semana"), ("dd/MM", "Dia e mês"), ("ddd, d MMM", "Curta"), ("d 'de' MMMM", "Por extenso"),
    ("dddd, d 'de' MMMM", "Completa"), ("dd/MM/yyyy", "Numérica"), ("yyyy-MM-dd", "ISO")];
fn compor(p: &Value) -> String {
    let (h12, seg) = (p["h12"] == true, p["segundos"] == true);
    let hora = if h12 { format!("h:mm{} AP", if seg { ":ss" } else { "" }) } else { format!("HH:mm{}", if seg { ":ss" } else { "" }) };
    match p["data"].as_str() { Some(d) if !d.is_empty() => format!("{d}  {hora}"), _ => hora }
}
fn fmt(f: &str) -> String { crate::dados::formatar(f, &crate::dados::agora()) }

/// Bloco de escolha visual (Escolha): devolve o palco onde desenhar o exemplo e se foi escolhido.
fn escolha(k: &mut Kit, r: Ret, sel: bool, rotulo: &str, detalhe: &str) -> (Ret, bool) {
    let c = k.c;
    let em = k.sobre(r);
    k.t.caixa(r, c.raio_grande, if sel { c.selecao } else if em { c.superficie_alta } else { c.superficie });
    k.t.borda(r, c.raio_grande, if sel { c.realce } else { c.linha });
    if sel { k.t.borda(r.dentro(1.0), (c.raio_grande - 1.0).max(0.0), c.realce) }
    let palco = ret(r.x + 10.0, r.y + 10.0, r.w - 20.0, 52.0);
    let rp = (c.raio - 2.0).max(4.0);
    k.t.caixa(palco, rp, c.fundo);
    k.t.borda(palco, rp, c.linha);
    let rot = k.t.letras.cortar(rotulo, T_CORPO, true, r.w - 24.0);
    k.texto(&rot, T_CORPO, true, c.texto, ret(r.x + 12.0, palco.baixo() + 9.0, r.w - 24.0, 18.0), Al::Esq);
    if !detalhe.is_empty() { let d = k.t.letras.cortar(detalhe, T_LEGENDA, false, r.w - 24.0); k.texto(&d, T_LEGENDA, false, c.texto3, ret(r.x + 12.0, palco.baixo() + 27.0, r.w - 24.0, 16.0), Al::Esq); }
    if sel {
        let q = ret(r.dir() - 23.0, r.y + 5.0, 18.0, 18.0);
        k.t.caixa(q, 9.0, c.realce);
        k.glifo(CHECK, 11.0, c.sobre_realce, q);
    }
    (palco, !sel && k.clicou(r))
}
/// Fileira de colunas iguais com `n` blocos.
fn colunas(r: Ret, n: usize, i: usize, espaco: f32) -> Ret { let w = (r.w - espaco * (n - 1) as f32) / n as f32; ret(r.x + i as f32 * (w + espaco), r.y, w, r.h) }

impl Barra {
    fn rodar(&mut self, argv: Vec<String>, msg: String) {
        if self.cmd.rodando() { return }
        self.msg = msg;
        self.cmd = Tarefa::nova(move || {
            std::process::Command::new(&argv[0]).args(&argv[1..]).stdin(std::process::Stdio::null()).output()
                .map(|o| (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned()))
                .unwrap_or((-1, String::new(), String::new()))
        });
    }
    fn info(&mut self, id: &str) -> Info { self.info.entry(id.into()).or_insert_with(|| info_app(id)).clone() }

    /// Mini barra com os mesmos glifos e opções da barra real.
    fn mini_barra(&self, k: &mut Kit, r: Ret, vert: bool, e: f32, glifos: &[char]) {
        let c = k.c;
        let tv = &self.tv;
        let transp = self.transp_arrasto.unwrap_or(self.bv["transparencia"].as_f64().unwrap_or(0.0) as f32);
        let frente = if transp >= 50.0 { Cor(255, 255, 255, 255) } else { c.texto };
        k.t.caixa(r, 0.0, c.fundo.alfa(1.0 - transp / 100.0));
        let estilo = tv["areas"].as_str().unwrap_or("numeros");
        let px = |v: f32| (v * e).round();
        // posição corrente (horizontal: x; vertical: y)
        let mut p = if vert { r.y + px(10.0) } else { r.x + px(10.0) };
        fn item(k: &mut Kit, p: &mut f32, r: Ret, vert: bool, larg: f32, alt: f32, f: &mut dyn FnMut(&mut Kit, Ret)) {
            let q = if vert { ret(r.x + (r.w - larg) / 2.0, *p, larg, alt) } else { ret(*p, r.y + (r.h - alt) / 2.0, larg, alt) };
            f(k, q);
            *p += if vert { alt } else { larg };
        }
        item(k, &mut p, r, vert, px(14.0), px(14.0), &mut |k, q| k.glifo(MENU, px(12.0), frente, q));
        p += px(9.0);
        if estilo != "ocultar" {
            let n = if estilo == "ocupadas" { 1 } else { 5 };
            for i in 1..=n {
                let foco = i == 1;
                if estilo == "pontos" {
                    let (w, h) = if foco && !vert { (px(16.0), px(6.0)) } else if foco { (px(6.0), px(16.0)) } else { (px(6.0), px(6.0)) };
                    let a = if foco { 1.0 } else if i == 2 { 0.85 } else { 0.3 };
                    item(k, &mut p, r, vert, w, h, &mut |k, q| k.t.caixa(q, q.w.min(q.h) / 2.0, if foco { c.realce } else { frente.alfa(a) }));
                    p += px(4.0);
                } else {
                    let s = if estilo == "numeros" && foco { "\u{F14FB}".to_string() } else { i.to_string() };
                    let cor = if estilo == "ocupadas" { c.realce } else { frente.alfa(if foco || i == 2 { 1.0 } else { 0.5 }) };
                    let w = k.largura(&s, px(11.0), estilo == "ocupadas").max(px(8.0));
                    item(k, &mut p, r, vert, w, px(14.0), &mut |k, q| { k.texto(&s, px(11.0), estilo == "ocupadas", cor, q, Al::Meio); });
                    p += px(6.0);
                }
            }
            p += px(3.0);
        }
        if tv["ativa"] == true {
            let mono = tv["opcoes"]["estiloIcones"].as_str() != Some("coloridos");
            let lado = px(tv["opcoes"]["tamanho"].as_f64().unwrap_or(18.0) as f32);
            let dentro = matches!(tv["posicao"].as_str(), Some("bottom" | "right"));
            for (i, id) in tv["fixados"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).take(if vert { 4 } else { 8 }).enumerate() {
                let g = glifos.get(i).copied().unwrap_or('\u{F08C6}');
                let icone = self.icones_v[id].as_str().map(String::from);
                item(k, &mut p, r, vert, lado + 2.0, lado + 2.0, &mut |k, q| {
                    if mono { k.glifo(g, lado, if i == 1 { c.realce } else { frente.alfa(if i <= 2 { 1.0 } else { 0.65 }) }, q) }
                    else if let Some(a) = &icone { k.t.imagem(a, q, 1.0) }
                    if i <= 1 {
                        let cor = if i == 1 { c.realce } else { frente };
                        let l = px(if i == 1 { 10.0 } else { 4.0 });
                        let ind = if vert { ret(if dentro { q.x - px(4.0) } else { q.dir() + px(2.0) }, q.y + (q.h - l) / 2.0, 2.0, l) }
                                  else { ret(q.x + (q.w - l) / 2.0, if dentro { q.y - px(5.0) } else { q.baixo() + px(3.0) }, l, 2.0) };
                        k.t.caixa(ind, 1.0, cor);
                    }
                });
                p += px(10.0);
            }
        }
        // status
        let gs = [WIFI, VOLUME_HIGH, BLUETOOTH, BATTERY];
        let passo = px(11.0) + px(10.0);
        let total = gs.len() as f32 * passo - px(10.0);
        let inicio = if vert { r.baixo() - px(10.0) - total } else { r.dir() - px(10.0) - total };
        for (i, g) in gs.iter().enumerate() {
            let o = inicio + i as f32 * passo;
            let q = if vert { ret(r.x, o, r.w, px(11.0)) } else { ret(o, r.y, px(11.0), r.h) };
            k.glifo(*g, px(11.0), frente, q);
        }
        // relógio
        let centro = tv["relogio"]["secao"].as_str() != Some("right");
        let partes = self.partes();
        if vert {
            let l = [fmt("HH"), fmt("mm")];
            let h = px(11.0) * 1.3;
            let y0 = if centro { r.y + (r.h - 2.0 * h) / 2.0 } else { inicio - px(12.0) - 2.0 * h };
            for (i, s) in l.iter().enumerate() { k.texto(s, px(11.0), false, frente, ret(r.x, y0 + i as f32 * h, r.w, h), Al::Meio); }
        } else {
            let s = fmt(&compor(&partes));
            let w = k.largura(&s, px(11.0), false);
            let x = if centro { r.x + (r.w - w) / 2.0 } else { inicio - px(12.0) - w };
            k.texto(&s, px(11.0), false, frente, ret(x, r.y, w + 2.0, r.h), Al::Esq);
        }
    }
    fn partes(&self) -> Value {
        let rl = &self.tv["relogio"];
        if rl["partes"].is_object() { return rl["partes"].clone() }
        let f = rl["formato"].as_str().unwrap_or("yyyy-MM-dd HH:mm");
        let d = DATAS.iter().skip(1).rev().find(|d| f.contains(d.0)).map_or("", |d| d.0);
        json!({ "data": d, "h12": f.contains("AP") || f.contains("ap"), "segundos": f.contains("ss") })
    }
}

impl Pagina for Barra {
    fn subtitulo(&self) -> String { t("Aparência, apps, áreas de trabalho e relógio da barra. Tudo aparece na barra na hora.") }
    fn desenhar(&mut self, k: &mut Kit) {
        let c = k.c;
        k.atualizar_em(1000);
        if let Some(v) = self.b.pronta() { self.bv = v.take(); self.b = Tarefa::vazia() }
        if let Some(v) = self.tt.pronta() {
            self.tv = v.take();
            self.tt = Tarefa::vazia();
            let mut a = vec!["barra-tarefas".to_string(), "icones".into()];
            a.extend(self.tv["fixados"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)));
            self.icones = Tarefa::nova(move || { let r: Vec<&str> = a.iter().map(String::as_str).collect(); json_de(&r) });
        }
        if let Some(v) = self.icones.pronta() { self.icones_v = v.take(); self.icones = Tarefa::vazia() }
        if let Some(o) = self.opcoes.pronta() { self.blur = o.get("decoration:blur:enabled").and_then(|x| x.as_bool()).unwrap_or(false); self.opcoes = Tarefa::vazia() }
        if let Some((cod, o, e)) = self.cmd.pronta().cloned() {
            self.cmd = Tarefa::vazia();
            self.b = Tarefa::nova(ler_b);
            self.tt = Tarefa::nova(ler_t);
            if cod == 0 && !self.msg.is_empty() { k.confirmar(&self.msg, DOCK_BOTTOM) }
            else if cod != 0 { let m = if e.trim().is_empty() { o } else { e }; let l = m.trim().lines().last().unwrap_or("").to_string(); k.confirmar(&if l.is_empty() { t("Não deu certo") } else { l }, ALERT) }
        }
        let ocupado = self.cmd.rodando();
        let fixados: Vec<String> = self.tv["fixados"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
        let infos: Vec<Info> = fixados.iter().map(|id| self.info(id)).collect();
        let glifos: Vec<char> = infos.iter().map(|i| i.glifo).collect();
        let tv = self.tv.clone();
        let bv = self.bv.clone();
        let posicao = tv["posicao"].as_str().unwrap_or("top").to_string();
        let vertical = posicao == "left" || posicao == "right";
        let altura = self.altura_arrasto.unwrap_or(tv["altura"].as_f64().unwrap_or(26.0) as f32);
        let oculta = bv["oculta"] == true;
        let tarefas_ativa = tv["ativa"] == true;
        let mut pedido: Option<(Vec<String>, String)> = None;
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<String>>();

        // ── prévia ──
        let r = k.reservar(230.0);
        k.espaco(4.0);
        if k.visivel(r) {
            k.t.caixa(r, c.raio_grande, c.superficie);
            let corte = k.t.corte;
            k.t.corte = Some(corte.map_or(r, |x| x.cruza(&r)));
            if let Some(Some(p)) = self.papel.pronta() { k.t.colado(p, r, 1.0) }
            k.t.caixa(r, 0.0, c.fundo.alfa(0.15));
            let g = (altura * 0.9).round();
            let jx = if posicao == "left" { g + 26.0 } else { 26.0 };
            let jy = if posicao == "top" { g + 22.0 } else { 22.0 };
            let j = ret(r.x + jx, r.y + jy, r.w - 52.0 - if vertical { g } else { 0.0 }, r.h - 44.0 - if vertical { 0.0 } else { g });
            k.t.caixa(j, c.raio.max(6.0), c.fundo.alfa(0.82));
            k.t.borda(j, c.raio.max(6.0), c.texto.alfa(0.12));
            for (i, f) in [0.42, 0.7, 0.58, 0.33].iter().enumerate() { k.t.caixa(ret(j.x + 18.0, j.y + 18.0 + i as f32 * 15.0, 260.0 * f, 7.0), 3.5, c.texto.alfa(0.12)) }
            if !oculta {
                let mb = match posicao.as_str() { "left" => ret(r.x, r.y, g, r.h), "right" => ret(r.dir() - g, r.y, g, r.h), "bottom" => ret(r.x, r.baixo() - g, r.w, g), _ => ret(r.x, r.y, r.w, g) };
                self.mini_barra(k, mb, vertical, 0.9, &glifos);
            } else {
                let s = t("Barra oculta · Super+Shift+Espaço mostra de novo");
                let w = k.largura(&s, T_CORPO, false) + 28.0;
                let q = ret(r.x + (r.w - w) / 2.0, r.y + (r.h - 34.0) / 2.0, w, 34.0);
                k.t.caixa(q, 17.0, c.fundo.alfa(0.85));
                k.texto(&s, T_CORPO, false, c.texto2, q, Al::Meio);
            }
            k.t.corte = corte;
            k.t.borda(r, c.raio_grande, c.linha);
        }

        // ── aparência ──
        k.secao(&t("Aparência"));
        let transp = self.transp_arrasto.unwrap_or(bv["transparencia"].as_f64().unwrap_or(0.0) as f32);
        let desfoque = pref("barraDesfoque").as_bool().unwrap_or(false);
        let blur = self.blur;
        let (mut alt_arr, mut tr_arr) = (self.altura_arrasto, self.transp_arrasto);
        let mut desf = None;
        k.cartao("aparencia", |k| {
            if let Resposta::Ligou(on) = k.linha(DOCK_BOTTOM, &t("Mostrar a barra"), &t("Também com Super+Shift+Espaço"), Controle::Interruptor(!oculta)) {
                pedido = Some((v(&["simba-toggle-bar", if on { "off" } else { "on" }]), if on { t("Barra visível") } else { t("Barra oculta") }));
            }
            let pos = ["top", "bottom", "left", "right"];
            let nomes = [com_icone(DOCK_TOP, &t("Topo")), com_icone(DOCK_BOTTOM, &t("Base")), com_icone(DOCK_LEFT, &t("Esquerda")), com_icone(DOCK_RIGHT, &t("Direita"))];
            let refs: Vec<&str> = nomes.iter().map(String::as_str).collect();
            let i = pos.iter().position(|p| *p == posicao).unwrap_or(usize::MAX);
            if let Resposta::Escolheu(n) = k.linha(DOCK_BOTTOM, &t("Posição"), "", Controle::Segmentado(&refs, i)) { pedido = Some((v(&["simba-bar", "position", pos[n]]), t("Barra movida"))) }
            // tamanho: deslizante com o nome do tamanho ao lado
            let nome = nome_altura(altura);
            let wn = k.largura(&nome, T_CORPO - 1.0, false) + 12.0;
            let a = k.linha_area(FORMAT_SIZE, &t("Tamanho da barra"), &t("Altura da barra (ou largura, na lateral) · padrão 26 px"), 260.0 + wn);
            k.texto(&nome, T_CORPO - 1.0, false, c.texto3, ret(a.dir() - wn, a.y, wn, a.h), Al::Dir);
            match k.deslizante_em("barra-altura", ret(a.x, a.y + (a.h - 28.0) / 2.0, 260.0, 28.0), altura, 22.0, 60.0, 2.0, " px") {
                Resposta::Moveu(x) => alt_arr = Some(x.round()),
                Resposta::Soltou(x) => { alt_arr = None; pedido = Some((v(&["barra-tarefas", "altura", &(x.round() as i32).to_string()]), t("Tamanho da barra ajustado"))) }
                _ => {}
            }
            match k.linha(OPACITY, &t("Transparência do fundo"), &t("Quanto do papel de parede aparece atrás da barra · 0 % = sólida"), Controle::Deslizante { valor: transp, de: 0.0, ate: 100.0, passo: 5.0, sufixo: " %" }) {
                Resposta::Moveu(x) => tr_arr = Some(x),
                Resposta::Soltou(x) => {
                    tr_arr = None;
                    let m = if x <= 0.0 { t("Barra sólida") } else if x >= 100.0 { t("Barra transparente") } else { t("Transparência da barra ajustada") };
                    pedido = Some((v(&["simba-bar", "transparency", &(x.round() as i32).to_string()]), m));
                }
                _ => {}
            }
            let desc = if blur { t("Vidro fosco: o que fica atrás da barra aparece desfocado. Combine com a transparência para deixar mais ou menos cor do tema.") } else { t("Precisa do desfoque ligado em Janelas e animações.") };
            if let Resposta::Ligou(on) = k.linha(BLUR, &t("Desfoque atrás da barra"), &desc, Controle::Interruptor(desfoque)) { desf = Some(on) }
            if let Resposta::Ligou(on) = k.linha(EYE_OUTLINE, &t("Ícones do centro"), &t("Indicadores, teclado, clima e atualizações no meio da barra. O relógio continua, se estiver lá."), Controle::Interruptor(tv["centroOculto"] != true)) {
                pedido = Some((v(&["barra-tarefas", "centro", if on { "mostrar" } else { "ocultar" }]), if on { t("Ícones do centro visíveis") } else { t("Ícones do centro ocultos") }));
            }
            if let Resposta::Ligou(on) = k.linha(CHEVRON_UP, &t("Seta de ícones ocultos"), &t("Arraste ícones para a seta para escondê-los, e de dentro dela para fora para mostrar de novo."), Controle::Interruptor(tv["bandeja"]["ativa"] == true)) {
                pedido = Some((v(&["barra-tarefas", "bandeja", if on { "ativar" } else { "desativar" }]), if on { t("Seta de ícones ocultos ativada") } else { t("Seta desativada, ícones de volta na barra") }));
            }
        });
        (self.altura_arrasto, self.transp_arrasto) = (alt_arr, tr_arr);
        if let Some(on) = desf { compositor::definir_desfoque_barra(on); k.confirmar(&if on { t("Desfoque da barra ligado") } else { t("Desfoque da barra desligado") }, BLUR) }

        // ── áreas de trabalho ──
        k.secao_desc(&t("Áreas de trabalho"), &t("Como as áreas aparecem na barra. Super + número continua levando a qualquer uma, mesmo ocultas."));
        let estilo = tv["areas"].as_str().unwrap_or("numeros").to_string();
        let fila = k.reservar(116.0);
        k.espaco(10.0);
        let est = [("numeros", "Números", "Padrão do Simba", "Áreas de trabalho: números"), ("pontos", "Pontos", "A atual em destaque", "Áreas de trabalho: pontos"),
                   ("ocupadas", "Só as ocupadas", "Com janelas abertas", "Áreas de trabalho: só as ocupadas"), ("ocultar", "Ocultar", "Use Super + número", "Áreas de trabalho ocultas")];
        for (i, (id, rot, det, msg)) in est.iter().enumerate() {
            let (p, ok) = escolha(k, colunas(fila, 4, i, 10.0), estilo == *id, &t(rot), &t(det));
            if ok && !ocupado { pedido = Some((v(&["barra-tarefas", "areas", id]), t(msg))) }
            match i {
                0 => {
                    let l = ["\u{F14FB}", "2", "3", "4", "5"];
                    let ws: Vec<f32> = l.iter().map(|s| k.largura(s, T_CORPO, false)).collect();
                    let mut x = p.x + (p.w - (ws.iter().sum::<f32>() + 36.0)) / 2.0;
                    for (j, s) in l.iter().enumerate() { k.texto(s, T_CORPO, false, c.texto.alfa(if j <= 1 { 1.0 } else { 0.45 }), ret(x, p.y, ws[j] + 1.0, p.h), Al::Esq); x += ws[j] + 9.0 }
                }
                1 => {
                    let mut x = p.x + (p.w - (18.0 + 4.0 * 6.0 + 4.0 * 5.0)) / 2.0;
                    for j in 0..5 { let w = if j == 0 { 18.0 } else { 6.0 }; k.t.caixa(ret(x, p.y + 23.0, w, 6.0), 3.0, if j == 0 { c.realce } else { c.texto.alfa(if j == 1 { 0.85 } else { 0.28 }) }); x += w + 5.0 }
                }
                2 => {
                    let x = p.x + (p.w - 48.0) / 2.0;
                    let q = ret(x, p.y + 16.0, 22.0, 20.0);
                    k.t.caixa(q, 6.0, c.texto.alfa(0.12));
                    k.texto("1", T_CORPO, true, c.realce, q, Al::Meio);
                    k.texto("3", T_CORPO, false, c.texto.alfa(0.7), ret(x + 26.0, p.y + 16.0, 22.0, 20.0), Al::Meio);
                }
                _ => {
                    let l = [t("Super"), "+".into(), "1…9".into()];
                    let ws: Vec<f32> = l.iter().map(|s| k.largura(s, T_LEGENDA, false) + if s == "+" { 0.0 } else { 14.0 }).collect();
                    let mut x = p.x + (p.w - (ws.iter().sum::<f32>() + 12.0)) / 2.0;
                    for (j, s) in l.iter().enumerate() {
                        let q = ret(x, p.y + 15.0, ws[j], 22.0);
                        if s != "+" { k.t.caixa(q, 5.0, c.superficie_alta); k.t.borda(q, 5.0, c.linha_forte) }
                        k.texto(s, T_LEGENDA, false, c.texto2, q, Al::Meio);
                        x += ws[j] + 6.0;
                    }
                }
            }
        }

        // ── barra de tarefas ──
        k.secao_desc(&t("Barra de tarefas"), &t("Seus apps na barra: clique abre ou alterna, clique do meio abre outra janela, botão direito fixa, desafixa ou fecha."));
        k.cartao("tarefas", |k| {
            if let Resposta::Ligou(on) = k.linha(APPS, &t("Mostrar apps na barra"), &t("Desligue para deixar a barra como o Simba vem (seus apps fixados ficam guardados)"), Controle::Interruptor(tarefas_ativa)) {
                pedido = Some((v(&["barra-tarefas", if on { "ativar" } else { "desativar" }]), if on { t("Barra de tarefas ativada") } else { t("Barra de tarefas desativada") }));
            }
        });
        if tarefas_ativa {
            k.espaco(2.0);
            k.ancora("tarefasIcones");
            let mono = tv["opcoes"]["estiloIcones"].as_str() != Some("coloridos");
            let fila = k.reservar(116.0);
            k.espaco(10.0);
            let (p, ok) = escolha(k, colunas(fila, 2, 0, 10.0), mono, &t("Ícones do tema"), &t("Monocromáticos, mudam de cor junto com o tema"));
            if ok && !ocupado { pedido = Some((v(&["barra-tarefas", "opcao", "estiloIcones", "\"tema\""]), t("Ícones do tema"))) }
            let n = glifos.len().min(6) as f32;
            let mut x = p.x + (p.w - (n * 20.0 + (n - 1.0).max(0.0) * 16.0)) / 2.0;
            for (i, g) in glifos.iter().take(6).enumerate() { k.glifo(*g, 20.0, if i == 1 { c.realce } else { c.texto.alfa(if i <= 1 { 1.0 } else { 0.7 }) }, ret(x, p.y, 20.0, p.h)); x += 36.0 }
            let (p, ok) = escolha(k, colunas(fila, 2, 1, 10.0), !mono, &t("Coloridos"), &t("Ícones originais dos apps (tema de ícones do sistema)"));
            if ok && !ocupado { pedido = Some((v(&["barra-tarefas", "opcao", "estiloIcones", "\"coloridos\""]), t("Ícones coloridos"))) }
            let n = fixados.len().min(6) as f32;
            let mut x = p.x + (p.w - (n * 22.0 + (n - 1.0).max(0.0) * 14.0)) / 2.0;
            for id in fixados.iter().take(6) { if let Some(a) = self.icones_v[id].as_str() { k.t.imagem(a, ret(x, p.y + 15.0, 22.0, 22.0), 1.0) } x += 36.0 }

            let op = &tv["opcoes"];
            k.cartao("tarefas-opcoes", |k| {
                let secs = ["left", "center", "right"];
                let nomes = [t("Esquerda"), t("Centro"), t("Direita")];
                let refs: Vec<&str> = nomes.iter().map(String::as_str).collect();
                let i = secs.iter().position(|s| tv["secao"].as_str() == Some(s)).unwrap_or(0);
                if let Resposta::Escolheu(n) = k.linha(DOCK_BOTTOM, &t("Onde ficam os apps"), "", Controle::Segmentado(&refs, i)) { pedido = Some((v(&["barra-tarefas", "secao", secs[n]]), t("Apps movidos"))) }
                let tams = [14, 18, 22];
                let nomes = [t("Pequeno"), t("Médio"), t("Grande")];
                let refs: Vec<&str> = nomes.iter().map(String::as_str).collect();
                let i = tams.iter().position(|s| op["tamanho"].as_i64() == Some(*s)).unwrap_or(usize::MAX);
                if let Resposta::Escolheu(n) = k.linha(RELATIVE_SCALE, &t("Tamanho dos ícones"), "", Controle::Segmentado(&refs, i)) { pedido = Some((v(&["barra-tarefas", "opcao", "tamanho", &tams[n].to_string()]), String::new())) }
                for (chave, g, tit, desc, padrao) in [
                    ("abertos", DOCK_WINDOW, "Mostrar apps abertos", "Além dos fixados, mostra todo app com janela aberta", true),
                    ("rotulos", FORMAT_TEXT, "Nome ao lado do ícone", "Título da janela ou nome do app; ocupa espaço, combina com poucos apps fixados", false),
                    ("cliqueMinimiza", MINUS, "Clicar no app em foco minimiza", "Clique de novo para trazer a janela de volta", true),
                    ("soEstaTela", MONITOR_MULTIPLE, "Só janelas desta tela", "Com mais de um monitor, cada barra mostra só as janelas abertas nele", false),
                ] {
                    if let Resposta::Ligou(on) = k.linha(g, &t(tit), &t(desc), Controle::Interruptor(op[chave].as_bool().unwrap_or(padrao))) {
                        pedido = Some((v(&["barra-tarefas", "opcao", chave, if on { "true" } else { "false" }]), String::new()));
                    }
                }
            });

            k.secao_desc(&t("Apps fixados"), &t("Na ordem em que aparecem na barra."));
            let (mut escolhendo, mut filtro) = (self.escolhendo, std::mem::take(&mut self.filtro));
            let lista_apps: Vec<(String, String)> = if escolhendo { self.apps.pronta().cloned().unwrap_or_default() } else { vec![] };
            k.cartao("fixados", |k| {
                let n = fixados.len();
                for (i, id) in fixados.iter().enumerate() {
                    let inf = &infos[i];
                    let desc = if inf.achado { inf.generico.clone() } else { t("App não encontrado") };
                    let a = k.linha_area(inf.glifo, &inf.nome, &desc, 3.0 * 36.0);
                    let y = a.y + (a.h - 30.0) / 2.0;
                    for (j, (g, ok, args, msg)) in [(CHEVRON_UP, i > 0, v(&["barra-tarefas", "mover", id, "-1"]), String::new()),
                                                     (CHEVRON_DOWN, i + 1 < n, v(&["barra-tarefas", "mover", id, "1"]), String::new()),
                                                     (CLOSE, true, v(&["barra-tarefas", "desafixar", id]), t("Desafixado"))].into_iter().enumerate() {
                        let q = ret(a.x + j as f32 * 36.0, y, 34.0, 30.0);
                        if ok && !ocupado { if k.botao_em(q, "", g, Tipo::Fantasma) { pedido = Some((args, msg)) } } else { k.glifo(g, 16.0, c.texto3.alfa(0.4), q) }
                    }
                }
                let esc = t("Escolher app…");
                let we = (k.largura(&esc, T_CORPO, false) + 48.0).max(200.0);
                let a = k.linha_area(PLUS, &t("Fixar um app"), &t("Ou clique com o botão direito num app aberto na barra"), we);
                let q = ret(a.x, a.y + (a.h - 32.0) / 2.0, we, 32.0);
                let rr = c.raio_pequeno + 1.0;
                k.t.caixa(q, rr, if k.sobre(q) || escolhendo { c.superficie_max } else { c.superficie_alta });
                k.t.borda(q, rr, if escolhendo { c.realce } else { c.linha });
                k.texto(&esc, T_CORPO, false, c.texto3, ret(q.x + 12.0, q.y, q.w - 40.0, q.h), Al::Esq);
                k.glifo(if escolhendo { CHEVRON_UP } else { CHEVRON_DOWN }, 16.0, c.texto3, ret(q.dir() - 30.0, q.y, 24.0, q.h));
                if k.clicou(q) { escolhendo = !escolhendo }
                if escolhendo {
                    let r = k.reservar(44.0);
                    k.campo("barra-fixar", ret(r.x + 64.0, r.y + 4.0, r.w - 64.0 - 14.0, 34.0), &mut filtro, &t("Procurar app…"), false);
                    let f = crate::apps::simples(filtro.trim());
                    let achados: Vec<&(String, String)> = lista_apps.iter().filter(|a| !fixados.contains(&a.0) && (f.is_empty() || crate::apps::simples(&a.1).contains(&f))).take(8).collect();
                    if lista_apps.is_empty() { let r = k.reservar(30.0); k.texto("…", T_CORPO, false, c.texto3, ret(r.x + 64.0, r.y, r.w, r.h), Al::Esq); }
                    for (id, nome) in achados {
                        let r = k.reservar(34.0);
                        let q = ret(r.x + 60.0, r.y, r.w - 60.0 - 10.0, r.h);
                        if k.sobre(q) { k.t.caixa(q, c.raio_pequeno, c.hover) }
                        k.glifo(glifo_app(id, "", nome, &[]), 16.0, c.texto2, ret(q.x + 6.0, q.y, 22.0, q.h));
                        k.texto(nome, T_CORPO, false, c.texto, ret(q.x + 36.0, q.y, q.w - 40.0, q.h), Al::Esq);
                        if k.clicou(q) && !ocupado { pedido = Some((v(&["barra-tarefas", "fixar", id]), t("App fixado na barra"))); escolhendo = false }
                    }
                    k.espaco(4.0);
                }
            });
            if !escolhendo { filtro.clear(); if k.m.foco.as_deref() == Some("barra-fixar") { k.m.foco = None } }
            (self.escolhendo, self.filtro) = (escolhendo, filtro);
        }

        // ── data e hora ──
        k.secao_desc(&t("Data e hora"), &t("Clique no relógio da barra para ver o calendário e a data completa."));
        let partes = self.partes();
        let mut relogio: Option<Value> = None;
        k.cartao("relogio", |k| {
            let r = k.reservar(96.0);
            k.texto(&fmt(&compor(&partes)), T_TITULAO, false, c.texto, ret(r.x, r.y + 18.0, r.w, 36.0), Al::Meio);
            k.texto(&format!("{}{}", t("Ao clicar: "), fmt(&t("dddd, d 'de' MMMM 'de' yyyy"))), T_LEGENDA + 1.0, false, c.texto3, ret(r.x, r.y + 56.0, r.w, 18.0), Al::Meio);
            k.t.caixa(ret(r.x, r.baixo() - 1.0, r.w, 1.0), 0.0, c.linha);
            let mudar = |m: Value| { let mut p = partes.clone(); for (a, b) in m.as_object().unwrap() { p[a] = b.clone() } p };
            let nomes = [t("24 horas"), t("12 horas")];
            let refs: Vec<&str> = nomes.iter().map(String::as_str).collect();
            if let Resposta::Escolheu(n) = k.linha(CLOCK_OUTLINE, &t("Formato da hora"), "", Controle::Segmentado(&refs, (partes["h12"] == true) as usize)) { relogio = Some(mudar(json!({ "h12": n == 1 }))) }
            if let Resposta::Ligou(on) = k.linha(TIMER, &t("Mostrar segundos"), "", Controle::Interruptor(partes["segundos"] == true)) { relogio = Some(mudar(json!({ "segundos": on }))) }
            let rot: Vec<String> = DATAS.iter().map(|d| if d.0.is_empty() { t(d.1) } else { format!("{}  ·  {}", fmt(d.0), t(d.1)) }).collect();
            let i = DATAS.iter().position(|d| partes["data"].as_str().unwrap_or("") == d.0).unwrap_or(0);
            if let Resposta::Escolheu(n) = k.linha(CALENDAR, &t("Data"), &t("Junto da hora, na barra"), Controle::Selecao(&rot, i)) { relogio = Some(mudar(json!({ "data": DATAS[n].0 }))) }
            let nomes = [t("Centro"), t("Canto")];
            let refs: Vec<&str> = nomes.iter().map(String::as_str).collect();
            let canto = tv["relogio"]["secao"].as_str() == Some("right");
            if let Resposta::Escolheu(n) = k.linha(SWAP_HORIZONTAL, &t("Posição do relógio"), &t("No centro, como no Simba, ou no canto, como no Windows"), Controle::Segmentado(&refs, canto as usize)) {
                pedido = Some((v(&["barra-tarefas", "relogio-secao", if n == 1 { "right" } else { "center" }]), if n == 1 { t("Relógio no canto") } else { t("Relógio no centro") }));
            }
        });
        if let Some(p) = relogio { pedido = Some((v(&["barra-tarefas", "relogio", &compor(&p), &p.to_string()]), t("Relógio atualizado"))) }

        // ── itens da barra ──
        k.secao_desc(&t("Itens da barra"), &t("Reordene com as setas, mude de seção ou tire da barra."));
        let secoes = [("left", t("Esquerda")), ("center", t("Centro")), ("right", t("Direita"))];
        let alt = |n: usize| 20.0 + 22.0 + (n.max(1) as f32) * 42.0;
        let maior = secoes.iter().map(|s| bv["layout"][s.0].as_array().map_or(0, |a| a.len())).max().unwrap_or(0);
        let fila = k.reservar(alt(maior));
        for (si, (sid, stit)) in secoes.iter().enumerate() {
            let itens: Vec<String> = bv["layout"][*sid].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
            let col = colunas(fila, 3, si, 10.0);
            let caixa = ret(col.x, col.y, col.w, alt(itens.len()));
            if !k.visivel(caixa) { continue }
            k.t.caixa(caixa, c.raio_grande, c.superficie);
            k.t.borda(caixa, c.raio_grande, c.linha);
            k.texto(&stit.to_uppercase(), T_LEGENDA, true, c.texto3, ret(caixa.x + 14.0, caixa.y + 10.0, caixa.w - 28.0, 18.0), Al::Esq);
            if itens.is_empty() { k.texto(&t("Vazia"), T_CORPO, false, c.texto3, ret(caixa.x + 14.0, caixa.y + 34.0, caixa.w, 38.0), Al::Esq); }
            for (i, id) in itens.iter().enumerate() {
                let r = ret(caixa.x + 10.0, caixa.y + 34.0 + i as f32 * 42.0, caixa.w - 20.0, 38.0);
                let em = k.sobre(r);
                if em { k.t.caixa(r, c.raio, c.superficie_alta) }
                k.glifo(glifo_item(id), 15.0, c.texto2, ret(r.x + 8.0, r.y, 18.0, r.h));
                let wb = if em { 4.0 * 28.0 } else { 0.0 };
                let nome = k.t.letras.cortar(&nome_item(id, &bv), T_CORPO, false, r.w - 40.0 - wb);
                k.texto(&nome, T_CORPO, false, c.texto, ret(r.x + 32.0, r.y, r.w - 40.0 - wb, r.h), Al::Esq);
                if !em { continue }
                let dest = if *sid == "left" { "center" } else if *sid == "center" { "right" } else { "center" };
                let ocultar = match id.as_str() { "tarefas" => v(&["barra-tarefas", "desativar"]), "areas" | "simba.workspaces" => v(&["barra-tarefas", "areas", "ocultar"]), _ => v(&["simba-plugin-disable", id]) };
                let bts = [(CHEVRON_UP, i > 0, v(&["simba-bar", "move", id, "--section", sid, "--index", &(i as i64 - 1).to_string()]), String::new()),
                           (CHEVRON_DOWN, i + 1 < itens.len(), v(&["simba-bar", "move", id, "--section", sid, "--index", &(i + 1).to_string()]), String::new()),
                           (if *sid == "right" { CHEVRON_LEFT } else { CHEVRON_RIGHT }, true, v(&["simba-bar", "move", id, "--section", dest]), String::new()),
                           (EYE_OFF, id != "simba.menu", ocultar, format!("{}{}", nome_item(id, &bv), t(" removido da barra")))];
                for (j, (g, ok, args, msg)) in bts.into_iter().enumerate() {
                    let q = ret(r.dir() - 4.0 - (4 - j) as f32 * 28.0, r.y + 5.0, 26.0, 28.0);
                    if ok && !ocupado { if k.botao_em(q, "", g, Tipo::Fantasma) { pedido = Some((args, msg)) } } else { k.glifo(g, 15.0, c.texto3.alfa(0.4), q) }
                }
            }
        }
        k.espaco(8.0);

        // ── adicionar ──
        let na_barra: Vec<&str> = ["left", "center", "right"].iter().flat_map(|s| bv["layout"][*s].as_array().into_iter().flatten().filter_map(|x| x.as_str())).collect();
        let disponiveis: Vec<String> = bv["catalogo"].as_array().into_iter().flatten().filter_map(|x| x["id"].as_str()).filter(|id| !na_barra.contains(id) && *id != "simba.workspaces").map(String::from).collect();
        if !disponiveis.is_empty() {
            k.secao(&t("Adicionar à barra"));
            let (mut x, mut y) = (k.x, k.y);
            for id in &disponiveis {
                let nome = nome_item(id, &bv);
                let w = k.largura(&nome, T_CORPO, true) + 32.0 + 24.0;
                if x + w > k.x + k.w { x = k.x; y += 40.0 }
                if k.botao_em(ret(x, y, w, 32.0), &nome, PLUS, Tipo::Normal) && !ocupado { pedido = Some((v(&["simba-plugin-enable", id]), format!("{nome}{}", t(" adicionado")))) }
                x += w + 8.0;
            }
            k.y = y + 40.0;
        }

        // ── rodapé ──
        k.espaco(16.0);
        let (b1, b2) = (t("Padrões da barra de tarefas"), t("Itens padrão"));
        let w1 = if tarefas_ativa { k.largura(&b1, T_CORPO, true) + 56.0 } else { 0.0 };
        let w2 = k.largura(&b2, T_CORPO, true) + 56.0;
        let txt = t("A barra é o simba-shell; a configuração fica em ~/.config/simba/shell.json e shell.toml.");
        let tw = k.w - w1 - w2 - 24.0;
        let l = k.quebrar(&txt, T_LEGENDA + 1.0, tw);
        let r = k.reservar((l.len() as f32 * 17.0).max(36.0));
        for (i, s) in l.iter().enumerate() { k.texto(s, T_LEGENDA + 1.0, false, c.texto3, ret(r.x, r.y + (r.h - l.len() as f32 * 17.0) / 2.0 + i as f32 * 17.0, tw, 17.0), Al::Esq); }
        let y = r.y + (r.h - 32.0) / 2.0;
        if tarefas_ativa && k.botao_em(ret(r.dir() - w2 - 8.0 - w1, y, w1, 32.0), &b1, BACKUP_RESTORE, Tipo::Normal) { pedido = Some((v(&["barra-tarefas", "padroes"]), t("Barra de tarefas restaurada"))) }
        if k.botao_em(ret(r.dir() - w2, y, w2, 32.0), &b2, BACKUP_RESTORE, Tipo::Normal) { pedido = Some((v(&["simba-bar", "defaults"]), t("Itens padrão restaurados"))) }

        if let Some((a, m)) = pedido { if !ocupado { self.rodar(a, m) } }
    }
}
