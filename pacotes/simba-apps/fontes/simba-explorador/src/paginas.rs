//! Páginas especiais (Início, Este Computador, Nuvem, Simba Remoto), barra lateral e painel de detalhes.
use crate::{arte, cfg, fr, idioma::t, janela::{Janela, Local, pasta}, mini, nuvem as nv, remoto as rm, tf, util as u, vista::rotulo};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use serde_json::{Map, Value, json};
use std::{cell::{Cell, RefCell}, rc::Rc, sync::{Arc, atomic::AtomicU64}};

fn vertical(n: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, n)
}
fn rolavel(w: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder().hexpand(true).vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).child(w).build()
}
fn titulo(s: &str) -> gtk::Label {
    let l = rotulo("titulo-secao serifa");
    l.set_label(&t(s));
    l
}
fn legenda(s: &str) -> gtk::Label {
    gtk::Label::builder().label(s).xalign(0.0).wrap(true).css_classes(["fraco"]).build()
}
fn fluxo(max: u32, larg: i32) -> gtk::FlowBox {
    let f = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).homogeneous(true).min_children_per_line(1).max_children_per_line(max).row_spacing(10).column_spacing(12).valign(gtk::Align::Start).build();
    f.set_widget_name(&larg.to_string());
    f
}
fn por(f: &gtk::FlowBox, w: &impl IsA<gtk::Widget>) {
    w.set_width_request(f.widget_name().parse().unwrap_or(200));
    f.append(w);
    if let Some(c) = w.parent() {
        c.set_focusable(false);
    }
}
fn clique(w: &impl IsA<gtk::Widget>, botao: u32, f: impl Fn(&gtk::Widget, f64, f64, gdk::ModifierType) + 'static) {
    let g = gtk::GestureClick::builder().button(botao).build();
    let h = move |g: &gtk::GestureClick, _: i32, x: f64, y: f64| if let Some(w) = g.widget() { f(&w, x, y, g.current_event_state()) };
    if botao == 1 { g.connect_released(h) } else { g.connect_pressed(h) };
    w.add_controller(g);
}
/// Cartão clicável (também com Enter): figura, nome, linha de baixo.
fn cartao(img: &impl IsA<gtk::Widget>, nome: &str, sub: &str, f: impl Fn() + 'static) -> (gtk::Box, gtk::Box, gtk::Label) {
    let c = gtk::Box::builder().spacing(14).css_classes(["cartao"]).focusable(true).build();
    c.set_cursor_from_name(Some("pointer"));
    c.append(img);
    let tx = vertical(2);
    tx.set_valign(gtk::Align::Center);
    tx.set_hexpand(true);
    let (a, b) = (rotulo("nome"), rotulo("legenda"));
    a.set_label(nome);
    b.set_label(sub);
    b.set_visible(!sub.is_empty());
    tx.append(&a);
    tx.append(&b);
    c.append(&tx);
    let f = Rc::new(f);
    let g = f.clone();
    clique(&c, 1, move |_, _, _, _| f());
    let k = gtk::EventControllerKey::new();
    k.connect_key_pressed(move |_, k, _, _| if matches!(k, gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::space) { g(); glib::Propagation::Stop } else { glib::Propagation::Proceed });
    c.add_controller(k);
    (c, tx, b)
}
fn img_pasta(p: &str, tam: i32) -> gtk::Image {
    let i = gtk::Image::builder().pixel_size(tam).build();
    arte::por_pasta(&i, Some(p));
    i
}
fn cartao_lugar(j: &Rc<Janela>, p: &str) -> gtk::Box {
    let l = pasta(p);
    let onde = u::curto(&u::pai(p));
    let (k, l1) = (j.clone(), l.clone());
    let (c, ..) = cartao(&img_pasta(p, 46), &l.titulo(), if onde == "~" { "" } else { &onde }, fr!(k, => k.ir(l1.clone(), None)));
    let (k, l1) = (j.clone(), l.clone());
    clique(&c, 2, fr!(k, _, _, _, _ => k.nova_aba(Some(l1.clone()), None, true)));
    let k = j.clone();
    clique(&c, 3, fr!(k, w, x, y, _ => { let (x, y) = k.coords(w, x, y); k.menu_lugar(&l, x, y); }));
    j.alvo_pasta(&c, p.into());
    c
}

/// Linha de baixo do título nas páginas sem lista de arquivos.
pub fn resumo(l: &Local) -> String {
    match l {
        Local::Inicio => {
            let h = glib::DateTime::now_local().map(|d| d.hour()).unwrap_or(12);
            let s = t(if h < 5 { "Boa noite" } else if h < 12 { "Bom dia" } else if h < 18 { "Boa tarde" } else { "Boa noite" });
            match disco("/") {
                Some((us, to, _)) => tf!("%1, %2. Você tem %3 livres neste computador.", s, u::nome_pasta(&u::casa()).unwrap_or_default(), u::tamanho(to.saturating_sub(us))),
                None => s,
            }
        }
        Local::Computador => t("Pastas, discos e nuvens deste computador."),
        Local::Nuvem => t("Suas contas aparecem como pastas comuns."),
        Local::Remoto => t("Celulares e computadores ligados nesta mesma rede."),
        _ => String::new(),
    }
}

// ── Início ──────────────────────────────────────────────────────────────────
pub fn inicio(j: &Rc<Janela>) -> gtk::Widget {
    let c = vertical(0);
    c.set_margin_bottom(20);
    c.append(&titulo("Acesso rápido"));
    let f = fluxo(4, 200);
    cfg::lista("fixados").iter().filter(|p| std::path::Path::new(p).is_dir()).for_each(|p| por(&f, &cartao_lugar(j, p)));
    c.append(&f);
    let favs: Vec<_> = cfg::lista("favoritos").iter().filter(|p| std::fs::symlink_metadata(p).is_ok()).map(|p| (gio::File::for_path(p), None)).collect();
    c.append(&titulo("Favoritos"));
    if favs.is_empty() {
        c.append(&legenda(&t("Clique com o botão direito num arquivo e escolha “Adicionar aos Favoritos”.")));
    } else {
        c.append(&linhas(j, favs));
    }
    c.append(&titulo("Recentes"));
    let mut r: Vec<_> = gtk::RecentManager::default().items().into_iter().filter(|r| r.uri().starts_with("file://") && r.exists()).map(|r| (r.modified(), gio::File::for_uri(&r.uri()))).filter(|(_, f)| u::texto(f.path()).is_some_and(|p| !p.contains("/."))).collect();
    r.sort_by_key(|x| -x.0.to_unix());
    if r.is_empty() {
        c.append(&legenda(&t("Os arquivos que você abrir vão aparecer aqui.")));
    } else {
        c.append(&linhas(j, r.into_iter().take(40).map(|(d, f)| (f, Some(d))).collect()));
    }
    rolavel(&c).upcast()
}
fn linhas(j: &Rc<Janela>, v: Vec<(gio::File, Option<glib::DateTime>)>) -> gtk::ListBox {
    let l = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["recentes"]).activate_on_single_click(false).build();
    let infos = Rc::new(RefCell::new(vec![]));
    for (f, d) in v {
        let Some(i) = u::info_de(&f) else { continue };
        let c = gtk::Box::new(gtk::Orientation::Horizontal, 18);
        c.append(&quadro(&i, 60, 42));
        let n = rotulo("nome");
        n.set_label(&u::nome(&i));
        n.set_hexpand(true);
        n.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        let o = rotulo("fraco");
        o.set_label(&u::curto(&u::pai(&u::caminho_de(&i).unwrap_or_default())));
        o.set_width_chars(26);
        o.set_max_width_chars(26);
        o.set_ellipsize(gtk::pango::EllipsizeMode::Start);
        let q = rotulo("fraco");
        q.set_label(&u::data(d.or_else(|| i.modification_date_time())));
        q.set_width_chars(16);
        [n, o, q].iter().for_each(|w| c.append(w));
        l.append(&c);
        infos.borrow_mut().push(i);
    }
    let (k, a) = (j.clone(), infos.clone());
    l.connect_row_activated(fr!(k, _, r => { let i = a.borrow().get(r.index() as usize).cloned(); if let Some(i) = i { k.abrir_info(&i, false); } }));
    let k = j.clone();
    clique(&l, 3, fr!(k, w, x, y, m => {
        let r = w.downcast_ref::<gtk::ListBox>().and_then(|l| l.row_at_y(y as i32));
        let i = r.and_then(|r| infos.borrow().get(r.index() as usize).cloned());
        if let Some(i) = i {
            let (x, y) = k.coords(w, x, y);
            k.menu_avulso(&i, x, y, m.contains(gdk::ModifierType::SHIFT_MASK));
        }
    }));
    l
}
/// Quadro com miniatura ou ícone discreto do tipo.
fn quadro(i: &gio::FileInfo, l: i32, a: i32) -> gtk::Box {
    let q = gtk::Box::builder().width_request(l).height_request(a).valign(gtk::Align::Center).overflow(gtk::Overflow::Hidden).css_classes(["quadro"]).build();
    let img = gtk::Image::builder().pixel_size(a / 2).hexpand(true).build();
    q.set_hexpand(false);
    if u::eh_pasta(i) {
        q.add_css_class("nu");
        img.set_pixel_size(a - 2);
        arte::por_pasta(&img, u::caminho_de(i).as_deref());
    } else if let Some(ic) = u::icone_atalho(i) {
        q.add_css_class("nu");
        img.set_pixel_size(a * 4 / 5);
        img.set_from_gicon(&ic);
    } else {
        img.set_from_gicon(&u::simbolo(i));
    }
    let dentro = gtk::Overlay::builder().child(&img).hexpand(true).build();
    q.append(&dentro);
    let cheio = mini::preenche(&u::tipo(i));
    let w = q.downgrade();
    mini::pedir(i, a > 128, &Arc::new(AtomicU64::new(0)), move |t| if let Some(q) = w.upgrade() {
        let p = gtk::Picture::builder().paintable(&t).content_fit(if cheio { gtk::ContentFit::Cover } else { gtk::ContentFit::Contain }).can_shrink(true).hexpand(true).build();
        img.set_opacity(0.0);
        if !cheio { q.add_css_class("nu"); }
        dentro.add_overlay(&p);
    });
    q
}

// ── Este Computador ─────────────────────────────────────────────────────────
/// (ponto, nome, ícone): um por dispositivo, sem os internos do sistema.
pub fn discos() -> Vec<(String, String, &'static str)> {
    const REAIS: [&str; 18] = ["ext4", "ext3", "btrfs", "xfs", "vfat", "exfat", "ntfs", "ntfs3", "fuseblk", "f2fs", "zfs", "fuse.rclone", "nfs", "nfs4", "cifs", "smb3", "iso9660", "udf"];
    const FORA: [&str; 12] = ["/boot", "/efi", "/var", "/run/user", "/snap", "/.snapshots", "/srv", "/opt", "/root", "/tmp", "/usr", "/nix"];
    let mut v: Vec<(String, String)> = vec![];
    for (dev, p, tipo) in u::montagens() {
        if !REAIS.contains(&tipo.as_str()) || FORA.iter().any(|o| u::dentro_de(&p, o)) || p.starts_with(&*nv::raiz().to_string_lossy()) || p.contains("/simba-remoto/rede/") {
            continue;
        }
        let k = if tipo == "fuse.rclone" { p.clone() } else { dev };
        match v.iter_mut().find(|x| x.0 == k) {
            Some(x) if x.1.len() <= p.len() => {}
            Some(x) => x.1 = p,
            None => v.push((k, p)),
        }
    }
    let mut v: Vec<_> = v.into_iter().map(|(_, p)| {
        let (n, i) = if p == "/" { (t("Disco local (Sistema)"), "drive-harddisk-symbolic") }
            else if p == u::casa() { (t("Pasta pessoal (/home)"), "drive-harddisk-symbolic") }
            else if p.starts_with("/run/media") || p.starts_with("/media") { (u::base(&p), "drive-removable-media-symbolic") }
            else { (format!("{} ({p})", u::base(&p)), "drive-harddisk-symbolic") };
        (p, n, i)
    }).collect();
    v.sort_by_key(|x| (x.0 != "/", x.0.clone()));
    v
}
/// (usado, total, só leitura)
fn disco(p: &str) -> Option<(u64, u64, bool)> {
    let c = std::ffi::CString::new(p).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 || s.f_blocks == 0 {
        return None;
    }
    let to = s.f_blocks * s.f_frsize;
    Some((to - s.f_bavail * s.f_frsize, to, s.f_flag & libc::ST_RDONLY != 0 && s.f_bavail == 0))
}
fn uso(barra: &gtk::LevelBar, l: &gtk::Label, us: u64, to: u64) {
    let f = us as f64 / to as f64;
    barra.set_value(f.clamp(0.0, 1.0));
    barra.set_visible(true);
    if f >= 0.9 {
        barra.add_css_class("cheio");
    }
    l.set_visible(true);
    if us > to {
        // conta acima da cota (o plano da nuvem diminuiu): diz quanto passou
        l.set_label(&tf!("Cheio, %1 acima do limite de %2", u::tamanho(us - to), u::tamanho(to)));
        l.add_css_class("perigo");
        l.set_tooltip_text(Some(&t("Libere espaço ou aumente o plano: enquanto estiver acima do limite, arquivos novos não são enviados para a nuvem.")));
    } else {
        l.set_label(&tf!("%1 livres de %2", u::tamanho(to - us), u::tamanho(to)));
    }
}
fn barra(tx: &gtk::Box, l: &gtk::Label) -> gtk::LevelBar {
    let b = gtk::LevelBar::builder().min_value(0.0).max_value(1.0).css_classes(["uso"]).visible(false).margin_top(4).margin_bottom(3).build();
    for n in ["low", "high", "full"] {
        b.remove_offset_value(Some(n));
    }
    tx.insert_child_after(&b, l.prev_sibling().as_ref());
    b
}
fn logo(id: &str, tam: i32) -> gtk::Image {
    let i = gtk::Image::builder().pixel_size(tam).css_classes(["logo"]).build();
    match nv::icone(id) {
        Some(ic) => i.set_from_gicon(&ic),
        None => i.set_icon_name(Some("folder-remote-symbolic")),
    }
    i
}
fn cartao_disco(j: &Rc<Janela>, p: String, nome: &str, img: gtk::Image, nuvem: Option<String>) -> gtk::Box {
    let (k, l) = (j.clone(), pasta(&p));
    let (c, tx, le) = cartao(&img, nome, "…", fr!(k, => k.ir(l.clone(), None)));
    let k = j.clone();
    let l = pasta(&p);
    clique(&c, 3, fr!(k, w, x, y, _ => { let (x, y) = k.coords(w, x, y); k.menu_lugar(&l, x, y); }));
    j.alvo_pasta(&c, p.clone());
    let (b, q) = (barra(&tx, &le), p.clone());
    let (b, le) = (b.downgrade(), le.downgrade());
    u::fundo(move || match nuvem { Some(n) => nv::espaco(&n).map(|(a, b)| (a, b, false)), None => disco(&q) }, move |r| {
        let (Some(b), Some(l)) = (b.upgrade(), le.upgrade()) else { return };
        match r {
            Some((_, to, true)) => l.set_label(&tf!("Somente leitura, %1", u::tamanho(to))), // CD, ISO: "cheio" é normal
            Some((us, to, _)) => uso(&b, &l, us, to),
            None => l.set_label(&u::curto(&p)),
        }
    });
    c
}
fn simbolo(ic: &str, tam: i32) -> gtk::Image {
    gtk::Image::builder().icon_name(ic).pixel_size(tam).build()
}
pub fn computador(j: &Rc<Janela>) -> gtk::Widget {
    let c = vertical(0);
    c.set_margin_bottom(20);
    c.append(&titulo("Dispositivos e unidades"));
    let f = fluxo(3, 270);
    for (p, n, ic) in discos() {
        por(&f, &cartao_disco(j, p, &n, simbolo(ic, 32), None));
    }
    for v in gio::VolumeMonitor::get().volumes().into_iter().filter(|v| v.get_mount().is_none() && v.can_mount()) {
        let i = gtk::Image::builder().gicon(&v.symbolic_icon()).pixel_size(32).build();
        let (k, vo) = (j.clone(), v.clone());
        let (b, ..) = cartao(&i, &v.name(), &t("Clique para montar"), fr!(k, => {
            let (k, v2) = (k.clone(), vo.clone());
            vo.mount(gio::MountMountFlags::NONE, Some(&gtk::MountOperation::new(Some(&k.win))), gio::Cancellable::NONE, move |r| match r {
                Ok(()) => if let Some(m) = v2.get_mount() { k.ir(Local::Arq(m.root()), None); },
                Err(e) => k.aviso(&tf!("Não foi possível montar: %1", e.message()), 5),
            });
        }));
        por(&f, &b);
    }
    c.append(&f);
    let n: Vec<_> = nv::listar().into_iter().filter(|n| n.ativo).collect();
    if !n.is_empty() {
        c.append(&titulo("Nuvem"));
        let f = fluxo(3, 270);
        for x in n {
            por(&f, &cartao_disco(j, x.pasta, &x.titulo, logo(&x.provedor, 32), Some(x.nome)));
        }
        c.append(&f);
    }
    c.append(&titulo("Pastas"));
    let f = fluxo(4, 200);
    u::pastas().iter().filter(|p| std::path::Path::new(&p.caminho).is_dir()).for_each(|p| por(&f, &cartao_lugar(j, &p.caminho)));
    c.append(&f);
    rolavel(&c).upcast()
}

// ── Nuvem ───────────────────────────────────────────────────────────────────
pub fn nuvem(j: &Rc<Janela>) -> gtk::Widget {
    let c = vertical(0);
    c.set_margin_bottom(20);
    c.append(&titulo("Suas nuvens"));
    let contas = nv::listar();
    if contas.is_empty() {
        c.append(&legenda(&t("Nenhuma nuvem conectada ainda. Escolha uma abaixo: ela aparece como uma pasta, em Nuvem na barra lateral e em ~/Nuvem.")));
    }
    let f = fluxo(2, 360);
    for x in contas {
        let k = j.clone();
        let y = x.clone();
        let abrir = Rc::new(fr!(k, => {
            if y.ativo {
                k.ir(pasta(&y.pasta), None);
            } else {
                let n = y.nome.clone();
                k.aviso(&t("Conectando…"), 2);
                let k = k.clone();
                u::fundo(move || nv::montar(&n), fr!(k, ok => {
                    if !ok { k.aviso(&t("a pasta não montou"), 4); }
                    k.atualizar_lateral();
                    if k.local() == Local::Nuvem { k.refazer(); }
                }));
            }
        }));
        let a2 = abrir.clone();
        let (b, tx, le) = cartao(&logo(&x.provedor, 40), &x.titulo, &t(if x.ativo { "Conectada" } else { "Desconectada" }), move || abrir());
        let bs = gtk::Box::builder().spacing(6).valign(gtk::Align::Center).build();
        let a = gtk::Button::with_label(&t(if x.ativo { "Abrir" } else { "Montar" }));
        a.connect_clicked(move |_| a2());
        let r = gtk::Button::builder().icon_name("user-trash-symbolic").tooltip_text(t("Remover")).css_classes(["flat"]).build();
        let (k, y) = (j.clone(), x.clone());
        r.connect_clicked(fr!(k, _ => k.remover_nuvem(y.clone())));
        bs.append(&a);
        bs.append(&r);
        b.append(&bs);
        if x.ativo {
            let ba = barra(&tx, &le);
            let (ba, le) = (ba.downgrade(), le.downgrade());
            u::fundo(move || nv::espaco(&x.nome), move |r| if let (Some((us, to)), Some(b), Some(l)) = (r, ba.upgrade(), le.upgrade()) { uso(&b, &l, us, to); });
        }
        por(&f, &b);
    }
    c.append(&f);
    c.append(&titulo("Adicionar uma conta"));
    let f = fluxo(4, 200);
    for p in nv::PROVEDORES {
        let k = j.clone();
        por(&f, &cartao(&logo(p.id, 30), &t(p.nome), "", fr!(k, => crate::dialogos::nuvem(&k, p))).0);
    }
    c.append(&f);
    let l = legenda(&t("O login abre no navegador (Google, Microsoft, Dropbox, Box, pCloud). Os arquivos ficam na nuvem e são baixados quando você abre; o que você salva na pasta sobe sozinho. Usa o rclone."));
    l.set_margin_top(16);
    c.append(&l);
    rolavel(&c).upcast()
}

// ── Simba Remoto ────────────────────────────────────────────────────────────
thread_local! {
    /// Aparelho cuja permissão se espera (a página não se refaz por cima da espera).
    static ESPERA: RefCell<Option<String>> = const { RefCell::new(None) };
}
fn limpar(c: &gtk::Box) {
    while let Some(w) = c.first_child() {
        c.remove(&w);
    }
}
fn cheia(c: &gtk::Box, ic: &str, tit: &str, tx: &str, bot: &str, f: impl Fn() + 'static) {
    limpar(c);
    let s = adw::StatusPage::builder().icon_name(ic).title(tit).description(tx).vexpand(true).build();
    let b = gtk::Button::builder().label(bot).halign(gtk::Align::Center).css_classes(["pill"]).build();
    b.connect_clicked(move |_| f());
    s.set_child(Some(&b));
    c.append(&s);
}
pub fn remoto(j: &Rc<Janela>) -> gtk::Widget {
    ESPERA.take();
    let c = vertical(0);
    c.set_margin_bottom(20);
    c.set_widget_name("remoto");
    remoto_montar(j, &c);
    rolavel(&c).upcast()
}
fn remoto_corpo(j: &Rc<Janela>) -> Option<gtk::Box> {
    fn achar(w: &gtk::Widget) -> Option<gtk::Box> {
        if w.widget_name() == "remoto" {
            return w.clone().downcast().ok();
        }
        std::iter::successors(w.first_child(), |x| x.next_sibling()).find_map(|x| achar(&x))
    }
    achar(j.aba()?.caixa.upcast_ref())
}
/// Entrou ou saiu alguém da rede.
pub fn remoto_mudou(j: &Rc<Janela>) {
    if j.local() == Local::Remoto && ESPERA.with_borrow(|e| e.is_none()) && let Some(c) = remoto_corpo(j) {
        remoto_montar(j, &c);
    }
}
fn religar(j: &Rc<Janela>) -> impl Fn() + 'static {
    let j = j.clone();
    fr!(j, => {
        u::rodar("systemctl", &["--user", "enable", "--now", "simba-remoto-arquivos.service"].map(String::from));
        u::daqui(1800, fr!(j, => remoto_mudou(&j)));
    })
}
fn remoto_montar(j: &Rc<Janela>, c: &gtk::Box) {
    if !rm::ligado() {
        return cheia(c, "phone-symbolic", &t("O Simba Remoto está desligado"), &t("Ligue para ver os aparelhos da rede e trocar arquivos com eles."), &t("Ligar"), religar(j));
    }
    let (k, c) = (j.clone(), c.downgrade());
    u::fundo(|| rm::api("estado", None), fr!(k, r: Result<Value, rm::Falha> => if let Some(c) = c.upgrade() && ESPERA.with_borrow(|e| e.is_none()) {
        match r {
            Ok(d) => remoto_mostrar(&k, &c, d),
            Err(e) => cheia(&c, "phone-symbolic", &e.0, &t("Tente ligar de novo."), &t("Ligar"), religar(&k)),
        }
    }));
}
fn linha_acao(ic: &str, tit: &str, sub: &str, bot: &str, f: impl Fn() + 'static) -> adw::ActionRow {
    let r = adw::ActionRow::builder().title(tit).subtitle(glib::markup_escape_text(sub)).build();
    r.add_prefix(&gtk::Image::from_icon_name(ic));
    let b = gtk::Button::builder().label(bot).valign(gtk::Align::Center).build();
    b.connect_clicked(move |_| f());
    r.add_suffix(&b);
    r
}
fn ajustar(j: &Rc<Janela>, d: Value) {
    let j = j.clone();
    u::fundo(move || rm::api("ajustes", Some(d)), fr!(j, r: Result<Value, rm::Falha> => if let Err(e) = r { j.aviso(&e.0, 4); }));
}
fn remoto_mostrar(j: &Rc<Janela>, c: &gtk::Box, d: Value) {
    limpar(c);
    c.append(&titulo("Aparelhos nesta rede"));
    let v: Vec<_> = d["aparelhos"].as_array().into_iter().flatten().map(rm::aparelho).collect();
    if v.is_empty() {
        c.append(&legenda(&t("Nenhum aparelho por enquanto. Abra o Simba Remoto no celular (aba Arquivos) ou em outro computador ligado nesta mesma rede: ele aparece aqui sozinho.")));
    }
    let f = fluxo(2, 340);
    for a in v {
        let est = t(if !a.perto { "fora da rede" } else if a.liberado { "acesso liberado" } else { "pede permissão" });
        let k = j.clone();
        let b = a.clone();
        let (w, ..) = cartao(&simbolo(rm::icone(&a.so), 32), &a.nome, &format!("{}, {est}", rm::so(&a.so)), fr!(k, => pedir_acesso(&k, b.clone())));
        w.set_sensitive(a.perto);
        if a.perto {
            let l = rotulo("fraco");
            l.set_label(&t(if a.liberado { "Abrir" } else { "Pedir acesso" }));
            w.append(&l);
        }
        por(&f, &w);
    }
    c.append(&f);
    c.append(&titulo("Este computador"));
    let g = adw::PreferencesGroup::new();
    let s = adw::SwitchRow::builder().title(t("Aparecer para os outros aparelhos")).subtitle(t("Eles veem o nome deste computador e precisam da sua permissão para entrar")).active(d["visivel"].as_bool().unwrap_or(false)).build();
    s.add_prefix(&gtk::Image::from_icon_name("network-wireless-symbolic"));
    let k = j.clone();
    s.connect_active_notify(fr!(k, r => ajustar(&k, json!({"visivel": r.is_active()}))));
    g.add(&s);
    let nomes = d["pastas"].as_object().map(|m| m.keys().cloned().collect::<Vec<_>>().join(", ")).filter(|s| !s.is_empty()).unwrap_or_else(|| t("Nenhuma"));
    let (k, d1) = (j.clone(), d.clone());
    g.add(&linha_acao("folder-open-symbolic", &t("Pastas que os outros podem ver"), &nomes, &t("Escolher"), fr!(k, => pastas_vistas(&k, &d1))));
    let n = d["liberados"].as_array().map(|a| a.len()).unwrap_or(0);
    let tx = match n { 0 => t("Nenhum entra sem perguntar"), 1 => t("1 aparelho entra sem perguntar"), n => tf!("%1 aparelhos entram sem perguntar", n) };
    let k = j.clone();
    g.add(&linha_acao("security-high-symbolic", &t("Aparelhos com acesso liberado"), &tx, &t("Gerenciar"), fr!(k, => liberados(&k, &d))));
    c.append(&g);
}
/// Abre um aparelho, esperando a permissão se for preciso.
pub fn pedir_acesso(j: &Rc<Janela>, a: rm::Aparelho) {
    if !a.perto {
        return j.aviso(&tf!("%1 não está na rede agora", a.nome), 3);
    }
    ESPERA.set(Some(a.id.clone()));
    if !a.liberado && let Some(c) = remoto_corpo(j) {
        let k = j.clone();
        cheia(&c, rm::icone(&a.so), &tf!("Esperando a permissão de %1", a.nome), &t("Apareceu um pedido na tela dele. Assim que alguém tocar em Permitir, os arquivos abrem aqui."), &t("Cancelar"), fr!(k, => { ESPERA.take(); remoto_mudou(&k); }));
    }
    let (k, id) = (j.clone(), a.id.clone());
    u::fundo(move || rm::api("abrir", Some(json!({"id": id}))), fr!(k, r: Result<Value, rm::Falha> => {
        if ESPERA.with_borrow(|e| e.as_ref() != Some(&a.id)) {
            return; // cancelou ou já está em outro lugar
        }
        ESPERA.take();
        match r {
            Ok(r) => k.ir(pasta(r["pasta"].as_str().unwrap_or("/")), None),
            Err(e) => {
                k.aviso(&format!("{}: {}", a.nome, e.0), 5);
                remoto_mudou(&k);
            }
        }
    }));
}
fn janelinha(j: &Rc<Janela>, tit: &str) -> (adw::Dialog, adw::PreferencesPage) {
    let p = adw::PreferencesPage::new();
    let tv = adw::ToolbarView::builder().content(&p).build();
    tv.add_top_bar(&adw::HeaderBar::new());
    let d = adw::Dialog::builder().title(tit).content_width(460).child(&tv).build();
    let k = j.clone();
    d.connect_closed(fr!(k, _ => remoto_mudou(&k)));
    (d, p)
}
fn pastas_vistas(j: &Rc<Janela>, d: &Value) {
    let (dlg, pag) = janelinha(j, &t("Pastas que os outros podem ver"));
    let g = adw::PreferencesGroup::builder().description(t("Só quem você permitir vê estas pastas. Ninguém apaga, renomeia ou substitui nada nelas.")).build();
    pag.add(&g);
    let esc: Rc<RefCell<Map<String, Value>>> = Rc::new(RefCell::new(d["pastas"].as_object().cloned().unwrap_or_default()));
    let (k, e, g1) = (j.clone(), esc.clone(), g.clone());
    let linha = Rc::new(move |nome: String, cam: String| {
        let r = adw::SwitchRow::builder().title(glib::markup_escape_text(&nome)).subtitle(glib::markup_escape_text(&cam)).active(e.borrow().values().any(|v| *v == cam)).build();
        let (k, e) = (k.clone(), e.clone());
        r.connect_active_notify(fr!(k, r => {
            if r.is_active() { e.borrow_mut().insert(nome.clone(), cam.clone().into()); } else { e.borrow_mut().retain(|_, v| *v != cam); }
            let v = e.borrow().clone();
            ajustar(&k, json!({"pastas": v}));
        }));
        g1.add(&r);
    });
    let pess: Vec<_> = u::pastas().iter().filter(|p| p.id != "desktop" && std::path::Path::new(&p.caminho).is_dir()).map(|p| (p.nome.clone(), p.caminho.clone())).collect();
    let outras: Vec<_> = esc.borrow().iter().filter_map(|(n, c)| Some((n.clone(), c.as_str()?.to_string()))).filter(|x| !pess.iter().any(|p| p.1 == x.1)).collect();
    pess.into_iter().chain(outras).for_each(|(n, c)| linha(n, c));
    let g2 = adw::PreferencesGroup::new();
    let b = adw::ButtonRow::builder().title(t("Escolher outra pasta")).start_icon_name("list-add-symbolic").build();
    let k = j.clone();
    b.connect_activated(fr!(k, _ => {
        let (e, l, k2) = (esc.clone(), linha.clone(), k.clone());
        gtk::FileDialog::builder().title(t("Escolher outra pasta")).build().select_folder(Some(&k.win), gio::Cancellable::NONE, move |r| {
            let Some(p) = r.ok().and_then(|f| u::texto(f.path())) else { return };
            if e.borrow().values().any(|v| *v == p) { return; }
            let b = u::base(&p);
            let n = std::iter::once(b.clone()).chain((2..).map(|n| format!("{b} ({n})"))).find(|n| !e.borrow().contains_key(n)).unwrap();
            e.borrow_mut().insert(n.clone(), p.clone().into());
            l(n, p);
            let v = e.borrow().clone();
            ajustar(&k2, json!({"pastas": v}));
        });
    }));
    g2.add(&b);
    pag.add(&g2);
    dlg.present(Some(&j.win));
}
fn liberados(j: &Rc<Janela>, d: &Value) {
    let (dlg, pag) = janelinha(j, &t("Aparelhos com acesso liberado"));
    let v = d["liberados"].as_array().cloned().unwrap_or_default();
    let g = adw::PreferencesGroup::builder().title(t("Entram aqui sem perguntar")).build();
    if v.is_empty() {
        g.set_description(Some(&t("Nenhum. Marque “Nunca mais perguntar” ao permitir um aparelho.")));
    }
    for a in v.iter().map(rm::aparelho) {
        let r = adw::ActionRow::builder().title(glib::markup_escape_text(&a.nome)).subtitle(format!("{}, {}", rm::so(&a.so), t(if a.gravar { "vê e envia arquivos" } else { "só vê e copia" }))).build();
        r.add_prefix(&simbolo(rm::icone(&a.so), 24));
        let b = gtk::Button::builder().label(t("Tirar acesso")).valign(gtk::Align::Center).css_classes(["destructive-action"]).build();
        let (k, rw, gw) = (j.clone(), r.downgrade(), g.downgrade());
        b.connect_clicked(fr!(k, _ => {
            ajustar(&k, json!({"tirar": a.id}));
            if let (Some(r), Some(g)) = (rw.upgrade(), gw.upgrade()) { g.remove(&r); }
        }));
        r.add_suffix(&b);
        g.add(&r);
    }
    pag.add(&g);
    dlg.present(Some(&j.win));
}

// ── barra lateral ───────────────────────────────────────────────────────────
#[derive(Clone)]
enum Alvo {
    Lugar(Local),
    Aparelho(String),
}
struct Linha {
    row: gtk::ListBoxRow,
    alvo: Alvo,
    secao: &'static str,
}
pub struct Lateral {
    pub raiz: gtk::Box,
    lista: gtk::ListBox,
    linhas: Rc<RefCell<Vec<Linha>>>,
    /// O que está montado: só refaz se algo mudou (a seleção e o foco não piscam).
    feito: RefCell<Vec<String>>,
    lixeira: Rc<Cell<u64>>,
}
impl Lateral {
    pub fn nova() -> Self {
        let raiz = vertical(0);
        raiz.add_css_class("lateral");
        raiz.set_width_request(190);
        raiz.append(&gtk::WindowHandle::builder().child(&gtk::Box::builder().height_request(26).build()).build());
        let lista = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::Single).build();
        lista.set_focus_on_click(false);
        let r = rolavel(&lista);
        r.set_hexpand(false);
        raiz.append(&r);
        Lateral { raiz, lista, linhas: Rc::default(), feito: RefCell::default(), lixeira: Rc::default() }
    }
    pub fn ligar(&self, j: &Rc<Janela>) {
        let l = self.linhas.clone();
        let ir = |j: &Rc<Janela>, l: &Rc<RefCell<Vec<Linha>>>, r: &gtk::ListBoxRow| {
            let a = l.borrow().iter().find(|x| x.row == *r).map(|x| x.alvo.clone());
            match a {
                Some(Alvo::Lugar(l)) => j.ir(l, None),
                Some(Alvo::Aparelho(id)) => j.abrir_aparelho(&id),
                None => {}
            }
        };
        let (k, l1) = (j.clone(), l.clone());
        self.lista.connect_row_activated(fr!(k, _, r => ir(&k, &l1, r)));
        let em = |w: &gtk::Widget, l: &Rc<RefCell<Vec<Linha>>>, y: f64| {
            let r = w.downcast_ref::<gtk::ListBox>()?.row_at_y(y as i32)?;
            let a = l.borrow().iter().find(|x| x.row == r).map(|x| x.alvo.clone());
            if let Some(Alvo::Lugar(l)) = a { Some(l) } else { None }
        };
        let (k, l1) = (j.clone(), l.clone());
        clique(&self.lista, 3, fr!(k, w, x, y, _ => if let Some(a) = em(w, &l1, y) { let (x, y) = k.coords(w, x, y); k.menu_lugar(&a, x, y); }));
        let (k, l1) = (j.clone(), l.clone());
        clique(&self.lista, 2, fr!(k, w, _, y, _ => if let Some(a) = em(w, &l1, y) { k.nova_aba(Some(a), None, true); }));
        self.lista.set_header_func(move |r, _| {
            let v = l.borrow();
            let Some(i) = v.iter().position(|x| x.row == *r) else { return };
            let s = v[i].secao;
            if s.is_empty() || (i > 0 && v[i - 1].secao == s) {
                r.set_header(gtk::Widget::NONE);
            } else {
                let h = rotulo("secao serifa");
                h.set_label(&t(s));
                r.set_header(Some(&h));
            }
        });
        // → expande e ← recolhe, com o foco num item que tem filhos
        let k = gtk::EventControllerKey::new();
        k.connect_key_pressed(|c, k, _, _| {
            let quer = match k { gdk::Key::Right => true, gdk::Key::Left => false, _ => return glib::Propagation::Proceed };
            let r = c.widget().and_downcast::<gtk::ListBox>().and_then(|l| l.focus_child());
            let b = r.and_then(|r| r.first_child()).and_then(|c| c.last_child()).and_downcast::<gtk::Button>();
            match b {
                Some(b) => {
                    if b.has_css_class("aberto") != quer { b.emit_clicked(); }
                    glib::Propagation::Stop
                }
                None => glib::Propagation::Proceed,
            }
        });
        self.lista.add_controller(k);
    }
    pub fn montar(&self, j: &Rc<Janela>) {
        struct Item { nome: String, icone: String, alvo: Alvo, secao: &'static str, recuo: i32, solta: Option<String>, chave: Option<&'static str>, logo: bool }
        let mut v: Vec<Item> = vec![];
        let mut mais = |nome: String, icone: &str, alvo: Alvo, secao, recuo, solta: Option<String>, chave, logo| v.push(Item { nome, icone: icone.into(), alvo, secao, recuo, solta, chave, logo });
        use Alvo::{Aparelho, Lugar};
        mais(t("Início"), "user-home-symbolic", Lugar(Local::Inicio), "", 0, None, None, false);
        mais(t("Galeria"), "folder-pictures-symbolic", Lugar(Local::Galeria), "", 0, None, None, false);
        for p in cfg::lista("fixados").into_iter().filter(|p| std::path::Path::new(p).is_dir()) {
            mais(pasta(&p).titulo(), &format!("{}-symbolic", u::icone_pasta(&p).unwrap_or("folder")), Lugar(pasta(&p)), "Pastas", 0, Some(p), None, false);
        }
        mais(t("Este Computador"), "computer-symbolic", Lugar(Local::Computador), "Lugares", 0, None, Some("pcExpandido"), false);
        if cfg::b("pcExpandido") {
            for (p, n, i) in discos() {
                mais(n, i, Lugar(pasta(&p)), "Lugares", 16, Some(p), None, false);
            }
        }
        if rm::instalado() {
            let perto: Vec<_> = rm::aparelhos().into_iter().filter(|a| a.perto).collect();
            mais(t("Simba Remoto"), "phone-symbolic", Lugar(Local::Remoto), "Lugares", 0, None, (!perto.is_empty()).then_some("remotoExpandido"), false);
            if cfg::b("remotoExpandido") {
                for a in perto {
                    let id = format!("remoto:{}", a.id);
                    let (al, so) = if a.pasta.is_empty() { (Aparelho(a.id), id) } else { (Lugar(pasta(&a.pasta)), a.pasta) };
                    mais(a.nome, rm::icone(&a.so), al, "Lugares", 16, Some(so), None, false);
                }
            }
        }
        mais(t("Nuvem"), "folder-remote-symbolic", Lugar(Local::Nuvem), "Lugares", 0, None, None, false);
        for c in nv::listar().into_iter().filter(|c| c.ativo) {
            mais(c.titulo, &c.provedor, Lugar(pasta(&c.pasta)), "Lugares", 16, Some(c.pasta), None, true);
        }
        mais(t("Rede"), "network-workgroup-symbolic", Lugar(Local::Arq(gio::File::for_uri("network:///"))), "Lugares", 0, None, None, false);
        mais(t("Lixeira"), "user-trash-symbolic", Lugar(Local::Arq(gio::File::for_uri("trash:///"))), "Lugares", 0, None, None, false);

        let feito: Vec<_> = v.iter().map(|i| format!("{}|{}|{}|{}|{}", i.nome, i.icone, i.recuo, i.solta.as_deref().unwrap_or(""), i.chave.map(|c| cfg::b(c).to_string()).unwrap_or_default())).collect();
        if *self.feito.borrow() != feito {
            *self.feito.borrow_mut() = feito;
            self.linhas.borrow_mut().clear();
            self.lista.remove_all();
            for i in v {
                let c = gtk::Box::new(gtk::Orientation::Horizontal, 12);
                c.append(&gtk::Box::builder().css_classes(["traco"]).valign(gtk::Align::Center).build());
                let im = if i.logo { logo(&i.icone, 16) } else { simbolo(&i.icone, 16) };
                im.set_margin_start(i.recuo);
                c.append(&im);
                let l = rotulo("");
                l.set_label(&i.nome);
                l.set_hexpand(true);
                c.append(&l);
                if let Some(k) = i.chave {
                    let b = gtk::Button::builder().icon_name("go-next-symbolic").css_classes(["flat", "seta"]).valign(gtk::Align::Center).can_focus(false).tooltip_text(t(if cfg::b(k) { "Recolher" } else { "Mostrar" })).build();
                    if cfg::b(k) {
                        b.add_css_class("aberto");
                    }
                    let j = j.clone();
                    b.connect_clicked(fr!(j, _ => { cfg::grava(k, !cfg::b(k)); glib::idle_add_local_once(crate::janela::atualizar_laterais) }));
                    c.append(&b);
                }
                let row = gtk::ListBoxRow::builder().child(&c).has_tooltip(true).build();
                // o nome inteiro só aparece quando não coube: a dica cobria o item de baixo e engolia o clique
                let l = l.downgrade();
                row.connect_query_tooltip(move |_, _, _, _, d| {
                    let Some(l) = l.upgrade().filter(|l| l.layout().is_ellipsized()) else { return false };
                    d.set_text(Some(&l.label()));
                    true
                });
                if let Some(p) = i.solta {
                    j.alvo_pasta(&row, p);
                }
                self.linhas.borrow_mut().push(Linha { row: row.clone(), alvo: i.alvo, secao: i.secao });
                self.lista.append(&row);
            }
            self.lista.invalidate_headers();
        }
        // Sem esperar a resposta: o gvfsd-trash olha todas as montagens e fica preso se uma delas não responde
        let vez = self.lixeira.get() + 1;
        self.lixeira.set(vez);
        let (n, w) = (self.lixeira.clone(), self.linhas.borrow().last().and_then(|l| l.row.child()).and_then(|c| c.first_child()).and_then(|c| c.next_sibling()).and_downcast::<gtk::Image>().map(|i| i.downgrade()));
        gio::File::for_uri("trash:///").query_info_async("trash::item-count", gio::FileQueryInfoFlags::NONE, glib::Priority::LOW, gio::Cancellable::NONE, move |r| if n.get() == vez && let (Ok(i), Some(w)) = (r, w.and_then(|w| w.upgrade())) {
            w.set_icon_name(Some(if i.attribute_uint32("trash::item-count") > 0 { "user-trash-full-symbolic" } else { "user-trash-symbolic" }));
        });
    }
    /// Destaca o lugar atual.
    pub fn marcar(&self, l: &Local) {
        let v = self.linhas.borrow();
        let r = v.iter().find(|x| matches!(&x.alvo, Alvo::Lugar(a) if a == l)).map(|x| x.row.clone());
        drop(v);
        self.lista.select_row(r.as_ref());
    }
}

// ── painel de detalhes / visualização ───────────────────────────────────────
pub struct Painel {
    pub raiz: gtk::Box,
    corpo: gtk::Box,
    vez: Rc<Cell<u64>>,
}
impl Painel {
    pub fn nova() -> Self {
        let corpo = vertical(6);
        corpo.set_margin_start(18);
        corpo.set_margin_end(6);
        let raiz = vertical(0);
        raiz.add_css_class("painel");
        raiz.set_width_request(290);
        let r = rolavel(&corpo);
        r.set_hexpand(false);
        raiz.append(&r);
        Painel { raiz, corpo, vez: Rc::default() }
    }
    pub fn mostrar(&self, s: &[gio::FileInfo], dir: Option<gio::FileInfo>) {
        let c = &self.corpo;
        limpar(c);
        self.vez.set(self.vez.get() + 1);
        if !self.raiz.is_visible() {
            return;
        }
        let texto = |s: &str, cl: &str| {
            let l = gtk::Label::builder().label(s).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(cl.split(' ').collect::<Vec<_>>()).build();
            c.append(&l);
        };
        if s.len() > 1 {
            texto(&tf!("%1 itens selecionados", s.len()), "titulo-secao serifa");
            texto(&tf!("Tamanho total: %1", u::tamanho(s.iter().filter(|i| !u::eh_pasta(i)).map(|i| i.size().max(0) as u64).sum())), "fraco");
            return;
        }
        let Some(i) = s.first().cloned().or(dir) else { return texto(&t("Selecione um arquivo para ver os detalhes."), "fraco") };
        let dir = u::eh_pasta(&i);
        if dir {
            let im = gtk::Image::builder().pixel_size(110).halign(gtk::Align::Start).margin_top(6).margin_bottom(6).build();
            arte::por_pasta(&im, u::caminho_de(&i).as_deref());
            c.append(&im);
        } else {
            c.append(&quadro(&i, 260, 180));
        }
        texto(&u::nome(&i), "titulo-secao serifa");
        texto(&u::tipo_desc(&i), "fraco");
        let ct = u::tipo(&i);
        let cam = u::caminho_de(&i);
        let vez = (self.vez.get(), self.vez.clone());
        let local = cam.clone().filter(|p| !u::em_nuvem(p) && !rm::dentro(p));
        if cfg::s("painel") == "visualizar" && let Some(p) = local.clone() && (ct.starts_with("text/") || ["application/json", "application/x-shellscript", "application/xml", "application/javascript", "application/toml", "application/yaml"].contains(&ct.as_str())) {
            let tv = gtk::TextView::builder().editable(false).cursor_visible(false).monospace(true).wrap_mode(gtk::WrapMode::WordChar).top_margin(10).left_margin(10).right_margin(10).bottom_margin(10).css_classes(["card"]).margin_top(8).build();
            c.append(&tv);
            let w = tv.downgrade();
            u::fundo(move || {
                let mut v = vec![];
                let _ = std::fs::File::open(p).and_then(|f| std::io::Read::read_to_end(&mut std::io::Read::take(f, 24000), &mut v));
                String::from_utf8_lossy(&v).replace('\0', "")
            }, move |s| if let Some(w) = w.upgrade() { w.buffer().set_text(&s); });
        }
        let g = gtk::Grid::builder().column_spacing(16).row_spacing(8).margin_top(14).build();
        let n = Cell::new(0);
        let linha = |k: &str, v: &str| {
            let a = rotulo("fraco");
            a.set_label(&t(k));
            a.set_valign(gtk::Align::Start);
            let b = gtk::Label::builder().label(v).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(true).focusable(false).hexpand(true).build();
            g.attach(&a, 0, n.get(), 1, 1);
            g.attach(&b, 1, n.get(), 1, 1);
            n.set(n.get() + 1);
            b
        };
        let d = |x: Option<glib::DateTime>| Some(u::data(x)).filter(|s| !s.is_empty()).unwrap_or_else(|| "—".into());
        let extra = if dir { Some(linha("Itens", "…")) } else {
            linha("Tamanho", &u::tamanho(i.size().max(0) as u64));
            ct.starts_with("image/").then(|| linha("Dimensões", "…"))
        };
        linha("Modificado", &d(i.modification_date_time()));
        linha("Criado", &d(u::quando(&i, "time::created")));
        linha("Acessado", &d(u::quando(&i, "time::access")));
        linha("Local", &cam.as_deref().map(|p| u::curto(&u::pai(p))).unwrap_or_default());
        c.append(&g);
        if let Some(l) = extra {
            let w = l.downgrade();
            u::fundo(move || {
                let p = local?;
                if dir {
                    std::fs::read_dir(p).ok().map(|d| d.count().to_string())
                } else {
                    gdk_pixbuf::Pixbuf::file_info(p).map(|(_, a, b)| format!("{a} × {b}"))
                }
            }, move |r: Option<String>| if vez.1.get() == vez.0 && let Some(l) = w.upgrade() { l.set_label(r.as_deref().unwrap_or("—")); });
        }
    }
}
