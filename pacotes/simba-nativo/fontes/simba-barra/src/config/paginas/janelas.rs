//! Janelas e animações, com as opções do compositor no módulo `compositor` abaixo
//! (a página Barra também usa: desfoque atrás da barra).
use super::*;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// Opções do compositor que o app muda: lê com `ajudante opcoes`, aplica na hora com `simbactl eval`,
/// guarda em preferencias.json → "compositor" e grava um bloco no fim de looknfeel.lua / input.lua (bin/bloco).
pub mod compositor {
    use super::*;
    use std::{collections::BTreeMap, io::Write, process::{Command, Stdio}, sync::{atomic::{AtomicU64, Ordering}, Mutex}};

    const AJUDANTE: &str = "/usr/share/simba-apps/configuracoes/ajudante";
    const BLOCO: &str = "/usr/share/simba-apps/configuracoes/bloco";
    pub const LOOKNFEEL: &[&str] = &[
        "general:gaps_in", "general:gaps_out", "general:border_size", "general:layout", "general:resize_on_border",
        "decoration:rounding", "decoration:rounding_power", "decoration:active_opacity", "decoration:inactive_opacity",
        "decoration:dim_inactive", "decoration:dim_strength",
        "decoration:blur:enabled", "decoration:blur:size", "decoration:blur:passes", "decoration:blur:vibrancy",
        "decoration:shadow:enabled", "decoration:shadow:range", "decoration:shadow:render_power",
        "animations:enabled", "cursor:hide_on_key_press", "cursor:inactive_timeout", "misc:focus_on_activate", "cursor:default_monitor",
    ];
    pub const ENTRADA: &[&str] = &[
        "input:kb_layout", "input:kb_variant", "input:kb_options", "input:repeat_rate", "input:repeat_delay",
        "input:numlock_by_default", "input:sensitivity", "input:accel_profile", "input:natural_scroll",
        "input:follow_mouse", "input:scroll_factor", "input:left_handed",
        "input:touchpad:natural_scroll", "input:touchpad:tap-to-click", "input:touchpad:clickfinger_behavior",
        "input:touchpad:disable_while_typing", "input:touchpad:scroll_factor", "input:touchpad:drag_3fg",
    ];
    /// As folhas de animação padrão do Simba (velocidade = duração: maior é mais lento).
    const FOLHAS: &[(&str, f64, &str, &str)] = &[
        ("global", 10.0, "default", ""), ("border", 5.39, "easeOutQuint", ""), ("windows", 3.79, "easeOutQuint", ""),
        ("windowsIn", 4.1, "easeOutQuint", "popin 87%"), ("windowsOut", 1.49, "linear", "popin 87%"),
        ("fadeIn", 1.73, "almostLinear", ""), ("fadeOut", 1.46, "almostLinear", ""), ("fade", 3.03, "quick", ""),
        ("layers", 3.81, "easeOutQuint", ""), ("layersIn", 4.0, "easeOutQuint", "fade"), ("layersOut", 1.5, "linear", "fade"),
        ("fadeLayersIn", 1.79, "almostLinear", ""), ("fadeLayersOut", 1.39, "almostLinear", ""),
        ("specialWorkspace", 3.0, "easeOutQuint", "slidevert"),
    ];

    static GERACAO: AtomicU64 = AtomicU64::new(0);
    static ERRO: Mutex<String> = Mutex::new(String::new());
    /// O que o compositor respondeu na última mudança ("" = tudo certo).
    pub fn erro() -> String { ERRO.lock().map(|e| e.clone()).unwrap_or_default() }

    /// Valores ao vivo de todas as opções (lento: rode numa Tarefa).
    pub fn ler() -> serde_json::Map<String, Value> {
        let mut a = vec!["opcoes"];
        a.extend(LOOKNFEEL);
        a.extend(ENTRADA);
        let o = Command::new(AJUDANTE).args(&a).stdin(Stdio::null()).stderr(Stdio::null()).output().map(|o| o.stdout).unwrap_or_default();
        serde_json::from_slice::<Value>(&o).ok().and_then(|v| v.as_object().cloned()).unwrap_or_default()
    }
    pub fn sobrepostas() -> serde_json::Map<String, Value> { pref("compositor").as_object().cloned().unwrap_or_default() }

    fn literal(v: &Value) -> String {
        match v {
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => { let f = n.as_f64().unwrap_or(0.0); let s = format!("{:.4}", f); s.trim_end_matches('0').trim_end_matches('.').to_string() }
            o => format!("\"{}\"", o.as_str().unwrap_or("").replace('\\', "\\\\").replace('"', "\\\"")),
        }
    }
    enum No { Folha(Value), Ramo(BTreeMap<String, No>) }
    /// {"a:b:c": v} → "{ a = { b = { c = v } } }"
    fn tabela(mapa: &serde_json::Map<String, Value>) -> String {
        let mut raiz: BTreeMap<String, No> = BTreeMap::new();
        for (k, v) in mapa {
            let partes: Vec<String> = k.split(':').map(|p| p.replace('-', "_")).collect();
            let mut no = &mut raiz;
            for p in &partes[..partes.len() - 1] {
                let e = no.entry(p.clone()).or_insert_with(|| No::Ramo(BTreeMap::new()));
                if let No::Folha(_) = e { *e = No::Ramo(BTreeMap::new()) }
                let No::Ramo(m) = e else { unreachable!() };
                no = m;
            }
            no.insert(partes[partes.len() - 1].clone(), No::Folha(v.clone()));
        }
        fn emitir(no: &BTreeMap<String, No>, nivel: usize, l: &mut Vec<String>) {
            let pad = "  ".repeat(nivel);
            for (k, v) in no {
                match v {
                    No::Folha(x) => l.push(format!("{pad}{k} = {},", literal(x))),
                    No::Ramo(m) => { l.push(format!("{pad}{k} = {{")); emitir(m, nivel + 1, l); l.push(format!("{pad}}},")) }
                }
            }
        }
        let mut l = vec!["{".to_string()];
        emitir(&raiz, 1, &mut l);
        l.push("}".into());
        l.join("\n")
    }
    fn bloco_looknfeel() -> String {
        let over: serde_json::Map<String, Value> = sobrepostas().into_iter().filter(|(k, _)| !k.starts_with("input:")).collect();
        let mut l = vec![];
        if !over.is_empty() { l.push(format!("simba.config({})", tabela(&over))) }
        if pref("barraDesfoque").as_bool().unwrap_or(false) {
            l.push("-- Barra com desfoque (Configurações › Personalização › Barra)".into());
            l.push("simba.layer_rule({ match = { namespace = \"^simba-bar$\" }, blur = true })".into());
        }
        let k = pref("animVelocidade").as_f64().unwrap_or(1.0);
        if k > 0.0 && (k - 1.0).abs() > 0.001 {
            l.push(format!("-- Velocidade das animações: {k}{}", t("× a duração padrão do Simba")));
            for (f, v, b, s) in FOLHAS {
                let vel = literal(&json!((v * k * 100.0).round() / 100.0));
                l.push(format!("simba.animation({{ leaf = \"{f}\", enabled = true, speed = {vel}, bezier = \"{b}\"{} }})", if s.is_empty() { String::new() } else { format!(", style = \"{s}\"") }));
            }
        }
        l.join("\n")
    }
    fn bloco_entrada() -> String {
        let over: serde_json::Map<String, Value> = sobrepostas().into_iter().filter(|(k, _)| k.starts_with("input:")).collect();
        let mut l = vec![];
        if !over.is_empty() { l.push(format!("simba.config({})", tabela(&over))) }
        if pref("gestos").as_bool().unwrap_or(false) {
            l.push("-- Gesto: deslizar com 3 dedos troca de área de trabalho".into());
            l.push("simba.gesture({ fingers = 3, direction = \"horizontal\", action = \"workspace\" })".into());
        }
        l.join("\n")
    }
    fn com_entrada(cmd: &[&str], entrada: &str) {
        if let Ok(mut f) = Command::new(cmd[0]).args(&cmd[1..]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
            if let Some(mut e) = f.stdin.take() { let _ = e.write_all(entrada.as_bytes()); }
            let _ = f.wait();
        }
    }
    /// Grava os blocos 700 ms depois da última mudança, mesmo se a página fechar.
    pub fn gravar() {
        let g = GERACAO.fetch_add(1, Ordering::SeqCst) + 1;
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(700));
            if GERACAO.load(Ordering::SeqCst) != g { return }
            let casa = crate::dados::casa();
            com_entrada(&[BLOCO, &casa.join(".config/compositor/looknfeel.lua").to_string_lossy()], &bloco_looknfeel());
            com_entrada(&[BLOCO, &casa.join(".config/compositor/input.lua").to_string_lossy()], &bloco_entrada());
            let o = Command::new("bash").args(["-c", "simbactl reload config-only >/dev/null; sleep 0.3; simbactl configerrors"]).stdin(Stdio::null()).output()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
            if let Ok(mut e) = ERRO.lock() { *e = if o.is_empty() || o == "no errors" { String::new() } else { o } }
            recarregar_tema();
            acordar();
        });
    }
    /// Muda uma opção: na hora, lembrada e gravada.
    pub fn definir(chave: &str, v: Value) {
        let mut over = sobrepostas();
        over.insert(chave.into(), v.clone());
        gravar_pref("compositor", Value::Object(over));
        let tema = matches!(chave, "decoration:rounding" | "animations:enabled");
        let mut m = serde_json::Map::new();
        m.insert(chave.into(), v);
        let lua = format!("simba.config({})", tabela(&m).split('\n').map(str::trim).collect::<Vec<_>>().join(" "));
        std::thread::spawn(move || {
            let o = Command::new("simbactl").args(["eval", &lua]).stdin(Stdio::null()).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
            if o.contains("error") { if let Ok(mut e) = ERRO.lock() { *e = o.trim().to_string() } acordar(); }
            if tema { recarregar_tema() }
        });
        gravar();
    }
    /// Esquece o valor do app para estas opções (volta o do usuário/Simba).
    pub fn restaurar(chaves: &[&str]) {
        let mut over = sobrepostas();
        for c in chaves { over.remove(*c); }
        gravar_pref("compositor", Value::Object(over));
        gravar();
    }
    pub fn definir_velocidade(k: f64) { gravar_pref("animVelocidade", json!(k)); gravar() }
    pub fn definir_desfoque_barra(on: bool) { gravar_pref("barraDesfoque", json!(on)); gravar() }
}

pub fn nova() -> Box<dyn Pagina> {
    let botoes = crate::dados::config().join("botoes-janela/config.json");
    let b = crate::dados::json(&botoes);
    let junta = |k: &str| b[k].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
    Box::new(Janelas {
        valores: Tarefa::nova(compositor::ler), v: Default::default(), rascunho: Default::default(), recarregar: None,
        previa: Tarefa::nova(|| foto_fundo(700, 260)),
        sem_espacos: crate::dados::estado().join("simba/toggles/compositor/window-no-gaps.lua").exists(),
        ativos: rodar(&["systemctl", "--user", "is-active", "botoes-janela.service"]), botoes_ativos: false,
        mostrar: junta("mostrar"), ocultar: junta("ocultar"), foco_antes: None, acao: Tarefa::vazia(),
    })
}
struct Janelas {
    valores: Tarefa<serde_json::Map<String, Value>>, v: serde_json::Map<String, Value>, rascunho: serde_json::Map<String, Value>,
    recarregar: Option<Instant>, previa: Tarefa<Option<tiny_skia::Pixmap>>, sem_espacos: bool,
    ativos: Tarefa<(i32, String)>, botoes_ativos: bool, mostrar: String, ocultar: String, foco_antes: Option<String>, acao: Tarefa<()>,
}
fn foto_fundo(w: u32, h: u32) -> Option<tiny_skia::Pixmap> {
    let p = crate::dados::estado().join("simba/current/background");
    crate::tela::foto(&std::fs::canonicalize(&p).unwrap_or(p).to_string_lossy(), w, h)
}

impl Janelas {
    fn n(&self, k: &str, p: f64) -> f64 { self.rascunho.get(k).or(self.v.get(k)).and_then(|x| x.as_f64().or(x.as_bool().map(|b| b as i32 as f64))).unwrap_or(p) }
    fn b(&self, k: &str, p: bool) -> bool { self.v.get(k).and_then(|x| x.as_bool().or(x.as_f64().map(|f| f != 0.0))).unwrap_or(p) }
    fn s(&self, k: &str, p: &str) -> String { self.v.get(k).and_then(|x| x.as_str()).unwrap_or(p).to_string() }
    fn definir(&mut self, k: &str, v: Value) { self.v.insert(k.into(), v.clone()); compositor::definir(k, v) }
    /// Resposta de um deslizante: arrastando mexe só na prévia; ao soltar, aplica.
    fn deslizou(&mut self, k: &str, r: Resposta, escala: f64) {
        match r {
            Resposta::Moveu(x) => { self.rascunho.insert(k.into(), json!(x as f64 / escala)); }
            Resposta::Soltou(x) => { self.rascunho.remove(k); self.definir(k, json!(((x as f64 / escala) * 1e4).round() / 1e4)) }
            _ => {}
        }
    }
    fn salvar_botoes(&self, k: &mut Kit) {
        let l = |s: &str| s.split(',').map(str::trim).filter(|x| !x.is_empty()).map(String::from).collect::<Vec<_>>();
        let p = crate::dados::config().join("botoes-janela/config.json");
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        let tmp = p.with_extension("json.tmp");
        let txt = serde_json::to_string_pretty(&json!({ "mostrar": l(&self.mostrar), "ocultar": l(&self.ocultar) })).unwrap_or_default() + "\n";
        if std::fs::write(&tmp, txt).is_ok() && std::fs::rename(&tmp, &p).is_ok() { k.confirmar(&t("Botões de janela atualizados"), DOCK_WINDOW) }
    }

    fn desenhar_previa(&mut self, k: &mut Kit) {
        let c = k.c;
        let r = k.reservar(250.0);
        if !k.visivel(r) { return }
        k.t.caixa(r, c.raio_grande, c.superficie);
        k.t.borda(r, c.raio_grande, c.linha);
        let tela = r.dentro(14.0);
        k.t.caixa(tela, c.raio, c.fundo);
        let corte = k.t.corte;
        k.t.corte = Some(corte.map_or(tela, |x| x.cruza(&tela)));
        if let Some(Some(p)) = self.previa.pronta() { k.t.colado(p, tela, 1.0) }
        k.t.caixa(ret(tela.x, tela.y, tela.w, 14.0), 0.0, c.fundo.alfa(0.9));
        let e = 0.62;
        let gi = self.n("general:gaps_in", 5.0) as f32 * e;
        let go = self.n("general:gaps_out", 10.0) as f32 * e;
        let bs = (self.n("general:border_size", 2.0) as f32 * e).max(0.0);
        let rd = self.n("decoration:rounding", 0.0) as f32 * e;
        let (op_a, op_i) = (self.n("decoration:active_opacity", 1.0) as f32, self.n("decoration:inactive_opacity", 1.0) as f32);
        let dim = self.b("decoration:dim_inactive", false);
        let dim_f = self.n("decoration:dim_strength", 0.5) as f32;
        let sombra = self.b("decoration:shadow:enabled", false);
        let sombra_r = self.n("decoration:shadow:range", 4.0) as f32;
        let blur = self.b("decoration:blur:enabled", false);
        let area = ret(tela.x + go, tela.y + 14.0 + go, tela.w - 2.0 * go, tela.h - 14.0 - 2.0 * go);
        let cores = crate::dados::toml_tema("colors.toml");
        let cor = |n: &str, p: Cor| cores.get(n).and_then(|v| Cor::hex(v)).unwrap_or(p);
        let linhas = [cor("green", c.texto), c.texto2, cor("blue", c.texto3), c.texto3, cor("yellow", c.texto2), c.texto3, cor("magenta", c.texto3)];
        let larg = [0.5, 0.8, 0.35, 0.65, 0.25, 0.7, 0.45];
        let acento = c.acento;
        for (fx, fy, fw, fh, ativa) in [(0.0, 0.0, 0.56, 1.0, true), (0.56, 0.0, 0.44, 0.5, false), (0.56, 0.5, 0.44, 0.5, false)] {
            let g = gi / 2.0;
            let x = area.x + fx * area.w + if fx > 0.0 { g } else { 0.0 };
            let y = area.y + fy * area.h + if fy > 0.0 { g } else { 0.0 };
            let w = fw * area.w - if fx > 0.0 || fw < 1.0 { g } else { 0.0 };
            let h = fh * area.h - if fh < 1.0 { g } else { 0.0 };
            let j = ret(x, y, w, h);
            if sombra {
                let n = (sombra_r / 4.0).clamp(1.0, 6.0) as i32;
                for i in (1..=n).rev() { let m = i as f32 * (sombra_r.min(20.0) / n as f32) * 0.6; k.t.caixa(ret(j.x - m, j.y - m + 2.0, j.w + 2.0 * m, j.h + 2.0 * m), rd + m, Cor(0, 0, 0, 255).alfa(0.7 / (n as f32 + 1.0))); }
            }
            let op = if ativa { op_a } else { op_i };
            if blur && op < 1.0 { k.t.caixa(j, rd, c.fundo.mistura(c.texto, 0.08).alfa(0.55)) }
            k.t.caixa(j, rd, c.fundo.alfa(op));
            if bs > 0.0 {
                let bc = if ativa { acento } else { Cor(0x59, 0x59, 0x59, 255) };
                let mut i = 0.0;
                while i < bs { k.t.borda(ret(j.x + i, j.y + i, j.w - 2.0 * i, j.h - 2.0 * i), (rd - i).max(0.0), bc); i += 1.0 }
            }
            for (i, cl) in linhas.iter().enumerate().take(if ativa { 7 } else { 3 }) {
                k.t.caixa(ret(j.x + 10.0 + bs, j.y + 10.0 + bs + i as f32 * 9.0, (w - 30.0) * larg[i], 4.0), 2.0, *cl);
            }
            if !ativa && dim { k.t.caixa(j, rd, Cor(0, 0, 0, 255).alfa(dim_f * 0.8)) }
        }
        k.t.corte = corte;
        let leg = t("Prévia");
        let lw = k.largura(&leg, T_LEGENDA, false) + 16.0;
        let lr = ret(r.dir() - 22.0 - lw, r.baixo() - 22.0 - 24.0, lw, 24.0);
        k.t.caixa(lr, if c.raio > 0.0 { 12.0 } else { 0.0 }, c.fundo.alfa(0.85));
        k.texto(&leg, T_LEGENDA, false, c.texto2, lr, Al::Meio);
    }
}

/// Linha de baixo de uma linha expandida (rótulo e deslizante de 240).
fn sub_deslizante(k: &mut Kit, id: &str, rotulo: &str, valor: f32, de: f32, ate: f32, passo: f32, sufixo: &str) -> Resposta {
    let c = k.c;
    let r = k.reservar(40.0);
    k.texto(rotulo, T_CORPO, false, c.texto2, ret(r.x + 64.0, r.y, r.w - 64.0 - 260.0, r.h), Al::Esq);
    k.deslizante_em(id, ret(r.dir() - 14.0 - 260.0, r.y + 6.0, 260.0, 28.0), valor, de, ate, passo, sufixo)
}
/// Véu por cima de uma linha desabilitada.
fn velar(k: &mut Kit, y0: f32) { let c = k.c; let r = ret(k.x, y0, k.w, k.y - y0); if k.visivel(r) { k.t.caixa(r, c.raio, c.superficie.alfa(0.6)) } }

impl Pagina for Janelas {
    fn subtitulo(&self) -> String { t("Espaços, bordas, cantos, transparência e movimento. A prévia mostra o resultado antes de soltar o controle.") }
    fn desenhar(&mut self, k: &mut Kit) {
        let c = k.c;
        if let Some(v) = self.valores.pronta() { self.v = std::mem::take(v); self.valores = Tarefa::vazia() }
        if self.recarregar.is_some_and(|q| q.elapsed() > Duration::from_millis(1600)) { self.recarregar = None; self.valores = Tarefa::nova(compositor::ler) }
        if self.recarregar.is_some() { k.atualizar_em(300) }
        if let Some((_, o)) = self.ativos.pronta() { self.botoes_ativos = o.trim() == "active"; self.ativos = Tarefa::vazia() }
        if self.acao.pronta().is_some() { self.acao = Tarefa::vazia(); self.ativos = rodar(&["systemctl", "--user", "is-active", "botoes-janela.service"]) }

        if self.sem_espacos {
            let texto = t("O modo “sem espaços” do sistema está ligado e zera espaços, bordas e cantos por cima destes ajustes.");
            let bt = t("Desligar");
            let wb = k.largura(&bt, T_CORPO, true) + 24.0;
            let l = k.quebrar(&texto, T_CORPO, k.w - 60.0 - wb - 16.0);
            let h = (l.len() as f32 * 19.0 + 22.0).max(46.0);
            let r = k.reservar(h);
            k.t.caixa(r, c.raio_grande, c.aviso.alfa(0.12));
            k.t.borda(r, c.raio_grande, c.aviso.alfa(0.35));
            k.glifo(ALERT, 18.0, c.aviso, ret(r.x + 12.0, r.y + 12.0, 22.0, 22.0));
            for (i, s) in l.iter().enumerate() { k.texto(s, T_CORPO, false, c.texto, ret(r.x + 46.0, r.y + 11.0 + i as f32 * 19.0, r.w - 56.0, 19.0), Al::Esq); }
            if k.botao_em(ret(r.dir() - 10.0 - wb, r.y + (h - 30.0) / 2.0, wb, 30.0), &bt, '\0', Tipo::Normal) {
                self.sem_espacos = false;
                self.acao = Tarefa::nova(|| { let _ = std::process::Command::new("simba-compositor-window-gaps-toggle").output(); });
                self.recarregar = Some(Instant::now());
            }
            k.espaco(8.0);
        }
        let erro = compositor::erro();
        if !erro.is_empty() { k.aviso(ALERT, &format!("{}{erro}", t("O compositor recusou um ajuste: ")), c.perigo) }

        self.desenhar_previa(k);
        k.espaco(8.0);

        // ── espaços e bordas ──
        k.secao(&t("Espaços e bordas"));
        let mut rs: Vec<(&str, Resposta, f64)> = vec![];
        let (gi, go, bo, ro, rp) = (self.n("general:gaps_in", 5.0), self.n("general:gaps_out", 10.0), self.n("general:border_size", 2.0), self.n("decoration:rounding", 0.0), self.n("decoration:rounding_power", 2.0));
        k.cartao("espacos", |k| {
            rs.push(("general:gaps_in", k.linha(ARROW_SPLIT_VERTICAL, &t("Espaço entre janelas"), &t("Padrão do sistema: 5 px"), Controle::Deslizante { valor: gi as f32, de: 0.0, ate: 30.0, passo: 1.0, sufixo: " px" }), 1.0));
            rs.push(("general:gaps_out", k.linha(BORDER_ALL, &t("Margem da tela"), &t("Distância até a borda da tela · padrão 10 px"), Controle::Deslizante { valor: go as f32, de: 0.0, ate: 60.0, passo: 1.0, sufixo: " px" }), 1.0));
            rs.push(("general:border_size", k.linha(SHAPE_SQUARE_ROUNDED_PLUS, &t("Espessura da borda"), &t("A cor vem do tema · padrão 2 px"), Controle::Deslizante { valor: bo as f32, de: 0.0, ate: 10.0, passo: 1.0, sufixo: " px" }), 1.0));
            rs.push(("decoration:rounding", k.linha(ROUNDED_CORNER, &t("Cantos arredondados"), &t("Também arredonda este app, a barra e os menus do sistema"), Controle::Deslizante { valor: ro as f32, de: 0.0, ate: 24.0, passo: 1.0, sufixo: " px" }), 1.0));
            let y0 = k.y;
            let r = k.linha(SINE_WAVE, &t("Suavidade dos cantos"), &t("2 = círculo · 4 ou mais = “squircle”, como no macOS"), Controle::Deslizante { valor: rp as f32, de: 1.0, ate: 10.0, passo: 0.5, sufixo: "" });
            if ro > 0.0 { if let Resposta::Soltou(_) = r { rs.push(("decoration:rounding_power", r, 1.0)) } } else { velar(k, y0) }
        });

        // ── transparência e efeitos ──
        k.secao(&t("Transparência e efeitos"));
        let (oa, oi, dim, dimf, blur, bsz, bps, sh, shr) = (self.n("decoration:active_opacity", 1.0), self.n("decoration:inactive_opacity", 1.0), self.b("decoration:dim_inactive", false),
            self.n("decoration:dim_strength", 0.5), self.b("decoration:blur:enabled", false), self.n("decoration:blur:size", 8.0), self.n("decoration:blur:passes", 1.0),
            self.b("decoration:shadow:enabled", false), self.n("decoration:shadow:range", 4.0));
        let mut liga: Vec<(&str, bool)> = vec![];
        k.cartao("efeitos", |k| {
            rs.push(("decoration:active_opacity", k.linha(OPACITY, &t("Opacidade da janela ativa"), &t("Multiplica a opacidade padrão do sistema"), Controle::Deslizante { valor: (oa * 100.0).round() as f32, de: 50.0, ate: 100.0, passo: 1.0, sufixo: "%" }), 100.0));
            rs.push(("decoration:inactive_opacity", k.linha(OPACITY, &t("Opacidade das janelas inativas"), "", Controle::Deslizante { valor: (oi * 100.0).round() as f32, de: 50.0, ate: 100.0, passo: 1.0, sufixo: "%" }), 100.0));
            if let Resposta::Ligou(v) = k.linha(CONTRAST, &t("Escurecer janelas inativas"), &t("Dá destaque à janela em foco"), Controle::Interruptor(dim)) { liga.push(("decoration:dim_inactive", v)) }
            if dim { rs.push(("decoration:dim_strength", sub_deslizante(k, "dim", &t("Intensidade"), (dimf * 100.0).round() as f32, 5.0, 90.0, 5.0, "%"), 100.0)) }
            if let Resposta::Ligou(v) = k.linha(BLUR, &t("Desfoque (blur)"), &t("Vidro fosco atrás de janelas translúcidas. Usa mais GPU."), Controle::Interruptor(blur)) { liga.push(("decoration:blur:enabled", v)) }
            if blur {
                let r = sub_deslizante(k, "raio", &t("Raio"), bsz as f32, 1.0, 20.0, 1.0, "");
                if let Resposta::Soltou(_) = r { rs.push(("decoration:blur:size", r, 1.0)) }
                let r = sub_deslizante(k, "passadas", &t("Passadas (qualidade)"), bps as f32, 1.0, 4.0, 1.0, "");
                if let Resposta::Soltou(_) = r { rs.push(("decoration:blur:passes", r, 1.0)) }
            }
            if let Resposta::Ligou(v) = k.linha(BOX_SHADOW, &t("Sombras"), &t("Profundidade sob as janelas"), Controle::Interruptor(sh)) { liga.push(("decoration:shadow:enabled", v)) }
            if sh { rs.push(("decoration:shadow:range", sub_deslizante(k, "alcance", &t("Alcance"), shr as f32, 1.0, 40.0, 1.0, " px"), 1.0)) }
        });

        // ── movimento ──
        k.secao(&t("Movimento"));
        let anim = self.b("animations:enabled", true);
        let mut vel = None;
        k.cartao("movimento", |k| {
            if let Resposta::Ligou(v) = k.linha(ANIMATION_PLAY, &t("Animações"), &t("Abrir, fechar e mover janelas e camadas. Este app também respeita."), Controle::Interruptor(anim)) { liga.push(("animations:enabled", v)) }
            let valores = [0.6, 1.0, 1.5, 2.2];
            let nomes = [t("Rápida"), t("Padrão"), t("Suave"), t("Lenta")];
            let refs: Vec<&str> = nomes.iter().map(String::as_str).collect();
            let atual = pref("animVelocidade").as_f64().unwrap_or(1.0);
            let i = valores.iter().position(|v| (v - atual).abs() < 0.001).unwrap_or(usize::MAX);
            let w = k.largura_segmentado(&refs);
            let a = k.linha_area(SPEEDOMETER, &t("Velocidade das animações"), "", w);
            if let Some(n) = k.segmentado_se(ret_meio(a, w, 32.0), &refs, i, anim) { vel = Some(valores[n]) }
        });
        if let Some(v) = vel { compositor::definir_velocidade(v); self.recarregar = Some(Instant::now()) }

        // ── botões de janela ──
        k.secao_desc(&t("Botões de janela"), &t("Minimizar, maximizar e fechar no canto superior direito das janelas que não desenham botões próprios (componente botoes-janela)."));
        let ativos = self.botoes_ativos;
        let mut alternar = None;
        let (mut mostrar, mut ocultar) = (std::mem::take(&mut self.mostrar), std::mem::take(&mut self.ocultar));
        let mut enter = false;
        k.cartao("botoes", |k| {
            let desc = if ativos { t("Ligados · janelas minimizadas voltam pelo aviso na base da tela") } else { t("Desligados") };
            if let Resposta::Ligou(v) = k.linha(DOTS_HORIZONTAL, &t("Botões de janela (minimizar, maximizar, fechar)"), &desc, Controle::Interruptor(ativos)) { alternar = Some(v) }
            if ativos {
                for (id, rot, dica, s) in [("bj-mostrar", t("Sempre mostrar em"), t("classes (regex), separadas por vírgula — ex.: ^code$, steam"), &mut mostrar),
                                           ("bj-ocultar", t("Nunca mostrar em"), t("classes (regex), separadas por vírgula"), &mut ocultar)] {
                    let r = k.reservar(42.0);
                    let c = k.c;
                    k.texto(&rot, T_CORPO, false, c.texto2, ret(r.x + 64.0, r.y, 150.0, r.h), Al::Esq);
                    if k.campo(id, ret(r.x + 64.0 + 160.0, r.y + 4.0, r.w - 64.0 - 160.0 - 14.0, 34.0), s, &dica, false) { enter = true }
                }
                let r = k.reservar(26.0);
                let c3 = k.c.texto3;
                k.texto(&t("A classe de uma janela aparece em “simbactl clients”. Vale na hora."), T_LEGENDA, false, c3, ret(r.x + 64.0, r.y, r.w - 64.0, 20.0), Al::Esq);
            }
        });
        (self.mostrar, self.ocultar) = (mostrar, ocultar);
        // salva ao apertar Enter ou ao sair do campo (editingFinished)
        let foco = k.m.foco.clone().filter(|f| f.starts_with("bj-"));
        if enter || (self.foco_antes.is_some() && foco != self.foco_antes) { self.salvar_botoes(k) }
        if enter { k.m.foco = None }
        self.foco_antes = if enter { None } else { foco };
        if let Some(v) = alternar {
            self.botoes_ativos = v;
            let a = if v { "enable" } else { "disable" };
            self.acao = Tarefa::nova(move || { let _ = std::process::Command::new("systemctl").args(["--user", a, "--now", "botoes-janela.service"]).output(); });
        }

        // ── comportamento ──
        k.secao(&t("Comportamento"));
        let layout = self.s("general:layout", "dwindle");
        let (rb, fa, hk, it) = (self.b("general:resize_on_border", false), self.b("misc:focus_on_activate", true), self.b("cursor:hide_on_key_press", true), self.n("cursor:inactive_timeout", 0.0).round() as i64);
        let mut escolha: Option<(&str, Value)> = None;
        k.cartao("comportamento", |k| {
            let desc = match layout.as_str() {
                "lua:janelas" => t("Cada janela abre maximizada; encaixe com Super+setas ou parando o mouse no maximizar"),
                "scrolling" => t("Colunas lado a lado que rolam, como no niri"), "master" => t("Uma janela principal e as outras empilhadas"),
                _ => t("Cada nova janela divide o espaço ao meio"),
            };
            let vals = ["lua:janelas", "dwindle", "master", "scrolling"];
            let nomes = [t("Windows"), t("Espiral"), t("Mestre"), t("Rolagem")];
            let refs: Vec<&str> = nomes.iter().map(String::as_str).collect();
            let i = vals.iter().position(|v| *v == layout).unwrap_or(usize::MAX);
            if let Resposta::Escolheu(n) = k.linha(VIEW_DASHBOARD, &t("Organização das janelas"), &desc, Controle::Segmentado(&refs, i)) { escolha = Some(("general:layout", json!(vals[n]))) }
            if let Resposta::Ligou(v) = k.linha(ARROW_EXPAND, &t("Redimensionar pelas bordas"), &t("Arraste a borda de uma janela com o mouse"), Controle::Interruptor(rb)) { liga.push(("general:resize_on_border", v)) }
            if let Resposta::Ligou(v) = k.linha(BELL_RING, &t("Focar janelas que pedem atenção"), &t("Um app que se ativa (ex.: link aberto no navegador) vem para a frente"), Controle::Interruptor(fa)) { liga.push(("misc:focus_on_activate", v)) }
            if let Resposta::Ligou(v) = k.linha(CURSOR_DEFAULT, &t("Ocultar cursor ao digitar"), "", Controle::Interruptor(hk)) { liga.push(("cursor:hide_on_key_press", v)) }
            let tempos = [0, 3, 5, 10, 30];
            let rot = vec![t("Nunca"), t("Após 3 s"), t("Após 5 s"), t("Após 10 s"), t("Após 30 s")];
            let i = tempos.iter().position(|x| *x == it).unwrap_or(usize::MAX);
            if let Resposta::Escolheu(n) = k.linha(TIMER, &t("Ocultar cursor parado"), "", Controle::Selecao(&rot, i)) { escolha = Some(("cursor:inactive_timeout", json!(tempos[n]))) }
        });
        for (ch, r, e) in rs { self.deslizou(ch, r, e) }
        for (ch, v) in liga { self.definir(ch, json!(v)) }
        if let Some((ch, v)) = escolha { self.definir(ch, v) }

        // ── rodapé ──
        k.espaco(6.0);
        let bt = t("Restaurar padrões do sistema");
        let wb = k.largura(&bt, T_CORPO, true) + 56.0;
        let txt = t("Os ajustes ficam num bloco marcado no fim de ~/.config/compositor/looknfeel.lua.");
        let l = k.quebrar(&txt, T_LEGENDA + 1.0, k.w - wb - 12.0);
        let r = k.reservar((l.len() as f32 * 17.0).max(36.0));
        for (i, s) in l.iter().enumerate() { k.texto(s, T_LEGENDA + 1.0, false, c.texto3, ret(r.x, r.y + (r.h - l.len() as f32 * 17.0) / 2.0 + i as f32 * 17.0, r.w - wb - 12.0, 17.0), Al::Esq); }
        if k.botao_em(ret(r.dir() - wb, r.y + (r.h - 32.0) / 2.0, wb, 32.0), &bt, BACKUP_RESTORE, Tipo::Normal) {
            compositor::restaurar(compositor::LOOKNFEEL);
            compositor::definir_velocidade(1.0);
            self.recarregar = Some(Instant::now());
            k.confirmar(&t("Padrões restaurados"), BACKUP_RESTORE);
        }
    }
}
