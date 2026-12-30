//! Explorador de Arquivos do Simba OS.
//!     simba-explorador [pasta|arquivo|URI…]   abre (arquivo: abre a pasta com ele selecionado)
//!     simba-explorador --residente            fica carregado sem janela (explorador.service)
mod arte;
mod cfg;
mod dialogos;
mod idioma;
mod janela;
mod mini;
mod nuvem;
mod ops;
mod paginas;
mod pasta;
mod ponte;
mod remoto;
mod util;
mod vista;

use adw::prelude::*;
use gtk::{gio, glib};
use janela::{Janela, Local, resolver};
use std::{cell::{Cell, RefCell}, time::Duration};
use util as u;

thread_local! {
    static APP: RefCell<Option<adw::Application>> = const { RefCell::new(None) };
    static VIGIAS: RefCell<Vec<gio::FileMonitor>> = const { RefCell::new(Vec::new()) };
    static MUDOU: Cell<bool> = const { Cell::new(false) };
    static OCIOSO: RefCell<Option<glib::SourceId>> = const { RefCell::new(None) };
    static SEGURA: RefCell<Option<gio::ApplicationHoldGuard>> = const { RefCell::new(None) };
}

pub fn abrir_janela(l: Vec<Option<Local>>) {
    let Some(app) = APP.with_borrow(|a| a.clone()) else { return };
    let j = Janela::nova(&app);
    let v = if l.is_empty() { vec![None] } else { l };
    for x in v {
        let (l, s) = x.map(|l| resolver(l, None)).map(|(l, s)| (Some(l), s)).unwrap_or((None, None));
        j.nova_aba(l, s, false);
    }
    j.win.present();
}

const ATALHOS: &[(&str, &[&str])] = &[
    ("win.voltar", &["<Alt>Left", "BackSpace", "XF86Back"]), ("win.avancar", &["<Alt>Right", "XF86Forward"]), ("win.acima", &["<Alt>Up"]),
    ("win.atualizar", &["F5", "<Control>r"]), ("win.inicio", &["<Alt>Home"]), ("win.endereco", &["<Control>l", "<Alt>d", "F4"]),
    ("win.pesquisar", &["<Control>f", "<Control>e", "F3"]), ("win.nova-aba", &["<Control>t"]), ("win.fechar-aba", &["<Control>w", "<Control>F4"]),
    ("win.reabrir-aba", &["<Control><Shift>t"]), ("win.proxima-aba", &["<Control>Tab", "<Control>Page_Down"]), ("win.aba-anterior", &["<Control><Shift>Tab", "<Control>Page_Up"]),
    ("win.nova-janela", &["<Control>n"]), ("win.abrir-nova-aba", &["<Control>Return"]), ("win.novo-pasta", &["<Control><Shift>n"]), ("win.renomear", &["F2"]),
    ("win.recortar", &["<Control>x"]), ("win.copiar", &["<Control>c"]), ("win.colar", &["<Control>v"]), ("win.desfazer", &["<Control>z"]),
    ("win.excluir", &["Delete", "<Control>d", "KP_Delete"]), ("win.excluir-definitivo", &["<Shift>Delete"]), ("win.propriedades", &["<Alt>Return"]),
    ("win.copiar-caminho", &["<Control><Shift>c"]), ("win.selecionar-tudo", &["<Control>a"]), ("win.terminal", &["<Control><Alt>t"]),
    ("win.zoom-mais", &["<Control>plus", "<Control>equal", "<Control>KP_Add"]), ("win.zoom-menos", &["<Control>minus", "<Control>KP_Subtract"]), ("win.tela-cheia", &["F11"]),
    ("win.atalhos", &["<Control>question", "F1"]), ("win.painel-visualizar", &["<Alt>p"]), ("win.painel-detalhes", &["<Alt><Shift>p"]), ("win.menu-teclado", &["<Shift>F10", "Menu"]),
    ("win.ocultos", &["<Control>h"]), ("win.abrir", &["<Alt>o"]),
];

fn vigiar(p: std::path::PathBuf, f: impl Fn() + 'static) {
    if let Ok(m) = gio::File::for_path(p).monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE) {
        m.connect_changed(move |_, _, _, _| f());
        VIGIAS.with_borrow_mut(|v| v.push(m));
    }
}
/// Junta vários avisos seguidos num só.
fn juntar(ms: u64, f: impl Fn() + 'static) -> impl Fn() + 'static {
    let (f, p) = (std::rc::Rc::new(f), std::rc::Rc::new(Cell::new(false)));
    move || if !p.replace(true) {
        let (f, p) = (f.clone(), p.clone());
        u::daqui(ms, move || { p.set(false); f(); });
    }
}

const DBUS: &str = r#"<node><interface name="org.freedesktop.FileManager1">
<method name="ShowFolders"><arg type="as" name="URIs" direction="in"/><arg type="s" name="StartupId" direction="in"/></method>
<method name="ShowItems"><arg type="as" name="URIs" direction="in"/><arg type="s" name="StartupId" direction="in"/></method>
<method name="ShowItemProperties"><arg type="as" name="URIs" direction="in"/><arg type="s" name="StartupId" direction="in"/></method>
</interface></node>"#;
/// "Mostrar na pasta" dos navegadores e outros programas.
fn mostrar_na_pasta(app: &adw::Application) {
    let (Some(c), Ok(n)) = (app.dbus_connection(), gio::DBusNodeInfo::for_xml(DBUS)) else { return };
    let Some(i) = n.lookup_interface("org.freedesktop.FileManager1") else { return };
    let r = c.register_object("/org/freedesktop/FileManager1", &i).method_call(|_, _, _, _, m, p, inv| {
        let (uris, _) = p.get::<(Vec<String>, String)>().unwrap_or_default();
        let f: Vec<_> = uris.iter().map(|u| gio::File::for_uri(u)).collect();
        abrir_janela(f.iter().map(|f| Some(Local::Arq(f.clone()))).collect());
        if m == "ShowItemProperties" {
            u::daqui(400, move || if let Some(j) = janela::todas().last() { j.propriedades(Some(f.iter().filter_map(u::info_de).collect())); });
        }
        inv.return_value(None);
    }).build();
    if r.is_ok() {
        gio::bus_own_name_on_connection(&c, "org.freedesktop.FileManager1", gio::BusNameOwnerFlags::REPLACE, |_, _| {}, |_, _| {});
    }
}

fn sair_se_livre(app: &adw::Application) {
    if !janela::todas().is_empty() {
        return;
    }
    if MUDOU.get() {
        return app.quit(); // pacote atualizado: o próximo pedido já abre a versão nova
    }
    // Sem janela por EXPLORADOR_OCIOSO minutos (padrão 15; 0 = sempre residente) encerra e devolve a
    // memória; o D-Bus o acorda no próximo pedido.
    let min: f64 = std::env::var("EXPLORADOR_OCIOSO").ok().and_then(|x| x.parse().ok()).unwrap_or(15.0);
    if min > 0.0 {
        let a = app.clone();
        let id = glib::timeout_add_local_once(Duration::from_secs_f64(min * 60.0), move || {
            OCIOSO.take();
            if janela::todas().is_empty() {
                a.quit();
            }
        });
        if let Some(v) = OCIOSO.replace(Some(id)) {
            v.remove();
        }
    }
}

fn main() -> glib::ExitCode {
    let mut args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "--ponte-ftp") {
        return (ponte::main(&args[2..]) as u8).into();
    }
    let n = args.len();
    args.retain(|a| a != "--residente" && a != "--servico");
    let residente = args.len() != n;
    // outro id = cópia de teste ao lado do Explorador instalado (sem o "Mostrar na pasta")
    let id = std::env::var("EXPLORADOR_ID").unwrap_or_else(|_| janela::APP_ID.into());
    let oficial = id == janela::APP_ID;
    let app = adw::Application::builder().application_id(&id).flags(gio::ApplicationFlags::HANDLES_OPEN).build();
    if residente && app.register(gio::Cancellable::NONE).is_ok() && app.is_remote() {
        // já há um aberto: espera ele sair e assume o lugar (sem janela à toa nem o systemd em laço)
        let l = glib::MainLoop::new(None, false);
        let (l1, viu) = (l.clone(), Cell::new(false));
        let _w = gio::bus_watch_name(gio::BusType::Session, &id, gio::BusNameWatcherFlags::NONE, move |_, _, _| {}, move |_, _| if !viu.replace(true) { l1.quit() });
        l.run();
        use std::os::unix::process::CommandExt;
        let _ = std::process::Command::new(std::env::current_exe().unwrap_or_else(|_| args[0].clone().into())).arg("--residente").exec();
        return glib::ExitCode::FAILURE;
    }
    let ligar = move |app: &adw::Application| {
        if APP.with_borrow(|a| a.is_some()) {
            return;
        }
        APP.set(Some(app.clone()));
        arte::iniciar();
        for (a, t) in ATALHOS {
            app.set_accels_for_action(a, t);
        }
        for n in 1..10 {
            app.set_accels_for_action(&format!("win.aba-n({n})"), &[&format!("<Control>{n}"), &format!("<Alt>{n}")]);
        }
        for n in 0..7 {
            app.set_accels_for_action(&format!("win.visao-n({n})"), &[&format!("<Control><Shift>{}", n + 1)]);
        }
        // contas montadas com opções antigas: reaplica as rápidas
        std::thread::spawn(nuvem::atualizar_montagens);
        vigiar(nuvem::conf_rclone(), juntar(1500, janela::atualizar_laterais));
        vigiar(remoto::lista_arq(), juntar(250, || {
            janela::atualizar_laterais();
            janela::todas().iter().for_each(paginas::remoto_mudou);
        }));
        let recentes = juntar(600, || janela::todas().iter().filter(|j| j.local() == Local::Inicio).for_each(|j| j.refazer()));
        gtk::RecentManager::default().connect_changed(move |_| recentes());
        if oficial {
            mostrar_na_pasta(app);
        }
    };
    app.connect_startup(ligar);
    if app.is_registered() {
        ligar(&app); // registrado antes de rodar: o sinal já passou
    }
    let primeira = Cell::new(residente);
    app.connect_activate(move |app| {
        if primeira.replace(false) {
            // 1ª ativação do residente: não abre janela, só deixa tudo carregado
            SEGURA.set(Some(app.hold()));
            if let Ok(p) = std::env::current_exe() {
                let a = app.clone();
                vigiar(p, juntar(3000, move || { MUDOU.set(true); sair_se_livre(&a); }));
            }
            app.connect_window_removed(|a, _| { let a = a.clone(); u::daqui(100, move || sair_se_livre(&a)); });
            sair_se_livre(app);
            return;
        }
        match janela::todas().last() {
            Some(j) => j.win.present(),
            None => abrir_janela(vec![]),
        }
    });
    app.connect_open(|_, f, _| abrir_janela(f.iter().map(|f| Some(Local::Arq(f.clone()))).collect()));
    app.run_with_args(&args)
}
