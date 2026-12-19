//! Ícone do Simba Remoto na bandeja (era `simba-remoto --bandeja`, Python + GTK 3/Ayatana).
//! Fala com o app pelas ações do GApplication no D-Bus (com.simba.Remoto) e sai sozinho
//! quando o app fecha.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use ksni::blocking::TrayMethods;
use ksni::menu::{CheckmarkItem, MenuItem, StandardItem};
use zbus::blocking::{fdo::DBusProxy, Connection};
use zbus::zvariant::Value;

use crate::{abrir, config_dir, rodar, Resultado};

pub(crate) const APP_ID: &str = "com.simba.Remoto";
const ICONE_PNG: &str = "/usr/lib/simba-remoto/simba_remoto/simba.png";
const AUTOSTART: &str = "[Desktop Entry]
Type=Application
Name=Simba Remoto
Comment=Deixa este computador pronto para receber acesso remoto
Exec=simba-remoto --segundo-plano
Icon=com.simba.Remoto
NoDisplay=true
X-GNOME-Autostart-enabled=true
";

fn icone() -> String {
    if std::path::Path::new(ICONE_PNG).is_file() { ICONE_PNG.into() } else { APP_ID.into() }
}

fn pasta_config() -> PathBuf {
    config_dir().join("simba-remoto")
}

pub(crate) fn arquivo_autostart() -> PathBuf {
    config_dir().join("autostart").join(format!("{APP_ID}.desktop"))
}

pub(crate) fn codigo() -> String {
    std::fs::read_to_string(pasta_config().join("config.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("codigo").and_then(|c| c.as_str()).map(String::from))
        .unwrap_or_default()
}

/// "956039680" → "956 039 680" (sinal.formatar_codigo)
fn formatar(c: &str) -> String {
    let d: String = c.chars().filter(char::is_ascii_digit).collect();
    let p = |a: usize, b: usize| d.get(a..b.min(d.len())).unwrap_or("").to_string();
    format!("{} {} {}", p(0, 3), p(3, 6), p(6, 9))
}

fn definir_autostart(ligar: bool) {
    let arq = arquivo_autostart();
    if ligar {
        if let Some(p) = arq.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let _ = std::fs::write(&arq, AUTOSTART);
    } else {
        let _ = std::fs::remove_file(&arq);
    }
    let _ = std::fs::create_dir_all(pasta_config());
    let _ = std::fs::write(pasta_config().join("autostart-decidido"), "1");
}

pub(crate) struct Remoto {
    pub(crate) con: Connection,
    pub(crate) codigo: String,
    pub(crate) auto: bool,
    pub(crate) sair: bool,
    /// dono do ícone é o simba-remoto-vigia (fica mesmo sem o app aberto)
    pub(crate) vigia: bool,
    /// antes de abrir o app pelo ícone: o vigia solta as portas da rede local
    pub(crate) ao_abrir: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Remoto {
    /// Ação do app (org.gtk.Actions.Activate): "mostrar" ou "sair".
    fn acao(&mut self, nome: &str) {
        let caminho = format!("/{}", APP_ID.replace('.', "/"));
        let params: (&str, Vec<Value>, std::collections::HashMap<&str, Value>) =
            (nome, vec![], Default::default());
        let r = self.con.call_method(Some(APP_ID), caminho.as_str(), Some("org.gtk.Actions"), "Activate", &params);
        if self.vigia && nome == "sair" {
            self.sair = true; // Sair desliga o acesso remoto: app (se aberto) e vigia
            return;
        }
        if r.is_err() {
            // app não está rodando: abre de novo (ou some, se era para sair)
            if nome == "mostrar" {
                if let Some(f) = &self.ao_abrir {
                    f();
                }
                abrir(&["simba-remoto"]);
            } else {
                self.sair = true;
            }
        }
    }
}

impl ksni::Tray for Remoto {
    fn id(&self) -> String {
        "simba-remoto".into()
    }
    fn title(&self) -> String {
        if self.codigo.is_empty() { "Simba Remoto".into() } else { format!("Simba Remoto — {}", formatar(&self.codigo)) }
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: self.title(), ..Default::default() }
    }
    fn category(&self) -> ksni::Category {
        ksni::Category::ApplicationStatus
    }
    fn icon_name(&self) -> String {
        icone()
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        self.acao("mostrar");
    }
    fn secondary_activate(&mut self, _x: i32, _y: i32) {
        self.acao("mostrar");
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        let cod = if self.codigo.is_empty() {
            "Endereço: preparando…".to_string()
        } else {
            format!("Endereço: {}  (copiar)", formatar(&self.codigo))
        };
        vec![
            StandardItem {
                label: "Abrir Simba Remoto".into(),
                activate: Box::new(|s: &mut Self| s.acao("mostrar")),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: cod,
                enabled: !self.codigo.is_empty(),
                activate: Box::new(|s: &mut Self| {
                    if !s.codigo.is_empty() && rodar(&["wl-copy", &s.codigo]) {
                        abrir(&["notify-send", "-a", "Simba Remoto", "-i", &icone(), "Endereço copiado", &formatar(&s.codigo)]);
                    }
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            CheckmarkItem {
                label: "Iniciar junto com o sistema".into(),
                checked: self.auto,
                activate: Box::new(|s: &mut Self| {
                    s.auto = !s.auto;
                    definir_autostart(s.auto);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Sair do Simba Remoto".into(),
                activate: Box::new(|s: &mut Self| s.acao("sair")),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub fn main() -> Resultado {
    let con = Connection::session()?;
    let dbus = DBusProxy::new(&con)?;
    let tray = Remoto { con: con.clone(), codigo: codigo(), auto: arquivo_autostart().exists(), sair: false, vigia: false, ao_abrir: None };
    let h = tray.assume_sni_available(true).spawn()?;
    let mut viu_app = false;
    loop {
        // o app fechou (Sair, falha): o ícone some junto
        let app = dbus.name_has_owner(APP_ID.try_into()?).unwrap_or(false);
        viu_app |= app;
        let sair = h.update(|t| {
            t.codigo = codigo();
            t.auto = arquivo_autostart().exists();
            t.sair
        });
        if sair != Some(false) || (viu_app && !app) {
            h.shutdown().wait();
            return Ok(());
        }
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(500));
            if h.update(|t| t.sair) != Some(false) {
                h.shutdown().wait();
                return Ok(());
            }
            if viu_app && !dbus.name_has_owner(APP_ID.try_into()?).unwrap_or(true) {
                h.shutdown().wait();
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod testes {
    #[test]
    fn formata() {
        assert_eq!(super::formatar("956039680"), "956 039 680");
    }
}
