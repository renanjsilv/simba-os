//! simba-residente — os processos que ficam o tempo todo rodando e fazem pouco, num binário
//! nativo (poucos MB de memória cada, contra 15–60 MB do Python + GTK que eles usavam).
//!
//! A função sai do nome com que o binário foi chamado (links em /usr/bin):
//!   simba-sync-tray                     ícone da sincronização da Conta (Google Drive)
//!   simba-remoto-bandeja                ícone do Simba Remoto (o app o abre e ele sai junto)
//!   simba-remoto-vigia                  Simba Remoto em segundo plano: escuta pedidos e só abre
//!                                       o app Python quando chega um (ícone da bandeja incluído)
//!   xdg-desktop-portal-simba-wallpaper  backend do portal "Definir como plano de fundo"
//! ou do 1º argumento: `simba-residente sync-tray|remoto-bandeja|portal-wallpaper`.
//! Consultas rápidas (no lugar de scripts lentos): `simba-residente sync-status` (barra, ícone
//! da Conta) e `simba-residente central-estado` (Central de controle).

mod area;
mod atalhos;
mod central;
mod pulse;
mod fundo;
mod portal;
mod remoto;
mod remoto_vigia;
mod sync;
mod vigia;

use std::path::PathBuf;
use std::process::{Command, Stdio};

fn main() {
    let mut args = std::env::args();
    let nome = args.next().unwrap_or_default();
    let nome = nome.rsplit('/').next().unwrap_or_default().to_string();
    let funcao = match nome.as_str() {
        "simba-sync-tray" => "sync-tray".to_string(),
        "simba-remoto-bandeja" => "remoto-bandeja".to_string(),
        "simba-remoto-vigia" => "remoto-vigia".to_string(),
        "xdg-desktop-portal-simba-wallpaper" => "portal-wallpaper".to_string(),
        _ => args.next().unwrap_or_default(),
    };
    let r = match funcao.as_str() {
        "sync-tray" => sync::main(),
        "vigiar-pastas" => { vigia::vigiar(); Ok(()) } // só a vigia, para os testes
        "remoto-bandeja" => remoto::main(),
        "remoto-vigia" => remoto_vigia::main(), // Simba Remoto em segundo plano (sem o Python)
        "portal-wallpaper" => portal::main(),
        "sync-status" => sync::imprimir(), // estado da sincronização (ícone e barra)
        "central-estado" => central::estado(), // simba-central estado (barra › Central)
        "fundo-vigiar" => fundo::vigiar(),     // papel de parede da Conta (conta-fundo.service)
        "area-listar" => area::listar(),       // ícones da Área de trabalho (cache do bin/area listar)
        "osd" => atalhos::osd(),               // simba-osd pelo socket do shell
        "volume" => atalhos::volume(),         // teclas de volume (simba-audio-output-volume)
        "brilho" => atalhos::brilho(),         // teclas de brilho (simba-brightness-display)
        "janela" => atalhos::janela(),         // alternar/trazer janela (simba-agentes --toggle)
        "terminal-cwd" => atalhos::terminal_cwd(), // simba-cmd-terminal-cwd (Super+Enter: ~40 ms → ~2 ms)
        _ => {
            eprintln!("uso: simba-residente sync-tray|remoto-bandeja|portal-wallpaper");
            std::process::exit(2)
        }
    };
    if let Err(e) = r {
        eprintln!("{nome}: {e}");
        std::process::exit(1);
    }
}

pub type Resultado = Result<(), Box<dyn std::error::Error>>;

/// Roda um comando e espera (saída descartada); true se terminou com sucesso.
pub fn rodar(cmd: &[&str]) -> bool {
    Command::new(cmd[0])
        .args(&cmd[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Abre um programa sem esperar (grupo próprio: não morre junto com este processo).
pub fn abrir(cmd: &[&str]) {
    use std::os::unix::process::CommandExt;
    if let Ok(mut f) = Command::new(cmd[0])
        .args(&cmd[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
    {
        std::thread::spawn(move || f.wait()); // sem processos zumbis
    }
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(Into::into).unwrap_or_else(|| "/".into())
}

pub fn config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(Into::into)
        .unwrap_or_else(|| home().join(".config"))
}

extern "C" {
    fn getuid() -> u32;
}

pub fn runtime_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(Into::into)
        .unwrap_or_else(|| format!("/run/user/{}", unsafe { getuid() }).into())
}
