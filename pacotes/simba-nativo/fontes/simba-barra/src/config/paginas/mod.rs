//! As páginas de Configurações. Cada uma mora no seu arquivo (`<id>.rs`) e só precisa de `pub fn nova() -> Box<dyn Pagina>`.

#![allow(unused_imports)]
pub use super::icones::*;
pub use super::kit::*;
pub use crate::{dados::t, tela::{ret, Al, Cor, Ret}};

pub mod inicio;
pub mod contas;
pub mod acesso;
pub mod usuarios;
pub mod tela;
pub mod som;
pub mod notificacoes;
pub mod energia;
pub mod restauracao;
pub mod saude;
pub mod sistema;
pub mod bluetooth;
pub mod impressoras;
pub mod entrada;
pub mod atalhos;
pub mod rede;
pub mod personalizacao;
pub mod bloqueio;
pub mod barra;
pub mod area;
pub mod janelas;
pub mod apps;
pub mod wine;
pub mod agentes;
pub mod draco;

/// O que cada página precisa fazer.
pub trait Pagina {
    /// Frase sob o título (o título vem da tabela abaixo).
    fn subtitulo(&self) -> String { String::new() }
    /// Título no lugar do da tabela (vazio = o da tabela).
    fn titulo(&self) -> String { String::new() }
    /// Desenha o conteúdo, de cima para baixo, a partir de `k.y`; trata os toques ali mesmo.
    fn desenhar(&mut self, k: &mut Kit);
    /// A janela deixou de aparecer (minimizada, outra área): larga o que gasta. O próximo `desenhar` retoma.
    fn pausar(&mut self) {}
    // ── só nas janelas próprias (a do Draco) ──
    /// Pediram para abrir (de novo) numa parte dela.
    fn abrir_em(&mut self, _onde: &str) {}
    /// Largura do menu ao lado (0 = sem ele), para a janela com `lw` de largura; `menu` o desenha em `r`.
    fn lateral(&self, _lw: f32) -> f32 { 0.0 }
    fn menu(&mut self, _: &mut Kit, _r: Ret) {}
    /// Altura do cabeçalho e do rodapé fixos.
    fn molduras(&self) -> (f32, f32) { (0.0, 0.0) }
    /// Desenham a faixa `r`; `x` e `w` são os da coluna da página.
    fn cabecalho(&mut self, _: &mut Kit, _r: Ret, _x: f32, _w: f32) {}
    fn rodape(&mut self, _: &mut Kit, _r: Ret, _x: f32, _w: f32) {}
}

pub struct Info { pub id: &'static str, pub titulo: &'static str, pub aba: &'static str, pub glifo: char, pub grupo: &'static str }
pub const PAGINAS: &[Info] = &[
    Info { id: "inicio", titulo: "Início", aba: "", glifo: HOME, grupo: "inicio" },
    Info { id: "contas", titulo: "Contas", aba: "Sua conta", glifo: ACCOUNT_CIRCLE, grupo: "g-contas" },
    Info { id: "acesso", titulo: "Opções de entrada", aba: "", glifo: LOCK, grupo: "g-contas" },
    Info { id: "usuarios", titulo: "Usuários", aba: "Outros usuários", glifo: ACCOUNT, grupo: "g-contas" },
    Info { id: "tela", titulo: "Tela", aba: "", glifo: MONITOR, grupo: "g-sistema" },
    Info { id: "som", titulo: "Som", aba: "", glifo: VOLUME_HIGH, grupo: "g-sistema" },
    Info { id: "notificacoes", titulo: "Notificações", aba: "", glifo: BELL, grupo: "g-sistema" },
    Info { id: "energia", titulo: "Energia e bateria", aba: "Energia", glifo: BATTERY_HEART, grupo: "g-sistema" },
    Info { id: "restauracao", titulo: "Restauração do sistema", aba: "Restauração", glifo: BACKUP_RESTORE, grupo: "g-sistema" },
    Info { id: "saude", titulo: "Saúde do sistema", aba: "Saúde", glifo: SPEEDOMETER, grupo: "g-sistema" },
    Info { id: "sistema", titulo: "Sobre o sistema", aba: "Sobre", glifo: INFORMATION_OUTLINE, grupo: "g-sistema" },
    Info { id: "bluetooth", titulo: "Bluetooth", aba: "", glifo: BLUETOOTH, grupo: "g-dispositivos" },
    Info { id: "impressoras", titulo: "Impressoras e scanners", aba: "Impressoras", glifo: PRINTER, grupo: "g-dispositivos" },
    Info { id: "entrada", titulo: "Teclado, mouse e touchpad", aba: "Teclado e mouse", glifo: KEYBOARD, grupo: "g-dispositivos" },
    Info { id: "atalhos", titulo: "Atalhos de teclado", aba: "Atalhos", glifo: KEYBOARD_OUTLINE, grupo: "g-dispositivos" },
    Info { id: "rede", titulo: "Rede e internet", aba: "", glifo: WIFI, grupo: "g-rede" },
    Info { id: "personalizacao", titulo: "Aparência", aba: "", glifo: PALETTE, grupo: "g-personalizacao" },
    Info { id: "bloqueio", titulo: "Bloqueio e inatividade", aba: "Tela de bloqueio", glifo: LOCK_CLOCK, grupo: "g-personalizacao" },
    Info { id: "barra", titulo: "Barra", aba: "", glifo: DOCK_TOP, grupo: "g-personalizacao" },
    Info { id: "area", titulo: "Área de trabalho", aba: "", glifo: VIEW_GRID_OUTLINE, grupo: "g-personalizacao" },
    Info { id: "janelas", titulo: "Janelas e animações", aba: "Janelas", glifo: DOCK_WINDOW, grupo: "g-personalizacao" },
    Info { id: "apps", titulo: "Aplicativos padrão", aba: "", glifo: APPS, grupo: "g-apps" },
    Info { id: "wine", titulo: "Compatibilidade Windows", aba: "Windows (.exe)", glifo: GAMEPAD_VARIANT, grupo: "g-apps" },
    Info { id: "agentes", titulo: "Agentes de IA", aba: "", glifo: ROBOT, grupo: "g-apps" },
];
/// (id, título, ícone) de cada grupo da barra lateral, na ordem.
pub const GRUPOS: &[(&str, &str, char)] = &[
    ("inicio", "Início", HOME),
    ("g-contas", "Contas", ACCOUNT_CIRCLE),
    ("g-sistema", "Sistema", LAPTOP),
    ("g-dispositivos", "Bluetooth e dispositivos", DEVICES),
    ("g-rede", "Rede e internet", WIFI),
    ("g-personalizacao", "Personalização", PALETTE),
    ("g-apps", "Aplicativos", APPS),
];
pub fn info(id: &str) -> &'static Info { PAGINAS.iter().find(|p| p.id == id).unwrap_or(&PAGINAS[0]) }

pub fn nova(id: &str) -> Box<dyn Pagina> {
    match id {
        "inicio" => inicio::nova(),
        "contas" => contas::nova(),
        "acesso" => acesso::nova(),
        "usuarios" => usuarios::nova(),
        "tela" => tela::nova(),
        "som" => som::nova(),
        "notificacoes" => notificacoes::nova(),
        "energia" => energia::nova(),
        "restauracao" => restauracao::nova(),
        "saude" => saude::nova(),
        "sistema" => sistema::nova(),
        "bluetooth" => bluetooth::nova(),
        "impressoras" => impressoras::nova(),
        "entrada" => entrada::nova(),
        "atalhos" => atalhos::nova(),
        "rede" => rede::nova(),
        "personalizacao" => personalizacao::nova(),
        "bloqueio" => bloqueio::nova(),
        "barra" => barra::nova(),
        "area" => area::nova(),
        "janelas" => janelas::nova(),
        "apps" => apps::nova(),
        "wine" => wine::nova(),
        "agentes" => agentes::nova(),
        _ => inicio::nova(),
    }
}
