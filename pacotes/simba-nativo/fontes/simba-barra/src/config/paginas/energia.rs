//! Energia e bateria: modo de energia na tomada/bateria (estado em
//! ~/.local/state/simba/powerprofiles), a bateria lida de /sys/class/power_supply e as ações de energia.
use super::*;
use std::{path::Path, time::Instant};

pub fn nova() -> Box<dyn Pagina> {
    Box::new(Energia { prefs: Tarefa::nova(ler_prefs), bat: Tarefa::nova(ler_bateria), lida: Instant::now(), definir: Tarefa::vazia(), suspender: Tarefa::vazia(), confirmando: None })
}
struct Energia {
    prefs: Tarefa<Prefs>, bat: Tarefa<(Option<Bateria>, bool, String)>, lida: Instant,
    definir: Tarefa<(String, String)>, suspender: Tarefa<(i32, String)>, confirmando: Option<(&'static str, Instant)>,
}

#[derive(Clone, Default)]
struct Prefs { ac: String, battery: String, suspender_oculto: bool, hibernar: bool, desempenho: bool }
fn ler_prefs() -> Prefs {
    let o = crate::dados::saida(&["bash", "-c", "d=${XDG_STATE_HOME:-$HOME/.local/state}/simba/powerprofiles; cat $d/ac 2>/dev/null || echo; echo @@; cat $d/battery 2>/dev/null || echo; echo @@; simba-toggle-enabled suspend-off && echo sim; echo @@; simba-hibernation-available && echo sim; echo @@; powerprofilesctl list 2>/dev/null | grep -q 'performance:' && echo sim"]);
    let p: Vec<&str> = o.split("@@").map(str::trim).collect();
    let g = |i: usize| p.get(i).copied().unwrap_or("");
    Prefs { ac: if g(0).is_empty() { "performance".into() } else { g(0).into() }, battery: if g(1).is_empty() { "balanced".into() } else { g(1).into() },
        suspender_oculto: g(2) == "sim", hibernar: g(3) == "sim", desempenho: g(4) == "sim" }
}

#[derive(Clone, Default)]
struct Bateria { pct: f64, estado: String, energia: f64, capacidade: f64, projeto: f64, watts: f64, modelo: String }
/// (bateria, na bateria agora, perfil atual)
fn ler_bateria() -> (Option<Bateria>, bool, String) {
    let ler = |p: &Path, f: &str| std::fs::read_to_string(p.join(f)).ok().map(|s| s.trim().to_string());
    let num = |p: &Path, f: &str| ler(p, f).and_then(|s| s.parse::<f64>().ok());
    let mut bat = None;
    let mut tomada = None;
    for e in std::fs::read_dir("/sys/class/power_supply").into_iter().flatten().flatten() {
        let p = e.path();
        match ler(&p, "type").as_deref() {
            Some("Mains") | Some("USB") => if let Some(o) = num(&p, "online") { tomada = Some(tomada.unwrap_or(false) || o > 0.0) },
            Some("Battery") if bat.is_none() && ler(&p, "scope").as_deref() != Some("Device") && num(&p, "present").unwrap_or(1.0) > 0.0 => {
                // energy_* em µWh; ou charge_* em µAh × tensão de projeto
                let v = num(&p, "voltage_min_design").or_else(|| num(&p, "voltage_now")).unwrap_or(0.0) / 1e6;
                let wh = |a: &str, b: &str| num(&p, a).map(|x| x / 1e6).or_else(|| num(&p, b).map(|x| x / 1e6 * v)).unwrap_or(0.0);
                let watts = num(&p, "power_now").map(|x| x / 1e6).or_else(|| Some(num(&p, "current_now")? / 1e6 * num(&p, "voltage_now")? / 1e6)).unwrap_or(0.0);
                let energia = wh("energy_now", "charge_now");
                let capacidade = wh("energy_full", "charge_full");
                let pct = num(&p, "capacity").unwrap_or(if capacidade > 0.0 { energia / capacidade * 100.0 } else { 0.0 }) / 100.0;
                bat = Some(Bateria { pct, estado: ler(&p, "status").unwrap_or_default(), energia, capacidade, projeto: wh("energy_full_design", "charge_full_design"), watts, modelo: ler(&p, "model_name").unwrap_or_default() });
            }
            _ => {}
        }
    }
    let descarregando = bat.as_ref().is_some_and(|b| b.estado == "Discharging");
    let na_bateria = tomada.map_or(descarregando, |t| !t);
    (bat, na_bateria, crate::dados::saida(&["powerprofilesctl", "get"]).trim().to_string())
}

fn nome_perfil(p: &str) -> String { t(match p { "performance" => "Desempenho", "power-saver" => "Economia", _ => "Equilibrado" }) }
fn tempo(horas: f64) -> String {
    if !(horas.is_finite() && horas > 0.0) || horas > 99.0 { return String::new() }
    let s = (horas * 3600.0) as i64;
    let (h, m) = (s / 3600, ((s % 3600) as f64 / 60.0).round() as i64);
    if h > 0 { format!("{h} h {m:02} min") } else { format!("{m} min") }
}
fn decimal(v: f64) -> String { let s = format!("{v:.1}"); if crate::dados::portugues() { s.replace('.', ",") } else { s } }

impl Pagina for Energia {
    fn subtitulo(&self) -> String { t("Modo de energia na tomada e na bateria, estado da bateria e as ações de energia.") }
    fn desenhar(&mut self, k: &mut Kit) {
        let c = k.c;
        if let Some((fonte, perfil)) = self.definir.pronta().cloned() {
            self.definir = Tarefa::vazia();
            self.prefs = Tarefa::nova(ler_prefs);
            k.confirmar(&format!("{}{}", if fonte == "ac" { t("Na tomada: ") } else { t("Na bateria: ") }, nome_perfil(&perfil)), LIGHTNING_BOLT);
        }
        if self.suspender.pronta().is_some() { self.suspender = Tarefa::vazia(); self.prefs = Tarefa::nova(ler_prefs) }
        if self.lida.elapsed().as_secs() >= 3 && !self.bat.rodando() { self.bat = Tarefa::nova(ler_bateria); self.lida = Instant::now() }
        k.atualizar_em(3000);
        if self.confirmando.is_some_and(|(_, i)| i.elapsed().as_millis() >= 3500) { self.confirmando = None }
        if self.confirmando.is_some() { k.atualizar_em(300) }

        let prefs = self.prefs.pronta().cloned();
        let (bat, na_bateria, perfil) = self.bat.pronta().cloned().unwrap_or((None, false, String::new()));
        let lida = self.bat.valor.is_some();

        // ── a bateria grande ──
        k.ancora("bateria");
        if let Some(b) = &bat {
            let r = k.reservar(150.0);
            if k.visivel(r) {
                k.t.caixa(r, c.raio_grande, c.superficie);
                k.t.borda(r, c.raio_grande, c.linha);
                let corpo = ret(r.x + 22.0, r.y + 40.0, 140.0, 70.0);
                let rc = c.raio + 4.0;
                k.t.caixa(corpo, rc, c.texto2);
                k.t.caixa(corpo.dentro(3.0), (rc - 3.0).max(0.0), c.superficie);
                let cheio = ret(corpo.x + 6.0, corpo.y + 6.0, ((corpo.w - 12.0) * b.pct.clamp(0.0, 1.0) as f32).max(4.0), corpo.h - 12.0);
                k.t.caixa(cheio, c.raio.max(0.0), if b.pct < 0.15 { c.perigo } else { c.realce });
                if !na_bateria {
                    // brilho correndo enquanto carrega
                    k.vivo(corpo, Mexe::Brilho(cheio, c.fundo.alfa(0.25), LIGHTNING_BOLT, c.fundo));
                }
                k.t.caixa(ret(corpo.x + 142.0, corpo.y + 24.0, 7.0, 22.0), 2.0, c.texto2);
                let tx = r.x + 22.0 + 150.0 + 26.0;
                let tw = r.dir() - tx - 22.0;
                let pct = format!("{}%", (b.pct * 100.0).round());
                let estado = if na_bateria {
                    let h = tempo(if b.watts > 0.05 { b.energia / b.watts } else { 0.0 });
                    format!("{}{}", t("Usando a bateria"), if h.is_empty() { String::new() } else { format!("{}{h}", t(" · resta ")) })
                } else if b.estado == "Full" || b.estado == "Not charging" { t("Carregada · na tomada") } else {
                    let h = tempo(if b.watts > 0.05 { (b.capacidade - b.energia) / b.watts } else { 0.0 });
                    format!("{}{}", t("Carregando"), if h.is_empty() { String::new() } else { format!("{}{h}", t(" · cheia em ")) })
                };
                let consumo = if b.watts > 0.05 { format!("{}{} W", t("Consumo agora: "), decimal(b.watts)) } else { String::new() };
                let n = if consumo.is_empty() { 2.0 } else { 3.0 };
                let y0 = r.y + (r.h - (44.0 + 20.0 + (n - 2.0) * 18.0)) / 2.0;
                k.texto(&pct, 40.0, true, c.texto, ret(tx, y0, tw, 44.0), Al::Esq);
                k.texto(&estado, T_CORPO, false, c.texto2, ret(tx, y0 + 44.0, tw, 20.0), Al::Esq);
                if !consumo.is_empty() { k.texto(&consumo, T_LEGENDA + 1.0, false, c.texto3, ret(tx, y0 + 64.0, tw, 18.0), Al::Esq); }
            }
            k.espaco(8.0);
        } else if lida {
            k.aviso(INFORMATION_OUTLINE, &t("Este computador não tem bateria."), c.realce);
        }

        // ── modos ──
        let agora = if perfil.is_empty() { "balanced" } else { perfil.as_str() };
        k.secao(&t("Modo de energia"));
        k.paragrafo(&format!("{}{}{}", t("Agora: "), nome_perfil(agora), t(". O Simba OS troca sozinho ao ligar ou tirar da tomada.")), T_LEGENDA + 1.0, c.texto3);
        k.espaco(6.0);
        let valores: Vec<&str> = if prefs.as_ref().is_none_or(|p| p.desempenho) { vec!["power-saver", "balanced", "performance"] } else { vec!["power-saver", "balanced"] };
        let rotulos: Vec<String> = valores.iter().map(|v| com_icone(match *v { "power-saver" => LEAF, "performance" => LIGHTNING_BOLT, _ => SPEEDOMETER_MEDIUM }, &nome_perfil(v))).collect();
        let refs: Vec<&str> = rotulos.iter().map(String::as_str).collect();
        let mut escolha = None;
        k.cartao("perfil", |k| {
            let i = prefs.as_ref().and_then(|p| valores.iter().position(|v| *v == p.ac)).unwrap_or(usize::MAX);
            if let Resposta::Escolheu(n) = k.linha(POWER_PLUG, &t("Na tomada"), &if na_bateria { String::new() } else { t("Em uso agora") }, Controle::Segmentado(&refs, i)) { escolha = Some(("ac", valores[n])) }
            if bat.is_some() {
                let i = prefs.as_ref().and_then(|p| valores.iter().position(|v| *v == p.battery)).unwrap_or(usize::MAX);
                if let Resposta::Escolheu(n) = k.linha(BATTERY, &t("Na bateria"), &if na_bateria { t("Em uso agora") } else { String::new() }, Controle::Segmentado(&refs, i)) { escolha = Some(("battery", valores[n])) }
            }
        });
        if let Some((fonte, p)) = escolha {
            let (f, p) = (fonte.to_string(), p.to_string());
            self.definir = Tarefa::nova(move || {
                let _ = crate::dados::saida(&["bash", "-c", &format!("d=${{XDG_STATE_HOME:-$HOME/.local/state}}/simba/powerprofiles; mkdir -p \"$d\"; echo {p} > \"$d/{f}\"; simba-powerprofiles-set autodetect")]);
                (f, p)
            });
        }

        // ── bateria ──
        if let Some(b) = &bat {
            k.secao(&t("Bateria"));
            k.cartao("bateria", |k| {
                let desc = if b.capacidade > 0.0 { format!("{}{}", t("Carga máxima de hoje comparada à de fábrica · "), if b.modelo.is_empty() { t("bateria") } else { b.modelo.clone() }) } else { String::new() };
                let saude = if b.projeto > 0.0 && b.capacidade > 0.0 { format!("{}%", (b.capacidade / b.projeto * 100.0).min(100.0).round()) } else { "—".into() };
                let w = k.largura(&saude, T_TITULO + 2.0, true) + 6.0;
                let a = k.linha_area(BATTERY_HEART, &t("Saúde da bateria"), &desc, w);
                k.texto(&saude, T_TITULO + 2.0, true, c.texto, a, Al::Dir);
                let wh = format!("{} de {}{}", decimal(b.energia), decimal(b.capacidade), t(" Wh"));
                k.linha(LIGHTNING_BOLT, &t("Energia armazenada"), "", Controle::Valor(&wh));
            });
        }

        // ── ações ──
        k.secao(&t("Ações"));
        let acoes: Vec<(&'static str, String, char, &str)> = [
            ("suspender", t("Suspender"), SLEEP, "systemctl suspend"),
            ("hibernar", t("Hibernar"), HARDDISK, "systemctl hibernate"),
            ("sair", t("Sair da sessão"), LOGOUT, "simba-system-logout"),
            ("reiniciar", t("Reiniciar"), RESTART, "simba-system-reboot"),
            ("desligar", t("Desligar"), POWER, "simba-system-shutdown"),
        ].into_iter().filter(|a| a.0 != "hibernar" || prefs.as_ref().is_some_and(|p| p.hibernar)).collect();
        let cols = if k.w > 700.0 { 5 } else { 3 };
        let (gap, alto) = (10.0, 92.0);
        let cw = (k.w - gap * (cols as f32 - 1.0)) / cols as f32;
        let linhas = acoes.len().div_ceil(cols);
        let area = k.reservar(linhas as f32 * (alto + gap) - gap);
        for (i, (id, rotulo, g, cmd)) in acoes.iter().enumerate() {
            let r = ret(area.x + (i % cols) as f32 * (cw + gap), area.y + (i / cols) as f32 * (alto + gap), cw, alto);
            let pedindo = self.confirmando.is_some_and(|(x, _)| x == *id);
            let em = k.sobre(r);
            if k.visivel(r) {
                k.t.caixa(r, c.raio_grande, if pedindo { c.perigo.alfa(0.16) } else if em { c.superficie_alta } else { c.superficie });
                k.t.borda(r, c.raio_grande, if pedindo { c.perigo.alfa(0.5) } else { c.linha });
                k.t.simbolo(*g, 24.0, if pedindo { c.perigo } else { c.texto }, ret(r.x, r.y + 18.0, r.w, 30.0));
                let (s, px) = if pedindo { (t("Clique para confirmar"), T_LEGENDA + 1.0) } else { (rotulo.clone(), T_CORPO) };
                k.texto(&s, px, false, if pedindo { c.perigo } else { c.texto }, ret(r.x + 4.0, r.y + 54.0, r.w - 8.0, 20.0), Al::Meio);
            }
            if k.clicou(r) {
                if pedindo { self.confirmando = None; soltar(&["bash", "-c", &format!("sleep 0.3; {cmd}")]) } else { self.confirmando = Some((id, Instant::now())) }
            }
        }
        k.espaco(18.0);
        k.cartao("suspenderMenu", |k| {
            if let Resposta::Ligou(_) = k.linha(SLEEP, &t("Mostrar “Suspender” no menu do sistema"), "", Controle::Interruptor(!prefs.as_ref().is_some_and(|p| p.suspender_oculto))) {
                if !self.suspender.rodando() { self.suspender = rodar(&["simba-toggle-suspend"]) }
            }
        });
    }
}
