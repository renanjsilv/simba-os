//! Contas › Opções de entrada: senha, reconhecimento facial e impressão digital.
//! Rosto e digital só aparecem se o hardware existir (simba-hw-camera-ir / simba-hw-fingerprint).
//! A configuração roda num terminal flutuante (os assistentes pedem para olhar/tocar).
use super::*;
use serde_json::Value;
use std::time::Instant;

const ESTADO: &str = "d=false; r=false; dc=false; rc=false; \
simba-hw-fingerprint && d=true; simba-hw-camera-ir >/dev/null && r=true; \
command -v fprintd-list >/dev/null && fprintd-list \"$USER\" 2>/dev/null | grep -qi finger && dc=true; \
[ -e /etc/simba/rosto-ativo ] && rc=true; \
echo \"{\\\"digitalHw\\\":$d,\\\"digital\\\":$dc,\\\"rostoHw\\\":$r,\\\"rosto\\\":$rc}\"";

pub fn nova() -> Box<dyn Pagina> {
    Box::new(Acesso { s: None, lendo: rodar(&["bash", "-c", ESTADO]), quando: Instant::now(), troca: rodar(&["simba-usuarios", "troca-rapida"]), contas: rodar(&["simba-usuarios", "listar"]), mudando: Tarefa::vazia(), troca_rapida: false, n_contas: 1 })
}
struct Acesso {
    s: Option<Value>, lendo: Tarefa<(i32, String)>, quando: Instant,
    troca: Tarefa<(i32, String)>, contas: Tarefa<(i32, String)>, mudando: Tarefa<(i32, String)>,
    troca_rapida: bool, n_contas: usize,
}
fn terminal(argv: &[&str]) {
    let mut v = vec!["simba-launch-floating-terminal-with-presentation"];
    v.extend_from_slice(argv);
    soltar(&v);
}

impl Acesso {
    fn ler_troca(&mut self) { self.troca = rodar(&["simba-usuarios", "troca-rapida"]); self.contas = rodar(&["simba-usuarios", "listar"]); }
}

impl Pagina for Acesso {
    fn subtitulo(&self) -> String { t("Como você entra no computador e desbloqueia a tela.") }
    fn desenhar(&mut self, k: &mut Kit) {
        if let Some((_, o)) = self.lendo.pronta() {
            if let Ok(v) = serde_json::from_str::<Value>(o.trim()) { self.s = Some(v) }
            self.lendo = Tarefa::vazia();
        }
        if !self.lendo.rodando() && self.quando.elapsed().as_millis() >= 4000 { self.lendo = rodar(&["bash", "-c", ESTADO]); self.quando = Instant::now() }
        k.atualizar_em(4000u64.saturating_sub(self.quando.elapsed().as_millis() as u64).max(50));
        if let Some((_, o)) = self.troca.pronta() { self.troca_rapida = o.trim() == "sim"; self.troca = Tarefa::vazia() }
        if let Some((_, o)) = self.contas.pronta() {
            if let Some(n) = serde_json::from_str::<Value>(o).ok().and_then(|v| v.as_array().map(Vec::len)) { self.n_contas = n }
            self.contas = Tarefa::vazia();
        }
        if self.mudando.pronta().is_some() { self.mudando = Tarefa::vazia(); self.ler_troca() }

        let g = |s: &Option<Value>, ch: &str| s.as_ref().is_some_and(|s| s[ch].as_bool().unwrap_or(false));
        let (rosto_hw, rosto, dig_hw, dig) = (g(&self.s, "rostoHw"), g(&self.s, "rosto"), g(&self.s, "digitalHw"), g(&self.s, "digital"));
        let mut apagar_digital = false;
        k.cartao("entrada", |k| {
            if k.linha(LOCK, &t("Senha"), &t("Entre com a senha da sua conta"), Controle::Botao(&t("Alterar"), Tipo::Normal)) == Resposta::Clicou { terminal(&["passwd"]) }
            if rosto_hw {
                let desc = if rosto { t("Ligado · olhe para a câmera para desbloquear") } else { t("Desbloqueie olhando para a câmera infravermelha") };
                let (txt, tp) = if rosto { (t("Remover"), Tipo::Fantasma) } else { (t("Configurar"), Tipo::Primario) };
                if k.linha(ACCOUNT, &t("Reconhecimento facial"), &desc, Controle::Botao(&txt, tp)) == Resposta::Clicou {
                    if rosto { terminal(&["simba-setup-security-face", "--remover"]) } else { terminal(&["simba-setup-security-face"]) }
                }
            }
            if dig_hw {
                let desc = if dig { t("Ligada · toque no leitor para desbloquear") } else { t("Desbloqueie com o leitor de impressão digital") };
                let (txt, tp) = if dig { (t("Remover"), Tipo::Fantasma) } else { (t("Configurar"), Tipo::Primario) };
                if k.linha(SHIELD_CHECK, &t("Impressão digital"), &desc, Controle::Botao(&txt, tp)) == Resposta::Clicou {
                    if dig { apagar_digital = true } else { terminal(&["simba-setup-security-fingerprint"]) }
                }
            }
        });
        if apagar_digital && !self.lendo.rodando() {
            let usuario = std::env::var("USER").unwrap_or_default();
            self.lendo = Tarefa::nova(move || {
                let _ = std::process::Command::new("fprintd-delete").arg(&usuario).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
                (0, crate::dados::saida(&["bash", "-c", ESTADO]))
            });
        }

        if self.n_contas > 1 {
            k.secao(&t("Troca de usuário"));
            let tr = self.troca_rapida;
            let mut novo = None;
            k.cartao("troca", |k| {
                let desc = if tr { t("Ligado · quem trocar para a sua sessão aberta entra sem digitar a senha. Menos seguro.") }
                    else { t("Quando alguém trocar para a sua sessão já aberta, não pedir a senha (como num computador da família)") };
                if let Resposta::Ligou(v) = k.linha(SWAP_HORIZONTAL, &t("Voltar para minha sessão sem senha"), &desc, Controle::Interruptor(tr)) { novo = Some(v) }
            });
            if let Some(v) = novo {
                self.troca_rapida = v;
                self.mudando = rodar(&["simba-usuarios", "troca-rapida", if v { "sim" } else { "nao" }]);
            }
        }

        if self.s.is_some() && !rosto_hw && !dig_hw {
            let c = k.c;
            k.aviso(INFORMATION_OUTLINE, &t("Este computador não tem leitor de impressão digital nem câmera infravermelha. Se você conectar um, as opções aparecem aqui."), c.realce);
        }
    }
}
