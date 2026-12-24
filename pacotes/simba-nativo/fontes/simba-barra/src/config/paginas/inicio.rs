//! Início: saudação, ajustes rápidos, visão geral e dicas.
use super::*;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

pub fn nova() -> Box<dyn Pagina> {
    Box::new(Inicio { e: None, ler: Tarefa::nova(ler), ultimo: Instant::now(), acoes: vec![] })
}

/// O que a página mostra; lido junto, numa linha de execução à parte, a cada 4 s.
#[derive(Clone, Default)]
struct Estado {
    luz: bool, dnd: bool, acordado: bool, tela: Value, ssid: String, wifi: bool, bt: Option<bool>,
    perfil: String, desempenho: bool, volume: Option<(f32, bool)>, saida: String, bateria: Option<(f32, bool)>,
    barra_oculta: bool, tema: String, fonte: String,
}
struct Inicio { e: Option<Estado>, ler: Tarefa<Estado>, ultimo: Instant, acoes: Vec<Tarefa<(i32, String)>> }

fn sh(cmd: &[&str]) -> String { crate::dados::saida(cmd) }
fn ler() -> Estado {
    let j = |cmd: &[&str]| serde_json::from_str::<Value>(&sh(cmd)).unwrap_or(Value::Null);
    let tela_bin = "/usr/share/simba-apps/configuracoes/tela";
    let ssid = sh(&["nmcli", "-t", "-f", "NAME,TYPE", "connection", "show", "--active"]).lines()
        .find_map(|l| l.strip_suffix(":802-11-wireless").map(String::from)).unwrap_or_default();
    let bt = sh(&["bluetoothctl", "show"]);
    let bt = if bt.contains("Controller") { Some(bt.contains("Powered: yes")) } else { None };
    let perfis = sh(&["powerprofilesctl", "list"]);
    let vol = sh(&["wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@"]);
    let volume = vol.split_whitespace().nth(1).and_then(|v| v.parse::<f32>().ok()).map(|v| (v, vol.contains("MUTED")));
    let insp = sh(&["wpctl", "inspect", "@DEFAULT_AUDIO_SINK@"]);
    let prop = |k: &str| insp.lines().find_map(|l| l.trim_start_matches([' ', '*']).strip_prefix(k).map(|v| v.trim_start_matches([' ', '=']).trim().trim_matches('"').to_string()));
    let saida = prop("node.nick").or_else(|| prop("node.description")).unwrap_or_default();
    let bateria = std::fs::read_dir("/sys/class/power_supply").ok().into_iter().flatten().flatten().find_map(|d| {
        let p = d.path();
        if std::fs::read_to_string(p.join("type")).ok()?.trim() != "Battery" { return None }
        if std::fs::read_to_string(p.join("present")).map_or(false, |s| s.trim() == "0") { return None }
        let c: f32 = std::fs::read_to_string(p.join("capacity")).ok()?.trim().parse().ok()?;
        Some((c / 100.0, std::fs::read_to_string(p.join("status")).unwrap_or_default().trim() == "Discharging"))
    });
    Estado {
        luz: j(&["simba-shell", "nightlight", "status"])["enabled"].as_bool().unwrap_or(false),
        dnd: sh(&["simba-shell", "notifications", "isDnd"]).trim() == "on",
        acordado: j(&["simba-toggle-idle", "status"])["enabled"].as_bool().unwrap_or(false),
        tela: j(&[tela_bin, "estado"]),
        ssid,
        wifi: sh(&["nmcli", "radio", "wifi"]).trim() != "disabled",
        bt,
        perfil: sh(&["powerprofilesctl", "get"]).trim().to_string(),
        desempenho: perfis.contains("performance:"),
        volume, saida, bateria,
        barra_oculta: std::process::Command::new("simba-toggle-enabled").arg("bar-off").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success()),
        tema: std::fs::read_to_string(crate::dados::estado().join("simba/current/theme.name")).unwrap_or_default().trim().to_string(),
        fonte: sh(&["fc-match", "-f", "%{family[0]}", "monospace"]).trim().to_string(),
    }
}

/// Abre outra página na mesma janela (o processo aberto recebe o pedido pelo soquete).
pub(super) fn ir(id: &str) {
    let exe = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or("simba-barra".into());
    soltar(&[exe.as_str(), "configuracoes", id]);
}
fn maiusculas(s: &str) -> String {
    s.split('-').map(|w| { let mut c = w.chars(); c.next().map(|p| p.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() }).collect::<Vec<_>>().join(" ")
}

/// Bloco dos ajustes rápidos; devolve se foi clicado.
fn bloco(k: &mut Kit, r: Ret, g: char, rotulo: &str, detalhe: &str, ativo: bool) -> bool {
    let c = k.c;
    if k.visivel(r) {
        let em = k.sobre(r);
        let r2 = if k.apertando(r) { r.dentro(2.0) } else { r };
        k.t.caixa(r2, c.raio_grande, if ativo { c.realce } else if em { c.superficie_alta } else { c.superficie });
        if !ativo { k.t.borda(r2, c.raio_grande, c.linha) }
        let q = ret(r.x + 14.0, r.y + (r.h - 36.0) / 2.0, 36.0, 36.0);
        k.t.caixa(q, if c.raio > 0.0 { 18.0 } else { 0.0 }, if ativo { c.sobre_realce.alfa(0.12) } else { c.superficie_alta });
        k.t.simbolo(g, 18.0, if ativo { c.sobre_realce } else { c.texto }, q);
        let tx = q.dir() + 12.0;
        let tw = r.dir() - 12.0 - tx;
        let cy = r.y + r.h / 2.0;
        k.t.texto(rotulo, T_CORPO, true, if ativo { c.sobre_realce } else { c.texto }, ret(tx, cy - 19.0, tw, 19.0), Al::Esq);
        k.t.texto(detalhe, T_LEGENDA + 1.0, false, if ativo { c.sobre_realce.alfa(0.75) } else { c.texto3 }, ret(tx, cy + 1.0, tw, 17.0), Al::Esq);
    }
    k.clicou(r)
}
/// Cartão da visão geral; devolve se foi clicado.
fn resumo(k: &mut Kit, r: Ret, g: char, rotulo: &str, valor: &str, detalhe: &str, progresso: f32) -> bool {
    let c = k.c;
    if k.visivel(r) {
        let em = k.sobre(r);
        k.t.caixa(r, c.raio_grande, if em { c.superficie_alta } else { c.superficie });
        k.t.borda(r, c.raio_grande, if em { c.linha_forte } else { c.linha });
        let d = r.dentro(16.0);
        k.t.simbolo(g, 15.0, c.texto2, ret(d.x, d.y, 16.0, 18.0));
        k.t.texto(rotulo, T_LEGENDA + 1.0, false, c.texto2, ret(d.x + 24.0, d.y, d.w - 44.0, 18.0), Al::Esq);
        if em { k.t.simbolo(ARROW_RIGHT, 14.0, c.texto3, ret(d.dir() - 16.0, d.y, 16.0, 18.0)) }
        let fim = if progresso >= 0.0 { d.baixo() - 7.0 } else { d.baixo() };
        k.t.texto(detalhe, T_LEGENDA + 1.0, false, c.texto3, ret(d.x, fim - 17.0, d.w, 17.0), Al::Esq);
        k.t.texto(valor, 22.0, true, c.texto, ret(d.x, fim - 17.0 - 32.0, d.w, 30.0), Al::Esq);
        if progresso >= 0.0 {
            k.t.caixa(ret(d.x, d.baixo() - 3.0, d.w, 3.0), 1.5, c.superficie_max);
            k.t.caixa(ret(d.x, d.baixo() - 3.0, d.w * progresso.clamp(0.0, 1.0), 3.0), 1.5, c.realce);
        }
    }
    k.clicou(r)
}
/// Posição da célula `i` numa grade de `cols` colunas com `alto` de altura.
fn celula(x: f32, y: f32, w: f32, cols: usize, alto: f32, i: usize) -> Ret {
    let cw = (w - 10.0 * (cols - 1) as f32) / cols as f32;
    ret(x + (i % cols) as f32 * (cw + 10.0), y + (i / cols) as f32 * (alto + 10.0), cw, alto)
}

impl Pagina for Inicio {
    fn titulo(&self) -> String {
        let h = crate::dados::agora().tm_hour;
        format!("{}.", t(if h < 5 { "Boa madrugada" } else if h < 12 { "Bom dia" } else if h < 18 { "Boa tarde" } else { "Boa noite" }))
    }
    fn subtitulo(&self) -> String { t("Tudo do seu Simba OS num só lugar. Dica: Ctrl+F procura qualquer ajuste.") }
    fn desenhar(&mut self, k: &mut Kit) {
        let c = k.c;
        // estado vivo
        if let Some(v) = self.ler.pronta() { self.e = Some(v.clone()); self.ler = Tarefa::vazia(); self.ultimo = Instant::now() }
        let n = self.acoes.len();
        self.acoes.retain_mut(|a| a.pronta().is_none());
        if self.acoes.len() < n { self.ultimo = Instant::now() - Duration::from_secs(10) }
        if !self.ler.rodando() && self.ultimo.elapsed() >= Duration::from_secs(4) { self.ler = Tarefa::nova(ler) }
        k.atualizar_em(1000);
        let mut e = self.e.clone().unwrap_or_default();
        let carregado = self.e.is_some();
        let nomes_modo = |m: &str| match m { "notebook" => t("Somente tela do notebook"), "duplicar" => t("Duplicada"), "estender" => t("Estendida"), "segunda" => t("Somente segunda tela"), "unico" => t("Uma tela"), _ => String::new() };
        let perfil = match e.perfil.as_str() { "performance" => t("Desempenho"), "power-saver" => t("Economia"), _ => t("Equilibrado") };

        // ── ajustes rápidos ──
        k.espaco(-8.0);
        k.secao(&t("Ajustes rápidos"));
        let cols = if k.w > 900.0 { 4 } else { 3 };
        let (x0, y0, w) = (k.x, k.y, k.w);
        let mostrar_icones = pref("area.mostrarIcones").as_bool().unwrap_or(true);
        let modo = if carregado { nomes_modo(e.tela["modo"].as_str().unwrap_or("")) } else { "…".into() };
        let blocos: Vec<(char, String, String, bool)> = vec![
            (WEATHER_NIGHT, t("Luz noturna"), t(if e.luz { "Ligada" } else { "Desligada" }), e.luz),
            (if e.dnd { BELL_OFF } else { BELL }, t("Não perturbe"), t(if e.dnd { "Notificações silenciadas" } else { "Notificações ativas" }), e.dnd),
            (COFFEE, t("Manter acordado"), t(if e.acordado { "Sem bloqueio automático" } else { "Inatividade normal" }), e.acordado),
            (match e.perfil.as_str() { "power-saver" => LEAF, "performance" => LIGHTNING_BOLT, _ => SPEEDOMETER_MEDIUM }, t("Modo de energia"), perfil.clone(), e.perfil == "performance"),
            (if e.wifi { WIFI } else { WIFI_OFF }, t("Wi-Fi"), if e.wifi { if e.ssid.is_empty() { t("Ligado") } else { e.ssid.clone() } } else { t("Desligado") }, e.wifi),
            (if e.bt == Some(true) { BLUETOOTH } else { BLUETOOTH_OFF }, t("Bluetooth"), match e.bt { None => t("Sem adaptador"), Some(true) => t("Ligado"), Some(false) => t("Desligado") }, e.bt == Some(true)),
            (VIEW_GRID_OUTLINE, t("Ícones na área de trabalho"), t(if mostrar_icones { "Visíveis" } else { "Ocultos" }), mostrar_icones),
            (DOCK_TOP, t("Barra"), t(if e.barra_oculta { "Oculta" } else { "Visível" }), !e.barra_oculta),
            (MONITOR_MULTIPLE, t("Projetar"), modo, false),
        ];
        let mut clicado = None;
        for (i, (g, r, d, a)) in blocos.iter().enumerate() {
            if bloco(k, celula(x0, y0, w, cols, 74.0, i), *g, r, d, *a) { clicado = Some(i) }
        }
        k.y = y0 + blocos.len().div_ceil(cols) as f32 * 84.0 - 10.0 + 8.0;
        let mut mudou = true;
        match clicado {
            Some(0) => { e.luz = !e.luz; self.acoes.push(rodar(&["simba-shell", "nightlight", "toggle"])) }
            Some(1) => { e.dnd = !e.dnd; self.acoes.push(rodar(&["simba-toggle-notification-silencing"])) }
            Some(2) => { e.acordado = !e.acordado; self.acoes.push(rodar(&["simba-toggle-idle"])) }
            Some(3) => {
                let ordem: &[&str] = if e.desempenho { &["power-saver", "balanced", "performance"] } else { &["power-saver", "balanced"] };
                let i = ordem.iter().position(|p| *p == e.perfil).map_or(0, |i| (i + 1) % ordem.len());
                e.perfil = ordem[i].into();
                self.acoes.push(rodar(&["powerprofilesctl", "set", ordem[i]]));
            }
            Some(4) => { e.wifi = !e.wifi; self.acoes.push(rodar(&["nmcli", "radio", "wifi", if e.wifi { "on" } else { "off" }])) }
            Some(5) => if let Some(b) = e.bt { e.bt = Some(!b); self.acoes.push(rodar(&["bluetoothctl", "power", if b { "off" } else { "on" }])) } else { mudou = false },
            Some(6) => { gravar_pref("area.mostrarIcones", json!(!mostrar_icones)); mudou = false }
            Some(7) => { e.barra_oculta = !e.barra_oculta; self.acoes.push(rodar(&["simba-toggle-bar", if e.barra_oculta { "on" } else { "off" }])) }
            Some(8) => { ir("tela"); mudou = false }
            _ => mudou = false,
        }
        if mudou && carregado { self.e = Some(e.clone()) }

        // ── visão geral ──
        k.secao(&t("Visão geral"));
        let cols = if k.w > 760.0 { 3 } else { 2 };
        let (x0, y0, w) = (k.x, k.y, k.w);
        let ativas = e.tela["monitores"].as_array().map(|m| m.iter().filter(|m| !m["disabled"].as_bool().unwrap_or(false)).count());
        let (vol_valor, vol_prog) = match e.volume { Some((_, true)) => (t("Mudo"), 0.0), Some((v, false)) => (format!("{}%", (v * 100.0).round()), v), None => ("—".into(), 0.0) };
        let bat_det = match e.bateria { Some((_, true)) => t("Usando a bateria · ") + &perfil, Some(_) => t("Carregando · ") + &perfil, None => perfil.clone() };
        let resumos: Vec<(char, String, String, String, f32, &str)> = vec![
            (MONITOR, t("Tela"), match ativas { Some(n) if carregado && !e.tela.is_null() => format!("{n}{}", t(if n == 1 { " tela ativa" } else { " telas ativas" })), _ => "…".into() },
                if e.tela.is_null() { String::new() } else { nomes_modo(e.tela["modo"].as_str().unwrap_or("")) + &t(" · Super+P para mudar") }, -1.0, "tela"),
            (VOLUME_HIGH, t("Som"), vol_valor, if e.volume.is_some() { e.saida.clone() } else { t("Sem saída de áudio") }, vol_prog, "som"),
            (BATTERY_HEART, t("Bateria"), e.bateria.map_or(t("Na tomada"), |(p, _)| format!("{}%", (p * 100.0).round())), bat_det, e.bateria.map_or(-1.0, |b| b.0), "energia"),
            (PALETTE, t("Tema"), maiusculas(&e.tema), format!("{} · {}", t(if c.escuro { "Escuro" } else { "Claro" }), e.fonte), -1.0, "personalizacao"),
            (if e.wifi { WIFI } else { WIFI_OFF }, t("Rede"), if !e.ssid.is_empty() { e.ssid.clone() } else { t(if e.wifi { "Sem Wi-Fi" } else { "Wi-Fi desligado" }) },
                t(if e.ssid.is_empty() { "Toque para ver as redes" } else { "Conectado" }), -1.0, "rede"),
            (KEYBOARD, t("Atalhos"), "Super + P".into(), t("Projetar: notebook, duplicar, estender…"), -1.0, "atalhos"),
        ];
        for (i, (g, r, v, d, p, pg)) in resumos.iter().enumerate() {
            if resumo(k, celula(x0, y0, w, cols, 118.0, i), *g, r, v, d, *p) { ir(pg) }
        }
        k.y = y0 + resumos.len().div_ceil(cols) as f32 * 128.0 - 10.0 + 8.0;

        // ── dicas ──
        k.secao(&t("Na área de trabalho"));
        k.cartao("dicas", |k| {
            if k.linha(CURSOR_DEFAULT, &t("Clique com o botão direito na área de trabalho"), &t("Atualizar, novo arquivo ou pasta, colar, trocar papel de parede, abrir o terminal e estas configurações."), Controle::Seta) == Resposta::Clicou { ir("area") }
            if k.linha(MONITOR_MULTIPLE, &t("Super + P troca o modo de projeção"), &t("Somente o notebook, duplicar, estender ou somente a segunda tela — com 15 s para desfazer."), Controle::Seta) == Resposta::Clicou { ir("tela") }
        });
    }
}
