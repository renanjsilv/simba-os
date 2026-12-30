//! Lista de arquivos de uma aba: editorial (cartões de pasta + linhas com miniatura), ícones, blocos e
//! lista, sobre o mesmo modelo, com arrastar e soltar, digitar para achar e Ctrl+roda.
use crate::{arte, cfg, fr, idioma::t, janela::Janela, mini, pasta::Pasta, remoto, util as u};
use gtk::{gdk, gio, glib, pango, prelude::*, subclass::prelude::*};
use serde_json::json;
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::HashSet,
    rc::{Rc, Weak},
    sync::{Arc, atomic::{AtomicU64, Ordering}},
    time::{Duration, Instant},
};

pub const VISOES: [(&str, &str); 7] = [
    ("detalhes", "Editorial"), ("lista", "Lista"), ("blocos", "Blocos"), ("pequena", "Ícones pequenos"), ("media", "Ícones médios"),
    ("grande", "Ícones grandes"), ("extragrande", "Ícones extragrandes"),
];
pub const ORDENS: [(&str, &str); 4] = [("nome", "Nome"), ("data", "Data de modificação"), ("tipo", "Tipo"), ("tamanho", "Tamanho")];
/// Mais pastas que isso não viram cartões: entram na lista como linhas.
const MAX_CARTOES: u32 = 8;

/// (tamanho do ícone, largura do item)
fn grade(v: &str) -> (i32, i32) {
    match v {
        "extragrande" => (168, 232),
        "grande" => (100, 152),
        "media" => (64, 112),
        "blocos" => (48, 270),
        _ => (34, 92),
    }
}
pub fn rotulo(classe: &str) -> gtk::Label {
    gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End).css_classes(classe.split(' ').filter(|x| !x.is_empty()).collect::<Vec<_>>()).build()
}
pub fn nome_visivel(i: &gio::FileInfo) -> String {
    let n = u::nome(i);
    if cfg::b("extensoes") || u::eh_pasta(i) { n } else { u::separa_ext(&n).0 }
}

// ── item (célula, ícone, bloco ou cartão) ───────────────────────────────────
#[derive(Clone, Copy, PartialEq)]
pub enum Tipo {
    Grade(i32, i32),
    Bloco,
    Lista,
    Linha,
    Cartao,
    Texto,
    Status,
}
mod imp_item {
    use super::*;
    #[derive(Default)]
    pub struct Item {
        pub tipo: Cell<Option<Tipo>>,
        pub quadro: OnceCell<gtk::Box>,
        pub img: OnceCell<gtk::Image>,
        pub pic: OnceCell<gtk::Picture>,
        pub emb: OnceCell<gtk::Image>,
        pub rot: OnceCell<gtk::Label>,
        pub sub: OnceCell<gtk::Label>,
        pub tam: OnceCell<gtk::Label>,
        pub info: RefCell<Option<gio::FileInfo>>,
        pub pos: Cell<u32>,
        pub vez: Arc<AtomicU64>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Item {
        const NAME: &'static str = "SimbaItem";
        type Type = super::Item;
        type ParentType = gtk::Box;
    }
    impl ObjectImpl for Item {
        fn dispose(&self) {
            self.vez.fetch_add(1, Ordering::Relaxed); // miniatura que ainda estava na fila não interessa mais
        }
    }
    impl WidgetImpl for Item {}
    impl BoxImpl for Item {}
}
glib::wrapper! {
    pub struct Item(ObjectSubclass<imp_item::Item>) @extends gtk::Box, gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}
impl Item {
    pub fn novo(tipo: Tipo) -> Self {
        let s: Self = glib::Object::new();
        let i = s.imp();
        i.tipo.set(Some(tipo));
        if tipo == Tipo::Texto {
            let r = rotulo("fraco");
            r.set_hexpand(true);
            s.append(&r);
            let _ = i.rot.set(r);
            return s;
        }
        // (largura, altura, ícone) do quadro da miniatura
        let (l, a, ic) = match tipo {
            Tipo::Grade(t, larg) => (if t >= 64 { larg - 20 } else { t }, t, t),
            Tipo::Bloco => (54, 48, 40),
            Tipo::Linha => (60, 42, 34),
            Tipo::Cartao => (44, 38, 44),
            Tipo::Status => (16, 16, 16),
            _ => (20, 20, 20),
        };
        let q = gtk::Box::builder().hexpand(false).vexpand(false).width_request(l).height_request(a).halign(gtk::Align::Center).valign(gtk::Align::Center).overflow(gtk::Overflow::Hidden).css_classes(["quadro", "nu"]).build();
        let img = gtk::Image::builder().pixel_size(ic).hexpand(true).vexpand(true).halign(gtk::Align::Center).valign(gtk::Align::Center).build();
        let pic = gtk::Picture::builder().can_shrink(true).hexpand(true).vexpand(true).visible(false).build();
        // só o ícone conta para o tamanho: foto larga ou alta não estica o quadro
        let dentro = gtk::Overlay::builder().child(&img).hexpand(true).vexpand(true).build();
        dentro.add_overlay(&pic);
        q.append(&dentro);
        if tipo == Tipo::Status {
            s.set_halign(gtk::Align::Center);
            s.append(&q);
        } else {
            let e = gtk::Image::builder().pixel_size((a / 5).clamp(11, 22)).halign(gtk::Align::Start).valign(gtk::Align::End).visible(false).css_classes(["emblema"]).build();
            let o = gtk::Overlay::builder().child(&q).hexpand(false).vexpand(false).halign(gtk::Align::Center).valign(gtk::Align::Center).build();
            o.add_overlay(&e);
            s.append(&o);
            let _ = i.emb.set(e);
        }
        let _ = (i.quadro.set(q), i.img.set(img), i.pic.set(pic));
        match tipo {
            Tipo::Grade(_, larg) => {
                s.set_orientation(gtk::Orientation::Vertical);
                s.set_spacing(8);
                s.set_width_request(larg);
                let r = gtk::Label::builder().wrap(true).wrap_mode(pango::WrapMode::WordChar).lines(2).ellipsize(pango::EllipsizeMode::End).justify(gtk::Justification::Center).max_width_chars(1).width_request(larg - 12).css_classes(["nome-grade"]).build();
                s.append(&r);
                let _ = i.rot.set(r);
            }
            Tipo::Bloco | Tipo::Cartao => {
                s.set_spacing(12);
                let c = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).spacing(1).hexpand(true).build();
                let (r, b) = (rotulo("nome"), rotulo("legenda"));
                r.set_max_width_chars(24);
                c.append(&r);
                c.append(&b);
                if tipo == Tipo::Bloco {
                    s.set_width_request(262);
                    let t = rotulo("legenda");
                    c.append(&t);
                    let _ = i.tam.set(t);
                } else {
                    s.set_css_classes(&["cartao"]);
                    s.set_focusable(true);
                    s.set_cursor_from_name(Some("pointer"));
                }
                s.append(&c);
                let _ = (i.rot.set(r), i.sub.set(b));
            }
            Tipo::Linha | Tipo::Lista => {
                s.set_spacing(if tipo == Tipo::Linha { 18 } else { 10 });
                let r = rotulo(if tipo == Tipo::Linha { "nome" } else { "" });
                r.set_hexpand(true);
                r.set_ellipsize(pango::EllipsizeMode::Middle);
                s.append(&r);
                let _ = i.rot.set(r);
            }
            _ => {}
        }
        s
    }
    pub fn info(&self) -> Option<gio::FileInfo> {
        self.imp().info.borrow().clone()
    }
    pub fn pos(&self) -> u32 {
        self.imp().pos.get()
    }
    pub fn sub(&self) -> Option<&gtk::Label> {
        self.imp().sub.get()
    }
    pub fn texto(&self, info: &gio::FileInfo, pos: u32, s: &str) {
        let i = self.imp();
        *i.info.borrow_mut() = Some(info.clone());
        i.pos.set(pos);
        if let Some(r) = i.rot.get() {
            r.set_label(s);
        }
    }
    pub fn ligar(&self, info: &gio::FileInfo, pos: u32) {
        let i = self.imp();
        i.vez.fetch_add(1, Ordering::Relaxed);
        let st = u::status(info);
        let marca = |w: &gtk::Image| {
            w.set_visible(st.is_some());
            ["st-ok", "st-syncing", "st-cloud", "st-paused", "st-error"].into_iter().for_each(|c| w.remove_css_class(c));
            if let Some((c, ic, d)) = &st {
                w.set_icon_name(Some(ic));
                w.set_tooltip_text(Some(d));
                w.add_css_class(&format!("st-{c}"));
            }
        };
        if i.tipo.get() == Some(Tipo::Status) {
            self.texto(info, pos, "");
            return marca(i.img.get().unwrap());
        }
        self.texto(info, pos, &nome_visivel(info));
        if let Some(e) = i.emb.get() {
            marca(e);
        }
        self.figura(info);
        let pasta = u::eh_pasta(info);
        match i.tipo.get() {
            Some(Tipo::Bloco) => {
                i.sub.get().unwrap().set_label(&u::tipo_desc(info));
                i.tam.get().unwrap().set_label(&if pasta { String::new() } else { u::tamanho(info.size().max(0) as u64) });
            }
            Some(Tipo::Cartao) => {
                // quantos itens há dentro, contado fora da janela (e nunca numa pasta distante)
                let l = i.sub.get().unwrap().clone();
                l.set_label("");
                let w = l.downgrade();
                if let Some(p) = u::caminho_de(info).filter(|p| !u::em_nuvem(p) && !remoto::dentro(p)) {
                    let ocultos = cfg::b("ocultos");
                    u::fundo(move || std::fs::read_dir(p).ok().map(|d| d.flatten().filter(|e| ocultos || !e.file_name().as_encoded_bytes().starts_with(b".")).count()), move |n| {
                        if let (Some(l), Some(n)) = (w.upgrade(), n) {
                            l.set_label(&u::itens(n));
                        }
                    });
                }
            }
            _ => {}
        }
        let mut d = format!("{}\n{}{}", u::nome(info), t("Tipo: "), u::tipo_desc(info));
        if !pasta {
            d += &format!("\n{}{}", t("Tamanho: "), u::tamanho(info.size().max(0) as u64));
        }
        d += &format!("\n{}{}", t("Modificado: "), u::data(info.modification_date_time()));
        self.set_tooltip_text(Some(&d));
    }
    /// Pasta desenhada, miniatura (quando fica pronta) ou ícone do tipo.
    fn figura(&self, info: &gio::FileInfo) {
        let i = self.imp();
        let (q, img, pic) = (i.quadro.get().unwrap(), i.img.get().unwrap(), i.pic.get().unwrap());
        let tipo = i.tipo.get().unwrap();
        pic.set_visible(false);
        pic.set_paintable(gdk::Paintable::NONE);
        img.set_visible(true);
        q.add_css_class("nu");
        if u::eh_pasta(info) {
            if let Tipo::Linha = tipo {
                img.set_pixel_size(40);
            }
            return arte::por_pasta(img, u::caminho_de(info).as_deref());
        }
        if let Some(ic) = u::icone_atalho(info) {
            if tipo == Tipo::Linha {
                img.set_pixel_size(34);
            }
            return img.set_from_gicon(&ic);
        }
        if tipo == Tipo::Linha {
            // na linha editorial o tipo vira um desenho discreto dentro do quadro
            img.set_pixel_size(20);
            q.remove_css_class("nu");
            img.set_from_gicon(&u::simbolo(info));
        } else {
            match info.icon() {
                Some(ic) => img.set_from_gicon(&ic),
                None => img.set_icon_name(Some("text-x-generic")),
            }
        }
        let ct = u::tipo(info);
        let (im, pi, qu) = (img.downgrade(), pic.downgrade(), q.downgrade());
        let cheio = mini::preenche(&ct);
        mini::pedir(info, matches!(tipo, Tipo::Grade(t, _) if t > 128), &i.vez, move |t| {
            if let (Some(im), Some(pi), Some(q)) = (im.upgrade(), pi.upgrade(), qu.upgrade()) {
                pi.set_content_fit(if cheio { gtk::ContentFit::Cover } else { gtk::ContentFit::Contain });
                if cheio { q.remove_css_class("nu") } else { q.add_css_class("nu") }
                pi.set_paintable(Some(&t));
                pi.set_visible(true);
                im.set_visible(false);
            }
        });
    }
}

// ── seleção sem as primeiras posições ───────────────────────────────────────
// Na visão editorial as pastas ficam em cartões e a lista mostra só o resto, mas a seleção é uma só:
// este modelo mostra a mesma seleção a partir da posição `corte`.
mod imp_fatia {
    use super::*;
    #[derive(Default)]
    pub struct Fatia {
        pub m: OnceCell<gtk::MultiSelection>,
        pub corte: Cell<u32>,
        pub n: Cell<u32>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Fatia {
        const NAME: &'static str = "SimbaFatia";
        type Type = super::Fatia;
        type Interfaces = (gio::ListModel, gtk::SelectionModel);
    }
    impl ObjectImpl for Fatia {}
    impl ListModelImpl for Fatia {
        fn item_type(&self) -> glib::Type {
            gio::FileInfo::static_type()
        }
        fn n_items(&self) -> u32 {
            self.n.get()
        }
        fn item(&self, p: u32) -> Option<glib::Object> {
            self.m.get()?.item(p + self.corte.get())
        }
    }
    impl Fatia {
        fn m(&self) -> &gtk::MultiSelection {
            self.m.get().unwrap()
        }
        fn mais(&self, b: &gtk::Bitset) -> gtk::Bitset {
            let c = b.copy();
            c.shift_right(self.corte.get());
            c
        }
    }
    impl SelectionModelImpl for Fatia {
        fn selection_in_range(&self, p: u32, n: u32) -> gtk::Bitset {
            let b = self.m().selection_in_range(p + self.corte.get(), n).copy();
            b.shift_left(self.corte.get());
            b
        }
        fn is_selected(&self, p: u32) -> bool {
            self.m().is_selected(p + self.corte.get())
        }
        fn select_all(&self) -> bool {
            self.m().select_all()
        }
        fn select_item(&self, p: u32, so: bool) -> bool {
            self.m().select_item(p + self.corte.get(), so)
        }
        fn select_range(&self, p: u32, n: u32, so: bool) -> bool {
            self.m().select_range(p + self.corte.get(), n, so)
        }
        fn set_selection(&self, s: &gtk::Bitset, q: &gtk::Bitset) -> bool {
            // seleção com o laço ou com Shift nesta lista solta os cartões, a não ser que só acrescente
            let (s2, q2) = (self.mais(s), self.mais(q));
            if q.size() >= self.n.get() as u64 && self.corte.get() > 0 {
                q2.add_range(0, self.corte.get());
            }
            self.m().set_selection(&s2, &q2)
        }
        fn unselect_all(&self) -> bool {
            self.m().unselect_all()
        }
        fn unselect_item(&self, p: u32) -> bool {
            self.m().unselect_item(p + self.corte.get())
        }
        fn unselect_range(&self, p: u32, n: u32) -> bool {
            self.m().unselect_range(p + self.corte.get(), n)
        }
    }
}
glib::wrapper! {
    pub struct Fatia(ObjectSubclass<imp_fatia::Fatia>) @implements gio::ListModel, gtk::SelectionModel;
}
impl Fatia {
    fn nova(m: &gtk::MultiSelection) -> Self {
        let f: Self = glib::Object::new();
        let _ = f.imp().m.set(m.clone());
        f.imp().n.set(m.n_items());
        let w = f.downgrade();
        m.connect_selection_changed(move |_, p, n| if let Some(f) = w.upgrade() {
            let c = f.imp().corte.get();
            let (a, b) = (p.max(c), (p + n).min(c + f.imp().n.get()));
            if b > a {
                f.selection_changed(a - c, b - a);
            }
        });
        f
    }
    /// A lista de baixo mudou (ou o número de cartões): repassa só o que mudou aqui.
    fn mudou(&self, corte: u32, pos: u32, sai: u32, entra: u32) {
        let i = self.imp();
        let velho = i.corte.replace(corte);
        let n0 = i.n.replace(i.m.get().unwrap().n_items().saturating_sub(corte));
        if velho == corte && pos >= corte {
            if sai + entra > 0 {
                self.items_changed(pos - corte, sai, entra);
            }
        } else if n0 + i.n.get() > 0 {
            self.items_changed(0, n0, i.n.get());
        }
    }
}

// ── vista ───────────────────────────────────────────────────────────────────
pub enum Fonte {
    Pasta(Rc<Pasta>),
    Aparelho(Rc<remoto::Lista>),
    /// Galeria e pesquisa: preenchida por outra thread; true enquanto procura.
    Fixa(gio::ListStore, Rc<Cell<bool>>),
}
pub struct Vista {
    pub raiz: gtk::Overlay,
    pub janela: RefCell<Weak<Janela>>,
    pub gfile: Option<gio::File>,
    pub fonte: Fonte,
    pub ordenado: gtk::SortListModel,
    pub selecao: gtk::MultiSelection,
    fatia: Fatia,
    filtro: gtk::CustomFilter,
    sorter: gtk::CustomSorter,
    texto: Rc<RefCell<String>>,
    pub visao: RefCell<String>,
    pub ordem: Rc<RefCell<String>>,
    pub desc: Rc<Cell<bool>>,
    rolagem: gtk::ScrolledWindow,
    cartoes: gtk::FlowBox,
    rev_cartoes: gtk::Revealer,
    vazio: gtk::Label,
    girando: gtk::Box,
    view: RefCell<Option<gtk::Widget>>,
    colunas: RefCell<Vec<(String, gtk::ColumnViewColumn)>>,
    busca: RefCell<(String, Option<Instant>)>,
    recolhida: Cell<bool>,
    avisando: Cell<bool>,
}

impl Vista {
    pub fn nova(janela: &Rc<Janela>, gfile: Option<gio::File>, fonte: Fonte, visao: Option<&str>) -> Rc<Self> {
        let uri = gfile.as_ref().map(|f| f.uri().to_string()).unwrap_or_default();
        let pp = cfg::por("visaoPorPasta", &uri);
        let de = |k: &str| pp[k].as_str().map(String::from).unwrap_or_else(|| cfg::s(k));
        let ordem = Rc::new(RefCell::new(de("ordem")));
        let desc = Rc::new(Cell::new(pp["desc"].as_bool().unwrap_or_else(|| cfg::b("desc"))));
        let texto = Rc::new(RefCell::new(String::new()));
        let tx = texto.clone();
        let filtro = gtk::CustomFilter::new(move |o| {
            let i = o.downcast_ref::<gio::FileInfo>().unwrap();
            let oculto = i.boolean("standard::is-hidden") || i.boolean("standard::is-backup") || i.name().as_os_str().as_encoded_bytes().starts_with(b".");
            (cfg::b("ocultos") || !oculto) && (tx.borrow().is_empty() || u::nome_simples(i).contains(&*tx.borrow()))
        });
        let (or, de_) = (ordem.clone(), desc.clone());
        let sorter = gtk::CustomSorter::new(move |a, b| {
            let (a, b) = (a.downcast_ref::<gio::FileInfo>().unwrap(), b.downcast_ref::<gio::FileInfo>().unwrap());
            let pastas = u::eh_pasta(b).cmp(&u::eh_pasta(a));
            if pastas.is_ne() {
                return pastas.into();
            }
            let r = match or.borrow().as_str() {
                "data" => u::modificado(a).cmp(&u::modificado(b)),
                "tamanho" => a.size().cmp(&b.size()),
                "tipo" => u::tipo_desc(a).cmp(&u::tipo_desc(b)),
                _ => std::cmp::Ordering::Equal,
            };
            let r = r.then_with(|| u::chave_nome(a).cmp(&u::chave_nome(b))).then_with(|| a.name().cmp(&b.name()));
            if de_.get() { r.reverse() } else { r }.into()
        });
        let modelo: gio::ListModel = match &fonte {
            Fonte::Pasta(d) => d.loja.clone().upcast(),
            Fonte::Aparelho(l) => l.loja.clone().upcast(),
            Fonte::Fixa(l, _) => l.clone().upcast(),
        };
        let filtrado = gtk::FilterListModel::new(Some(modelo), Some(filtro.clone()));
        let ordenado = gtk::SortListModel::new(Some(filtrado), Some(sorter.clone()));
        let selecao = gtk::MultiSelection::new(Some(ordenado.clone()));
        let rolagem = gtk::ScrolledWindow::builder().hexpand(true).vexpand(true).build();
        let cartoes = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).homogeneous(true).min_children_per_line(2).max_children_per_line(4).row_spacing(10).column_spacing(12).margin_bottom(10).build();
        let rev = gtk::Revealer::builder().child(&cartoes).transition_type(gtk::RevealerTransitionType::SlideDown).transition_duration(200).build();
        let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
        col.append(&rev);
        col.append(&rolagem);
        let raiz = gtk::Overlay::builder().child(&col).build();
        let vazio = gtk::Label::builder().css_classes(["vazio", "serifa"]).wrap(true).justify(gtk::Justification::Center).halign(gtk::Align::Center).valign(gtk::Align::Center).visible(false).build();
        vazio.set_can_target(false);
        let girando = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).halign(gtk::Align::Center).valign(gtk::Align::Center).visible(false).build();
        girando.append(&adw::Spinner::builder().width_request(32).height_request(32).build());
        let longe = gfile.as_ref().and_then(|f| u::texto(f.path())).is_some_and(|p| remoto::dentro(&p));
        if longe {
            girando.append(&gtk::Label::builder().label(t("Buscando os arquivos no aparelho…")).css_classes(["fraco"]).build());
        }
        raiz.add_overlay(&vazio);
        raiz.add_overlay(&girando);
        let v = Rc::new(Vista {
            raiz, janela: RefCell::new(Rc::downgrade(janela)), gfile, fonte, ordenado, fatia: Fatia::nova(&selecao), selecao, filtro, sorter, texto,
            visao: RefCell::new(visao.map(String::from).unwrap_or_else(|| de("visao"))), ordem, desc, rolagem, cartoes, rev_cartoes: rev, vazio, girando,
            view: RefCell::default(), colunas: RefCell::default(), busca: RefCell::default(), recolhida: Cell::new(false), avisando: Cell::new(false),
        });
        v.ligar();
        v.montar();
        v
    }
    pub fn j(&self) -> Option<Rc<Janela>> {
        self.janela.borrow().upgrade()
    }
    fn ligar(self: &Rc<Self>) {
        let v = self.clone();
        let mudou = fr!(v, => v.atualizar_vazio());
        match &self.fonte {
            Fonte::Pasta(d) => {
                *d.mudou.borrow_mut() = Some(Box::new(mudou));
                let w = Rc::downgrade(self);
                *d.guarda.borrow_mut() = Some(Box::new(move || {
                    let nomes: HashSet<_> = w.upgrade().map(|v| v.selecionados().iter().map(|i| i.name()).collect()).unwrap_or_default();
                    let w = w.clone();
                    Box::new(move || if let (Some(v), false) = (w.upgrade(), nomes.is_empty()) {
                        (0..v.n()).filter(|p| !v.selecao.is_selected(*p) && v.item(*p).is_some_and(|i| nomes.contains(&i.name()))).for_each(|p| { v.selecao.select_item(p, false); });
                    })
                }));
                d.recarregar();
            }
            Fonte::Aparelho(l) => {
                *l.mudou.borrow_mut() = Some(Box::new(mudou));
                l.recarregar();
            }
            Fonte::Fixa(..) => {}
        }
        self.selecao.connect_items_changed(fr!(v, _, p, s, e => v.itens_mudaram(p, s, e)));
        self.selecao.connect_selection_changed(fr!(v, _, _, _ => {
            v.marcar_cartoes();
            v.avisar();
        }));
        // a pasta já nasce carregando, sem sinal nenhum: sem isto uma pasta demorada pareceria vazia
        u::daqui(150, fr!(v, => v.atualizar_vazio()));

        let g = gtk::GestureClick::builder().button(3).build();
        g.connect_pressed(fr!(v, g, _, x, y => {
            g.set_state(gtk::EventSequenceState::Claimed);
            v.clique_direito(v.item_em(x, y), g.current_event_state(), x, y);
        }));
        self.raiz.add_controller(g);
        let g = gtk::GestureClick::builder().button(1).propagation_phase(gtk::PropagationPhase::Capture).build();
        g.connect_pressed(fr!(v, _, _, x, y => v.elastico(!v.item_em(x, y).is_some_and(|w| !matches!(w.imp().tipo.get(), Some(Tipo::Texto | Tipo::Status))))));
        self.raiz.add_controller(g);
        let g = gtk::GestureClick::builder().button(2).build();
        g.connect_pressed(fr!(v, _, _, x, y => if let (Some(i), Some(j)) = (v.item_em(x, y).and_then(|w| w.info()), v.j()) && u::eh_pasta(&i) {
            j.abrir_info(&i, true);
        }));
        self.raiz.add_controller(g);
        let k = gtk::EventControllerKey::new();
        let w = Rc::downgrade(self);
        k.connect_key_pressed(move |_, k, _, m| match w.upgrade() {
            Some(v) if v.tecla(k, m) => glib::Propagation::Stop,
            _ => glib::Propagation::Proceed,
        });
        self.raiz.add_controller(k);
        let r = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE);
        r.set_propagation_phase(gtk::PropagationPhase::Capture);
        let w = Rc::downgrade(self);
        r.connect_scroll(move |r, _, dy| {
            if !r.current_event_state().contains(gdk::ModifierType::CONTROL_MASK) {
                return glib::Propagation::Proceed;
            }
            if let Some(v) = w.upgrade() && dy != 0.0 {
                v.zoom(if dy > 0.0 { -1 } else { 1 });
            }
            glib::Propagation::Stop
        });
        self.raiz.add_controller(r);
        self.raiz.add_controller(self.alvo());
        let adj = self.rolagem.vadjustment();
        adj.connect_value_changed(fr!(v, a => v.rolou(a)));
        self.rolagem.hadjustment().connect_page_size_notify(fr!(v, _ => glib::idle_add_local_once(fr!(v, => v.acertar_colunas()))));
    }

    // ── modelo ──
    fn corte(&self) -> u32 {
        if *self.visao.borrow() != "detalhes" || !cfg::b("cartoes") || self.lixeira() || matches!(self.fonte, Fonte::Fixa(..)) {
            return 0;
        }
        let k = (0..=MAX_CARTOES).take_while(|p| self.item(*p).is_some_and(|i| u::eh_pasta(&i))).count() as u32;
        if k > MAX_CARTOES { 0 } else { k }
    }
    /// Só pastas (em cartões): o cabeçalho das colunas não tem o que nomear.
    fn cabecalho(&self) {
        if let Some(h) = self.view.borrow().as_ref().filter(|v| v.is::<gtk::ColumnView>()).and_then(|v| v.first_child()) {
            h.set_visible(self.fatia.n_items() > 0);
        }
    }
    fn itens_mudaram(self: &Rc<Self>, p: u32, s: u32, e: u32) {
        let (velho, corte) = (self.fatia.imp().corte.get(), self.corte());
        self.fatia.mudou(corte, p, s, e);
        if velho != corte || p < corte {
            self.montar_cartoes();
        }
        self.cabecalho();
        self.atualizar_vazio();
        self.avisar();
    }
    /// Conta e seleção mudaram: um aviso só por volta do laço (uma pasta cheia chega em vários lotes).
    fn avisar(self: &Rc<Self>) {
        if !self.avisando.replace(true) {
            let v = self.clone();
            glib::idle_add_local_once(fr!(v, => {
                v.avisando.set(false);
                if let Some(j) = v.j() {
                    j.selecao_mudou(&v);
                }
            }));
        }
    }
    pub fn lixeira(&self) -> bool {
        self.gfile.as_ref().is_some_and(|f| f.has_uri_scheme("trash"))
    }
    pub fn n(&self) -> u32 {
        self.ordenado.n_items()
    }
    pub fn item(&self, p: u32) -> Option<gio::FileInfo> {
        self.ordenado.item(p).and_downcast()
    }
    pub fn carregando(&self) -> bool {
        match &self.fonte {
            Fonte::Pasta(d) => d.carregando.get(),
            Fonte::Aparelho(l) => l.carregando.get(),
            Fonte::Fixa(_, c) => c.get(),
        }
    }
    pub fn atualizar_vazio(&self) {
        let (c, n) = (self.carregando(), self.n());
        self.girando.set_visible(c && n == 0);
        let erro = match &self.fonte {
            Fonte::Pasta(d) => d.erro.borrow().clone(),
            Fonte::Aparelho(l) => l.erro.borrow().clone(),
            _ => None,
        };
        let s = match erro {
            Some(e) => format!("{}\n{e}", t("Não foi possível abrir esta pasta.")),
            None if c || n > 0 => String::new(),
            None if !self.texto.borrow().is_empty() || matches!(self.fonte, Fonte::Fixa(..)) => t("Nenhum item corresponde à pesquisa."),
            None if self.lixeira() => t("A Lixeira está vazia."),
            None => t("Esta pasta está vazia."),
        };
        self.vazio.set_visible(!s.is_empty());
        self.vazio.set_label(&s);
    }
    pub fn definir_ordem(&self, ordem: Option<&str>, desc: Option<bool>) {
        if let Some(o) = ordem {
            *self.ordem.borrow_mut() = o.into();
        }
        if let Some(d) = desc {
            self.desc.set(d);
        }
        self.sorter.changed(gtk::SorterChange::Different);
        self.lembrar();
        self.seta_da_ordem();
    }
    pub fn refiltrar(&self) {
        self.filtro.changed(gtk::FilterChange::Different);
    }
    pub fn filtrar(&self, s: &str) {
        *self.texto.borrow_mut() = u::normalizar(s.trim());
        self.refiltrar();
        self.atualizar_vazio();
    }
    pub fn recarregar(&self) {
        match &self.fonte {
            Fonte::Pasta(d) => d.recarregar(),
            Fonte::Aparelho(l) => l.recarregar(),
            _ => {}
        }
    }
    fn lembrar(&self) {
        if let Some(f) = &self.gfile {
            cfg::por_grava("visaoPorPasta", &f.uri(), Some(json!({"visao": *self.visao.borrow(), "ordem": *self.ordem.borrow(), "desc": self.desc.get()})));
        }
    }

    // ── montagem ──
    fn max_colunas(&self) -> u32 {
        // o GridView monta umas 32 linhas inteiras de max_columns: o teto segue a largura
        let l = Some(self.rolagem.width()).filter(|l| *l > 0).unwrap_or(1100);
        (l / (grade(&self.visao.borrow()).1 + 16)).clamp(2, 64) as u32
    }
    fn acertar_colunas(&self) {
        // janela estreita: o nome vale mais que o tipo e a data
        let l = self.rolagem.width();
        for (k, c) in self.colunas.borrow().iter().filter(|_| l > 0) {
            c.set_visible(match k.as_str() { "tipo" | "local" => l >= 680, "data" => l >= 480, _ => true });
        }
        if let Some(g) = self.view.borrow().as_ref().and_then(|v| v.downcast_ref::<gtk::GridView>()) {
            let n = self.max_colunas();
            if g.max_columns() != n {
                g.set_max_columns(n);
            }
        }
    }
    fn fabrica(self: &Rc<Self>, tipo: Tipo, texto: Option<fn(&gio::FileInfo) -> String>, xalign: f32) -> gtk::SignalListItemFactory {
        let f = gtk::SignalListItemFactory::new();
        let v = self.clone();
        f.connect_setup(fr!(v, _, li => {
            let w = Item::novo(tipo);
            if let (Tipo::Texto, Some(r)) = (tipo, w.imp().rot.get()) {
                r.set_xalign(xalign);
            } else if tipo != Tipo::Status {
                v.arrastavel(&w);
                w.add_controller(v.alvo());
            }
            li.downcast_ref::<gtk::ListItem>().unwrap().set_child(Some(&w));
        }));
        f.connect_bind(fr!(v, _, li => {
            let li = li.downcast_ref::<gtk::ListItem>().unwrap();
            if let (Some(w), Some(i)) = (li.child().and_downcast::<Item>(), li.item().and_downcast::<gio::FileInfo>()) {
                match texto {
                    Some(f) => w.texto(&i, li.position(), &f(&i)),
                    None => w.ligar(&i, li.position()),
                }
                v.estilo(&w, &i);
            }
        }));
        f.connect_unbind(|_, li| if let Some(w) = li.downcast_ref::<gtk::ListItem>().and_then(|l| l.child()).and_downcast::<Item>() {
            w.imp().vez.fetch_add(1, Ordering::Relaxed);
        });
        f
    }
    fn estilo(&self, w: &Item, i: &gio::FileInfo) {
        let poe = |c: &str, s: bool| if s { w.add_css_class(c) } else { w.remove_css_class(c) };
        poe("oculto", i.boolean("standard::is-hidden") || u::nome(i).starts_with('.'));
        poe("recortado", u::arquivo_de(i).is_some_and(|f| crate::janela::recortado(&f.uri())));
    }
    pub fn montar(self: &Rc<Self>) {
        let visao = self.visao.borrow().clone();
        self.colunas.borrow_mut().clear();
        self.fatia.mudou(self.corte(), 0, 0, 0);
        self.montar_cartoes();
        let um = cfg::b("cliqueUnico");
        let v = self.clone();
        let abrir = |corte: bool| fr!(v, p => {
            let p = p + if corte { v.fatia.imp().corte.get() } else { 0 };
            if let (Some(i), Some(j)) = (v.item(p), v.j()) {
                j.abrir_info(&i, false);
            }
        });
        let w: gtk::Widget = match visao.as_str() {
            "detalhes" => {
                let c = gtk::ColumnView::builder().model(&self.fatia).enable_rubberband(true).reorderable(true).single_click_activate(um).build();
                self.criar_colunas(&c);
                let f = abrir(true);
                c.connect_activate(move |_, p| f(p));
                c.upcast()
            }
            "lista" => {
                let l = gtk::ListView::builder().model(&self.selecao).factory(&self.fabrica(Tipo::Lista, None, 0.0)).css_classes(["lista"]).enable_rubberband(true).single_click_activate(um).build();
                let f = abrir(false);
                l.connect_activate(move |_, p| f(p));
                l.upcast()
            }
            x => {
                let (tam, larg) = grade(x);
                let tipo = if x == "blocos" { Tipo::Bloco } else { Tipo::Grade(tam, larg) };
                let g = gtk::GridView::builder().model(&self.selecao).factory(&self.fabrica(tipo, None, 0.0)).min_columns(1).max_columns(self.max_colunas()).enable_rubberband(true).single_click_activate(um).build();
                let f = abrir(false);
                g.connect_activate(move |_, p| f(p));
                g.upcast()
            }
        };
        self.rolagem.set_child(Some(&w));
        *self.view.borrow_mut() = Some(w);
        self.cabecalho();
    }
    fn criar_colunas(self: &Rc<Self>, cv: &gtk::ColumnView) {
        type F = fn(&gio::FileInfo) -> String;
        let pai: F = |i| u::arquivo_de(i).and_then(|f| f.parent()).and_then(|p| u::texto(p.path())).map(|p| u::curto(&p)).unwrap_or_default();
        let data: F = |i| u::data(i.modification_date_time());
        let tam: F = |i| if u::eh_pasta(i) { String::new() } else { u::tamanho(i.size().max(0) as u64) };
        let origem: F = |i| i.attribute_byte_string("trash::orig-path").map(|o| u::curto(&u::pai(&o))).unwrap_or_default();
        let excluido: F = |i| u::data(i.deletion_date());
        let mut c: Vec<(&str, &str, Option<F>, i32)> = vec![("nome", "Nome", None, 0)];
        if self.lixeira() {
            c.extend([("origem", "Local original", Some(origem), 260), ("excluido", "Data da exclusão", Some(excluido), 165)]);
        } else {
            if matches!(self.fonte, Fonte::Fixa(..)) {
                c.push(("local", "Local", Some(pai), 240));
            }
            // a coluna do estado na nuvem só aparece onde existe nuvem
            if self.gfile.as_ref().and_then(|f| u::info_de(f)).is_some_and(|i| u::status(&i).is_some()) {
                c.push(("status", "Status", None, 70));
            }
            c.extend([("tipo", "Tipo", Some(u::tipo_desc as F), 170), ("data", "Data de modificação", Some(data), 165)]);
        }
        c.push(("tamanho", "Tamanho", Some(tam), 105));
        for (k, nome, texto, larg) in c {
            let tipo = match k {
                "nome" => Tipo::Linha,
                "status" => Tipo::Status,
                _ => Tipo::Texto,
            };
            let col = gtk::ColumnViewColumn::builder().title(t(nome)).factory(&self.fabrica(tipo, texto, if k == "tamanho" { 1.0 } else { 0.0 })).resizable(true).expand(k == "nome").build();
            if ORDENS.iter().any(|o| o.0 == k) {
                col.set_sorter(Some(&gtk::CustomSorter::new(|_, _| gtk::Ordering::Equal))); // só para o cabeçalho clicável: quem ordena é a vista
            }
            if larg > 0 {
                col.set_fixed_width(larg);
            }
            cv.append_column(&col);
            self.colunas.borrow_mut().push((k.into(), col));
        }
        *self.view.borrow_mut() = Some(cv.clone().upcast());
        self.seta_da_ordem();
        let v = self.clone();
        if let Some(s) = cv.sorter() {
            s.connect_changed(fr!(v, s, _ => {
                let Some(s) = s.downcast_ref::<gtk::ColumnViewSorter>() else { return };
                let Some(c) = s.primary_sort_column() else { return };
                let k = v.colunas.borrow().iter().find(|x| x.1 == c).map(|x| x.0.clone());
                let d = s.primary_sort_order() == gtk::SortType::Descending;
                if let Some(k) = k && (*v.ordem.borrow() != k || v.desc.get() != d) {
                    v.definir_ordem(Some(&k), Some(d));
                    if let Some(j) = v.j() {
                        j.estados();
                    }
                }
            }));
        }
    }
    fn seta_da_ordem(&self) {
        let c = self.colunas.borrow().iter().find(|c| c.0 == *self.ordem.borrow()).map(|c| c.1.clone());
        let v = self.view.borrow().clone();
        if let Some(cv) = v.and_downcast_ref::<gtk::ColumnView>() {
            cv.sort_by_column(c.as_ref(), if self.desc.get() { gtk::SortType::Descending } else { gtk::SortType::Ascending });
        }
    }

    // ── cartões de pasta ──
    pub fn montar_cartoes(self: &Rc<Self>) {
        self.cartoes.remove_all();
        let k = self.fatia.imp().corte.get();
        for p in 0..k {
            let Some(i) = self.item(p) else { continue };
            let w = Item::novo(Tipo::Cartao);
            w.ligar(&i, p);
            self.estilo(&w, &i);
            self.arrastavel(&w);
            w.add_controller(self.alvo());
            let v = self.clone();
            let g = gtk::GestureClick::new();
            g.connect_released(fr!(v, g, n, _, _ => {
                let Some(w) = g.widget().and_downcast::<Item>() else { return };
                let m = g.current_event_state();
                if m.contains(gdk::ModifierType::CONTROL_MASK) {
                    if v.selecao.is_selected(v.pos_de(&w)) { v.selecao.unselect_item(v.pos_de(&w)); } else { v.selecao.select_item(v.pos_de(&w), false); }
                } else if m.contains(gdk::ModifierType::SHIFT_MASK) {
                    let a = v.posicoes().first().copied().unwrap_or(0);
                    v.selecao.select_range(a.min(v.pos_de(&w)), a.abs_diff(v.pos_de(&w)) + 1, true);
                } else if n == 2 || cfg::b("cliqueUnico") {
                    if let (Some(i), Some(j)) = (w.info(), v.j()) {
                        j.abrir_info(&i, false);
                    }
                    return;
                } else {
                    v.selecao.select_item(v.pos_de(&w), true);
                }
                w.grab_focus();
            }));
            w.add_controller(g);
            let key = gtk::EventControllerKey::new();
            let f = Rc::downgrade(self);
            key.connect_key_pressed(move |c, k, _, m| {
                let (Some(v), Some(w)) = (f.upgrade(), c.widget().and_downcast::<Item>()) else { return glib::Propagation::Proceed };
                match k {
                    gdk::Key::Return | gdk::Key::KP_Enter if m.is_empty() => {
                        if let (Some(i), Some(j)) = (w.info(), v.j()) {
                            j.abrir_info(&i, false);
                        }
                    }
                    gdk::Key::space => {
                        v.selecao.select_item(v.pos_de(&w), true);
                    }
                    _ => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            });
            w.add_controller(key);
            self.cartoes.append(&w);
            if let Some(c) = w.parent() {
                c.set_focusable(false); // o foco é do cartão, não da caixa em volta
            }
        }
        self.rev_cartoes.set_reveal_child(k > 0 && !self.recolhida.get());
        self.marcar_cartoes();
    }
    fn cada_cartao(&self, f: impl Fn(&Item)) {
        let mut c = self.cartoes.first_child();
        while let Some(x) = c {
            if let Some(i) = x.first_child().and_downcast_ref::<Item>() {
                f(i);
            }
            c = x.next_sibling();
        }
    }
    fn marcar_cartoes(&self) {
        self.cada_cartao(|w| if self.selecao.is_selected(w.pos()) { w.add_css_class("on") } else { w.remove_css_class("on") });
    }
    /// Descendo a lista, a capa e os cartões se recolhem; voltando ao topo, reaparecem.
    fn rolou(&self, a: &gtk::Adjustment) {
        let Some(j) = self.j() else { return };
        let sobra = a.upper() - a.page_size();
        if !self.recolhida.get() && a.value() > 60.0 && sobra > 420.0 {
            self.recolhida.set(true);
        } else if self.recolhida.get() && a.value() <= 0.0 {
            self.recolhida.set(false);
        } else {
            return;
        }
        let r = self.recolhida.get();
        self.rev_cartoes.set_reveal_child(!r && self.fatia.imp().corte.get() > 0);
        j.recolher(r);
    }
    pub fn recolhida(&self) -> bool {
        self.recolhida.get()
    }

    pub fn definir_visao(self: &Rc<Self>, v: &str) {
        if self.visao.replace(v.into()) != v {
            self.montar();
            self.lembrar();
        }
    }
    pub fn zoom(&self, d: i32) {
        let o = ["detalhes", "lista", "pequena", "media", "grande", "extragrande"];
        let a = o.iter().position(|x| *x == *self.visao.borrow()).unwrap_or(3) as i32;
        if let Some(j) = self.j() {
            j.definir_visao(o[(a + d).clamp(0, 5) as usize]);
        }
    }

    // ── seleção ──
    pub fn posicoes(&self) -> Vec<u32> {
        let b = self.selecao.selection();
        (0..b.size() as u32).map(|n| b.nth(n)).collect()
    }
    pub fn selecionados(&self) -> Vec<gio::FileInfo> {
        self.posicoes().into_iter().filter_map(|p| self.item(p)).collect()
    }
    pub fn inverter(&self) {
        let todos = gtk::Bitset::new_range(0, self.n());
        let s = todos.copy();
        s.subtract(&self.selecao.selection());
        self.selecao.set_selection(&s, &todos);
    }
    pub fn rolar_ate(&self, p: u32) {
        let c = self.fatia.imp().corte.get();
        if p < c {
            self.rolagem.vadjustment().set_value(0.0);
            return self.cada_cartao(|w| if w.pos() == p { w.grab_focus(); });
        }
        let f = gtk::ListScrollFlags::FOCUS;
        if let Some(v) = &*self.view.borrow() {
            if let Some(x) = v.downcast_ref::<gtk::GridView>() {
                x.scroll_to(p, f, None);
            } else if let Some(x) = v.downcast_ref::<gtk::ListView>() {
                x.scroll_to(p, f, None);
            } else if let Some(x) = v.downcast_ref::<gtk::ColumnView>() {
                x.scroll_to(p - c, None, f, None);
            }
        }
    }
    pub fn selecionar_nome(&self, nome: &str) -> bool {
        let p = (0..self.n()).find(|p| self.item(*p).is_some_and(|i| i.name().as_os_str() == nome));
        if let Some(p) = p {
            self.selecao.select_item(p, true);
            self.rolar_ate(p);
        }
        p.is_some()
    }
    /// Arquivo recém-criado: seleciona quando o vigia da pasta o trouxer.
    pub fn quando_aparecer(self: &Rc<Self>, nome: String, depois: impl Fn() + 'static) {
        let (w, n) = (Rc::downgrade(self), Cell::new(60));
        glib::timeout_add_local(Duration::from_millis(80), move || {
            let Some(v) = w.upgrade() else { return glib::ControlFlow::Break };
            n.set(n.get() - 1);
            if v.selecionar_nome(&nome) {
                depois();
                return glib::ControlFlow::Break;
            }
            if n.get() > 0 { glib::ControlFlow::Continue } else { glib::ControlFlow::Break }
        });
    }
    pub fn focar(&self) {
        if let Some(v) = &*self.view.borrow() {
            v.grab_focus();
        }
    }

    // ── mouse, teclado, arrastar ──
    fn item_em(&self, x: f64, y: f64) -> Option<Item> {
        fn dentro(w: &gtk::Widget) -> Option<Item> {
            if let Some(i) = w.downcast_ref::<Item>() {
                return Some(i.clone());
            }
            let mut c = w.first_child();
            while let Some(x) = c {
                if let Some(i) = dentro(&x) {
                    return Some(i);
                }
                c = x.next_sibling();
            }
            None
        }
        let mut w = self.raiz.pick(x, y, gtk::PickFlags::DEFAULT);
        while let Some(x) = w {
            if x.is::<Item>() || ["row", "child", "flowboxchild"].contains(&x.css_name().as_str()) {
                return dentro(&x);
            }
            if x == self.raiz {
                break;
            }
            w = x.parent();
        }
        None
    }
    /// Posição na seleção inteira (as linhas da lista editorial contam a partir dos cartões).
    /// Onde está agora o arquivo que o item mostra. A posição de quando o item foi montado não serve:
    /// se algo entra ou sai da lista, o clique pegaria o vizinho.
    fn pos_de(&self, w: &Item) -> u32 {
        let i = w.info();
        (0..self.n()).find(|p| self.item(*p) == i).unwrap_or(gtk::INVALID_LIST_POSITION)
    }
    fn clique_direito(&self, w: Option<Item>, m: gdk::ModifierType, x: f64, y: f64) {
        let Some(j) = self.j() else { return };
        match &w {
            Some(w) => {
                let p = self.pos_de(w);
                if !self.selecao.is_selected(p) {
                    self.selecao.select_item(p, true);
                }
            }
            None => {
                self.selecao.unselect_all();
            }
        }
        j.selecao_ja(self);
        if m.contains(gdk::ModifierType::SHIFT_MASK) && j.roda(None) {
            return;
        }
        let (x, y) = j.coords(&self.raiz, x, y);
        j.menu_contexto(x, y, w.is_some());
    }
    fn tecla(&self, k: gdk::Key, m: gdk::ModifierType) -> bool {
        use gdk::ModifierType as M;
        if m.intersects(M::CONTROL_MASK | M::ALT_MASK | M::SUPER_MASK) {
            return false;
        }
        if k == gdk::Key::Escape && !self.posicoes().is_empty() {
            self.selecao.unselect_all();
            return true;
        }
        let Some(c) = k.to_unicode().filter(|c| !c.is_control()) else { return false };
        let mut b = self.busca.borrow_mut();
        if b.1.is_none_or(|q| q.elapsed() > Duration::from_secs(1)) {
            b.0.clear();
        }
        if c == ' ' && b.0.is_empty() {
            return false;
        }
        b.0 += &u::normalizar(&c.to_string());
        b.1 = Some(Instant::now());
        let s = b.0.clone();
        drop(b);
        if let Some(p) = (0..self.n()).find(|p| self.item(*p).is_some_and(|i| u::nome_simples(&i).starts_with(&s))) {
            self.selecao.select_item(p, true);
            self.rolar_ate(p);
        }
        true
    }
    fn arrastavel(self: &Rc<Self>, w: &Item) {
        let d = gtk::DragSource::builder().actions(gdk::DragAction::COPY | gdk::DragAction::MOVE).build();
        let v = Rc::downgrade(self);
        d.connect_prepare(move |d, _, _| {
            let (v, w) = (v.upgrade()?, d.widget().and_downcast::<Item>()?);
            let p = v.pos_de(&w);
            if !v.selecao.is_selected(p) {
                v.selecao.select_item(p, true);
            }
            let f: Vec<_> = v.selecionados().iter().filter_map(u::arquivo_de).collect();
            d.set_icon(Some(&gtk::WidgetPaintable::new(w.imp().quadro.get())), 16, 16);
            Some(gdk::ContentProvider::for_value(&gdk::FileList::from_array(&f).to_value()))
        });
        w.add_controller(d);
    }
    /// Num arrasto rápido o retângulo de seleção do GTK ganhava do arrasto do arquivo: a cada clique, só um dos dois vale.
    fn elastico(&self, sim: bool) {
        if let Some(w) = &*self.view.borrow() {
            w.set_property("enable-rubberband", sim);
        }
    }
    fn alvo(self: &Rc<Self>) -> gtk::DropTarget {
        let a = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY | gdk::DragAction::MOVE);
        let v = Rc::downgrade(self);
        a.connect_drop(move |a, val, _, _| {
            let Some(v) = v.upgrade() else { return false };
            let item = a.widget().and_downcast::<Item>();
            let pasta = item.as_ref().and_then(|w| w.info()).filter(u::eh_pasta).and_then(|i| u::caminho_de(&i));
            if item.is_some() && pasta.is_none() {
                return false; // soltou em cima de um arquivo: quem recebe é a pasta aberta
            }
            let Some(d) = pasta.or_else(|| v.gfile.as_ref().and_then(|f| u::texto(f.path()))) else { return false };
            v.j().is_some_and(|j| j.soltou(a, val, &d))
        });
        a
    }
}
