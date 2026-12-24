//! Aplicativos padrão: `ajudante padroes` diz o atual e os instalados; simba-default-* troca.
use super::*;
use serde_json::Value;

const AJUDANTE: &str = "/usr/share/simba-apps/configuracoes/ajudante";

pub fn nova() -> Box<dyn Pagina> { Box::new(Apps { carga: rodar(&[AJUDANTE, "padroes"]), p: Value::Null, definindo: None }) }
struct Apps { carga: Tarefa<(i32, String)>, p: Value, definindo: Option<(Tarefa<(i32, String)>, String)> }

impl Pagina for Apps {
    fn subtitulo(&self) -> String { t("O que abre com os atalhos do sistema (Super+Enter, Super+Shift+B…) e com links e arquivos.") }
    fn desenhar(&mut self, k: &mut Kit) {
        if let Some((_, o)) = self.carga.pronta() {
            if let Ok(v) = serde_json::from_str::<Value>(o.trim()) { if v.is_object() { self.p = v } }
            self.carga = Tarefa::vazia();
        }
        if let Some((code, rotulo)) = self.definindo.as_mut().and_then(|(t, r)| t.pronta().map(|x| (x.0, r.clone()))) {
            self.definindo = None;
            self.carga = rodar(&[AJUDANTE, "padroes"]);
            if code == 0 { k.confirmar(&format!("{rotulo} {}", t("definido")), CHECKBOX_MARKED_CIRCLE) } else { k.confirmar(&t("Não deu certo"), ALERT) }
        }
        let linhas = [
            ("navegador", WEB, "Navegador", "Links, Super+Shift+B e os web apps", "simba-default-browser", "Navegador"),
            ("terminal", TERMINAL, "Terminal", "Super+Enter e os apps de terminal", "simba-default-terminal", "Terminal"),
            ("editor", FILE_DOCUMENT_EDIT, "Editor", "Arquivos de texto e de configuração", "simba-default-editor", "Editor"),
            ("agente", ROBOT, "Agente de IA", "O assistente que o sistema abre com Super+Shift+Ctrl+A", "simba-default-agent", "Agente"),
        ];
        let mut definir: Option<(&str, String, String)> = None;
        let p = &self.p;
        k.cartao("padroes", |k| {
            for (chave, g, titulo, desc, cmd, rotulo) in linhas {
                let ops = p[chave]["opcoes"].as_array().cloned().unwrap_or_default();
                let valores: Vec<String> = ops.iter().map(|o| o["valor"].as_str().unwrap_or("").to_string()).collect();
                let rotulos: Vec<String> = ops.iter().map(|o| o["rotulo"].as_str().unwrap_or("").to_string()).collect();
                let atual = p[chave]["atual"].as_str().unwrap_or("");
                let i = valores.iter().position(|v| v == atual).unwrap_or(usize::MAX);
                if let Resposta::Escolheu(n) = k.linha(g, &t(titulo), &t(desc), Controle::Selecao(&rotulos, i)) { definir = Some((cmd, valores[n].clone(), t(rotulo))) }
            }
        });
        if let Some((cmd, valor, rotulo)) = definir { self.definindo = Some((rodar(&[cmd, &valor]), rotulo)) }

        k.secao(&t("Tipos de arquivo"));
        k.cartao("tipos", |k| {
            if k.linha(FOLDER_COG, &t("Escolher o app de um tipo de arquivo"), &t("No Arquivos (Nautilus): clique direito no arquivo › Abrir com outro aplicativo › marque “Sempre usar”."),
                Controle::Botao(&t("Abrir Arquivos"), Tipo::Normal)) == Resposta::Clicou { soltar(&["simba-app", "--", "nautilus", "--new-window"]) }
        });
    }
}
