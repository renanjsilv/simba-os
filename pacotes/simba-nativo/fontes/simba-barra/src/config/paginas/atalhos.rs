//! Atalhos de teclado: lista de `ajudante atalhos`, com filtro.
use super::*;

pub fn nova() -> Box<dyn Pagina> {
    Box::new(Atalhos { lista: rodar(&["/usr/share/simba-apps/configuracoes/ajudante", "atalhos"]), filtro: String::new() })
}
struct Atalhos { lista: Tarefa<(i32, String)>, filtro: String }

pub fn teclas(s: &str) -> Vec<String> {
    let (mods, tecla) = s.split_once('+').map_or((s, ""), |(a, b)| (a, b));
    let tecla = tecla.trim();
    let nome = |m: &str| -> Option<String> {
        Some(match m {
            "SUPER" => t("Super"), "SHIFT" => t("Shift"), "CTRL" | "CONTROL" => t("Ctrl"), "ALT" => t("Alt"), "RETURN" => t("Enter"), "SPACE" => t("Espaço"),
            "LEFT" => "←".into(), "RIGHT" => "→".into(), "UP" => "↑".into(), "DOWN" => "↓".into(), "ESCAPE" => t("Esc"), "PRINT" => t("PrtSc"), "TAB" => t("Tab"),
            "BACKSPACE" => "⌫".into(), "DELETE" => t("Del"), "COMMA" => ",".into(), "PERIOD" => ".".into(), "SLASH" => "/".into(), "MINUS" => "−".into(),
            "EQUAL" => "=".into(), "GRAVE" => "`".into(), "APOSTROPHE" => "'".into(), "BRACKETLEFT" => "[".into(), "BRACKETRIGHT" => "]".into(),
            "SEMICOLON" => ";".into(), "BACKSLASH" => "\\".into(), "MOUSE_DOWN" => t("Rolar ↓"), "MOUSE_UP" => t("Rolar ↑"),
            "EXCLAM" => "!".into(), "AT" => "@".into(), "NUMBERSIGN" => "#".into(), "DOLLAR" => "$".into(), "PERCENT" => "%".into(), "AMPERSAND" => "&".into(),
            "ASTERISK" => "*".into(), "PARENLEFT" => "(".into(), "PARENRIGHT" => ")".into(), "UNDERSCORE" => "_".into(), "PLUS" => "+".into(), "QUESTION" => "?".into(),
            "COLON" => ":".into(), "QUOTEDBL" => "\"".into(), "LESS" => "<".into(), "GREATER" => ">".into(), "DEAD_DIAERESIS" => "¨".into(),
            "MOUSE:272" => t("Clique esq."), "MOUSE:273" => t("Clique dir."), _ => return None,
        })
    };
    let cap = |m: &str| { let mut c = m.chars(); c.next().map_or(String::new(), |p| p.to_string() + &c.as_str().to_lowercase()) };
    let mut out: Vec<String> = mods.split_whitespace().map(|m| nome(m).unwrap_or_else(|| cap(m))).collect();
    if !tecla.is_empty() {
        out.push(nome(&tecla.to_uppercase()).unwrap_or_else(|| if tecla.chars().count() > 1 && !tecla.starts_with("XF86") { cap(tecla) } else { tecla.replace("XF86", "") }));
    }
    out
}
/// Tecla desenhada como uma tecla de verdade (Tecla); devolve a largura.
fn tecla_larg(k: &Kit, s: &str) -> f32 { (k.largura(s, T_LEGENDA + 1.0, true) + 14.0).max(26.0) }
fn tecla(k: &mut Kit, x: f32, y: f32, s: &str) -> f32 {
    let c = k.c;
    let w = tecla_larg(k, s);
    let r = ret(x, y, w, 26.0);
    if k.visivel(r) {
        let rr = c.raio_pequeno + 1.0;
        k.t.caixa(r, rr, c.superficie_alta);
        k.t.borda(r, rr, c.linha_forte);
        k.t.caixa(ret(r.x + 1.0, r.baixo() - 3.0, r.w - 2.0, 2.0), 1.0, c.linha_forte);
        k.texto(s, T_LEGENDA + 1.0, true, c.texto, ret(r.x, r.y - 1.0, r.w, r.h), Al::Meio);
    }
    w
}
/// Teclas com “+” entre elas, terminando em `dir`.
fn combinacao(k: &mut Kit, dir: f32, y: f32, ts: &[String]) {
    let mais = k.largura("+", T_CORPO, false);
    let total: f32 = ts.iter().map(|s| tecla_larg(k, s)).sum::<f32>() + (ts.len().saturating_sub(1)) as f32 * (mais + 8.0);
    let mut x = dir - total;
    let c3 = k.c.texto3;
    for (i, s) in ts.iter().enumerate() {
        if i > 0 { k.texto("+", T_CORPO, false, c3, ret(x + 4.0, y, mais, 26.0), Al::Esq); x += mais + 8.0 }
        x += tecla(k, x, y, s);
    }
}
fn de_apps() -> std::path::PathBuf {
    let c = std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::Path::new(&std::env::var_os("HOME").unwrap_or_default()).join(".config"));
    c.join("simba/atalhos-globais.json")
}
fn norm(s: &str) -> String { crate::apps::simples(s) }

impl Pagina for Atalhos {
    fn subtitulo(&self) -> String { t("Todos os atalhos ativos agora (do sistema e os seus). Para mudar, edite ~/.config/compositor/bindings.lua.") }
    fn desenhar(&mut self, k: &mut Kit) {
        let c = k.c;
        let todos: Vec<(String, String)> = self.lista.pronta().map(|x| serde_json::from_str::<serde_json::Value>(&x.1).unwrap_or_default()).unwrap_or_default()
            .as_array().into_iter().flatten().map(|a| (a["teclas"].as_str().unwrap_or("").to_string(), a["acao"].as_str().unwrap_or("").to_string())).collect();
        let total = todos.len();
        let f = norm(&self.filtro);
        let f = f.trim();
        let lista: Vec<&(String, String)> = todos.iter().filter(|a| !a.1.is_empty()).filter(|a| f.is_empty() || norm(&format!("{} {}", a.0, a.1)).contains(f)).collect();

        k.cartao("fixos", |k| {
            let a = k.linha_area(MONITOR_MULTIPLE, &t("Projetar (modo de exibição)"), &t("Novo: substitui “Pseudo-janela”, que era o padrão do sistema nesta tecla"), 90.0);
            combinacao(k, a.dir(), a.y + (a.h - 26.0) / 2.0, &[t("Super"), "P".into()]);
            let a = k.linha_area(COG, &t("Configurações"), &t("Pelo menu de aplicativos (Super+Espaço) ou clique direito na área de trabalho"), 130.0);
            combinacao(k, a.dir(), a.y + (a.h - 26.0) / 2.0, &[t("Super"), t("Espaço")]);
        });

        // atalhos globais que a pessoa deixou os apps usarem (escritos pelo simba-portal)
        let arq = de_apps();
        let g: serde_json::Value = std::fs::read_to_string(&arq).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let apps: Vec<(&String, &serde_json::Value)> = g.as_object().into_iter().flatten().collect();
        if !apps.is_empty() {
            k.secao(&t("Atalhos de apps"));
            let mut tirar = None;
            k.cartao("atalhos-apps", |k| for (app, l) in &apps {
                let d: Vec<String> = l.as_object().into_iter().flatten().filter(|(_, a)| a["teclas"].as_str().is_some_and(|s| !s.is_empty()))
                    .map(|(id, a)| format!("{}: {}", a["descricao"].as_str().filter(|s| !s.is_empty()).unwrap_or(id), crate::config::nomes_das_teclas(a["teclas"].as_str().unwrap_or("")).join("+"))).collect();
                let d = if d.is_empty() { t("Sem teclas") } else { d.join(" · ") };
                if k.linha(KEYBOARD_OUTLINE, &crate::escolher::nome_do_app(app), &d, Controle::Botao(&t("Perguntar de novo"), Tipo::Normal)) == Resposta::Clicou { tirar = Some(app.to_string()) }
            });
            if let Some(a) = tirar {
                let mut g = g.clone();
                if let Some(o) = g.as_object_mut() { o.remove(&a); }
                let _ = std::fs::write(&arq, g.to_string());
            }
        }

        // título com o filtro à direita
        k.espaco(10.0);
        let r = k.reservar(44.0);
        k.texto(&t("Todos os atalhos"), T_SUBTITULO, true, c.texto, ret(r.x + 2.0, r.y, r.w, 22.0), Al::Esq);
        k.texto(&format!("{} {} {}", lista.len(), t("de"), total), T_LEGENDA + 1.0, false, c.texto3, ret(r.x + 2.0, r.y + 22.0, r.w, 18.0), Al::Esq);
        let campo = ret(r.dir() - 280.0, r.y + 4.0, 280.0, 34.0);
        k.campo_com("filtro-atalhos", campo, &mut self.filtro, &t("Filtrar: terminal, captura, Super+…"), false, MAGNIFY);
        k.espaco(8.0);

        if lista.is_empty() { return }
        k.cartao("lista", |k| {
            for (i, a) in lista.iter().enumerate() {
                let r = k.reservar(44.0);
                if !k.visivel(r) { continue }
                if i > 0 { k.t.caixa(ret(r.x + 16.0, r.y, r.w - 32.0, 1.0), 0.0, c.linha) }
                let ts = teclas(&a.0);
                k.texto(&a.1, T_CORPO, false, c.texto, ret(r.x + 16.0, r.y, r.w * 0.55, r.h), Al::Esq);
                combinacao(k, r.dir() - 16.0, r.y + 9.0, &ts);
            }
        });
    }
}
