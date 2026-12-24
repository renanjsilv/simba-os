//! Impressoras e scanners: lista do CUPS (bin/impressoras), padrão, página de teste e fila;
//! adicionar/remover fica com o system-config-printer.
use super::*;
use serde_json::Value;
use std::time::Instant;

const BIN: &str = "/usr/share/simba-apps/configuracoes/impressoras";

pub fn nova() -> Box<dyn Pagina> { Box::new(Impressoras { s: None, lendo: rodar(&[BIN, "estado"]), quando: Instant::now(), acao: Tarefa::vazia() }) }
struct Impressoras { s: Option<Value>, lendo: Tarefa<(i32, String)>, quando: Instant, acao: Tarefa<(i32, String, String, String)> }

fn codigo(cmd: &[&str]) -> i32 {
    std::process::Command::new(cmd[0]).args(&cmd[1..]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().ok().and_then(|s| s.code()).unwrap_or(-1)
}
fn nome_estado(e: &str) -> String {
    match e { "idle" => t("Pronta"), "printing" => t("Imprimindo"), "disabled" => t("Pausada"), "stopped" => t("Parada"), _ => e.into() }
}
/// Botão que pode estar desligado (fica a 40%).
pub(super) fn botao_ou_apagado(k: &mut Kit, r: Ret, texto: &str, tipo: Tipo, ligado: bool) -> bool {
    if ligado { return k.botao_em(r, texto, '\0', tipo) }
    let c = k.c;
    let rr = c.raio_pequeno + 1.0;
    let fundo = c.superficie_alta.mistura(c.superficie, 0.6);
    k.t.caixa(r, rr, fundo);
    k.t.borda(r, rr, c.linha.alfa(0.05));
    k.texto(texto, T_CORPO, false, c.texto.mistura(c.superficie, 0.6), r, Al::Meio);
    false
}

impl Pagina for Impressoras {
    fn subtitulo(&self) -> String { t("Impressoras na rede e por USB costumam ser encontradas sozinhas. Se a sua não aparecer, use “Adicionar impressora”.") }
    fn desenhar(&mut self, k: &mut Kit) {
        if let Some((_, o)) = self.lendo.pronta() {
            if let Ok(v) = serde_json::from_str::<Value>(o) { self.s = Some(v) }
            self.lendo = Tarefa::vazia();
        }
        if !self.lendo.rodando() && self.quando.elapsed().as_millis() >= 6000 { self.lendo = rodar(&[BIN, "estado"]); self.quando = Instant::now() }
        k.atualizar_em(6000u64.saturating_sub(self.quando.elapsed().as_millis() as u64).max(50));
        if let Some((cod, oque, nome, desc)) = self.acao.pronta().cloned() {
            self.acao = Tarefa::vazia();
            if oque == "padrao" {
                if cod == 0 { k.confirmar(&format!("{}{desc}", t("Impressora padrão: ")), PRINTER) }
                let _ = nome;
                self.lendo = rodar(&[BIN, "estado"]); self.quando = Instant::now();
            } else {
                k.confirmar(&if cod == 0 { t("Página de teste enviada") } else { t("Não foi possível imprimir") }, PRINTER);
            }
        }
        let c = k.c;
        let s = self.s.clone();
        if s.as_ref().is_some_and(|s| !s["cups"].as_bool().unwrap_or(false)) {
            k.aviso(ALERT, &t("O serviço de impressão (CUPS) está desligado. Rode o instalador do Simba OS (usuario-comum.sh) para ligá-lo."), c.aviso);
        }
        let scanner = s.as_ref().is_some_and(|s| s["scanner"].as_bool().unwrap_or(false));
        k.cartao("acoes", |k| {
            if k.linha(PLUS_CIRCLE, &t("Adicionar impressora"), &t("Procura impressoras na rede e no USB · pede a senha de administrador"), Controle::Botao(&t("Adicionar"), Tipo::Primario)) == Resposta::Clicou {
                soltar(&["system-config-printer"])
            }
            let txt = t("Digitalizar");
            let w = k.largura(&txt, T_CORPO, true) + 30.0;
            let desc = if scanner { t("Abre o Digitalizador de Documentos") } else { t("Instale o Digitalizador com o instalador do Simba OS") };
            let a = k.linha_area(SCANNER, &t("Digitalizar documento"), &desc, w);
            if botao_ou_apagado(k, ret_meio(a, w, 32.0), &txt, Tipo::Normal, scanner) { soltar(&["simple-scan"]) }
        });

        let lista: Vec<Value> = s.as_ref().and_then(|s| s["impressoras"].as_array().cloned()).unwrap_or_default();
        k.secao_desc(&t("Impressoras"), &if s.is_some() && lista.is_empty() { t("Nenhuma impressora configurada ainda.") } else { String::new() });
        if !lista.is_empty() {
            k.cartao("impressoras", |k| {
                for p in &lista {
                    let nome = p["nome"].as_str().unwrap_or("").to_string();
                    let desc = p["descricao"].as_str().unwrap_or(&nome).to_string();
                    let padrao = p["padrao"].as_bool().unwrap_or(false);
                    let (tp, tt, tf) = (t("Tornar padrão"), t("Página de teste"), t("Fila"));
                    let lw = |k: &Kit, s: &str| k.largura(s, T_CORPO, true) + 22.0;
                    let (wp, wt, wf) = (if padrao { 0.0 } else { lw(k, &tp) }, lw(k, &tt), lw(k, &tf));
                    let titulo = format!("{desc}{}", if padrao { t("  · padrão") } else { String::new() });
                    let a = k.linha_area(PRINTER, &titulo, &nome_estado(p["estado"].as_str().unwrap_or("")), wp + wt + wf + 16.0);
                    let y = a.y + (a.h - 28.0) / 2.0;
                    let mut x = a.x;
                    if !padrao {
                        if k.botao_em(ret(x, y, wp, 28.0), &tp, '\0', Tipo::Fantasma) && !self.acao.rodando() {
                            let (n, d) = (nome.clone(), desc.clone());
                            self.acao = Tarefa::nova(move || (codigo(&[BIN, "padrao", &n]), "padrao".into(), n, d));
                        }
                        x += wp + 8.0;
                    }
                    if k.botao_em(ret(x, y, wt, 28.0), &tt, '\0', Tipo::Normal) && !self.acao.rodando() {
                        let (n, d) = (nome.clone(), desc.clone());
                        self.acao = Tarefa::nova(move || (codigo(&[BIN, "teste", &n]), "teste".into(), n, d));
                    }
                    x += wt + 8.0;
                    if k.botao_em(ret(x, y, wf, 28.0), &tf, '\0', Tipo::Fantasma) { soltar(&["system-config-printer", "--show-jobs", &nome]) }
                }
            });
        }

        k.secao(&t("Mais"));
        k.cartao("mais", |k| {
            if k.linha(COG, &t("Gerenciar impressoras"), &t("Remover, renomear, compartilhar e opções avançadas"), Controle::Botao(&t("Abrir"), Tipo::Normal)) == Resposta::Clicou {
                soltar(&["system-config-printer"])
            }
        });
    }
}
