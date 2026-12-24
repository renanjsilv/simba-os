//! Compatibilidade Windows: sincronizar atalhos, prefixos do simba-exe e ferramentas.
use super::*;

pub fn nova() -> Box<dyn Pagina> { Box::new(Wine { sinc: Tarefa::vazia() }) }
struct Wine { sinc: Tarefa<(i32, String)> }

fn prefixo(nome: &str) -> String { crate::dados::casa().join(".local/share/simba-exe/prefixes").join(nome).to_string_lossy().into_owned() }

impl Pagina for Wine {
    fn subtitulo(&self) -> String { t("Execução e integração transparente de jogos e programas Windows usando Wine Staging e Proton (UMU).") }
    fn desenhar(&mut self, k: &mut Kit) {
        if self.sinc.pronta().is_some() {
            self.sinc = Tarefa::vazia();
            k.confirmar(&t("Atalhos do Windows sincronizados!"), CHECKBOX_MARKED_CIRCLE);
        }
        k.secao(&t("Atalhos e Menu de Aplicativos"));
        k.cartao("atalhos", |k| {
            if k.linha(SYNC, &t("Sincronizar atalhos instalados"), &t("Varre os prefixos e atalhos do Windows e cria lançadores nativos com ícones no seu menu de aplicativos."),
                Controle::Botao(&t("Sincronizar Agora"), Tipo::Normal)) == Resposta::Clicou && !self.sinc.rodando() {
                self.sinc = rodar(&["simba-exe", "--integrar"]);
            }
        });
        k.secao(&t("Ambientes e Prefixos do Simba"));
        k.cartao("prefixos", |k| {
            if k.linha(GAMEPAD_VARIANT, &t("Prefixo de Jogos (Proton / UMU)"), &t("Otimizado para jogos DirectX 9/11/12 e Vulkan, com DXVK, VKD3D, FSR e GameMode nativo."),
                Controle::Botao(&t("Abrir Pasta"), Tipo::Normal)) == Resposta::Clicou { soltar(&["xdg-open", &prefixo("jogos")]) }
            if k.linha(APPLICATION, &t("Prefixo de Aplicativos (Wine)"), &t("Ambiente leve e rápido para programas utilitários, instaladores clássicos e ferramentas de escritório."),
                Controle::Botao(&t("Abrir Pasta"), Tipo::Normal)) == Resposta::Clicou { soltar(&["xdg-open", &prefixo("apps")]) }
        });
        k.secao(&t("Ferramentas e Configurações"));
        k.cartao("ferramentas", |k| {
            if k.linha(COG_OUTLINE, &t("Painel de Controle do Wine (winecfg)"), &t("Configurar versão do Windows simulada, resolução, drivers de áudio e substituições de DLL."),
                Controle::Botao(&t("Abrir winecfg"), Tipo::Normal)) == Resposta::Clicou { soltar(&["simba-exe", "--modo", "app", "winecfg"]) }
            if k.linha(SPEEDOMETER, &t("Telemetria de Jogos (MangoHud)"), &t("Monitor de FPS, temperaturas e consumo de GPU/CPU. Pressione Shift Direito + F12 em qualquer jogo."),
                Controle::Botao(&t("Editar Perfil"), Tipo::Normal)) == Resposta::Clicou { soltar(&["simba-default-editor", "/etc/MangoHud/MangoHud.conf"]) }
        });
    }
}
