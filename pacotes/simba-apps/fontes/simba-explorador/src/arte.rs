//! Visual Editorial: cores do tema do Simba (branco, preto ou outro), CSS, capas e pastas desenhadas.
use crate::{cfg, idioma::t, mini, util as u};
use gdk_pixbuf::Pixbuf;
use gtk::{gdk, gio, glib, graphene, gsk, prelude::*, subclass::prelude::*};
use std::{cell::{Cell, RefCell}, collections::HashMap, path::PathBuf};

#[derive(Clone, Copy, PartialEq)]
pub struct Cores {
    pub fundo: gdk::RGBA,
    pub texto: gdk::RGBA,
    pub acento: gdk::RGBA,
    /// O tema tem cor de destaque de verdade (não é preto, branco ou cinza)?
    pub colorido: bool,
    pub escuro: bool,
}
thread_local! {
    static CORES: Cell<Cores> = Cell::new(ler());
    static CSS: gtk::CssProvider = gtk::CssProvider::new();
    static MON: RefCell<Option<(gio::FileMonitor, Option<glib::SourceId>)>> = const { RefCell::new(None) };
}
pub fn cores() -> Cores {
    CORES.get()
}
fn tema() -> PathBuf {
    u::HOME.join(".local/state/simba/current/theme")
}
fn cor(s: &str) -> Option<gdk::RGBA> {
    let s = s.trim().trim_matches('"').trim_start_matches('#');
    gdk::RGBA::parse(format!("#{}", s.get(..6)?)).ok()
}
pub fn mix(a: gdk::RGBA, b: gdk::RGBA, k: f32) -> gdk::RGBA {
    let m = |x: f32, y: f32| x + (y - x) * k;
    gdk::RGBA::new(m(a.red(), b.red()), m(a.green(), b.green()), m(a.blue(), b.blue()), 1.0)
}
fn luz(c: gdk::RGBA) -> f32 {
    0.2126 * c.red() + 0.7152 * c.green() + 0.0722 * c.blue()
}
fn ler() -> Cores {
    let (branco, preto) = (gdk::RGBA::WHITE, gdk::RGBA::BLACK);
    match cfg::s("aparencia").as_str() {
        "branco" => return Cores { fundo: branco, texto: preto, acento: preto, colorido: false, escuro: false },
        "preto" => return Cores { fundo: preto, texto: branco, acento: branco, colorido: false, escuro: true },
        _ => {}
    }
    let mut m = HashMap::new();
    for l in std::fs::read_to_string(tema().join("colors.toml")).unwrap_or_default().lines() {
        if let Some((k, v)) = l.split_once('=') {
            m.insert(k.trim().to_string(), v.trim().trim_matches('"').to_string());
        }
    }
    let c = |k: &str| m.get(k).and_then(|x| cor(x));
    let fundo = c("background").unwrap_or(branco);
    let escuro = match m.get("mode").map(String::as_str) {
        _ if tema().join("light.mode").exists() => false,
        Some(x) => x != "light",
        None => luz(fundo) < 0.45,
    };
    let texto = c("foreground").unwrap_or(if escuro { branco } else { preto });
    let a = c("accent").or(c("color4")).unwrap_or(texto);
    let (ma, mi) = (a.red().max(a.green()).max(a.blue()), a.red().min(a.green()).min(a.blue()));
    let colorido = (ma - mi) / ma.max(0.004) >= 0.18;
    Cores { fundo, texto, acento: if colorido { a } else { texto }, colorido, escuro }
}

const FOLHA: &str = include_str!("../dados/estilo.css");
fn aplicar() {
    let c = ler();
    CORES.set(c);
    let (f, x, e) = (c.fundo, c.texto, c.escuro);
    let k = |claro: f32, escuro: f32| mix(f, x, if e { escuro } else { claro });
    let base = k(0.015, 0.045);
    let v = [
        ("FUNDO", base), ("TEXTO", x), ("ACENTO", c.acento),
        ("SOBREACENTO", if luz(c.acento) > 0.5 { gdk::RGBA::BLACK } else { gdk::RGBA::WHITE }),
        ("PAPEL", k(0.0, 0.085)), ("POPOVER", k(0.0, 0.10)), ("LINHA", k(0.10, 0.15)), ("FORTE", k(0.28, 0.32)),
        ("HOVER", k(0.045, 0.09)), ("SELECAO", mix(base, c.acento, if e { 0.17 } else { 0.095 })), ("QUADRO", k(0.07, 0.12)), ("PRESSIONADO", k(0.12, 0.18)),
        ("APAGADO", k(0.55, 0.58)),
    ];
    let mut css = FOLHA.to_string();
    for (n, c) in v {
        css = css.replace(&format!("@{n}@"), &c.to_str());
    }
    adw::StyleManager::default().set_color_scheme(if e { adw::ColorScheme::ForceDark } else { adw::ColorScheme::ForceLight });
    CSS.with(|p| p.load_from_string(&css));
}
/// Troca de tema (do sistema ou pela opção Aparência): cores novas em todas as janelas.
pub fn reaplicar() {
    let antes = cores();
    aplicar();
    if antes == cores() {
        return;
    }
    crate::janela::todas().iter().for_each(|j| j.tema_mudou());
}
pub fn iniciar() {
    let d = gdk::Display::default().unwrap();
    CSS.with(|p| gtk::style_context_add_provider_for_display(&d, p, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1));
    aplicar();
    // theme.name é escrito por último; mesmo assim espera assentar e confere de novo depois
    let m = gio::File::for_path(tema().with_file_name("theme.name")).monitor_file(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE);
    if let Ok(m) = m {
        m.connect_changed(|_, _, _, _| MON.with_borrow_mut(|x| if let Some((_, id)) = x {
            if let Some(i) = id.take() {
                i.remove();
            }
            *id = Some(glib::timeout_add_local_once(std::time::Duration::from_millis(400), || {
                MON.with_borrow_mut(|x| x.as_mut().and_then(|x| x.1.take()));
                reaplicar();
                u::daqui(1500, reaplicar);
            }));
        }));
        MON.set(Some((m, None)));
    }
}

fn ret(x: f32, y: f32, l: f32, a: f32) -> graphene::Rect {
    graphene::Rect::new(x, y, l, a)
}
fn com_alfa(c: gdk::RGBA, a: f32) -> gdk::RGBA {
    gdk::RGBA::new(c.red(), c.green(), c.blue(), a)
}

// ── capas ───────────────────────────────────────────────────────────────────
/// Altura da capa grande.
pub const ALTURA: i32 = 120;
/// (id, nome, escura, foco vertical, PNG 640×360 em pixel art)
pub static CENAS: [(&str, &str, bool, f32, &[u8]); 9] = [
    ("claro-floresta", "Floresta clara", false, 0.62, include_bytes!("../dados/capas/claro-floresta.png")),
    ("claro-mar", "Mar", false, 0.86, include_bytes!("../dados/capas/claro-mar.png")),
    ("claro-neve", "Neve", false, 0.72, include_bytes!("../dados/capas/claro-neve.png")),
    ("claro-janela", "Janela", false, 0.62, include_bytes!("../dados/capas/claro-janela.png")),
    ("floresta-neblina", "Floresta à noite", true, 0.62, include_bytes!("../dados/capas/floresta-neblina.png")),
    ("montanhas-lua", "Montanhas", true, 0.62, include_bytes!("../dados/capas/montanhas-lua.png")),
    ("cidade-lua", "Cidade", true, 0.78, include_bytes!("../dados/capas/cidade-lua.png")),
    ("lago-pier", "Lago", true, 0.74, include_bytes!("../dados/capas/lago-pier.png")),
    ("janela-chuva", "Chuva", true, 0.72, include_bytes!("../dados/capas/janela-chuva.png")),
];
/// Capa própria de cada lugar do sistema: (chave, clara, escura), 960×104, desenhadas por ferramentas/capas.
macro_rules! lugares {
    ($($chave:literal => $n:literal),*) => {
        [$(($chave, include_bytes!(concat!("../dados/lugares/", $n, "-claro.png")), include_bytes!(concat!("../dados/lugares/", $n, "-escuro.png")))),*]
    };
}
static LUGARES: [(&str, &[u8], &[u8]); 6] = lugares!(
    "inicio" => "inicio", "computador" => "computador", "remoto" => "remoto",
    "nuvem" => "nuvem", "network:///" => "rede", "trash:///" => "lixeira"
);

mod imp_capa {
    use super::*;
    #[derive(Default)]
    pub struct Capa {
        pub tex: RefCell<Option<gdk::Texture>>,
        pub foco: Cell<f32>,
        pub pixel: Cell<bool>,
        /// Arte larga feita para a capa: presa à direita, 1 ponto do desenho = 1,5 da tela.
        pub faixa: Cell<bool>,
        pub altura: Cell<i32>,
        pub vez: Cell<u64>,
        pub chave: RefCell<String>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Capa {
        const NAME: &'static str = "SimbaCapa";
        type Type = super::Capa;
        type ParentType = gtk::Widget;
    }
    impl ObjectImpl for Capa {}
    impl WidgetImpl for Capa {
        fn measure(&self, o: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let a = if o == gtk::Orientation::Vertical { self.altura.get() } else { 0 };
            (a, a, -1, -1)
        }
        fn snapshot(&self, s: &gtk::Snapshot) {
            let w = self.obj();
            let (l, a) = (w.width() as f32, w.height() as f32);
            let Some(tex) = self.tex.borrow().clone() else { return };
            if a < 1.0 || l < 1.0 {
                return;
            }
            s.push_rounded_clip(&gsk::RoundedRect::from_rect(ret(0.0, 0.0, l, a), 16.0));
            let (tl, ta) = (tex.width() as f32, tex.height() as f32);
            // a escala usa a altura da capa aberta: recolher não faz a imagem mudar de tamanho
            let mut k = (l / tl).max(a.max(ALTURA as f32) / ta);
            if self.pixel.get() {
                let d = w.native().and_then(|n| n.surface()).map(|x| x.scale() as f32).unwrap_or(1.0);
                k = (k * d).ceil() / d; // pixels inteiros: a arte fica nítida em qualquer tela
            }
            if self.faixa.get() {
                let d = w.native().and_then(|n| n.surface()).map(|x| x.scale() as f32).unwrap_or(1.0);
                // o que faltar à esquerda fica debaixo do degradê; só janela enorme aumenta o desenho
                k = ((1.5 * d * 2.0).round() / (2.0 * d)).max(l * 0.72 * 3.0 / tl) / 3.0; // a textura vem com cada ponto em 3×3
            }
            let (il, ia) = (tl * k, ta * k);
            let filtro = if self.pixel.get() && !self.faixa.get() { gsk::ScalingFilter::Nearest } else { gsk::ScalingFilter::Trilinear };
            s.append_scaled_texture(&tex, filtro, &ret(l - il, -((ia - a) * self.foco.get()).round(), il, ia));
            let c = cores();
            let f = mix(c.fundo, c.texto, if c.escuro { 0.045 } else { 0.015 });
            let p = |o: f32, x: f32| gsk::ColorStop::new(o, com_alfa(f, x));
            s.append_linear_gradient(&ret(0.0, 0.0, l, a), &graphene::Point::new(0.0, 0.0), &graphene::Point::new(l, 0.0), &[p(0.0, 0.98), p(0.28, 0.9), p(0.5, 0.5), p(0.8, 0.0)]);
            s.pop();
        }
    }
}
glib::wrapper! {
    pub struct Capa(ObjectSubclass<imp_capa::Capa>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}
impl Capa {
    pub fn nova() -> Self {
        let c: Self = glib::Object::builder().property("hexpand", true).build();
        c.set_accessible_role(gtk::AccessibleRole::Presentation);
        c
    }
    pub fn altura(&self, a: i32) {
        if self.imp().altura.replace(a) != a {
            self.queue_resize();
        }
    }
    /// Capa do lugar: a escolhida pela pessoa ou a própria dele, no tom do tema.
    pub fn mostrar(&self, lugar: &str) {
        let i = self.imp();
        let escolha = cfg::por("capas", lugar).as_str().map(String::from).unwrap_or_default();
        let chave = format!("{lugar} {} {escolha}", cores().escuro);
        if *i.chave.borrow() == chave {
            return;
        }
        *i.chave.borrow_mut() = chave;
        let vez = i.vez.get() + 1;
        i.vez.set(vez);
        let desenho = |png: &'static [u8], foco: f32, faixa: bool| {
            let b = glib::Bytes::from_static(png);
            *i.tex.borrow_mut() = if faixa {
                // 3× em blocos e depois reduzida: em 1,5 os pontos continuam nítidos e do mesmo tamanho
                Pixbuf::from_stream(&gio::MemoryInputStream::from_bytes(&b), gio::Cancellable::NONE).ok()
                    .and_then(|p| p.scale_simple(p.width() * 3, p.height() * 3, gdk_pixbuf::InterpType::Nearest)).map(|p| mini::textura(&p))
            } else {
                gdk::Texture::from_bytes(&b).ok()
            };
            i.foco.set(foco);
            i.pixel.set(true);
            i.faixa.set(faixa);
            self.queue_draw();
        };
        if escolha.is_empty() {
            let l = LUGARES.iter().find(|l| l.0 == lugar).unwrap_or(&LUGARES[0]);
            return desenho(if cores().escuro { l.2 } else { l.1 }, 0.42, true);
        }
        if let Some(id) = escolha.strip_prefix("cena:") {
            let c = CENAS.iter().find(|c| c.0 == id).unwrap_or(&CENAS[0]);
            return desenho(c.4, c.3, false);
        }
        let w = self.downgrade();
        let lugar = lugar.to_string();
        u::fundo(move || mini::escalada(&escolha, 2400, 2400).map(|p: Pixbuf| mini::textura(&p)), move |t| {
            let Some(w) = w.upgrade().filter(|w| w.imp().vez.get() == vez) else { return };
            let i = w.imp();
            match t {
                Some(t) => {
                    *i.tex.borrow_mut() = Some(t);
                    i.foco.set(0.5);
                    i.pixel.set(false);
                    i.faixa.set(false);
                    w.queue_draw();
                }
                None => {
                    // a foto foi apagada ou movida: volta para a capa padrão
                    cfg::por_grava("capas", &lugar, None);
                    w.mostrar(&lugar);
                }
            }
        });
    }
}

// ── faixa de abas ───────────────────────────────────────────────────────────
mod imp_abas {
    use super::*;
    use adw::prelude::*;
    #[derive(Default)]
    pub struct SoAbas {
        pub faixa: RefCell<Option<adw::TabBar>>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for SoAbas {
        const NAME: &'static str = "SimbaSoAbas";
        type Type = super::SoAbas;
        type ParentType = gtk::Widget;
    }
    impl ObjectImpl for SoAbas {
        fn dispose(&self) {
            if let Some(f) = self.faixa.take() {
                f.unparent();
            }
        }
    }
    impl WidgetImpl for SoAbas {
        fn measure(&self, o: gtk::Orientation, n: i32) -> (i32, i32, i32, i32) {
            let f = self.faixa.borrow();
            let Some(f) = f.as_ref() else { return (0, 0, -1, -1) };
            let (min, nat, _, _) = f.measure(o, n);
            let abas = f.view().map_or(1, |v| v.n_pages().max(1));
            (min, if o == gtk::Orientation::Vertical { nat } else { min.max(212 * abas + 6) }, -1, -1)
        }
        fn size_allocate(&self, l: i32, a: i32, b: i32) {
            if let Some(f) = &*self.faixa.borrow() {
                f.allocate(l, a, b, None);
            }
        }
    }
}
glib::wrapper! {
    /// Barra de abas com a largura só das que existem (a do Adwaita pede sempre a mesma).
    pub struct SoAbas(ObjectSubclass<imp_abas::SoAbas>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}
impl SoAbas {
    pub fn nova(f: &adw::TabBar) -> Self {
        let s: Self = glib::Object::new();
        f.set_parent(&s);
        *s.imp().faixa.borrow_mut() = Some(f.clone());
        let w = s.downgrade();
        if let Some(v) = f.view() {
            v.connect_n_pages_notify(move |_| if let Some(w) = w.upgrade() { w.queue_resize(); });
        }
        s
    }
}

// ── pasta desenhada ─────────────────────────────────────────────────────────
mod imp_pasta {
    use super::*;
    #[derive(Default)]
    pub struct Pasta {
        pub glifo: RefCell<Option<gtk::IconPaintable>>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Pasta {
        const NAME: &'static str = "SimbaPasta";
        type Type = super::Pasta;
        type Interfaces = (gdk::Paintable,);
    }
    impl ObjectImpl for Pasta {}
    impl PaintableImpl for Pasta {
        fn intrinsic_width(&self) -> i32 {
            100
        }
        fn intrinsic_height(&self) -> i32 {
            86
        }
        fn intrinsic_aspect_ratio(&self) -> f64 {
            100.0 / 86.0
        }
        fn snapshot(&self, s: &gdk::Snapshot, l: f64, a: f64) {
            let s = s.downcast_ref::<gtk::Snapshot>().unwrap();
            let c = cores();
            let g = |v: f32| gdk::RGBA::new(v, v, v, 1.0);
            let (alto, baixo, tras, gl) = if c.colorido {
                let (b, p) = (gdk::RGBA::WHITE, gdk::RGBA::BLACK);
                (mix(c.acento, b, 0.22), mix(c.acento, p, 0.06), mix(c.acento, p, 0.38), com_alfa(p, 0.5))
            } else if c.escuro {
                (g(0.93), g(0.70), g(0.44), com_alfa(gdk::RGBA::BLACK, 0.52))
            } else {
                (g(0.47), g(0.29), g(0.19), com_alfa(gdk::RGBA::WHITE, 0.88))
            };
            s.save();
            s.scale(l as f32 / 100.0, a as f32 / 86.0);
            let p = gsk::PathBuilder::new();
            p.move_to(6.0, 16.0);
            p.quad_to(6.0, 8.0, 14.0, 8.0);
            p.line_to(36.0, 8.0);
            p.cubic_to(40.0, 8.0, 42.0, 10.0, 44.0, 12.0);
            p.line_to(48.0, 16.0);
            p.line_to(86.0, 16.0);
            p.quad_to(94.0, 16.0, 94.0, 24.0);
            p.line_to(94.0, 60.0);
            p.line_to(6.0, 60.0);
            p.close();
            s.append_fill(&p.to_path(), gsk::FillRule::Winding, &tras);
            let frente = |d: f32| {
                let p = gsk::PathBuilder::new();
                p.move_to(4.0, 36.0 + d);
                p.quad_to(4.0, 28.0 + d, 12.0, 28.0 + d);
                p.line_to(88.0, 28.0 + d);
                p.quad_to(96.0, 28.0 + d, 96.0, 36.0 + d);
                p.line_to(94.0, 74.0);
                p.quad_to(93.6, 82.0, 86.0, 82.0);
                p.line_to(14.0, 82.0);
                p.quad_to(6.4, 82.0, 6.0, 74.0);
                p.close();
                p.to_path()
            };
            s.append_fill(&frente(0.0), gsk::FillRule::Winding, &mix(alto, gdk::RGBA::WHITE, 0.4)); // fio de luz na borda
            s.push_fill(&frente(1.3), gsk::FillRule::Winding);
            s.append_linear_gradient(&ret(0.0, 28.0, 100.0, 56.0), &graphene::Point::new(0.0, 28.0), &graphene::Point::new(0.0, 82.0), &[gsk::ColorStop::new(0.0, alto), gsk::ColorStop::new(1.0, baixo)]);
            s.pop();
            if let Some(i) = &*self.glifo.borrow() && l >= 30.0 {
                s.translate(&graphene::Point::new(37.0, 43.0));
                i.snapshot_symbolic(s, 26.0, 26.0, &[gl]);
            }
            s.restore();
        }
    }
}
glib::wrapper! {
    pub struct Pasta(ObjectSubclass<imp_pasta::Pasta>) @implements gdk::Paintable;
}
fn pasta(glifo: &str) -> Pasta {
    thread_local!(static P: RefCell<HashMap<String, Pasta>> = RefCell::default());
    P.with_borrow_mut(|m| m.entry(glifo.into()).or_insert_with(|| {
        let p: Pasta = glib::Object::new();
        if !glifo.is_empty() {
            let tema = gtk::IconTheme::for_display(&gdk::Display::default().unwrap());
            *p.imp().glifo.borrow_mut() = Some(tema.lookup_icon(glifo, &[], 26, 2, gtk::TextDirection::None, gtk::IconLookupFlags::FORCE_SYMBOLIC));
        }
        p
    }).clone())
}
/// Ícone de uma pasta: a desenhada (preto, branco ou cor do tema) ou, se a pessoa preferir, a do tema de ícones.
pub fn por_pasta(img: &gtk::Image, caminho: Option<&str>) {
    let ic = caminho.and_then(u::icone_pasta);
    if cfg::b("pastasDoTema") {
        return img.set_icon_name(Some(ic.unwrap_or("folder")));
    }
    // a área de trabalho e a pasta pessoal também são pastas: só ganham o desenho na frente
    img.set_paintable(Some(&pasta(&ic.map(|i| format!("{i}-symbolic")).unwrap_or_default())));
}
pub fn nome_cena(id: &str) -> String {
    CENAS.iter().find(|c| c.0 == id).map(|c| t(c.1)).unwrap_or_default()
}
