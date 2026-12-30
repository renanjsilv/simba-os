//! Janela: topo, capa, comandos, abas, ações, menus e diálogos.
use crate::{arte, cfg, fr, idioma::t, nuvem, ops::{self, Resposta}, paginas, remoto, tf, util as u, vista::{Fonte, ORDENS, VISOES, Vista}};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
    rc::Rc,
    sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc::Sender},
    time::Duration,
};

pub const APP_ID: &str = "com.simba.Explorador";
const COMPACTADOS: [&str; 15] = [
    "application/zip", "application/x-tar", "application/x-compressed-tar", "application/x-bzip-compressed-tar", "application/x-xz-compressed-tar",
    "application/x-7z-compressed", "application/vnd.rar", "application/x-rar", "application/gzip", "application/x-zstd-compressed-tar",
    "application/x-cd-image", "application/zstd", "application/x-xz", "application/x-bzip2", "application/java-archive",
];

thread_local! {
    static JANELAS: RefCell<Vec<Rc<Janela>>> = const { RefCell::new(Vec::new()) };
    static RECORTADOS: RefCell<HashSet<String>> = RefCell::default();
    /// Aba arrastada de uma janela para outra: sai daqui e entra lá.
    static SOLTA: RefCell<Option<Rc<Aba>>> = const { RefCell::new(None) };
}
pub fn todas() -> Vec<Rc<Janela>> {
    JANELAS.with_borrow(|j| j.clone())
}
pub fn ativa() -> Option<Rc<Janela>> {
    let j = todas();
    j.iter().find(|j| j.win.is_active()).or(j.last()).cloned()
}
pub fn avisar(s: &str, seg: u32) {
    if let Some(j) = ativa() {
        j.aviso(s, seg);
    }
}
pub fn recortado(uri: &str) -> bool {
    RECORTADOS.with_borrow(|r| r.contains(uri))
}
pub fn atualizar_laterais() {
    todas().iter().for_each(|j| j.atualizar_lateral());
}

#[derive(Clone)]
pub enum Local {
    Inicio,
    Galeria,
    Computador,
    Nuvem,
    Remoto,
    /// (pasta, texto)
    Busca(String, String),
    Arq(gio::File),
}
impl PartialEq for Local {
    fn eq(&self, o: &Self) -> bool {
        match (self, o) {
            (Local::Arq(a), Local::Arq(b)) => a.equal(b),
            (Local::Busca(a, b), Local::Busca(c, d)) => a == c && b == d,
            _ => !matches!(self, Local::Arq(_) | Local::Busca(..)) && std::mem::discriminant(self) == std::mem::discriminant(o),
        }
    }
}
pub fn pasta(p: &str) -> Local {
    Local::Arq(gio::File::for_path(p))
}
impl Local {
    pub fn caminho(&self) -> Option<String> {
        if let Local::Arq(f) = self { u::texto(f.path()) } else { None }
    }
    pub fn lixeira(&self) -> bool {
        matches!(self, Local::Arq(f) if f.has_uri_scheme("trash"))
    }
    pub fn chave(&self) -> String {
        match self {
            Local::Inicio => "inicio".into(),
            Local::Galeria => "galeria".into(),
            Local::Computador => "computador".into(),
            Local::Nuvem => "nuvem".into(),
            Local::Remoto => "remoto".into(),
            Local::Busca(p, _) => gio::File::for_path(p).uri().into(),
            Local::Arq(f) => f.uri().into(),
        }
    }
    /// Só os lugares do sistema têm capa; pastas comuns, discos e buscas ficam com o título simples.
    pub fn tem_capa(&self) -> bool {
        match self {
            Local::Busca(..) | Local::Galeria => false,
            Local::Arq(f) => matches!(f.uri().as_str(), "network:///" | "trash:///"),
            _ => true,
        }
    }
    pub fn titulo(&self) -> String {
        match self {
            Local::Inicio => t("Início"),
            Local::Galeria => t("Galeria"),
            Local::Computador => t("Este Computador"),
            Local::Nuvem => t("Nuvem"),
            Local::Remoto => t("Simba Remoto"),
            Local::Busca(_, s) => format!("“{s}”"),
            Local::Arq(f) => {
                if self.lixeira() && f.parent().is_none() {
                    return t("Lixeira");
                }
                if f.uri() == "network:///" {
                    return t("Rede");
                }
                match u::texto(f.path()) {
                    Some(p) if p == "/" => t("Disco local (Sistema)"),
                    Some(p) => u::nome_pasta(&p).unwrap_or_else(|| u::base(&p)),
                    None => f.basename().map(|b| b.to_string_lossy().into_owned()).filter(|b| b != "/").unwrap_or_else(|| f.uri().into()),
                }
            }
        }
    }
    fn icone(&self) -> gio::Icon {
        let n = match self {
            Local::Inicio => "user-home-symbolic",
            Local::Galeria => "folder-pictures-symbolic",
            Local::Computador => "computer-symbolic",
            Local::Nuvem => "folder-remote-symbolic",
            Local::Remoto => "phone-symbolic",
            Local::Busca(..) => "system-search-symbolic",
            Local::Arq(_) if self.lixeira() => "user-trash-symbolic",
            Local::Arq(_) => &format!("{}-symbolic", self.caminho().and_then(|p| u::icone_pasta(&p)).unwrap_or("folder")),
        };
        gio::ThemedIcon::new(n).upcast()
    }
    /// Caminho clicável até aqui (sem o próprio lugar, que é o título).
    /// Caminho até aqui, com o lugar atual no fim.
    fn migalhas(&self) -> Vec<(String, Local)> {
        let mut v = self.pais();
        v.push((self.titulo(), self.clone()));
        v
    }
    fn pais(&self) -> Vec<(String, Local)> {
        match self {
            Local::Busca(p, _) => vec![(pasta(p).titulo(), pasta(p))],
            Local::Arq(f) => {
                let Some(p) = self.caminho() else {
                    return std::iter::successors(f.parent(), |x| x.parent()).map(|x| (Local::Arq(x.clone()).titulo(), Local::Arq(x))).collect::<Vec<_>>().into_iter().rev().collect();
                };
                let (raiz, mut v) = if remoto::dentro(&p) {
                    (remoto::raiz(), vec![(t("Simba Remoto"), Local::Remoto)])
                } else if u::dentro_de(&p, &u::casa()) {
                    (u::casa(), if p == u::casa() { vec![(t("Este Computador"), Local::Computador)] } else { vec![(pasta(&u::casa()).titulo(), pasta(&u::casa()))] })
                } else {
                    ("/".into(), if p == "/" { vec![(t("Este Computador"), Local::Computador)] } else { vec![(t("Este Computador"), Local::Computador), (t("Disco local (Sistema)"), pasta("/"))] })
                };
                if let Ok(r) = Path::new(&p).strip_prefix(&raiz) {
                    let mut a = Path::new(&raiz).to_path_buf();
                    let n = r.components().count();
                    for c in r.components().take(n.saturating_sub(1)) {
                        a.push(c);
                        let l = pasta(&a.to_string_lossy());
                        v.push((l.titulo(), l));
                    }
                }
                v
            }
            _ => vec![],
        }
    }
}

// ── aba ─────────────────────────────────────────────────────────────────────
pub struct Aba {
    pub caixa: gtk::Box,
    pub local: RefCell<Local>,
    historia: RefCell<Vec<Local>>,
    pos: Cell<usize>,
    pub vista: RefCell<Option<Rc<Vista>>>,
    parar: RefCell<Arc<AtomicBool>>,
}
impl Aba {
    fn nova() -> Rc<Self> {
        Rc::new(Aba { caixa: gtk::Box::new(gtk::Orientation::Vertical, 0), local: RefCell::new(Local::Inicio), historia: RefCell::default(), pos: Cell::new(0), vista: RefCell::default(), parar: RefCell::default() })
    }
    pub fn local(&self) -> Local {
        self.local.borrow().clone()
    }
    pub fn vista(&self) -> Option<Rc<Vista>> {
        self.vista.borrow().clone()
    }
}

type Tarefa = Box<dyn Fn()>;
pub struct Janela {
    pub win: adw::ApplicationWindow,
    toast: adw::ToastOverlay,
    raiz: gtk::Box,
    pub abas: adw::TabView,
    lista: RefCell<Vec<Rc<Aba>>>,
    pagina_menu: RefCell<Option<adw::TabPage>>,
    fechadas: RefCell<Vec<Local>>,
    lateral: paginas::Lateral,
    painel: paginas::Painel,
    centro: gtk::Box,
    capa: arte::Capa,
    /// Retrato da tela anterior, que se dissolve sobre a nova (ver `esmaecer`).
    veu: gtk::Picture,
    /// Guarda sempre o último quadro pintado: um criado na hora vem vazio se algo já mudou (clique, aba).
    quadro: gtk::WidgetPaintable,
    veu_vez: Cell<u32>,
    veu_novo: Cell<bool>,
    anim: RefCell<Option<adw::TimedAnimation>>,
    pilha: gtk::Stack,
    migalhas: gtk::Box,
    endereco: gtk::Entry,
    titulo: gtk::Label,
    sub: gtk::Label,
    pesquisa: gtk::SearchEntry,
    menu_novo: gio::Menu,
    rot_ordem: gtk::Label,
    rot_visao: gtk::Label,
    da_selecao: gtk::Box,
    colar: gtk::Button,
    da_lixeira: gtk::Box,
    bt_painel: gtk::ToggleButton,
    estado: gtk::Label,
    prog: gtk::Box,
    prog_rot: gtk::Label,
    prog_barra: gtk::ProgressBar,
    paned: gtk::Paned,
    sinais: RefCell<Vec<(glib::Object, glib::SignalHandlerId)>>,
}

fn botao(ic: &str, acao: &str, dica: &str) -> gtk::Button {
    gtk::Button::builder().icon_name(ic).action_name(acao).tooltip_text(dica).css_classes(["flat", "icone"]).build()
}
fn menu_botao(ic: &str, rot: Option<&gtk::Label>, menu: &gio::Menu, dica: &str, classe: &str) -> gtk::MenuButton {
    let c = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    c.append(&gtk::Image::from_icon_name(ic));
    if let Some(r) = rot {
        c.append(r);
    }
    gtk::MenuButton::builder().menu_model(menu).child(&c).tooltip_text(dica).css_classes(["flat", classe]).build()
}
fn secao(m: &gio::Menu, titulo: Option<&str>, itens: &[(&str, &str)]) {
    let s = gio::Menu::new();
    for (r, a) in itens {
        s.append(Some(&t(r)), Some(a));
    }
    m.append_section(titulo.map(t).as_deref(), &s);
}
fn item_com(rot: &str, acao: &str, alvo: &str) -> gio::MenuItem {
    let i = gio::MenuItem::new(Some(rot), None);
    i.set_action_and_target_value(Some(acao), Some(&alvo.to_variant()));
    i
}
fn menu_ordem() -> gio::Menu {
    let m = gio::Menu::new();
    let s = gio::Menu::new();
    ORDENS.iter().for_each(|(k, n)| s.append_item(&item_com(&t(n), "win.ordem", k)));
    m.append_section(None, &s);
    secao(&m, None, &[("Crescente", "win.desc::nao"), ("Decrescente", "win.desc::sim")]);
    m
}
fn menu_exibir() -> gio::Menu {
    let m = gio::Menu::new();
    let s = gio::Menu::new();
    VISOES.iter().for_each(|(k, n)| s.append_item(&item_com(&t(n), "win.visao", k)));
    m.append_section(None, &s);
    let s = gio::Menu::new();
    let sub = |r: &str, i: &[(&str, &str)]| {
        let x = gio::Menu::new();
        i.iter().for_each(|(r, a)| x.append(Some(&t(r)), Some(a)));
        s.append_submenu(Some(&t(r)), &x);
        x
    };
    sub("Aparência", &[("Conforme o sistema", "win.aparencia::sistema"), ("Branco", "win.aparencia::branco"), ("Preto", "win.aparencia::preto")]);
    let c = sub("Capa", &[("Grande", "win.capa::grande"), ("Compacta", "win.capa::compacta"), ("Sem capa", "win.capa::nenhuma")]);
    let d = gio::Menu::new();
    let cenas = gio::Menu::new();
    arte::CENAS.iter().for_each(|x| cenas.append_item(&item_com(&arte::nome_cena(x.0), "win.capa-cena", x.0)));
    d.append_submenu(Some(&t("Desenho deste lugar")), &cenas);
    d.append(Some(&t("Usar uma foto neste lugar…")), Some("win.capa-foto"));
    d.append(Some(&t("Voltar à capa padrão")), Some("win.capa-padrao"));
    c.append_section(None, &d);
    sub("Painel lateral", &[("Painel de detalhes", "win.painel::detalhes"), ("Painel de visualização", "win.painel::visualizar"), ("Sem painel", "win.painel::")]);
    m.append_section(None, &s);
    secao(&m, Some("Mostrar"), &[
        ("Pastas em cartões", "win.cartoes"), ("Itens ocultos", "win.ocultos"), ("Extensões de nomes de arquivos", "win.extensoes"), ("Pastas do tema de ícones", "win.pastas-tema"),
        ("Abrir com um clique", "win.clique-unico"),
    ]);
    m
}

impl Janela {
    pub fn nova(app: &adw::Application) -> Rc<Self> {
        let win = adw::ApplicationWindow::builder().application(app).title(t("Explorador de Arquivos")).default_width(1280).default_height(820).width_request(420).height_request(360).icon_name(APP_ID).css_classes(["explorador"]).build();
        let caixa = |v: bool, n: i32| gtk::Box::new(if v { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal }, n);
        // topo: abas e botões da janela; embaixo, a navegação: setas, caminho e pesquisa
        let abas = adw::TabView::new();
        let topo = caixa(false, 2);
        topo.add_css_class("topo");
        let nav = caixa(false, 2);
        nav.add_css_class("navegacao");
        for (i, a, d) in [("go-previous-symbolic", "win.voltar", "Voltar (Alt+←)"), ("go-next-symbolic", "win.avancar", "Avançar (Alt+→)"), ("go-up-symbolic", "win.acima", "Subir um nível (Alt+↑)"), ("view-refresh-symbolic", "win.atualizar", "Atualizar (F5)")] {
            nav.append(&botao(i, a, &t(d)));
        }
        let faixa = adw::TabBar::builder().view(&abas).autohide(false).expand_tabs(false).build();
        // largura só das abas que existem (o "+" fica logo depois da última), encolhendo quando são muitas
        let so_abas = arte::SoAbas::nova(&faixa);
        topo.append(&so_abas);
        topo.append(&botao("list-add-symbolic", "win.nova-aba", &t("Nova aba (Ctrl+T)")));
        topo.append(&gtk::Box::builder().hexpand(true).build());
        topo.append(&gtk::WindowControls::new(gtk::PackType::End));

        let migalhas = caixa(false, 0);
        migalhas.add_css_class("caminho");
        let endereco = gtk::Entry::builder().hexpand(true).css_classes(["endereco"]).build();
        let pilha = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).transition_duration(100).vhomogeneous(false).build();
        let rol = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::External).vscrollbar_policy(gtk::PolicyType::Never).hexpand(true).child(&migalhas).build();
        rol.hadjustment().connect_changed(|a| { let a = a.clone(); glib::idle_add_local_once(move || a.set_value(a.upper() - a.page_size())); }); // caminho comprido: mostra o final
        pilha.add_named(&rol, Some("migalhas"));
        pilha.add_named(&endereco, Some("entrada"));
        pilha.add_css_class("barra-caminho");
        nav.append(&pilha);
        let pesquisa = gtk::SearchEntry::builder().css_classes(["procurar"]).width_chars(10).max_width_chars(28).build();
        nav.append(&pesquisa);

        // capa (só nos lugares do sistema): título e resumo por cima do desenho
        let capa = arte::Capa::nova();
        let titulo = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["capa-titulo", "serifa"]).build();
        let sub = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["capa-sub"]).build();
        let txt = caixa(true, 0);
        txt.add_css_class("capa-texto");
        txt.set_valign(gtk::Align::End);
        txt.append(&titulo);
        txt.append(&sub);
        let sobre = gtk::Overlay::builder().child(&capa).build();
        sobre.add_overlay(&txt);

        // comandos
        let menu_novo = gio::Menu::new();
        let rot = |s: &str| gtk::Label::new(Some(s));
        let (rot_novo, rot_ordem, rot_visao) = (rot(&t("Novo")), rot(""), rot(""));
        let com = caixa(false, 2);
        com.add_css_class("comandos");
        com.append(&menu_botao("list-add-symbolic", Some(&rot_novo), &menu_novo, &t("Novo item (Ctrl+Shift+N: pasta)"), "novo"));
        com.append(&menu_botao("view-sort-descending-symbolic", Some(&rot_ordem), &menu_ordem(), &t("Classificar"), "fraco"));
        com.append(&menu_botao("view-list-symbolic", Some(&rot_visao), &menu_exibir(), &t("Exibir"), "fraco"));
        let mais = gio::Menu::new();
        secao(&mais, None, &[("Desfazer", "win.desfazer"), ("Selecionar tudo", "win.selecionar-tudo"), ("Desmarcar tudo", "win.desmarcar"), ("Inverter seleção", "win.inverter")]);
        secao(&mais, None, &[("Copiar caminho", "win.copiar-caminho"), ("Abrir no Terminal", "win.terminal"), ("Fixar no Acesso rápido", "win.fixar"), ("Propriedades", "win.propriedades")]);
        secao(&mais, None, &[("Nova janela", "win.nova-janela"), ("Ícones mais bonitos (Configurações)", "win.icones"), ("Atalhos de teclado", "win.atalhos"), ("Sobre o Explorador", "win.sobre")]);
        com.append(&menu_botao("view-more-symbolic", None, &mais, &t("Ver mais"), "icone"));
        let sep = || gtk::Separator::new(gtk::Orientation::Vertical);
        let colar = botao("edit-paste-symbolic", "win.colar", &t("Colar (Ctrl+V)"));
        com.append(&colar);
        let da_selecao = caixa(false, 2);
        da_selecao.append(&sep());
        for (i, a, d) in [("edit-cut-symbolic", "win.recortar", "Recortar (Ctrl+X)"), ("edit-copy-symbolic", "win.copiar", "Copiar (Ctrl+C)"), ("document-edit-symbolic", "win.renomear", "Renomear (F2)"), ("emblem-shared-symbolic", "win.compartilhar", "Compartilhar"), ("user-trash-symbolic", "win.excluir", "Excluir (Del), Shift+Del exclui de vez")] {
            da_selecao.append(&botao(i, a, &t(d)));
        }
        com.append(&da_selecao);
        let da_lixeira = caixa(false, 2);
        da_lixeira.append(&sep());
        for (r, a) in [("Restaurar", "win.restaurar"), ("Esvaziar Lixeira", "win.esvaziar-lixeira")] {
            da_lixeira.append(&gtk::Button::builder().label(t(r)).action_name(a).css_classes(["flat"]).build());
        }
        com.append(&da_lixeira);
        com.append(&gtk::Box::builder().hexpand(true).build());
        let bt_painel = gtk::ToggleButton::builder().icon_name("sidebar-show-right-symbolic").tooltip_text(t("Painel de detalhes (Alt+Shift+P)")).css_classes(["flat", "icone"]).build();
        com.append(&bt_painel);

        // estado
        let est = caixa(false, 8);
        est.add_css_class("estado");
        let estado = gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build();
        let prog = gtk::Box::builder().spacing(10).visible(false).build();
        let prog_rot = gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::Middle).max_width_chars(60).build();
        let prog_barra = gtk::ProgressBar::builder().valign(gtk::Align::Center).width_request(170).build();
        let parar = gtk::Button::builder().icon_name("process-stop-symbolic").tooltip_text(t("Cancelar")).css_classes(["flat"]).build();
        parar.connect_clicked(|_| ops::CANCELAR.store(true, Ordering::Relaxed));
        prog.append(&prog_rot);
        prog.append(&prog_barra);
        prog.append(&parar);
        est.append(&estado);
        est.append(&prog);

        let col = caixa(true, 0);
        col.set_hexpand(true);
        [sobre.upcast_ref::<gtk::Widget>(), com.upcast_ref(), abas.upcast_ref()].into_iter().for_each(|w| col.append(w));
        abas.set_vexpand(true);
        let lateral = paginas::Lateral::nova();
        let painel = paginas::Painel::nova();
        let meio = caixa(false, 18);
        meio.append(&col);
        let ao_lado = gtk::Box::new(gtk::Orientation::Horizontal, 0); // some em janela estreita sem mudar a escolha
        ao_lado.append(&painel.raiz);
        meio.append(&ao_lado);
        let centro = caixa(true, 0);
        centro.set_margin_start(22);
        meio.set_margin_end(26);
        est.set_margin_end(26);
        let alca = gtk::WindowHandle::builder().child(&topo).margin_end(10).build();
        nav.set_margin_end(26);
        centro.append(&alca);
        centro.append(&nav);
        centro.append(&meio);
        centro.append(&est);
        let paned = gtk::Paned::builder().start_child(&lateral.raiz).end_child(&centro).position(cfg::v("lateral").as_i64().unwrap_or(230) as i32).shrink_start_child(false).shrink_end_child(false).resize_start_child(false).css_classes(["sem-linha"]).build();
        let raiz = caixa(true, 0);
        raiz.append(&paned);
        paned.set_vexpand(true);
        let toast = adw::ToastOverlay::new();
        let veu = gtk::Picture::builder().content_fit(gtk::ContentFit::Fill).can_target(false).can_focus(false).visible(false).css_classes(["veu"]).accessible_role(gtk::AccessibleRole::Presentation).build();
        let palco = gtk::Overlay::builder().child(&raiz).build();
        palco.add_overlay(&veu);
        let quadro = gtk::WidgetPaintable::new(Some(&raiz));
        toast.set_child(Some(&palco));
        win.set_content(Some(&toast));

        // janela estreita: some primeiro o texto dos botões, depois a barra lateral
        let estreita = |l: f64| adw::Breakpoint::new(adw::BreakpointCondition::new_length(adw::BreakpointConditionLengthType::MaxWidth, l, adw::LengthUnit::Px));
        let nao = false.to_value();
        let c = estreita(1240.0);
        c.add_setter(&rot_ordem, "visible", Some(&nao));
        c.add_setter(&rot_visao, "visible", Some(&nao));
        win.add_breakpoint(c);
        let a = estreita(1040.0);
        a.add_setter(&ao_lado, "visible", Some(&nao));
        a.add_setter(&rot_ordem, "visible", Some(&nao));
        a.add_setter(&rot_visao, "visible", Some(&nao));
        win.add_breakpoint(a);
        let b = estreita(760.0);
        for w in [&rot_ordem, &rot_visao, &rot_novo] {
            b.add_setter(w, "visible", Some(&nao));
        }
        b.add_setter(&pesquisa, "max-width-chars", Some(&14.to_value()));
        b.add_setter(&ao_lado, "visible", Some(&nao));
        b.add_setter(&lateral.raiz, "visible", Some(&nao));
        win.add_breakpoint(b);

        let j = Rc::new(Janela {
            win, toast, raiz, abas, lista: RefCell::default(), pagina_menu: RefCell::default(), fechadas: RefCell::default(), lateral, painel, centro, capa, veu, quadro, veu_vez: Cell::default(), veu_novo: Cell::default(), anim: RefCell::default(),
            pilha, migalhas, endereco, titulo, sub, pesquisa, menu_novo, rot_ordem, rot_visao, da_selecao, colar, da_lixeira, bt_painel, estado, prog, prog_rot, prog_barra, paned, sinais: RefCell::default(),
        });
        JANELAS.with_borrow_mut(|v| v.push(j.clone()));
        j.acoes();
        j.ligar(&rol);
        j.lateral.ligar(&j);
        j.lateral.montar(&j);
        j.aplicar_painel();
        j.altura_capa(false);
        j
    }

    fn ligar(self: &Rc<Self>, rol: &gtk::ScrolledWindow) {
        let j = self.clone();
        let m = gio::Menu::new();
        secao(&m, None, &[("Duplicar aba", "win.aba-duplicar"), ("Abrir em nova janela", "win.aba-janela")]);
        secao(&m, None, &[("Fechar aba", "win.aba-fechar"), ("Fechar outras abas", "win.aba-outras"), ("Fechar abas à direita", "win.aba-direita")]);
        self.abas.set_menu_model(Some(&m));
        self.abas.connect_setup_menu(fr!(j, _, p => if p.is_some() { *j.pagina_menu.borrow_mut() = p.cloned(); }));
        self.abas.connect_selected_page_notify(fr!(j, _ => { j.esmaecer(); j.local_mudou(); }));
        let f = Rc::downgrade(self);
        self.abas.connect_close_page(move |v, p| {
            if let Some(j) = f.upgrade() && let Some(a) = j.aba_de(p) {
                j.fechadas.borrow_mut().push(a.local());
            }
            v.close_page_finish(p, true);
            glib::Propagation::Stop
        });
        let app = self.win.application().and_downcast::<adw::Application>().unwrap();
        self.abas.connect_create_window(move |_| {
            let n = Janela::nova(&app);
            n.win.present();
            Some(n.abas.clone())
        });
        self.abas.connect_page_detached(fr!(j, v, p, _ => {
            let c = p.child();
            let a = j.lista.borrow().iter().position(|a| *a.caixa.upcast_ref::<gtk::Widget>() == c);
            if let Some(a) = a {
                let a = j.lista.borrow_mut().remove(a);
                a.parar.borrow().store(true, Ordering::Relaxed);
                SOLTA.set(Some(a));
                glib::idle_add_local_once(|| { SOLTA.take(); });
            }
            if v.n_pages() == 0 {
                let w = j.win.clone();
                glib::idle_add_local_once(move || w.close());
            }
        }));
        self.abas.connect_page_attached(fr!(j, _, p, _ => {
            // aba que veio de outra janela: passa a obedecer a esta
            if let Some(a) = SOLTA.take().filter(|a| *a.caixa.upcast_ref::<gtk::Widget>() == p.child()) {
                j.lista.borrow_mut().push(a.clone());
                let l = a.local();
                glib::idle_add_local_once(fr!(j, => j.ir_na(&a, l, false, None)));
            }
        }));

        // caminho: clique no vazio vira campo de texto
        let g = gtk::GestureClick::new();
        g.connect_released(fr!(j, g, _, x, y => {
            let w = g.widget().and_then(|w| w.pick(x, y, gtk::PickFlags::DEFAULT));
            if w.is_none_or(|w| !w.is::<gtk::Button>() && w.ancestor(gtk::Button::static_type()).is_none()) {
                j.editar_caminho(true);
            }
        }));
        rol.add_controller(g);
        self.endereco.connect_activate(fr!(j, e => j.digitado(&e.text())));
        let k = gtk::EventControllerKey::new();
        let f = Rc::downgrade(self);
        k.connect_key_pressed(move |_, k, _, _| match f.upgrade() {
            Some(j) if k == gdk::Key::Escape => {
                j.editar_caminho(false);
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        self.endereco.add_controller(k);
        let fo = gtk::EventControllerFocus::new();
        fo.connect_leave(fr!(j, _ => u::daqui(150, fr!(j, => j.pilha.set_visible_child_name("migalhas")))));
        self.endereco.add_controller(fo);

        self.pesquisa.connect_search_changed(fr!(j, e => if let Some(v) = j.vista() && !matches!(j.local(), Local::Busca(..)) { v.filtrar(&e.text()); }));
        self.pesquisa.connect_activate(fr!(j, e => {
            let s = e.text().trim().to_string();
            if !s.is_empty() {
                let p = match j.local() {
                    Local::Busca(p, _) => p,
                    l => l.caminho().unwrap_or_else(u::casa),
                };
                j.ir(Local::Busca(p, s), None);
            }
        }));
        self.pesquisa.connect_stop_search(fr!(j, e => {
            e.set_text("");
            if let Some(v) = j.vista() {
                v.focar();
            }
        }));
        self.bt_painel.connect_toggled(fr!(j, b => if b.is_active() == cfg::s("painel").is_empty() { j.definir_painel(if b.is_active() { "detalhes" } else { "" }); }));
        self.paned.connect_position_notify(|p| cfg::grava("lateral", p.position()));
        let cb = self.win.clipboard();
        let s = cb.connect_changed(fr!(j, _ => j.pode_colar()));
        self.sinais.borrow_mut().push((cb.upcast(), s));
        // guarda o monitor junto do sinal: o VolumeMonitor::get() de depois pode ser outro objeto
        let vm = gio::VolumeMonitor::get();
        let monta = fr!(j, => u::daqui(600, fr!(j, => {
            j.atualizar_lateral();
            if j.local() == Local::Computador { j.refazer(); }
        })));
        let (a, b, c, d) = (monta.clone(), monta.clone(), monta.clone(), monta);
        let ids = [vm.connect_mount_added(move |_, _| a()), vm.connect_mount_removed(move |_, _| b()), vm.connect_volume_added(move |_, _| c()), vm.connect_volume_removed(move |_, _| d())];
        self.sinais.borrow_mut().extend(ids.map(|i| (vm.clone().upcast(), i)));
        self.win.connect_default_height_notify(fr!(j, _ => j.altura_capa(false)));
        self.win.connect_maximized_notify(fr!(j, _ => u::daqui(200, fr!(j, => j.altura_capa(false)))));
        self.win.connect_close_request(fr_fecha(self));
    }

    fn fechou(&self) {
        cfg::descarregar();
        for (o, s) in self.sinais.take() {
            o.disconnect(s);
        }
        self.lista.borrow().iter().for_each(|a| a.parar.borrow().store(true, Ordering::Relaxed));
        self.lista.take().iter().for_each(|a| { a.vista.take(); });
        let w = self.win.clone();
        glib::idle_add_local_once(move || {
            JANELAS.with_borrow_mut(|v| v.retain(|j| j.win != w));
            // devolve ao sistema o que a janela usava: o programa continua residente
            u::daqui(1500, || unsafe { libc::malloc_trim(0); });
        });
    }

    // ── ações ──
    fn acao(self: &Rc<Self>, nome: &str, f: impl Fn(&Rc<Self>) + 'static) {
        let a = gio::SimpleAction::new(nome, None);
        let j = self.clone();
        a.connect_activate(fr!(j, _, _ => f(&j)));
        self.win.add_action(&a);
    }
    fn acao_com<T: glib::variant::StaticVariantType + glib::variant::FromVariant>(self: &Rc<Self>, nome: &str, f: impl Fn(&Rc<Self>, T) + 'static) {
        let a = gio::SimpleAction::new(nome, Some(&T::static_variant_type()));
        let j = self.clone();
        a.connect_activate(fr!(j, _, v => if let Some(v) = v.and_then(|v| v.get::<T>()) { f(&j, v); }));
        self.win.add_action(&a);
    }
    fn opcao(self: &Rc<Self>, nome: &str, inicial: glib::Variant, f: impl Fn(&Rc<Self>, &glib::Variant) + 'static) {
        let tipo = inicial.type_().to_owned();
        let a = gio::SimpleAction::new_stateful(nome, (tipo.as_str() == "s").then_some(&*tipo), &inicial);
        let j = self.clone();
        a.connect_change_state(fr!(j, a, v => if let Some(v) = v { j.esmaecer(); a.set_state(v); f(&j, v); }));
        self.win.add_action(&a);
    }
    fn acoes(self: &Rc<Self>) {
        let nav = |d: isize| move |j: &Rc<Self>| if let Some(a) = j.aba() {
            let p = a.pos.get() as isize + d;
            let l = a.historia.borrow().get(p as usize).cloned();
            if let (true, Some(l)) = (p >= 0, l) {
                a.pos.set(p as usize);
                j.ir_na(&a, l, false, None);
            }
        };
        self.acao("voltar", nav(-1));
        self.acao("avancar", nav(1));
        self.acao("acima", |j| j.acima());
        self.acao("atualizar", |j| j.atualizar());
        self.acao("inicio", |j| j.ir(Local::Inicio, None));
        self.acao("endereco", |j| j.editar_caminho(true));
        self.acao("pesquisar", |j| { j.pesquisa.grab_focus(); });
        self.acao("nova-aba", |j| { j.nova_aba(None, None, false); });
        self.acao("fechar-aba", |j| if let Some(p) = j.abas.selected_page() { j.abas.close_page(&p); });
        self.acao("reabrir-aba", |j| { let l = j.fechadas.borrow_mut().pop(); if l.is_some() { j.nova_aba(l, None, false); } });
        let troca = |d: i32| move |j: &Rc<Self>| if let Some(p) = j.abas.selected_page() {
            let n = j.abas.n_pages();
            j.abas.set_selected_page(&j.abas.nth_page((j.abas.page_position(&p) + d).rem_euclid(n)));
        };
        self.acao("proxima-aba", troca(1));
        self.acao("aba-anterior", troca(-1));
        self.acao_com("aba-n", |j, n: i32| {
            let c = j.abas.n_pages();
            j.abas.set_selected_page(&j.abas.nth_page(if n < 9 { n.min(c) - 1 } else { c - 1 }));
        });
        self.acao("aba-duplicar", |j| { let a = j.pagina_menu.borrow().as_ref().and_then(|p| j.aba_de(p)).or_else(|| j.aba()); if let Some(a) = a { j.nova_aba(Some(a.local()), None, false); } });
        self.acao("aba-janela", |j| { let a = j.pagina_menu.borrow().as_ref().and_then(|p| j.aba_de(p)).or_else(|| j.aba()); if let Some(a) = a { crate::abrir_janela(vec![Some(a.local())]); } });
        let pag = |f: fn(&adw::TabView, &adw::TabPage)| move |j: &Rc<Self>| { let p = j.pagina_menu.borrow().clone(); if let Some(p) = p { f(&j.abas, &p); } };
        self.acao("aba-fechar", pag(|v, p| v.close_page(p)));
        self.acao("aba-outras", pag(|v, p| v.close_other_pages(p)));
        self.acao("aba-direita", pag(|v, p| v.close_pages_after(p)));
        self.acao("nova-janela", |j| crate::abrir_janela(vec![Some(j.local())]));
        self.acao("abrir", |j| j.abrir_selecao());
        self.acao("abrir-nova-aba", |j| for i in j.selecao().iter().filter(|i| u::eh_pasta(i)) { j.nova_aba(u::arquivo_de(i).map(Local::Arq), None, true); });
        self.acao("abrir-com", |j| j.abrir_com());
        self.acao_com("abrir-com-app", |j, id: String| if let Some(a) = gio::AppInfo::all().into_iter().find(|a| a.id().is_some_and(|x| x == id)) { j.lancar(&a, &j.arquivos()); });
        self.acao("novo-pasta", |j| if let Some(p) = j.pasta() {
            match ops::nova_pasta(&p) {
                Ok(a) => j.renomear_quando_aparecer(&a),
                Err(e) => j.aviso(&tf!("Não foi possível criar a pasta: %1", e), 5),
            }
        });
        self.acao("novo-texto", |j| j.novo_arquivo(&t("Novo documento de texto.txt"), b""));
        self.acao("novo-vazio", |j| j.novo_arquivo(&t("Novo arquivo"), b""));
        self.acao_com("novo-modelo", |j, p: String| if let Ok(b) = std::fs::read(&p) { j.novo_arquivo(&u::base(&p), &b); });
        self.acao("recortar", |j| j.copiar(true));
        self.acao("copiar", |j| j.copiar(false));
        self.acao("colar", |j| j.colar());
        self.acao("renomear", |j| j.renomear());
        self.acao("compartilhar", |j| j.compartilhar());
        self.acao("excluir", |j| j.excluir(false));
        self.acao("excluir-definitivo", |j| j.excluir(true));
        self.acao("desfazer", |_| ops::desfazer());
        self.acao("selecionar-tudo", |j| if let Some(v) = j.vista() { v.selecao.select_all(); });
        self.acao("desmarcar", |j| if let Some(v) = j.vista() { v.selecao.unselect_all(); });
        self.acao("inverter", |j| if let Some(v) = j.vista() { v.inverter(); });
        self.acao("copiar-caminho", |j| {
            let c = Some(j.caminhos()).filter(|c| !c.is_empty()).unwrap_or_else(|| j.pasta().into_iter().collect());
            if !c.is_empty() {
                j.win.clipboard().set_text(&c.iter().map(|c| if c.contains(' ') { format!("\"{c}\"") } else { c.clone() }).collect::<Vec<_>>().join("\n"));
                j.aviso(&t("Caminho copiado"), 1);
            }
        });
        self.acao("terminal", |j| if let Some(p) = j.selecao().iter().find(|i| u::eh_pasta(i)).and_then(u::caminho_de).or_else(|| j.pasta()) { terminal(&p); });
        self.acao("propriedades", |j| j.propriedades(None));
        self.acao("fixar", |j| {
            let s: Vec<_> = j.selecao().iter().filter(|i| u::eh_pasta(i)).filter_map(u::caminho_de).collect();
            j.fixar(if s.is_empty() { j.pasta().into_iter().collect() } else { s });
        });
        self.acao("favorito", |j| j.favorito(&j.caminhos()));
        self.acao("compactar", |j| {
            let c = j.caminhos();
            if let Some(p) = c.first() {
                let b = if c.len() > 1 { u::base(&u::pai(p)) } else if Path::new(p).is_dir() { u::base(p) } else { u::separa_ext(&u::base(p)).0 };
                let z = u::nome_livre(&u::pai(p), &format!("{b}.zip"));
                ops::compactar(c.clone(), z.clone());
                if let Some(v) = j.vista() { v.quando_aparecer(u::base(&z), || {}); }
            }
        });
        self.acao("extrair", |j| if let Some(c) = j.caminhos().first() { extrair(c); });
        self.acao("papel-parede", |j| if let Some(c) = j.caminhos().first() && u::rodar("simba-theme-bg-set", std::slice::from_ref(c)) { j.aviso(&t("Papel de parede alterado"), 1); });
        self.acao("enviar-celular", |j| { u::rodar("localsend", &j.caminhos()); });
        self.acao("enviar-email", |j| { u::rodar("xdg-email", &j.caminhos().into_iter().flat_map(|c| ["--attach".into(), c]).collect::<Vec<_>>()); });
        self.acao("remoto", |j| j.ir(Local::Remoto, None));
        self.acao_com("enviar-remoto", |j, id: String| remoto::enviar(id, j.caminhos(), String::new()));
        self.acao("restaurar", |j| if let Some(v) = j.vista().filter(|v| v.lixeira()) {
            let s = Some(v.selecionados()).filter(|s| !s.is_empty()).unwrap_or_else(|| (0..v.n()).filter_map(|p| v.item(p)).collect());
            ops::restaurar(s.iter().filter_map(u::arquivo_de).map(|f| f.uri().into()).collect());
        });
        self.acao("esvaziar-lixeira", |j| j.confirmar(&t("Esvaziar a Lixeira?"), &t("Todos os itens da Lixeira serão apagados de vez."), &t("Esvaziar"), ops::esvaziar));
        self.acao("zoom-mais", |j| if let Some(v) = j.vista() { v.zoom(1); });
        self.acao("zoom-menos", |j| if let Some(v) = j.vista() { v.zoom(-1); });
        self.acao("tela-cheia", |j| if j.win.is_fullscreen() { j.win.unfullscreen() } else { j.win.fullscreen() });
        self.acao("atalhos", |j| crate::dialogos::atalhos(&j.win));
        self.acao("icones", |_| { u::rodar("/usr/bin/configuracoes", &["personalizacao".into(), "icones".into()]); });
        self.acao("sobre", |j| adw::AboutDialog::builder().application_name(t("Explorador de Arquivos")).application_icon(APP_ID).version(env!("CARGO_PKG_VERSION")).developer_name("Renan").comments(t("Gerenciador de arquivos do Simba OS.")).license_type(gtk::License::MitX11).build().present(Some(&j.win)));
        self.acao_com("visao-n", |j, n: i32| if let Some(v) = VISOES.iter().rev().nth(n as usize) { j.definir_visao(v.0); });
        let alterna = |m: &'static str| move |j: &Rc<Self>| j.definir_painel(if cfg::s("painel") == m { "" } else { m });
        self.acao("painel-detalhes", alterna("detalhes"));
        self.acao("painel-visualizar", alterna("visualizar"));
        self.acao("menu-teclado", |j| if let Some(v) = j.vista() { j.menu_contexto(j.win.width() as f64 / 2.0, j.win.height() as f64 / 3.0, !v.posicoes().is_empty()); });
        self.acao_com("capa-cena", |j, id: String| j.trocar_capa(Some(format!("cena:{id}"))));
        self.acao("capa-padrao", |j| j.trocar_capa(None));
        self.acao("capa-foto", |j| {
            let f = gtk::FileFilter::new();
            f.add_pixbuf_formats();
            f.set_name(Some(&t("Imagens")));
            let l = gio::ListStore::from_iter([f]);
            let j2 = j.clone();
            gtk::FileDialog::builder().title(t("Foto da capa")).filters(&l).build().open(Some(&j.win), gio::Cancellable::NONE, fr!(j2, r => if let Some(p) = r.ok().and_then(|f| u::texto(f.path())) { j2.trocar_capa(Some(p)); }));
        });
        let st = |v: &glib::Variant| v.get::<String>().unwrap_or_default();
        let bo = |v: &glib::Variant| v.get::<bool>().unwrap_or_default();
        let s = |k: &str| cfg::s(k).to_variant();
        self.opcao("ordem", s("ordem"), move |j, v| { if let Some(x) = j.vista() { x.definir_ordem(Some(&st(v)), None); } j.estados(); });
        self.opcao("desc", (if cfg::b("desc") { "sim" } else { "nao" }).to_variant(), move |j, v| { if let Some(x) = j.vista() { x.definir_ordem(None, Some(st(v) == "sim")); } j.estados(); });
        self.opcao("visao", s("visao"), move |j, v| j.definir_visao(&st(v)));
        self.opcao("painel", s("painel"), move |j, v| j.definir_painel(&st(v)));
        self.opcao("capa", s("capa"), move |_, v| { cfg::grava("capa", st(v)); todas().iter().for_each(|j| j.altura_capa(true)); });
        self.opcao("aparencia", s("aparencia"), move |_, v| { cfg::grava("aparencia", st(v)); arte::reaplicar(); });
        for (nome, k) in [("ocultos", "ocultos"), ("extensoes", "extensoes"), ("clique-unico", "cliqueUnico"), ("cartoes", "cartoes"), ("pastas-tema", "pastasDoTema")] {
            self.opcao(nome, cfg::b(k).to_variant(), move |_, v| {
                cfg::grava(k, bo(v));
                for j in todas() {
                    if let Some(a) = j.win.lookup_action(nome).and_downcast::<gio::SimpleAction>() {
                        a.set_state(v);
                    }
                    for a in j.lista.borrow().iter() {
                        if let Some(x) = a.vista() {
                            if k == "ocultos" { x.refiltrar(); }
                            x.montar();
                        }
                    }
                    if k == "pastasDoTema" && j.vista().is_none() { j.refazer(); }
                }
            });
        }
    }
    fn liga(&self, a: &str, sim: bool) {
        if let Some(a) = self.win.lookup_action(a).and_downcast::<gio::SimpleAction>() {
            a.set_enabled(sim);
        }
    }
    /// Menus e botões mostram a ordem e a visão da pasta atual.
    pub fn estados(&self) {
        let põe = |a: &str, v: &str| if let Some(a) = self.win.lookup_action(a).and_downcast::<gio::SimpleAction>() { a.set_state(&v.to_variant()); };
        if let Some(v) = self.vista() {
            let (o, vi, d) = (v.ordem.borrow().clone(), v.visao.borrow().clone(), v.desc.get());
            põe("ordem", &o);
            põe("visao", &vi);
            põe("desc", if d { "sim" } else { "nao" });
            self.rot_ordem.set_label(&match (o.as_str(), d) {
                ("nome", false) => t("Por nome"),
                ("nome", true) => t("Por nome, de Z a A"),
                ("data", false) => t("Mais antigos"),
                ("data", true) => t("Mais recentes"),
                ("tamanho", false) => t("Menores primeiro"),
                ("tamanho", true) => t("Maiores primeiro"),
                _ => t("Por tipo"),
            });
            self.rot_visao.set_label(&VISOES.iter().find(|x| x.0 == vi).map(|x| t(x.1)).unwrap_or_default());
        } else {
            self.rot_ordem.set_label(&t("Classificar"));
            self.rot_visao.set_label(&t("Exibir"));
        }
    }

    // ── abas e navegação ──
    fn aba_de(&self, p: &adw::TabPage) -> Option<Rc<Aba>> {
        let c = p.child();
        self.lista.borrow().iter().find(|a| *a.caixa.upcast_ref::<gtk::Widget>() == c).cloned()
    }
    pub fn aba(&self) -> Option<Rc<Aba>> {
        self.abas.selected_page().and_then(|p| self.aba_de(&p))
    }
    pub fn vista(&self) -> Option<Rc<Vista>> {
        self.aba().and_then(|a| a.vista())
    }
    pub fn local(&self) -> Local {
        self.aba().map(|a| a.local()).unwrap_or(Local::Inicio)
    }
    fn pasta(&self) -> Option<String> {
        self.local().caminho()
    }
    pub fn nova_aba(self: &Rc<Self>, l: Option<Local>, sel: Option<String>, atras: bool) -> Rc<Aba> {
        let l = l.unwrap_or_else(|| if cfg::s("abrirEm") == "pessoal" { pasta(&u::casa()) } else { Local::Inicio });
        let a = Aba::nova();
        self.lista.borrow_mut().push(a.clone());
        *a.local.borrow_mut() = l.clone();
        let p = match self.abas.selected_page() {
            Some(s) => self.abas.insert(&a.caixa, self.abas.page_position(&s) + 1),
            None => self.abas.append(&a.caixa),
        };
        if !atras {
            self.abas.set_selected_page(&p);
        }
        self.ir_na(&a, l, true, sel);
        a
    }
    pub fn ir(self: &Rc<Self>, l: Local, sel: Option<String>) {
        let (l, sel) = resolver(l, sel);
        match self.aba() {
            Some(a) => self.ir_na(&a, l, true, sel),
            None => drop(self.nova_aba(Some(l), sel, false)),
        }
    }
    pub fn refazer(self: &Rc<Self>) {
        if let Some(a) = self.aba() {
            let l = a.local();
            self.ir_na(&a, l, false, None);
        }
    }
    fn ir_na(self: &Rc<Self>, a: &Rc<Aba>, l: Local, registrar: bool, sel: Option<String>) {
        // digitando na pesquisa a tela muda a cada letra: aí a troca é seca
        if self.aba().is_some_and(|x| Rc::ptr_eq(&x, a)) && !matches!((&*a.local.borrow(), &l), (Local::Busca(..), Local::Busca(..))) {
            self.esmaecer();
        }
        a.parar.replace(Arc::default()).store(true, Ordering::Relaxed);
        if registrar {
            let mut h = a.historia.borrow_mut();
            if !h.is_empty() {
                h.truncate(a.pos.get() + 1);
            }
            h.push(l.clone());
            a.pos.set(h.len() - 1);
        }
        *a.local.borrow_mut() = l.clone();
        let parar = a.parar.borrow().clone();
        let mut vista = None;
        let w: gtk::Widget = match &l {
            Local::Inicio => paginas::inicio(self),
            Local::Computador => paginas::computador(self),
            Local::Nuvem => paginas::nuvem(self),
            Local::Remoto => paginas::remoto(self),
            _ => {
                let v = match &l {
                    Local::Arq(f) => {
                        let longe = u::texto(f.path()).is_some_and(|p| remoto::dentro(&p)) && remoto::rapido();
                        let fonte = if longe { Fonte::Aparelho(remoto::Lista::nova(f)) } else { Fonte::Pasta(crate::pasta::Pasta::nova(f)) };
                        Vista::nova(self, Some(f.clone()), fonte, None)
                    }
                    Local::Busca(p, s) => {
                        let v = Vista::nova(self, None, Fonte::Fixa(gio::ListStore::new::<gio::FileInfo>(), Rc::new(Cell::new(true))), Some("detalhes"));
                        procurar(&v, p.clone(), s.clone(), parar);
                        v
                    }
                    _ => {
                        let v = Vista::nova(self, None, Fonte::Fixa(gio::ListStore::new::<gio::FileInfo>(), Rc::new(Cell::new(true))), Some("grande"));
                        *v.ordem.borrow_mut() = "data".into();
                        v.desc.set(true);
                        galeria(&v, parar);
                        v
                    }
                };
                vista = Some(v.clone());
                v.raiz.clone().upcast()
            }
        };
        while let Some(c) = a.caixa.first_child() {
            a.caixa.remove(&c);
        }
        w.set_vexpand(true);
        a.caixa.append(&w);
        *a.vista.borrow_mut() = vista.clone();
        if let (Some(v), Some(s)) = (&vista, sel) {
            v.quando_aparecer(s, || {});
        }
        let p = self.abas.page(&a.caixa);
        p.set_title(&l.titulo());
        p.set_icon(Some(&l.icone()));
        if self.aba().is_some_and(|x| Rc::ptr_eq(&x, a)) {
            self.local_mudou();
            if let Some(v) = vista && !self.pesquisa.has_focus() {
                glib::idle_add_local_once(move || v.focar());
            }
        }
    }
    /// Chamar antes de trocar o que está na tela: a imagem de agora fica por cima e se dissolve. A tela
    /// nova já está viva por baixo e recebe os cliques, então nada espera pela animação.
    fn esmaecer(self: &Rc<Self>) {
        const ESPERA: i64 = 120_000; // tempo que uma pasta tem para se encher antes de começar
        if self.veu_novo.get() || !self.raiz.is_mapped() || !self.win.settings().is_gtk_enable_animations() {
            return;
        }
        let dura = std::env::var("EXPLORADOR_ESMAECER").ok().and_then(|x| x.parse().ok()).unwrap_or(140.0) * 1000.0; // ms; os testes alongam para fotografar o meio
        self.veu.set_paintable(Some(&self.quadro.current_image()));
        self.veu.set_opacity(1.0);
        self.veu.set_visible(true);
        self.veu_novo.set(true);
        let vez = self.veu_vez.get().wrapping_add(1);
        self.veu_vez.set(vez);
        let j = Rc::downgrade(self);
        let (nasceu, comeco) = (Cell::new(0), Cell::new(0));
        self.veu.add_tick_callback(move |veu, relogio| {
            let Some(j) = j.upgrade().filter(|j| j.veu_vez.get() == vez) else { return glib::ControlFlow::Break };
            j.veu_novo.set(false);
            let agora = relogio.frame_time();
            if nasceu.get() == 0 {
                nasceu.set(agora);
                return glib::ControlFlow::Continue;
            }
            if comeco.get() == 0 {
                if agora - nasceu.get() < ESPERA && j.vista().is_some_and(|v| v.carregando() && v.n() == 0) {
                    return glib::ControlFlow::Continue;
                }
                comeco.set(agora);
            }
            let p = (agora - comeco.get()) as f64 / dura;
            if p >= 1.0 {
                veu.set_visible(false);
                veu.set_paintable(gdk::Paintable::NONE);
                return glib::ControlFlow::Break;
            }
            veu.set_opacity((1.0 - p).powi(3));
            glib::ControlFlow::Continue
        });
    }
    fn acima(self: &Rc<Self>) {
        if let Local::Arq(f) = self.local() {
            match f.parent() {
                Some(p) if u::texto(p.path()) == Some(remoto::raiz()) => self.ir(Local::Remoto, None),
                Some(p) => self.ir(Local::Arq(p), f.basename().map(|b| b.to_string_lossy().into())),
                None => self.ir(Local::Computador, None),
            }
        }
    }
    fn local_mudou(self: &Rc<Self>) {
        let Some(a) = self.aba() else { return };
        let l = a.local();
        let tit = l.titulo();
        self.win.set_title(Some(&tf!("%1 — Explorador de Arquivos", tit)));
        self.titulo.set_label(&tit);
        self.montar_migalhas(&l);
        if l.tem_capa() {
            self.capa.mostrar(&l.chave());
        }
        self.altura_capa(true);
        ["capa-cena", "capa-foto", "capa-padrao"].iter().for_each(|x| self.liga(x, l.tem_capa()));
        self.lateral.marcar(&l);
        self.liga("voltar", a.pos.get() > 0);
        self.liga("avancar", a.pos.get() + 1 < a.historia.borrow().len());
        self.liga("acima", matches!(l, Local::Arq(_)));
        self.da_lixeira.set_visible(l.lixeira());
        self.pesquisa.set_placeholder_text(Some(&match &l {
            Local::Busca(p, _) => tf!("Pesquisar em %1", pasta(p).titulo()),
            _ => tf!("Pesquisar em %1", tit),
        }));
        self.pesquisa.set_text(if let Local::Busca(_, s) = &l { s } else { "" });
        self.sub.set_label("");
        self.menu_novo_montar();
        self.estados();
        let v = a.vista();
        self.recolher(v.as_ref().is_some_and(|v| v.recolhida()));
        self.selecao_mudou_geral(v.as_deref());
    }
    fn montar_migalhas(self: &Rc<Self>, l: &Local) {
        while let Some(c) = self.migalhas.first_child() {
            self.migalhas.remove(&c);
        }
        let v = l.migalhas();
        let ultimo = v.len() - 1;
        for (i, (r, d)) in v.into_iter().enumerate() {
            let b = gtk::Button::builder().label(r).css_classes(if i == ultimo { vec!["flat", "atual"] } else { vec!["flat"] }).build();
            let (j, d2) = (self.clone(), d.clone());
            b.connect_clicked(fr!(j, _ => j.ir(d2.clone(), None)));
            if let Some(p) = d.caminho() {
                self.alvo_pasta(&b, p);
            }
            self.migalhas.append(&b);
            let s = gtk::MenuButton::builder().icon_name("go-next-symbolic").css_classes(["flat"]).tooltip_text(t("Subpastas")).build();
            match d.caminho() {
                Some(p) => {
                    let j = self.clone();
                    s.set_create_popup_func(fr!(j, mb => j.subpastas(mb, &p)));
                }
                None if i == ultimo => continue,
                None => s.set_sensitive(false),
            }
            self.migalhas.append(&s);
        }
        self.endereco.set_text(&match l {
            Local::Arq(f) => u::texto(f.path()).unwrap_or_else(|| f.uri().into()),
            l => l.titulo(),
        });
    }
    fn subpastas(self: &Rc<Self>, mb: &gtk::MenuButton, p: &str) {
        let oc = cfg::b("ocultos");
        let mut n: Vec<_> = std::fs::read_dir(p).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| oc || !n.starts_with('.')).collect();
        n.sort_by_key(|x| u::normalizar(x));
        n.truncate(300);
        let c = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let pop = gtk::Popover::builder().has_arrow(false).child(&gtk::ScrolledWindow::builder().max_content_height(420).propagate_natural_height(true).propagate_natural_width(true).hscrollbar_policy(gtk::PolicyType::Never).child(&c).build()).build();
        for x in &n {
            let l = gtk::Label::builder().label(x).xalign(0.0).build();
            let b = gtk::Button::builder().child(&l).css_classes(["flat"]).build();
            let (j, po, f) = (self.clone(), pop.downgrade(), gio::File::for_path(p).child(x));
            b.connect_clicked(fr!(j, _ => {
                if let Some(p) = po.upgrade() { p.popdown(); }
                j.ir(Local::Arq(f.clone()), None);
            }));
            c.append(&b);
        }
        if n.is_empty() {
            c.append(&gtk::Label::builder().label(t("Sem subpastas")).css_classes(["legenda"]).margin_top(8).margin_bottom(8).margin_start(12).margin_end(12).build());
        }
        mb.set_popover(Some(&pop));
    }
    fn editar_caminho(&self, sim: bool) {
        self.pilha.set_visible_child_name(if sim { "entrada" } else { "migalhas" });
        if sim {
            self.endereco.grab_focus();
            self.endereco.select_region(0, -1);
        } else if let Some(v) = self.vista() {
            v.focar();
        }
    }
    fn digitado(self: &Rc<Self>, s: &str) {
        self.editar_caminho(false);
        let s = s.trim().trim_matches('"');
        if s.is_empty() {
            return;
        }
        let n = u::normalizar(s);
        if let Some(l) = [Local::Inicio, Local::Galeria, Local::Computador, Local::Nuvem, Local::Remoto].into_iter().find(|l| u::normalizar(&l.titulo()) == n) {
            return self.ir(l, None);
        }
        let s = if s == "~" || s.starts_with("~/") { u::casa() + &s[1..] } else { s.to_string() };
        let f = if s.contains("://") { gio::File::for_uri(&s) } else { gio::File::for_path(if s.starts_with('/') { s.clone() } else { format!("{}/{s}", self.pasta().unwrap_or_else(u::casa)) }) };
        if f.path().is_some_and(|p| !p.exists()) {
            return self.aviso(&tf!("O Explorador não encontra “%1”. Verifique o nome e tente de novo.", s), 4);
        }
        self.ir(Local::Arq(f), None);
    }
    fn atualizar(self: &Rc<Self>) {
        match self.vista() {
            Some(v) if v.gfile.is_some() => v.recarregar(),
            _ => self.refazer(),
        }
        self.atualizar_lateral();
    }
    pub fn atualizar_lateral(self: &Rc<Self>) {
        self.lateral.montar(self);
        self.lateral.marcar(&self.local());
    }
    pub fn tema_mudou(self: &Rc<Self>) {
        if self.local().tem_capa() {
            self.capa.mostrar(&self.local().chave());
        }
        self.capa.queue_draw();
        // as pastas são desenhadas com as cores do tema
        for a in self.lista.borrow().iter() {
            if let Some(v) = a.vista() {
                v.montar();
            }
        }
        if self.vista().is_none() {
            self.refazer();
        }
    }

    // ── capa ──
    pub fn recolher(self: &Rc<Self>, r: bool) {
        if r != self.centro.has_css_class("recolhida") {
            if r { self.centro.add_css_class("recolhida") } else { self.centro.remove_css_class("recolhida") }
            self.altura_capa(true);
        }
    }
    fn altura_capa(&self, anima: bool) {
        let modo = cfg::s("capa");
        let baixa = self.win.height().max(if self.win.is_mapped() { 0 } else { self.win.default_height() }) < 640;
        let sem = modo == "nenhuma" || !self.aba().is_some_and(|a| a.local().tem_capa());
        if sem { self.centro.add_css_class("sem-capa") } else { self.centro.remove_css_class("sem-capa") }
        if let Some(p) = self.capa.parent() {
            p.set_visible(!sem);
        }
        // descendo a lista, a capa sai de vez e deixa o espaço para os arquivos
        let alvo = match modo.as_str() {
            _ if self.centro.has_css_class("recolhida") => 0,
            "grande" if !baixa => arte::ALTURA,
            _ => 88,
        };
        if let Some(a) = self.anim.take() {
            a.skip();
        }
        let de = self.capa.height();
        if !anima || sem || de == alvo {
            return self.capa.altura(alvo);
        }
        let c = self.capa.downgrade();
        let an = adw::TimedAnimation::new(&self.capa, de as f64, alvo as f64, 200, adw::CallbackAnimationTarget::new(move |v| if let Some(c) = c.upgrade() { c.altura(v.round() as i32); }));
        an.play();
        *self.anim.borrow_mut() = Some(an);
    }
    fn trocar_capa(self: &Rc<Self>, c: Option<String>) {
        cfg::por_grava("capas", &self.local().chave(), c.map(Into::into));
        if cfg::s("capa") == "nenhuma" {
            self.win.change_action_state("capa", &"grande".to_variant());
        }
        todas().iter().filter(|j| j.local().tem_capa()).for_each(|j| j.capa.mostrar(&j.local().chave()));
    }

    // ── seleção e estado ──
    pub fn selecao(&self) -> Vec<gio::FileInfo> {
        self.vista().map(|v| v.selecionados()).unwrap_or_default()
    }
    fn arquivos(&self) -> Vec<gio::File> {
        self.selecao().iter().filter(|i| !u::eh_pasta(i)).filter_map(u::arquivo_de).collect()
    }
    fn caminhos(&self) -> Vec<String> {
        self.selecao().iter().filter_map(u::caminho_de).collect()
    }
    /// Vem adiado da vista (um aviso por lote); selecao_ja é para quando o menu abre em seguida.
    pub fn selecao_mudou(&self, v: &Rc<Vista>) {
        if self.vista().is_some_and(|x| Rc::ptr_eq(&x, v)) {
            self.selecao_mudou_geral(Some(v));
        }
    }
    pub fn selecao_ja(&self, v: &Vista) {
        self.selecao_mudou_geral(Some(v));
    }
    fn selecao_mudou_geral(&self, v: Option<&Vista>) {
        let l = self.local();
        let sel = v.map(|v| v.selecionados()).unwrap_or_default();
        let tem = !sel.is_empty();
        let p = l.caminho();
        let longe = p.as_ref().is_some_and(|p| remoto::dentro(p)); // num aparelho: só ver, copiar e enviar
        let lixo = l.lixeira();
        for a in ["copiar", "compartilhar", "abrir-com", "copiar-caminho", "desmarcar"] {
            self.liga(a, tem);
        }
        for a in ["recortar", "renomear", "compactar", "favorito"] {
            self.liga(a, tem && !longe && !lixo);
        }
        self.liga("excluir", tem && !longe);
        self.liga("excluir-definitivo", tem && !longe);
        self.liga("terminal", p.is_some());
        for a in ["novo-pasta", "novo-texto", "novo-vazio", "novo-modelo"] {
            self.liga(a, p.is_some() && !longe);
        }
        for a in ["selecionar-tudo", "inverter", "ordem", "desc", "visao"] {
            self.liga(a, v.is_some());
        }
        self.da_selecao.set_visible(tem && !lixo);
        self.pode_colar();
        let Some(v) = v else {
            let r = paginas::resumo(&l);
            self.estado.set_label(if l.tem_capa() { "" } else { &r });
            self.sub.set_label(&r);
            self.painel.mostrar(&[], None);
            return;
        };
        let n = v.n() as usize;
        let mut s = String::new();
        if tem {
            s = if sel.len() == 1 { t("1 item selecionado") } else { tf!("%1 itens selecionados", sel.len()) };
            let b: u64 = sel.iter().filter(|i| !u::eh_pasta(i)).map(|i| i.size().max(0) as u64).sum();
            if b > 0 {
                s += &format!(", {}", u::tamanho(b));
            }
        }
        let sub = match &l {
            Local::Busca(p, _) if v.carregando() => tf!("Procurando em %1…", pasta(p).titulo()),
            Local::Busca(..) => match n {
                1 => t("1 resultado"),
                n if n >= 3000 => tf!("%1 resultados (limite atingido)", n),
                n => tf!("%1 resultados", n),
            },
            _ if v.carregando() && n == 0 => String::new(),
            _ => {
                let itens = (0..v.n()).filter_map(|p| v.item(p));
                let (mut b, mut m) = (0u64, 0u64);
                for i in itens {
                    if !u::eh_pasta(&i) {
                        b += i.size().max(0) as u64;
                    }
                    m = m.max(u::modificado(&i));
                }
                let mut s = u::itens(n);
                if b > 0 {
                    s += &format!(", {}", u::tamanho(b));
                }
                if m > 0 && !lixo {
                    s = tf!("%1. Última mudança: %2", s, u::data(glib::DateTime::from_unix_local(m as i64).ok()).to_lowercase());
                }
                s
            }
        };
        self.estado.set_label(if tem { &s } else { &sub });
        self.sub.set_label(&sub);
        if self.painel.raiz.is_visible() {
            let pasta = if let Local::Arq(f) = &l { u::info_de(f) } else { None };
            self.painel.mostrar(&sel, pasta);
        }
    }
    fn pode_colar(&self) {
        let f = self.win.clipboard().formats();
        let tem = f.contains_type(gdk::FileList::static_type()) || ["x-special/gnome-copied-files", "text/uri-list", "image/png"].iter().any(|m| f.contain_mime_type(m));
        let ok = tem && self.pasta().is_some();
        self.liga("colar", ok);
        self.colar.set_visible(ok);
    }
    pub fn definir_visao(self: &Rc<Self>, v: &str) {
        cfg::grava("visao", v);
        if let Some(x) = self.vista() {
            x.definir_visao(v);
        }
        self.estados();
    }
    fn definir_painel(self: &Rc<Self>, m: &str) {
        cfg::grava("painel", m);
        self.aplicar_painel();
    }
    fn aplicar_painel(self: &Rc<Self>) {
        let m = cfg::s("painel");
        self.painel.raiz.set_visible(!m.is_empty());
        self.bt_painel.set_active(!m.is_empty());
        if let Some(a) = self.win.lookup_action("painel").and_downcast::<gio::SimpleAction>() {
            a.set_state(&m.to_variant());
        }
        if !m.is_empty() {
            self.selecao_mudou_geral(self.vista().as_deref());
        }
    }

    // ── abrir ──
    pub fn abrir_info(self: &Rc<Self>, i: &gio::FileInfo, nova: bool) {
        let Some(f) = u::arquivo_de(i) else { return };
        let atalho = i.file_type() == gio::FileType::Shortcut;
        if u::eh_pasta(i) || atalho {
            let f = i.attribute_string("standard::target-uri").filter(|_| atalho || i.file_type() == gio::FileType::Mountable).map(|x| gio::File::for_uri(&x)).unwrap_or(f);
            if nova { self.nova_aba(Some(Local::Arq(f)), None, true); } else { self.ir(Local::Arq(f), None); }
            return;
        }
        if f.has_uri_scheme("trash") {
            return self.aviso(&t("Restaure o item para abri-lo"), 3);
        }
        if let Some(a) = u::atalho_de(i) {
            return self.abrir_atalho(a, u::nome(i).trim_end_matches(".desktop"));
        }
        let ct = u::tipo(i);
        let mut app = if ct.is_empty() { None } else { gio::AppInfo::default_for_type(&ct, false) };
        if app.is_none() && COMPACTADOS.contains(&ct.as_str()) {
            return u::texto(f.path()).iter().for_each(|p| extrair(p));
        }
        gtk::RecentManager::default().add_item(&f.uri());
        if app.as_ref().and_then(|a| a.id()).is_some_and(|x| x == "imv.desktop") {
            // o imv com um arquivo só não tem para onde ir nas setas; o imv-dir abre a pasta inteira
            app = gio::AppInfo::all().into_iter().find(|a| a.id().is_some_and(|x| x == "imv-dir.desktop")).or(app);
        }
        if !app.is_some_and(|a| self.lancar(&a, std::slice::from_ref(&f))) {
            gtk::FileLauncher::new(Some(&f)).launch(Some(&self.win), gio::Cancellable::NONE, |_| {});
        }
    }
    /// Atalho: abre o programa (ou a página). Sem permissão de execução, mostra o comando e pergunta antes.
    fn abrir_atalho(&self, a: u::Atalho, nome: &str) {
        if !a.instalado {
            return self.aviso(&tf!("O programa do atalho “%1” não está instalado", nome), 4);
        }
        let texto = a.endereco.clone().unwrap_or(a.comando);
        let abrir = move || match &a.endereco {
            Some(e) => { let _ = gio::AppInfo::launch_default_for_uri(e, gio::AppLaunchContext::NONE); }
            None => { u::rodar("gio", &["launch".into(), a.caminho.clone()]); }
        };
        if a.confiavel {
            return abrir();
        }
        self.confirmar(&tf!("Abrir o atalho “%1”?", nome), &tf!("Ele não está marcado como confiável. Só abra se souber de onde veio. O que ele executa: %1", texto), &t("Abrir"), abrir);
    }
    pub fn lancar(&self, a: &gio::AppInfo, f: &[gio::File]) -> bool {
        a.launch(f, Some(&WidgetExt::display(&self.win).app_launch_context())).is_ok()
    }
    fn abrir_selecao(self: &Rc<Self>) {
        let s = self.selecao();
        let pastas: Vec<_> = s.iter().filter(|i| u::eh_pasta(i)).collect();
        s.iter().filter(|i| !u::eh_pasta(i)).for_each(|i| self.abrir_info(i, false));
        pastas.iter().for_each(|i| self.abrir_info(i, pastas.len() > 1));
    }
    fn abrir_com(self: &Rc<Self>) {
        let s: Vec<_> = self.selecao().into_iter().filter(|i| !u::eh_pasta(i)).collect();
        if let Some(i) = s.first() {
            crate::dialogos::abrir_com(self, i, s.iter().filter_map(u::arquivo_de).collect());
        }
    }

    // ── área de transferência ──
    fn copiar(&self, recortar: bool) {
        let f: Vec<_> = self.selecao().iter().filter_map(u::arquivo_de).collect();
        if f.is_empty() {
            return;
        }
        let uris: Vec<String> = f.iter().map(|f| f.uri().into()).collect();
        let b = |m: &str, s: String| gdk::ContentProvider::for_bytes(m, &glib::Bytes::from_owned(s.into_bytes()));
        let p = gdk::ContentProvider::new_union(&[
            b("x-special/gnome-copied-files", format!("{}\n{}", if recortar { "cut" } else { "copy" }, uris.join("\n"))),
            b("text/uri-list", uris.join("\r\n") + "\r\n"),
            gdk::ContentProvider::for_value(&gdk::FileList::from_array(&f).to_value()),
            b("text/plain;charset=utf-8", f.iter().map(|f| u::texto(f.path()).unwrap_or_else(|| f.uri().into())).collect::<Vec<_>>().join("\n")),
        ]);
        let _ = self.win.clipboard().set_content(Some(&p));
        RECORTADOS.set(if recortar { uris.into_iter().collect() } else { HashSet::new() });
        redesenhar_recortados();
        self.aviso(&match (f.len(), recortar) {
            (1, true) => t("1 item recortado"),
            (1, false) => t("1 item copiado"),
            (n, true) => tf!("%1 itens recortados", n),
            (n, false) => tf!("%1 itens copiados", n),
        }, 1);
    }
    fn colar(self: &Rc<Self>) {
        let Some(d) = self.pasta() else { return };
        let (cb, j) = (self.win.clipboard(), self.clone());
        glib::spawn_future_local(async move {
            let f = cb.formats();
            let Some(m) = ["x-special/gnome-copied-files", "text/uri-list"].into_iter().find(|m| f.contain_mime_type(m)) else {
                if f.contain_mime_type("image/png") {
                    if let Ok(Some(x)) = cb.read_texture_future().await {
                        let a = u::nome_livre(&d, &t("Imagem colada.png"));
                        if x.save_to_png(&a).is_ok() && let Some(v) = j.vista() {
                            v.quando_aparecer(u::base(&a), || {});
                        }
                    }
                } else if let Ok(v) = cb.read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT).await && let Ok(l) = v.get::<gdk::FileList>() {
                    j.colar_lista(false, l.files().iter().filter_map(|f| u::texto(f.path())).collect(), d);
                }
                return;
            };
            // sem bloquear: o próprio Explorador pode ser quem fornece os dados
            let mem = gio::MemoryOutputStream::new_resizable();
            let r = match cb.read_future(&[m], glib::Priority::DEFAULT).await {
                Ok((s, _)) => mem.splice_future(&s, gio::OutputStreamSpliceFlags::CLOSE_SOURCE | gio::OutputStreamSpliceFlags::CLOSE_TARGET, glib::Priority::DEFAULT).await.map(|_| ()),
                Err(e) => Err(e),
            };
            if let Err(e) = r {
                return j.aviso(&tf!("Não foi possível colar: %1", e.message()), 5);
            }
            let b = mem.steal_as_bytes();
            let s = String::from_utf8_lossy(&b).into_owned();
            let l: Vec<_> = s.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
            let corta = l.first() == Some(&"cut");
            j.colar_lista(corta, l.iter().filter(|x| x.contains("://")).filter_map(|x| u::texto(gio::File::for_uri(x).path())).collect(), d);
        });
    }
    fn colar_lista(self: &Rc<Self>, corta: bool, c: Vec<String>, d: String) {
        if c.is_empty() || self.enviar_remoto(&c, &d) {
            return;
        }
        // de um aparelho só se copia: nada é apagado lá
        let mover = corta && !c.iter().any(|x| remoto::dentro(x));
        ops::transferir(c, d, mover);
        if mover {
            RECORTADOS.take();
            let _ = self.win.clipboard().set_content(gdk::ContentProvider::NONE);
        }
    }
    /// Colar ou soltar num aparelho é enviar. false se o destino não é um aparelho.
    fn enviar_remoto(&self, c: &[String], d: &str) -> bool {
        let Some((a, p)) = remoto::aparelho_de(d) else {
            if remoto::dentro(d) {
                self.aviso(&t("O aparelho não está mais na rede"), 3);
                return true;
            }
            return false;
        };
        if c.iter().any(|x| remoto::dentro(x)) {
            self.aviso(&t("Copie primeiro para este computador"), 3);
        } else if a.liberado && !a.gravar {
            self.aviso(&tf!("%1 não aceita receber arquivos seus", a.nome), 3);
        } else {
            remoto::enviar(a.id, c.to_vec(), p);
        }
        true
    }
    pub fn soltou(self: &Rc<Self>, alvo: &gtk::DropTarget, val: &glib::Value, d: &str) -> bool {
        let Ok(l) = val.get::<gdk::FileList>() else { return false };
        let c: Vec<_> = l.files().iter().filter_map(|f| u::texto(f.path())).collect();
        if c.is_empty() || c.iter().any(|x| x == d) {
            return false;
        }
        if self.enviar_remoto(&c, d) {
            return true;
        }
        let m = alvo.current_event_state();
        let disco = |p: &str| std::fs::symlink_metadata(p).ok().map(|m| m.dev());
        // mesmo disco: move; outro disco: copia (como no Windows). Ctrl copia, Shift move
        let copiar = c.iter().any(|x| remoto::dentro(x)) || m.contains(gdk::ModifierType::CONTROL_MASK) || (!m.contains(gdk::ModifierType::SHIFT_MASK) && (disco(&c[0]).is_none() || disco(&c[0]) != disco(d)));
        if !copiar && c.iter().all(|x| u::pai(x) == d) {
            return false; // já está nesta pasta
        }
        ops::transferir(c, d.into(), !copiar);
        true
    }
    pub fn alvo_pasta(self: &Rc<Self>, w: &impl IsA<gtk::Widget>, p: String) {
        let a = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY | gdk::DragAction::MOVE);
        let f = Rc::downgrade(self);
        a.connect_drop(move |a, v, _, _| f.upgrade().is_some_and(|j| j.soltou(a, v, &p)));
        w.add_controller(a);
    }

    // ── criar, renomear, excluir ──
    fn menu_novo_montar(&self) {
        let m = &self.menu_novo;
        m.remove_all();
        secao(m, None, &[("Pasta", "win.novo-pasta")]);
        let s = gio::Menu::new();
        s.append(Some(&t("Documento de texto")), Some("win.novo-texto"));
        s.append(Some(&t("Arquivo vazio")), Some("win.novo-vazio"));
        if let Some(d) = glib::user_special_dir(glib::UserDirectory::Templates).filter(|d| *d != *u::HOME) {
            let mut v: Vec<_> = std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
            v.sort();
            for p in v.iter().take(20) {
                s.append_item(&item_com(&p.file_stem().unwrap_or_default().to_string_lossy(), "win.novo-modelo", &p.to_string_lossy()));
            }
        }
        m.append_section(None, &s);
    }
    fn novo_arquivo(self: &Rc<Self>, nome: &str, b: &[u8]) {
        if let Some(p) = self.pasta() {
            match ops::novo_arquivo(&p, nome, b) {
                Ok(a) => self.renomear_quando_aparecer(&a),
                Err(e) => self.aviso(&tf!("Não foi possível criar o arquivo: %1", e), 5),
            }
        }
    }
    fn renomear_quando_aparecer(self: &Rc<Self>, a: &str) {
        if let Some(v) = self.vista() {
            let j = self.clone();
            v.quando_aparecer(u::base(a), fr!(j, => j.renomear()));
        }
    }
    fn renomear(self: &Rc<Self>) {
        let s = self.selecao();
        let Some(p) = s.first().filter(|_| !self.local().lixeira()) else { return };
        let nome = u::nome(p);
        let um = s.len() == 1;
        let d = adw::AlertDialog::new(Some(&if um { t("Renomear") } else { tf!("Renomear %1 itens", s.len()) }), if um { None } else { Some(t("Todos recebem este nome com um número: “Nome (1)”, “Nome (2)”…")) }.as_deref());
        let (b, _) = u::separa_ext(&nome);
        let e = gtk::Entry::builder().text(if um { &nome } else { &b }).activates_default(true).width_chars(36).build();
        d.set_extra_child(Some(&e));
        d.add_responses(&[("cancelar", &t("Cancelar")), ("ok", &t("Renomear"))]);
        d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
        d.set_default_response(Some("ok"));
        d.set_close_response("cancelar");
        let fim = if um && !u::eh_pasta(p) { b.chars().count() as i32 } else { -1 };
        let (j, e2) = (self.clone(), e.clone());
        d.connect_response(Some("ok"), fr!(j, _, _ => {
            let novo = e2.text().trim().to_string();
            if novo.is_empty() || novo.contains('/') || novo == "." || novo == ".." {
                return j.aviso(&t("Nome inválido"), 3);
            }
            let pares: Vec<_> = s.iter().filter_map(|i| Some((u::caminho_de(i)?, u::eh_pasta(i)))).enumerate().map(|(n, (c, dir))| {
                let ext = if dir { String::new() } else { u::separa_ext(&u::base(&c)).1 };
                let x = if s.len() == 1 { novo.clone() } else { format!("{novo} ({}){ext}", n + 1) };
                (c, x)
            }).collect();
            let primeiro = pares.first().map(|x| x.1.clone());
            match ops::renomear(pares) {
                Err(e) => j.aviso(&tf!("Não foi possível renomear: %1", e), 5),
                Ok(()) => if let (Some(v), Some(n)) = (j.vista(), primeiro) { v.quando_aparecer(n, || {}); },
            }
        }));
        d.present(Some(&self.win));
        u::daqui(120, move || {
            e.grab_focus();
            e.select_region(0, fim);
        });
    }
    pub fn confirmar(&self, titulo: &str, texto: &str, botao: &str, f: impl Fn() + 'static) {
        let d = adw::AlertDialog::new(Some(titulo), Some(texto));
        d.add_responses(&[("cancelar", &t("Cancelar")), ("sim", botao)]);
        d.set_response_appearance("sim", adw::ResponseAppearance::Destructive);
        d.set_close_response("cancelar");
        d.connect_response(Some("sim"), move |_, _| f());
        d.present(Some(&self.win));
    }
    fn excluir(&self, de_vez: bool) {
        let s = self.selecao();
        if s.is_empty() {
            return;
        }
        let lixo = self.local().lixeira();
        if lixo || de_vez || s.iter().any(|i| !i.boolean("access::can-trash")) {
            let alvos: Vec<String> = s.iter().filter_map(|i| if lixo { u::arquivo_de(i).map(|f| f.uri().into()) } else { u::caminho_de(i) }).collect();
            let q = if s.len() == 1 { format!("“{}”", u::nome(&s[0])) } else { tf!("%1 itens", s.len()) };
            let tx = if s.len() == 1 { tf!("%1 vai ser apagado de vez, sem passar pela Lixeira.", q) } else { tf!("%1 vão ser apagados de vez, sem passar pela Lixeira.", q) };
            return self.confirmar(&t("Excluir permanentemente?"), &tx, &t("Excluir"), move || ops::excluir(alvos.clone()));
        }
        ops::lixeira(s.iter().filter_map(u::caminho_de).collect());
    }
    pub fn fixar(self: &Rc<Self>, c: Vec<String>) {
        let mut l = cfg::lista("fixados");
        let n = l.len();
        c.into_iter().for_each(|c| if !l.contains(&c) { l.push(c); });
        if l.len() != n {
            cfg::grava("fixados", l);
            self.fixados_mudaram();
            self.aviso(&t("Fixado no Acesso rápido"), 1);
        }
    }
    pub fn desafixar(self: &Rc<Self>, p: &str) {
        cfg::grava("fixados", cfg::lista("fixados").into_iter().filter(|x| x != p).collect::<Vec<_>>());
        self.fixados_mudaram();
    }
    fn fixados_mudaram(&self) {
        atualizar_laterais();
        todas().iter().filter(|j| j.local() == Local::Inicio).for_each(|j| j.refazer());
    }
    pub fn favorito(&self, c: &[String]) {
        let mut l = cfg::lista("favoritos");
        for p in c {
            match l.iter().position(|x| x == p) {
                Some(k) => drop(l.remove(k)),
                None => l.insert(0, p.clone()),
            }
        }
        cfg::grava("favoritos", l);
        self.aviso(&t("Favoritos atualizados"), 1);
        todas().iter().filter(|j| j.local() == Local::Inicio).for_each(|j| j.refazer());
    }

    // ── menus ──
    pub fn coords(&self, w: &impl IsA<gtk::Widget>, x: f64, y: f64) -> (f64, f64) {
        w.compute_point(&self.raiz, &gtk::graphene::Point::new(x as f32, y as f32)).map(|p| (p.x() as f64, p.y() as f64)).unwrap_or((x, y))
    }
    fn popover(&self, m: &gio::Menu, x: f64, y: f64, topo: Option<gtk::Widget>) -> gtk::PopoverMenu {
        let p = gtk::PopoverMenu::from_model_full(m, gtk::PopoverMenuFlags::NESTED);
        p.set_parent(&self.raiz);
        p.set_has_arrow(false);
        p.set_halign(gtk::Align::Start);
        p.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        if let Some(w) = topo {
            p.add_child(&w, "topo");
        }
        p.connect_closed(|p| {
            let p = p.clone();
            glib::idle_add_local_once(move || p.unparent());
        });
        let q = p.clone();
        glib::idle_add_local_once(move || q.popup()); // já com o estilo aplicado, o GTK mede a altura certa
        p
    }
    /// Menu com funções na hora: [(rótulo, função)].
    pub fn menu(self: &Rc<Self>, x: f64, y: f64, itens: Vec<(String, Tarefa)>) {
        let m = gio::Menu::new();
        for (n, (r, f)) in itens.into_iter().enumerate() {
            let a = gio::SimpleAction::new(&format!("ctx-{n}"), None);
            a.connect_activate(move |_, _| f());
            self.win.add_action(&a);
            m.append(Some(&r), Some(&format!("win.ctx-{n}")));
        }
        self.popover(&m, x, y, None);
    }
    fn compartilhar(&self) {
        let m = gio::Menu::new();
        if u::existe_programa("localsend") {
            m.append(Some(&t("Enviar com o LocalSend (computadores e celulares por perto)")), Some("win.enviar-celular"));
        }
        m.append(Some(&t("Anexar num e-mail")), Some("win.enviar-email"));
        m.append(Some(&t("Copiar caminho")), Some("win.copiar-caminho"));
        let (x, y) = self.coords(&self.da_selecao, 60.0, self.da_selecao.height() as f64);
        self.popover(&m, x, y, None);
    }
    pub fn menu_contexto(self: &Rc<Self>, x: f64, y: f64, em_item: bool) {
        let m = gio::Menu::new();
        if self.local().lixeira() {
            secao(&m, None, if em_item { &[("Restaurar", "win.restaurar"), ("Excluir permanentemente", "win.excluir"), ("Propriedades", "win.propriedades")] } else { &[("Restaurar todos os itens", "win.restaurar"), ("Esvaziar Lixeira", "win.esvaziar-lixeira"), ("Atualizar", "win.atualizar")] });
            self.popover(&m, x, y, None);
            return;
        }
        let sel = self.selecao();
        if !em_item || sel.is_empty() {
            let s = gio::Menu::new();
            s.append_submenu(Some(&t("Exibir")), &menu_exibir());
            s.append_submenu(Some(&t("Classificar por")), &menu_ordem());
            s.append(Some(&t("Atualizar")), Some("win.atualizar"));
            m.append_section(None, &s);
            secao(&m, None, &[("Colar", "win.colar"), ("Desfazer", "win.desfazer")]);
            let s = gio::Menu::new();
            s.append_submenu(Some(&t("Novo")), &self.menu_novo);
            s.append(Some(&t("Abrir no Terminal")), Some("win.terminal"));
            s.append(Some(&t("Selecionar tudo")), Some("win.selecionar-tudo"));
            m.append_section(None, &s);
            secao(&m, None, &[("Fixar no Acesso rápido", "win.fixar"), ("Propriedades", "win.propriedades")]);
            self.popover(&m, x, y, None);
            return;
        }
        let (pastas, arqs): (Vec<_>, Vec<_>) = sel.iter().partition(|i| u::eh_pasta(i));
        let cams = self.caminhos();
        let topo = gio::Menu::new();
        let it = gio::MenuItem::new(None, None);
        it.set_attribute_value("custom", Some(&"topo".to_variant()));
        topo.append_item(&it);
        m.append_section(None, &topo);
        let s = gio::Menu::new();
        s.append(Some(&t("Abrir")), Some("win.abrir"));
        if !pastas.is_empty() {
            s.append(Some(&t("Abrir em nova aba")), Some("win.abrir-nova-aba"));
            s.append(Some(&t("Abrir no Terminal")), Some("win.terminal"));
        }
        if let Some(a) = arqs.first() {
            let c = gio::Menu::new();
            let ct = u::tipo(a);
            for x in gio::AppInfo::all_for_type(&ct).into_iter().take(10) {
                if let Some(id) = x.id() {
                    let i = item_com(&x.display_name().replace('_', "__"), "win.abrir-com-app", &id);
                    i.set_icon(&x.icon().unwrap_or_else(|| gio::ThemedIcon::new("application-x-executable").upcast()));
                    c.append_item(&i);
                }
            }
            secao(&c, None, &[("Escolher outro aplicativo…", "win.abrir-com")]);
            s.append_submenu(Some(&t("Abrir com")), &c);
        }
        m.append_section(None, &s);
        let s = gio::Menu::new();
        let mais = |r: &str, a: &str| s.append(Some(&t(r)), Some(a));
        let longe = cams.iter().any(|c| remoto::dentro(c));
        let fix = cfg::lista("fixados");
        if !pastas.is_empty() && !longe && !pastas.iter().filter_map(|i| u::caminho_de(i)).all(|p| fix.contains(&p)) {
            mais("Fixar no Acesso rápido", "win.fixar");
        }
        let fav = cfg::lista("favoritos");
        mais(if cams.iter().all(|c| fav.contains(c)) { "Remover dos Favoritos" } else { "Adicionar aos Favoritos" }, "win.favorito");
        mais("Compactar para arquivo ZIP", "win.compactar");
        if let [a] = arqs[..] {
            let ct = u::tipo(a);
            if COMPACTADOS.contains(&ct.as_str()) {
                mais("Extrair tudo aqui", "win.extrair");
            }
            if ct.starts_with("image/") {
                mais("Definir como papel de parede", "win.papel-parede");
            }
        }
        if remoto::instalado() && !longe {
            let e = gio::Menu::new();
            for a in remoto::aparelhos().iter().filter(|a| a.perto && (a.gravar || !a.liberado)).take(10) {
                let i = item_com(&a.nome.replace('_', "__"), "win.enviar-remoto", &a.id);
                i.set_icon(&gio::ThemedIcon::new(remoto::icone(&a.so)));
                e.append_item(&i);
            }
            secao(&e, None, &[("Ver todos os aparelhos…", "win.remoto")]);
            s.append_submenu(Some(&t("Enviar com o Simba Remoto")), &e);
        }
        if u::existe_programa("localsend") {
            mais("Enviar com LocalSend (celular e PC)", "win.enviar-celular");
        }
        mais("Copiar como caminho", "win.copiar-caminho");
        m.append_section(None, &s);
        secao(&m, None, &[("Excluir permanentemente", "win.excluir-definitivo"), ("Propriedades", "win.propriedades")]);
        let c = gtk::Box::builder().spacing(2).halign(gtk::Align::Center).css_classes(["menu-topo"]).build();
        for (i, a, d) in [("edit-cut-symbolic", "win.recortar", "Recortar"), ("edit-copy-symbolic", "win.copiar", "Copiar"), ("document-edit-symbolic", "win.renomear", "Renomear"), ("emblem-shared-symbolic", "win.compartilhar", "Compartilhar"), ("user-trash-symbolic", "win.excluir", "Excluir")] {
            let b = botao(i, a, &t(d));
            b.connect_clicked(|b| if let Some(p) = b.ancestor(gtk::PopoverMenu::static_type()).and_downcast::<gtk::PopoverMenu>() { p.popdown(); });
            c.append(&b);
        }
        self.popover(&m, x, y, Some(c.upcast()));
    }
    /// Shift + botão direito: a Roda de Arquivos, com a seleção ou, no vazio, com a pasta aberta.
    pub fn roda(&self, c: Option<Vec<String>>) -> bool {
        let c = c.unwrap_or_else(|| if self.selecao().is_empty() { self.pasta().into_iter().collect() } else { self.caminhos() });
        // a licença do FileWheel só vem com a versão da área de trabalho que tem a Roda
        !c.is_empty() && std::path::Path::new("/usr/share/licenses/simba-nativo/filewheel-MIT.txt").exists() && u::rodar("simba-barra", &["roda".into(), "--".into()].into_iter().chain(c).collect::<Vec<String>>())
    }
    /// Botão direito num item da página Início.
    pub fn menu_avulso(self: &Rc<Self>, i: &gio::FileInfo, x: f64, y: f64, shift: bool) {
        let Some(p) = u::caminho_de(i) else { return };
        if shift && self.roda(Some(vec![p.clone()])) {
            return;
        }
        let fav = cfg::lista("favoritos").contains(&p);
        let (a, b, c, d) = (self.clone(), self.clone(), self.clone(), self.clone());
        let (i1, i2, p1, p2) = (i.clone(), i.clone(), p.clone(), p);
        self.menu(x, y, vec![
            (t("Abrir"), Box::new(fr!(a, => a.abrir_info(&i1, false)))),
            (t("Abrir local do arquivo"), Box::new(fr!(b, => b.ir(pasta(&u::pai(&p1)), Some(u::base(&p1)))))),
            (t(if fav { "Remover dos Favoritos" } else { "Adicionar aos Favoritos" }), Box::new(fr!(c, => c.favorito(std::slice::from_ref(&p2))))),
            (t("Propriedades"), Box::new(fr!(d, => d.propriedades(Some(vec![i2.clone()]))))),
        ]);
    }
    /// Botão direito na barra lateral ou num cartão do Acesso rápido.
    pub fn menu_lugar(self: &Rc<Self>, l: &Local, x: f64, y: f64) {
        let Local::Arq(f) = l else { return };
        let j = self.clone();
        let l1 = l.clone();
        let mut v: Vec<(String, Tarefa)> = vec![(t("Abrir em nova aba"), Box::new(fr!(j, => j.nova_aba(Some(l1.clone()), None, false))))];
        if let Some(p) = l.caminho() {
            let q = p.clone();
            v.push((t("Abrir no Terminal"), Box::new(move || terminal(&q))));
            if cfg::lista("fixados").contains(&p) {
                v.push((t("Desafixar do Acesso rápido"), Box::new(fr!(j, => j.desafixar(&p)))));
            } else if !remoto::dentro(&p) {
                v.push((t("Fixar no Acesso rápido"), Box::new(fr!(j, => j.fixar(vec![p.clone()])))));
            }
            if let Ok(m) = f.find_enclosing_mount(gio::Cancellable::NONE).map_err(|_| ()) && (m.can_eject() || m.can_unmount()) && m.root().equal(f) {
                v.push((t("Ejetar"), Box::new(fr!(j, => {
                    let k = j.clone();
                    let fim = move |r: Result<(), glib::Error>| match r {
                        Ok(()) => k.aviso(&t("Já pode retirar o disco"), 3),
                        Err(e) => k.aviso(&tf!("Não foi possível ejetar: %1", e.message()), 5),
                    };
                    let op = gtk::MountOperation::new(Some(&j.win));
                    if m.can_eject() { m.eject_with_operation(gio::MountUnmountFlags::NONE, Some(&op), gio::Cancellable::NONE, fim) } else { m.unmount_with_operation(gio::MountUnmountFlags::NONE, Some(&op), gio::Cancellable::NONE, fim) }
                }))));
            }
        }
        if l.lixeira() {
            v.push((t("Esvaziar Lixeira"), Box::new(fr!(j, => WidgetExt::activate_action(&j.win, "win.esvaziar-lixeira", None).is_ok()))));
        }
        let f = f.clone();
        v.push((t("Propriedades"), Box::new(fr!(j, => if let Some(i) = u::info_de(&f) { j.propriedades(Some(vec![i])); }))));
        self.menu(x, y, v);
    }
    pub fn propriedades(self: &Rc<Self>, i: Option<Vec<gio::FileInfo>>) {
        let mut s = i.unwrap_or_else(|| self.selecao());
        if s.is_empty() && let Local::Arq(f) = self.local() {
            s.extend(u::info_de(&f));
        }
        if !s.is_empty() {
            crate::dialogos::propriedades(self, s);
        }
    }

    // ── aparelhos (Simba Remoto) ──
    pub fn abrir_aparelho(self: &Rc<Self>, id: &str) {
        match remoto::aparelhos().into_iter().find(|a| a.id == id) {
            Some(a) if !a.pasta.is_empty() && a.perto => self.ir(pasta(&a.pasta), None),
            Some(a) => {
                if self.local() != Local::Remoto {
                    self.ir(Local::Remoto, None);
                }
                paginas::pedir_acesso(self, a);
            }
            None => self.ir(Local::Remoto, None),
        }
    }
    pub fn remover_nuvem(self: &Rc<Self>, c: nuvem::Conta) {
        let n = c.nome.clone();
        self.confirmar(&tf!("Remover %1?", c.titulo), &t("A pasta some deste computador e o login é apagado. Os arquivos continuam na nuvem."), &t("Remover"), move || {
            let n = n.clone();
            u::fundo(move || nuvem::desconectar(&n), |_| {
                atualizar_laterais();
                todas().iter().filter(|j| j.local() == Local::Nuvem).for_each(|j| j.refazer());
            });
        });
    }

    // ── operações ──
    pub fn progresso(&self, s: &str, f: f64) {
        self.prog.set_visible(true);
        self.prog_rot.set_label(s);
        if f < 0.0 { self.prog_barra.pulse() } else { self.prog_barra.set_fraction(f) }
    }
    pub fn terminou(self: &Rc<Self>, ok: bool) {
        self.prog.set_visible(false);
        self.atualizar_lateral();
        if let Some(v) = self.vista().filter(|_| ok) {
            v.montar_cartoes(); // a contagem de itens das subpastas pode ter mudado
        }
        // a pasta do aparelho não avisa sozinha que mudou
        if let Some(v) = self.vista().filter(|v| ok && matches!(v.fonte, Fonte::Aparelho(_))) {
            u::daqui(1300, move || v.recarregar());
        }
    }
    pub fn conflito(&self, nome: &str, tx: Sender<(Resposta, bool)>) {
        self.win.present();
        let d = adw::AlertDialog::new(Some(&t("Substituir ou pular arquivos")), Some(&tf!("O destino já tem um item chamado “%1”.", nome)));
        let c = gtk::CheckButton::with_label(&t("Fazer isso para os próximos conflitos"));
        d.set_extra_child(Some(&c));
        d.add_responses(&[("pular", &t("Pular")), ("ambos", &t("Manter ambos")), ("substituir", &t("Substituir"))]);
        d.set_response_appearance("substituir", adw::ResponseAppearance::Destructive);
        d.set_default_response(Some("ambos"));
        d.set_close_response("pular");
        d.connect_response(None, move |_, r| {
            let _ = tx.send((match r { "substituir" => Resposta::Substituir, "ambos" => Resposta::Ambos, _ => Resposta::Pular }, c.is_active()));
        });
        d.present(Some(&self.win));
    }
    pub fn aviso(&self, s: &str, seg: u32) {
        self.toast.add_toast(adw::Toast::builder().title(s).use_markup(false).timeout(seg).build());
    }
}

fn fr_fecha(j: &Rc<Janela>) -> impl Fn(&adw::ApplicationWindow) -> glib::Propagation + 'static {
    let f = Rc::downgrade(j);
    move |_| {
        if let Some(j) = f.upgrade() {
            j.fechou();
        }
        glib::Propagation::Proceed
    }
}
fn redesenhar_recortados() {
    todas().iter().for_each(|j| if let Some(v) = j.vista() { let s = v.posicoes(); v.montar(); s.iter().for_each(|p| { v.selecao.select_item(*p, false); }); });
}
/// Um arquivo no lugar da pasta: abre a pasta dele com o arquivo selecionado.
pub fn resolver(l: Local, sel: Option<String>) -> (Local, Option<String>) {
    if let Local::Arq(f) = &l && let Some(p) = f.path() && p.is_file() && let Some(pai) = f.parent() {
        return (Local::Arq(pai), p.file_name().map(|x| x.to_string_lossy().into()));
    }
    (l, sel)
}
pub fn terminal(p: &str) {
    u::rodar("xdg-terminal-exec", &[format!("--dir={p}")]);
}
fn extrair(c: &str) {
    let mut n = u::base(c);
    let b = n.to_lowercase();
    if let Some(e) = [".tar.gz", ".tar.xz", ".tar.bz2", ".tar.zst", ".tgz", ".zip", ".7z", ".rar", ".tar", ".iso", ".jar"].iter().find(|e| b.ends_with(**e)) {
        n.truncate(n.len() - e.len());
    }
    ops::extrair(c.into(), u::nome_livre(&u::pai(c), &n));
}

// ── galeria e pesquisa (varredura em segundo plano) ─────────────────────────
type Lote = u::Leva<Vec<gio::FileInfo>>;
/// Entrega lotes à vista enquanto a varredura anda; None no fim.
fn receber(v: &Rc<Vista>) -> impl Fn(Option<Vec<gio::FileInfo>>) + Send + 'static {
    let w = Arc::new(u::Leva::nova(Rc::downgrade(v)));
    struct Fraca(Arc<u::Leva<std::rc::Weak<Vista>>>);
    unsafe impl Send for Fraca {} // só é aberta no laço do GTK
    let w = Fraca(w);
    move |l| {
        let w = Fraca(w.0.clone());
        let l: Option<Lote> = l.map(u::Leva::nova);
        glib::idle_add_once(move || {
            let w = w;
            let Some(v) = w.0.ver().upgrade() else { return };
            let Fonte::Fixa(loja, procurando) = &v.fonte else { return };
            match l {
                Some(l) => loja.extend_from_slice(&l.tira()),
                None => {
                    procurando.set(false);
                    v.atualizar_vazio();
                    if let Some(j) = v.j() {
                        j.selecao_mudou(&v);
                    }
                }
            }
        });
    }
}
fn varrer(d: &Path, ocultos: bool, parar: &AtomicBool, f: &mut dyn FnMut(&std::fs::DirEntry) -> bool) -> bool {
    let mut dirs = vec![];
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        if parar.load(Ordering::Relaxed) {
            return false;
        }
        if !ocultos && e.file_name().as_encoded_bytes().starts_with(b".") {
            continue;
        }
        if !f(&e) {
            return false;
        }
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            dirs.push(e.path());
        }
    }
    dirs.iter().all(|d| varrer(d, ocultos, parar, f))
}
fn procurar(v: &Rc<Vista>, p: String, s: String, parar: Arc<AtomicBool>) {
    let (dar, s, oc) = (receber(v), u::normalizar(&s), cfg::b("ocultos"));
    std::thread::spawn(move || {
        let (mut lote, mut n, mut quando) = (vec![], 0, std::time::Instant::now());
        varrer(Path::new(&p), oc, &parar, &mut |e| {
            if u::normalizar(&e.file_name().to_string_lossy()).contains(&s) && let Some(i) = u::info_de(&gio::File::for_path(e.path())) {
                lote.push(i);
                n += 1;
            }
            if !lote.is_empty() && (lote.len() >= 100 || quando.elapsed() > Duration::from_millis(150)) {
                dar(Some(std::mem::take(&mut lote)));
                quando = std::time::Instant::now();
            }
            n < 3000
        });
        dar(Some(lote));
        dar(None);
    });
}
/// Fotos e vídeos das pastas Imagens e Vídeos, os mais novos primeiro.
fn galeria(v: &Rc<Vista>, parar: Arc<AtomicBool>) {
    let dar = receber(v);
    let raizes: Vec<_> = u::pastas().iter().filter(|p| p.id == "imagens" || p.id == "videos").map(|p| p.caminho.clone()).collect();
    std::thread::spawn(move || {
        let mut a = vec![];
        for r in raizes {
            varrer(Path::new(&r), false, &parar, &mut |e| {
                let n = e.file_name().to_string_lossy().to_lowercase();
                if ["jpg", "jpeg", "png", "webp", "gif", "heic", "avif", "jxl", "bmp", "mp4", "mkv", "webm", "mov", "avi"].contains(&n.rsplit('.').next().unwrap_or("")) && let Ok(m) = e.metadata() {
                    a.push((m.mtime(), e.path()));
                }
                a.len() < 20000
            });
        }
        a.sort_by(|a, b| b.cmp(a));
        a.truncate(5000);
        for l in a.chunks(150) {
            if parar.load(Ordering::Relaxed) {
                return;
            }
            dar(Some(l.iter().filter_map(|x| u::info_de(&gio::File::for_path(&x.1))).collect()));
        }
        dar(None);
    });
}
/// rwxr-xr-x
pub fn modo_texto(m: u32) -> String {
    (0..9).map(|i| if m & (0o400 >> i) != 0 { ['r', 'w', 'x'][i % 3] } else { '-' }).collect()
}
pub fn mudar_modo(p: &str, leitura: bool, exec: Option<bool>) -> std::io::Result<u32> {
    let mut m = std::fs::metadata(p)?.permissions().mode();
    m = if leitura { m & !0o222 } else { m | 0o200 };
    if let Some(x) = exec {
        m = if x { m | 0o111 } else { m & !0o111 };
    }
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(m))?;
    Ok(m)
}
