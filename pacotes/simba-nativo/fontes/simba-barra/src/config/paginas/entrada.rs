//! Teclado, mouse e touchpad. As opções do compositor valem na hora (`simbactl eval`), ficam em
//! preferencias.json → "compositor" e nos blocos gerenciados de looknfeel.lua e input.lua, tudo pelo `janelas::compositor`.
use super::{janelas::compositor, *};
use serde_json::{json, Map, Value};
use std::time::{Duration, Instant};

const AJUDANTE: &str = "/usr/share/simba-apps/configuracoes/ajudante";

pub fn nova() -> Box<dyn Pagina> {
    Box::new(Entrada {
        valores: Map::new(), ler: Tarefa::nova(compositor::ler), ler_em: None,
        layouts: Tarefa::nova(|| lista(&[AJUDANTE, "layouts"])), variantes: Tarefa::vazia(), variantes_de: String::new(),
        touchpad: Tarefa::nova(touchpad), tp_desligado: None, tp_mudar: Tarefa::vazia(),
        teste: String::new(), aberta: None, busca: String::new(),
    })
}
struct Entrada {
    valores: Map<String, Value>, ler: Tarefa<Map<String, Value>>, ler_em: Option<Instant>,
    layouts: Tarefa<Vec<(String, String)>>, variantes: Tarefa<Vec<(String, String)>>, variantes_de: String,
    touchpad: Tarefa<(bool, bool)>, tp_desligado: Option<bool>, tp_mudar: Tarefa<(i32, String)>,
    teste: String, aberta: Option<&'static str>, busca: String,
}

fn lista(cmd: &[&str]) -> Vec<(String, String)> {
    serde_json::from_str::<Value>(&crate::dados::saida(cmd)).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default().iter()
        .map(|o| (o["valor"].as_str().unwrap_or("").to_string(), o["rotulo"].as_str().unwrap_or("").to_string())).collect()
}
fn touchpad() -> (bool, bool) {
    let tem = std::process::Command::new("simba-hw-touchpad").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success());
    (tem, crate::dados::estado().join("simba/toggles/compositor/touchpad-disabled-name").exists())
}

impl Entrada {
    fn v(&self, k: &str) -> Option<&Value> { self.valores.get(k).filter(|v| !v.is_null()) }
    fn b(&self, k: &str, p: bool) -> bool { self.v(k).map_or(p, |v| v.as_bool().unwrap_or_else(|| v.as_f64().unwrap_or(0.0) != 0.0)) }
    fn f(&self, k: &str, p: f64) -> f64 { self.v(k).and_then(Value::as_f64).unwrap_or(p) }
    fn s(&self, k: &str, p: &str) -> String { self.v(k).map_or(p.to_string(), |v| v.as_str().map(String::from).unwrap_or_else(|| v.to_string())) }
    /// Muda uma opção: na hora, lembrada e gravada (Compositor.definir).
    fn definir(&mut self, chave: &str, v: Value) {
        self.valores.insert(chave.into(), v.clone());
        compositor::definir(chave, v);
    }
    /// Esquece os valores do app: volta o do usuário/Simba (Compositor.restaurar).
    fn restaurar(&mut self) {
        gravar_pref("gestos", json!(false));
        compositor::restaurar(compositor::ENTRADA);
        self.ler_em = Some(Instant::now() + Duration::from_millis(1600));
    }
    /// Escolha numa lista longa (layouts, variantes): botão que abre uma busca com os resultados embaixo.
    fn escolher(&mut self, k: &mut Kit, id: &'static str, area: Ret, opcoes: &[(String, String)], atual: &str) -> Option<String> {
        let c = k.c;
        let aberta = self.aberta == Some(id);
        let r = ret(area.x, area.y + (area.h - 32.0) / 2.0, area.w, 32.0);
        let rr = c.raio_pequeno + 1.0;
        k.t.caixa(r, rr, if aberta || k.sobre(r) { c.superficie_max } else { c.superficie_alta });
        k.t.borda(r, rr, if aberta { c.realce } else { c.linha });
        let rotulo = opcoes.iter().find(|o| o.0 == atual).map_or(if atual.is_empty() { "—".to_string() } else { atual.to_string() }, |o| o.1.clone());
        k.texto(&rotulo, T_CORPO, false, c.texto, ret(r.x + 12.0, r.y, r.w - 40.0, r.h), Al::Esq);
        k.glifo(if aberta { CHEVRON_UP } else { CHEVRON_DOWN }, 16.0, c.texto3, ret(r.dir() - 30.0, r.y, 24.0, r.h));
        if k.clicou(r) {
            self.aberta = if aberta { None } else { Some(id) };
            self.busca.clear();
            k.m.foco = if aberta { None } else { Some(format!("busca-{id}")) };
        }
        if !aberta { return None }
        let (x0, w0) = (k.x, k.w);
        (k.x, k.w) = (x0 + 64.0, w0 - 78.0);
        let r = k.reservar(36.0);
        let mut busca = std::mem::take(&mut self.busca);
        k.campo(&format!("busca-{id}"), ret(r.x, r.y, r.w, 34.0), &mut busca, &t("Procurar…"), false);
        let q = crate::apps::simples(busca.trim());
        self.busca = busca;
        k.espaco(4.0);
        let achadas: Vec<&(String, String)> = opcoes.iter().filter(|o| q.is_empty() || crate::apps::simples(&o.1).contains(&q) || crate::apps::simples(&o.0).contains(&q)).take(10).collect();
        let mut res = None;
        for (v, rot) in achadas {
            let r = k.reservar(32.0);
            let sel = v == atual;
            if sel { k.t.caixa(r, c.raio_pequeno, c.selecao) } else if k.sobre(r) { k.t.caixa(r, c.raio_pequeno, c.hover) }
            k.texto(rot, T_CORPO, sel, c.texto, ret(r.x + 10.0, r.y, r.w - 80.0, r.h), Al::Esq);
            k.texto(v, T_LEGENDA + 1.0, false, c.texto3, ret(r.dir() - 70.0, r.y, 60.0, r.h), Al::Dir);
            if k.clicou(r) { res = Some(v.clone()) }
        }
        k.espaco(8.0);
        (k.x, k.w) = (x0, w0);
        if res.is_some() { self.aberta = None; k.m.foco = None }
        res
    }
}

impl Pagina for Entrada {
    fn subtitulo(&self) -> String { t("Vale na hora e fica salvo num bloco no fim de ~/.config/compositor/input.lua (suas linhas continuam lá).") }
    fn desenhar(&mut self, k: &mut Kit) {
        let c = k.c;
        // ── tarefas ──
        if let Some(v) = self.ler.pronta() { self.valores = std::mem::take(v); self.ler = Tarefa::vazia() }
        if self.ler_em.is_some_and(|i| Instant::now() >= i) && !self.ler.rodando() { self.ler_em = None; self.ler = Tarefa::nova(compositor::ler) }
        if self.ler_em.is_some() { k.atualizar_em(200) }
        if let Some(&mut (tem, desl)) = self.touchpad.pronta() { if self.tp_desligado.is_none() || !tem { self.tp_desligado = Some(desl) } }
        if self.tp_mudar.pronta().is_some() { self.tp_mudar = Tarefa::vazia() }
        let layout = self.s("input:kb_layout", "us").split(',').next().unwrap_or("us").to_string();
        if self.variantes_de != layout && !self.valores.is_empty() {
            self.variantes_de = layout.clone();
            let l = layout.clone();
            self.variantes = Tarefa::nova(move || lista(&[AJUDANTE, "variantes", &l]));
        }

        let erro = compositor::erro();
        if !erro.is_empty() { k.aviso(ALERT, &(t("O compositor recusou um ajuste: ") + &erro), c.perigo) }

        // ── teclado ──
        k.espaco(-8.0);
        k.secao(&t("Teclado"));
        let layouts = self.layouts.pronta().cloned().unwrap_or_default();
        let variantes = self.variantes.pronta().cloned().unwrap_or_default();
        k.cartao("teclado", |k| {
            let todos = self.s("input:kb_layout", "");
            let desc = if todos.contains(',') { t("Vários layouts configurados: ") + &todos } else { t("ABNT2 = Portuguese (Brazil)") };
            let a = k.linha_area(KEYBOARD, &t("Layout do teclado"), &desc, 280.0);
            if let Some(x) = self.escolher(k, "layout", a, &layouts, &layout) {
                self.definir("input:kb_layout", json!(x));
                self.definir("input:kb_variant", json!(""));
                k.confirmar(&(t("Layout: ") + &x), KEYBOARD);
            }
            let var = self.s("input:kb_variant", "").split(',').next().unwrap_or("").to_string();
            let a = k.linha_area(KEYBOARD_VARIANT, &t("Variante"), "", 280.0);
            if let Some(x) = self.escolher(k, "variante", a, &variantes, &var) { self.definir("input:kb_variant", json!(x)) }
            let ops = self.s("input:kb_options", "");
            let desc = if ops.is_empty() { t("Liga as maiúsculas") } else if ops.contains("compose:caps") { t("Vira a tecla Compose (acentos e símbolos); maiúsculas com as duas Shift") } else { t("Opções: ") + &ops };
            let valores = ["", "compose:caps,shift:both_capslock_cancel"];
            let nomes = [t("Maiúsculas"), t("Compose")];
            let refs: Vec<&str> = nomes.iter().map(String::as_str).collect();
            let i = valores.iter().position(|v| *v == ops).unwrap_or(usize::MAX);
            if let Resposta::Escolheu(n) = k.linha(FORMAT_LETTER_CASE, &t("Tecla Caps Lock"), &desc, Controle::Segmentado(&refs, i)) { self.definir("input:kb_options", json!(valores[n])) }
            if let Resposta::Soltou(x) = k.linha(SPEEDOMETER, &t("Velocidade de repetição"), &t("Quantas vezes por segundo uma tecla segurada se repete"), Controle::Deslizante { valor: self.f("input:repeat_rate", 40.0) as f32, de: 10.0, ate: 80.0, passo: 1.0, sufixo: "/s" }) {
                self.definir("input:repeat_rate", json!(x.round() as i64))
            }
            if let Resposta::Soltou(x) = k.linha(TIMER, &t("Atraso antes de repetir"), "", Controle::Deslizante { valor: self.f("input:repeat_delay", 250.0) as f32, de: 150.0, ate: 800.0, passo: 25.0, sufixo: " ms" }) {
                self.definir("input:repeat_delay", json!(x.round() as i64))
            }
            if let Resposta::Ligou(x) = k.linha(CPU64_BIT, &t("Num Lock ligado ao entrar"), "", Controle::Interruptor(self.b("input:numlock_by_default", true))) { self.definir("input:numlock_by_default", json!(x)) }
            let a = k.linha_area(FORMAT_TEXT, &t("Testar"), &t("Digite aqui para conferir o layout e a repetição"), 280.0);
            k.campo("teste-teclado", ret(a.x, a.y + (a.h - 34.0) / 2.0, a.w, 34.0), &mut self.teste, &t("çãé ~ ´ ` ^ ? / | \\"), false);
        });

        // ── mouse ──
        k.secao(&t("Mouse"));
        k.cartao("mouse", |k| {
            if let Resposta::Soltou(x) = k.linha(CURSOR_DEFAULT, &t("Velocidade do ponteiro"), &t("Vale para mouse e touchpad · 0 = padrão"), Controle::Deslizante { valor: self.f("input:sensitivity", 0.0) as f32, de: -1.0, ate: 1.0, passo: 0.05, sufixo: "" }) {
                self.definir("input:sensitivity", json!((x as f64 * 100.0).round() / 100.0))
            }
            let nomes = [t("Adaptativa"), t("Sem aceleração")];
            let refs: Vec<&str> = nomes.iter().map(String::as_str).collect();
            let i = if self.s("input:accel_profile", "") == "flat" { 1 } else { 0 };
            if let Resposta::Escolheu(n) = k.linha(SPEEDOMETER_MEDIUM, &t("Aceleração do ponteiro"), &t("Sem aceleração = movimento 1:1, preferido para jogos"), Controle::Segmentado(&refs, i)) {
                self.definir("input:accel_profile", json!(["adaptive", "flat"][n]))
            }
            if let Resposta::Ligou(x) = k.linha(SWAP_VERTICAL, &t("Rolagem natural"), &t("O conteúdo acompanha o dedo, como no celular"), Controle::Interruptor(self.b("input:natural_scroll", false))) { self.definir("input:natural_scroll", json!(x)) }
            if let Resposta::Soltou(x) = k.linha(MOUSE, &t("Velocidade da rolagem"), "", Controle::Deslizante { valor: self.f("input:scroll_factor", 1.0) as f32, de: 0.2, ate: 3.0, passo: 0.1, sufixo: "×" }) {
                self.definir("input:scroll_factor", json!((x as f64 * 10.0).round() / 10.0))
            }
            if let Resposta::Ligou(x) = k.linha(SWAP_HORIZONTAL, &t("Modo canhoto"), &t("Troca o botão esquerdo pelo direito"), Controle::Interruptor(self.b("input:left_handed", false))) { self.definir("input:left_handed", json!(x)) }
            if let Resposta::Ligou(x) = k.linha(CURSOR_POINTER, &t("Foco segue o mouse"), &t("A janela sob o cursor recebe o teclado sem clicar. Desligado (como no Windows), a janela clicada vem para a frente de todas"), Controle::Interruptor(self.f("input:follow_mouse", 1.0) == 1.0)) {
                self.definir("input:follow_mouse", json!(if x { 1 } else { 0 }))
            }
        });

        // ── touchpad ──
        if self.touchpad.valor.is_some_and(|v| v.0) {
            k.secao(&t("Touchpad"));
            k.cartao("touchpad", |k| {
                let desl = self.tp_desligado.unwrap_or(false);
                if let Resposta::Ligou(x) = k.linha(GESTURE_TAP, &t("Touchpad"), &t(if desl { "Desligado (útil com mouse)" } else { "Ligado" }), Controle::Interruptor(!desl)) {
                    self.tp_mudar = rodar(&["simba-toggle-touchpad", if x { "on" } else { "off" }]);
                    self.tp_desligado = Some(!x);
                }
                k.proxima("touchpadNatural");
                if let Resposta::Ligou(x) = k.linha(SWAP_VERTICAL, &t("Rolagem natural"), "", Controle::Interruptor(self.b("input:touchpad:natural_scroll", false))) { self.definir("input:touchpad:natural_scroll", json!(x)) }
                if let Resposta::Ligou(x) = k.linha(GESTURE_TAP, &t("Tocar para clicar"), "", Controle::Interruptor(self.b("input:touchpad:tap-to-click", true))) { self.definir("input:touchpad:tap-to-click", json!(x)) }
                if let Resposta::Ligou(x) = k.linha(GESTURE_TWO_TAP, &t("Clique com dois dedos = botão direito"), &t("Desligado, o botão direito é o canto inferior direito"), Controle::Interruptor(self.b("input:touchpad:clickfinger_behavior", true))) { self.definir("input:touchpad:clickfinger_behavior", json!(x)) }
                if let Resposta::Ligou(x) = k.linha(KEYBOARD_OUTLINE, &t("Desativar enquanto digita"), "", Controle::Interruptor(self.b("input:touchpad:disable_while_typing", true))) { self.definir("input:touchpad:disable_while_typing", json!(x)) }
                k.proxima("touchpadRolagem");
                if let Resposta::Soltou(x) = k.linha(GESTURE_SWIPE, &t("Velocidade da rolagem"), "", Controle::Deslizante { valor: self.f("input:touchpad:scroll_factor", 0.4) as f32, de: 0.1, ate: 2.0, passo: 0.05, sufixo: "×" }) {
                    self.definir("input:touchpad:scroll_factor", json!((x as f64 * 100.0).round() / 100.0))
                }
                if let Resposta::Ligou(x) = k.linha(DRAG_VARIANT, &t("Arrastar com três dedos"), &t("Move janelas e seleciona texto sem segurar o clique"), Controle::Interruptor(self.f("input:touchpad:drag_3fg", 0.0) > 0.0)) {
                    self.definir("input:touchpad:drag_3fg", json!(if x { 1 } else { 0 }))
                }
                if let Resposta::Ligou(x) = k.linha(GESTURE_SWIPE_HORIZONTAL, &t("Trocar de área de trabalho com três dedos"), &t("Deslize para os lados"), Controle::Interruptor(pref("gestos").as_bool().unwrap_or(false))) {
                    gravar_pref("gestos", json!(x));
                    compositor::gravar();
                }
            });
        }

        k.espaco(6.0);
        let rot = t("Restaurar padrões");
        let w = k.largura(&rot, T_CORPO, true) + 56.0;
        let r = k.reservar(36.0);
        if k.botao_em(ret(r.dir() - w, r.y + 2.0, w, 32.0), &rot, BACKUP_RESTORE, Tipo::Normal) {
            self.restaurar();
            k.confirmar(&t("Entrada restaurada"), BACKUP_RESTORE);
        }
    }
}
