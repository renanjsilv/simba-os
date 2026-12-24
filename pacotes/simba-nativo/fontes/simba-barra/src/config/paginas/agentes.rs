//! Agentes de IA: a ordem de uso, quais estão ligados, o login de cada um,
//! o modelo e a troca automática quando o limite acaba (comando `agentes`).
use super::*;
use serde_json::Value;
use std::{collections::{HashMap, HashSet}, time::{Duration, Instant}};

const BIN: &str = "agentes";

pub fn nova() -> Box<dyn Pagina> {
    Box::new(Agentes { s: Value::Null, ler: Tarefa::nova(ler), ultimo: Instant::now(), modelos: Tarefa::nova(|| json_de(&[BIN, "modelos"])), acoes: vec![], instalando: HashSet::new() })
}
struct Agentes { s: Value, ler: Tarefa<Value>, ultimo: Instant, modelos: Tarefa<Value>, acoes: Vec<Tarefa<(i32, String)>>, instalando: HashSet<String> }
fn json_de(cmd: &[&str]) -> Value { serde_json::from_str(&crate::dados::saida(cmd)).unwrap_or(Value::Null) }
fn ler() -> Value { json_de(&[BIN, "estado"]) }
fn pct(x: &Value) -> String { format!("{}%", (x.as_f64().unwrap_or(0.0) * 100.0).round()) }
fn descricao(a: &Value) -> String {
    if a["conectado"] == Value::Bool(false) { return t("Sem conta conectada — clique em Entrar") }
    let mut p = vec![];
    if let Some(s) = a["esgotadoTexto"].as_str().filter(|s| !s.is_empty()) { p.push(t("Sem limite até ") + s) }
    if !a["uso"]["sessao"].is_null() { p.push(t("Sessão ") + &pct(&a["uso"]["sessao"])) }
    if !a["uso"]["semana"].is_null() { p.push(t("Semana ") + &pct(&a["uso"]["semana"])) }
    if a["conectado"].is_null() { p.push(t("Login não verificável — ligue só se já entrou nele")) }
    if p.is_empty() { t("Conectado") } else { p.join(" · ") }
}
fn botao_on(k: &mut Kit, r: Ret, texto: &str, g: char, tipo: Tipo, ativo: bool) -> bool {
    k.botao_se(r, texto, g, tipo, ativo, false)
}
fn lb(k: &Kit, s: &str) -> f32 { k.largura(s, T_CORPO, true) + 32.0 }

impl Agentes {
    fn rodar(&mut self, args: &[&str]) { let mut a = vec![BIN]; a.extend(args); self.acoes.push(rodar(&a)) }
}

impl Pagina for Agentes {
    fn subtitulo(&self) -> String { t("Use vários agentes em sequência: quando o limite de um acaba, o próximo continua o trabalho com o contexto, sem você reconfigurar nada.") }
    fn desenhar(&mut self, k: &mut Kit) {
        let c = k.c;
        if let Some(v) = self.ler.pronta() {
            if v.is_object() {
                self.s = v.clone();
                for a in self.s["agentes"].as_array().into_iter().flatten() {
                    if a["instalado"].as_bool().unwrap_or(false) || !a["instalando"].as_bool().unwrap_or(false) { if let Some(id) = a["id"].as_str() { self.instalando.remove(id); } }
                }
            }
            self.ler = Tarefa::vazia();
            self.ultimo = Instant::now();
        }
        let n = self.acoes.len();
        self.acoes.retain_mut(|a| a.pronta().is_none());
        if self.acoes.len() < n { self.ultimo = Instant::now() - Duration::from_secs(60) }
        let agentes: Vec<Value> = self.s["agentes"].as_array().cloned().unwrap_or_default();
        let algum = agentes.iter().any(|a| a["instalando"].as_bool().unwrap_or(false)) || !self.instalando.is_empty();
        if !self.ler.rodando() && self.ultimo.elapsed() >= Duration::from_millis(if algum { 1500 } else { 5000 }) { self.ler = Tarefa::nova(ler) }
        k.atualizar_em(500);
        let catalogo: HashMap<String, Vec<Value>> = self.modelos.pronta().and_then(|m| m.as_object().cloned()).unwrap_or_default().into_iter().filter_map(|(k, v)| Some((k, v.as_array()?.clone()))).collect();
        let instalados: Vec<Value> = agentes.iter().filter(|a| a["instalado"].as_bool().unwrap_or(false)).cloned().collect();
        let disponiveis: Vec<Value> = agentes.iter().filter(|a| !a["instalado"].as_bool().unwrap_or(false) && a["instalavel"].as_bool().unwrap_or(false)).cloned().collect();

        k.cartao("abrir", |k| {
            if k.linha(ROBOT, &t("Abrir o agente"), &t("Super+Shift+Ctrl+A ou “Agentes de IA” na barra · começa pelo primeiro ligado que ainda tem limite"), Controle::Botao(&t("Abrir"), Tipo::Primario)) == Resposta::Clicou { soltar(&["simba-agentes"]) }
        });

        // ── ordem ──
        k.secao_desc(&t("Ordem de uso"), &t("Quando o limite de um acaba, passa para o próximo ligado. Para trocar, o agente precisa estar com a conta conectada."));
        k.cartao("ordem", |k| for (i, a) in instalados.iter().enumerate() {
            let id = a["id"].as_str().unwrap_or("").to_string();
            let entrar = a["conectado"] != Value::Bool(true);
            let apagar = a["instalavel"].as_bool().unwrap_or(false);
            let rot_entrar = t("Entrar");
            let we = if entrar { lb(k, &rot_entrar) + 8.0 } else { 0.0 };
            let w = 36.0 + 4.0 + 36.0 + 8.0 + we + 44.0 + if apagar { 8.0 + 36.0 } else { 0.0 };
            let ar = k.linha_area(ROBOT, &format!("{}. {}", i + 1, a["nome"].as_str().unwrap_or("")), &descricao(a), w);
            let y = ar.y + (ar.h - 32.0) / 2.0;
            let mut x = ar.x;
            let mut mover = 0i32;
            if botao_on(k, ret(x, y, 36.0, 32.0), "", CHEVRON_UP, Tipo::Fantasma, i > 0) { mover = -1 }
            x += 40.0;
            if botao_on(k, ret(x, y, 36.0, 32.0), "", CHEVRON_DOWN, Tipo::Fantasma, i + 1 < instalados.len()) { mover = 1 }
            x += 44.0;
            if mover != 0 {
                let mut ids: Vec<String> = instalados.iter().filter_map(|a| a["id"].as_str().map(String::from)).collect();
                ids.swap(i, (i as i32 + mover) as usize);
                let mut args = vec!["ordem"];
                args.extend(ids.iter().map(String::as_str));
                self.rodar(&args);
            }
            if entrar { if k.botao_em(ret(x, y, we - 8.0, 32.0), &rot_entrar, '\0', Tipo::Normal) { self.rodar(&["entrar", &id]) } x += we }
            if let Some(v) = k.interruptor(ret(x, ar.y + (ar.h - 22.0) / 2.0, 44.0, 22.0), a["ativo"].as_bool().unwrap_or(false)) { self.rodar(&["ativar", &id, if v { "1" } else { "0" }]) }
            x += 52.0;
            if apagar && k.botao_em(ret(x, y, 36.0, 32.0), "", DELETE_OUTLINE, Tipo::Fantasma) { self.rodar(&["remover", &id]) }
            // modelo
            let lista: Vec<Value> = catalogo.get(&id).cloned().unwrap_or_else(|| a["modelos"].as_array().cloned().unwrap_or_default());
            let modelo = a["modelo"].as_str().unwrap_or("").to_string();
            let mut valores = vec![String::new()];
            let mut rotulos = vec![t("Padrão do agente")];
            for o in &lista {
                let Some(v) = o["valor"].as_str().filter(|v| !v.is_empty()) else { continue };
                valores.push(v.into());
                rotulos.push(o["rotulo"].as_str().filter(|r| !r.is_empty()).unwrap_or(v).into());
            }
            if !modelo.is_empty() && !valores.contains(&modelo) { valores.push(modelo.clone()); rotulos.push(modelo.clone()) }
            let r = k.reservar(40.0);
            k.texto(&t("Modelo"), T_CORPO, false, c.texto2, ret(r.x + 64.0, r.y, r.w - 360.0, 36.0), Al::Esq);
            let atual = valores.iter().position(|v| *v == modelo).unwrap_or(0);
            if let Some(n) = k.selecao_em(&format!("modelo/{id}"), ret(r.dir() - 14.0 - 280.0, r.y + 2.0, 280.0, 32.0), &rotulos, atual) { let v = valores[n].clone(); self.rodar(&["modelo", &id, &v]) }
            k.espaco(8.0);
            if i + 1 < instalados.len() { k.divisoria() }
        });

        // ── instalar ──
        if !disponiveis.is_empty() {
            k.secao_desc(&t("Instalar outros agentes"), &t("Baixe com um clique, sem precisar de comandos no terminal."));
            k.cartao("instalar", |k| for a in &disponiveis {
                let id = a["id"].as_str().unwrap_or("").to_string();
                let andamento = a["instalando"].as_bool().unwrap_or(false) || self.instalando.contains(&id);
                let rot = t("Instalar");
                let w = lb(k, &rot);
                let ar = k.linha_area(ROBOT, a["nome"].as_str().unwrap_or(""), a["sobre"].as_str().filter(|s| !s.is_empty()).unwrap_or(&t("Disponível para instalar")), w);
                if k.botao_se(ret(ar.x, ar.y + (ar.h - 32.0) / 2.0, w, 32.0), &rot, '\0', Tipo::Primario, true, andamento) {
                    self.instalando.insert(id.clone());
                    soltar(&[BIN, "instalar", &id]);
                    self.ultimo = Instant::now() - Duration::from_secs(60);
                }
            });
        }

        // ── troca automática ──
        k.secao(&t("Troca automática"));
        let troca = self.s["trocaAutomatica"].as_bool().unwrap_or(false);
        let esperar = self.s["esperar"].as_f64().unwrap_or(8.0) as f32;
        k.cartao("troca", |k| {
            if let Resposta::Ligou(x) = k.linha(SWAP_VERTICAL, &t("Trocar de agente quando o limite acabar"), &t("Leva o contexto: pedido, conversa, comandos e estado do Git vão para o próximo agente"), Controle::Interruptor(troca)) {
                self.s["trocaAutomatica"] = Value::Bool(x);
                self.rodar(&["opcao", "trocaAutomatica", if x { "true" } else { "false" }]);
            }
            if let Resposta::Soltou(v) = k.linha(TIMER, &t("Esperar antes de trocar"), &t("Tempo para cancelar com Esc, caso não seja o limite de verdade · 0 troca na hora"), Controle::Deslizante { valor: esperar, de: 0.0, ate: 30.0, passo: 1.0, sufixo: " s" }) {
                self.s["esperar"] = serde_json::json!(v.round());
                self.rodar(&["opcao", "esperar", &(v.round() as i64).to_string()]);
            }
        });
    }
}
