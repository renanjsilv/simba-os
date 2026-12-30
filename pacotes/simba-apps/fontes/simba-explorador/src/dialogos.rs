//! Diálogos: propriedades, abrir com, conectar nuvem e atalhos.
use crate::{fr, idioma::t, janela::{Janela, atualizar_laterais, modo_texto, mudar_modo, pasta}, nuvem as nv, tf, util as u};
use adw::prelude::*;
use gtk::{gio, glib};
use std::{collections::HashMap, os::unix::fs::MetadataExt, path::Path, rc::Rc, sync::{Arc, atomic::{AtomicBool, Ordering}}};

fn dialogo(tit: &str, l: i32, c: &impl IsA<gtk::Widget>) -> adw::Dialog {
    let tv = adw::ToolbarView::builder().content(c).build();
    tv.add_top_bar(&adw::HeaderBar::new());
    adw::Dialog::builder().title(tit).content_width(l).child(&tv).build()
}

pub fn propriedades(j: &Rc<Janela>, s: Vec<gio::FileInfo>) {
    let i = &s[0];
    let um = s.len() == 1;
    let Some(f) = u::arquivo_de(i) else { return };
    let p = adw::PreferencesPage::new();
    let g = adw::PreferencesGroup::new();
    let c = gtk::Box::builder().spacing(16).build();
    let im = gtk::Image::builder().pixel_size(56).build();
    if u::eh_pasta(i) { crate::arte::por_pasta(&im, u::caminho_de(i).as_deref()) } else if let Some(ic) = u::icone_atalho(i).or_else(|| i.icon()) { im.set_from_gicon(&ic) }
    c.append(&im);
    c.append(&gtk::Label::builder().label(if um { u::nome(i) } else { tf!("%1 itens", s.len()) }).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).xalign(0.0).hexpand(true).css_classes(["titulo-secao", "serifa"]).build());
    g.add(&c);
    p.add(&g);
    let g = adw::PreferencesGroup::new();
    let linha = |k: &str, v: &str| {
        let r = adw::ActionRow::builder().title(t(k)).subtitle(glib::markup_escape_text(v)).subtitle_selectable(true).css_classes(["property"]).build();
        g.add(&r);
        r
    };
    linha("Tipo", &if um { u::tipo_desc(i) } else { t("Vários tipos") });
    linha("Local", &f.parent().map(|p| u::texto(p.path()).unwrap_or_else(|| p.uri().into())).unwrap_or_default());
    let tam = linha("Tamanho", &t("Calculando…"));
    let cont = s.iter().any(u::eh_pasta).then(|| linha("Contém", "…"));
    if um {
        linha("Modificado", &u::data(i.modification_date_time()));
        for (k, d) in [("Criado", u::quando(i, "time::created")), ("Acessado", u::quando(i, "time::access"))] {
            if d.is_some() {
                linha(k, &u::data(d));
            }
        }
        if let Some(d) = i.attribute_string("owner::user") {
            linha("Dono", &d);
        }
    }
    p.add(&g);
    if um && let Some(cam) = u::texto(f.path()) {
        let g = adw::PreferencesGroup::builder().title(t("Atributos")).build();
        let m = i.attribute_uint32("unix::mode");
        let perm = adw::ActionRow::builder().title(t("Permissões")).subtitle(modo_texto(m)).css_classes(["property"]).build();
        let le = adw::SwitchRow::builder().title(t("Somente leitura")).active(m & 0o200 == 0).build();
        let ex = adw::SwitchRow::builder().title(t("Permitir executar como programa")).active(m & 0o100 != 0).visible(!u::eh_pasta(i)).build();
        let (k, l2, e2, pe) = (j.clone(), le.downgrade(), ex.downgrade(), perm.downgrade());
        let mudar = Rc::new(fr!(k, => if let (Some(l), Some(e), Some(p)) = (l2.upgrade(), e2.upgrade(), pe.upgrade()) {
            match mudar_modo(&cam, l.is_active(), e.is_visible().then(|| e.is_active())) {
                Ok(m) => p.set_subtitle(&modo_texto(m)),
                Err(e) => k.aviso(&tf!("Não foi possível mudar: %1", e), 5),
            }
        }));
        let b = mudar.clone();
        le.connect_active_notify(move |_| mudar());
        ex.connect_active_notify(move |_| b());
        [perm.upcast_ref::<gtk::Widget>(), le.upcast_ref(), ex.upcast_ref()].into_iter().for_each(|w| g.add(w));
        p.add(&g);
    }
    let d = dialogo(&t("Propriedades"), 440, &p);
    let parar = Arc::new(AtomicBool::new(false));
    let x = parar.clone();
    d.connect_closed(move |_| x.store(true, Ordering::Relaxed));
    d.present(Some(&j.win));
    let v: Vec<_> = s.iter().map(|i| (u::caminho_de(i), i.size().max(0) as u64)).collect();
    fn medir(p: &Path, n: &mut (u64, u64, u64), parar: &AtomicBool) {
        for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
            if parar.load(Ordering::Relaxed) {
                return;
            }
            match e.metadata() {
                Ok(m) if m.is_dir() => {
                    n.2 += 1;
                    medir(&e.path(), n, parar);
                }
                Ok(m) => {
                    n.1 += 1;
                    n.0 += m.size();
                }
                _ => {}
            }
        }
    }
    u::fundo(move || {
        let mut n = (0, 0, 0);
        for (p, t) in v {
            match p {
                Some(p) if std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_dir()) => medir(Path::new(&p), &mut n, &parar),
                _ => { n.0 += t; n.1 += 1; }
            }
        }
        n
    }, move |(b, a, d)| {
        let s = b.to_string();
        let mil: String = s.chars().enumerate().flat_map(|(i, c)| (i > 0 && (s.len() - i) % 3 == 0).then_some(if *crate::idioma::DECIMAL == "," { '.' } else { ',' }).into_iter().chain([c])).collect();
        tam.set_subtitle(&if b < 1024 { u::tamanho(b) } else { format!("{} ({mil} bytes)", u::tamanho(b)) });
        if let Some(c) = cont {
            c.set_subtitle(&tf!("%1 arquivos, %2 pastas", a, d));
        }
    });
}

pub fn abrir_com(j: &Rc<Janela>, i: &gio::FileInfo, arqs: Vec<gio::File>) {
    let ct = Some(u::tipo(i)).filter(|c| !c.is_empty()).unwrap_or_else(|| "application/octet-stream".into());
    let c = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(10).margin_start(14).margin_end(14).margin_bottom(14).build();
    let q = gtk::SearchEntry::builder().placeholder_text(t("Procurar um aplicativo")).build();
    c.append(&q);
    let l = gtk::ListBox::builder().css_classes(["boxed-list"]).valign(gtk::Align::Start).build();
    let rec: Vec<_> = gio::AppInfo::all_for_type(&ct).iter().filter_map(|a| a.id()).collect();
    let mut apps: Vec<_> = gio::AppInfo::all().into_iter().filter(|a| a.should_show()).map(|a| (!a.id().is_some_and(|x| rec.contains(&x)), u::normalizar(&a.display_name()), a)).collect();
    apps.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    for (outro, _, a) in &apps {
        let r = adw::ActionRow::builder().title(glib::markup_escape_text(&a.display_name())).subtitle(if *outro { String::new() } else { t("Recomendado") }).activatable(true).build();
        let im = gtk::Image::builder().pixel_size(32).build();
        if let Some(ic) = a.icon() {
            im.set_from_gicon(&ic);
        }
        r.add_prefix(&im);
        l.append(&r);
    }
    let apps = Rc::new(apps);
    let (a1, q1) = (apps.clone(), q.downgrade());
    l.set_filter_func(move |r| q1.upgrade().is_none_or(|q| a1[r.index() as usize].1.contains(&u::normalizar(&q.text()))));
    let l1 = l.downgrade();
    q.connect_search_changed(move |_| if let Some(l) = l1.upgrade() { l.invalidate_filter(); });
    c.append(&gtk::ScrolledWindow::builder().vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).child(&l).build());
    let ext = u::separa_ext(&u::nome(i)).1;
    let sempre = gtk::CheckButton::with_label(&if ext.is_empty() { t("Sempre usar este aplicativo para este tipo de arquivo") } else { tf!("Sempre usar este aplicativo para arquivos .%1", &ext[1..]) });
    c.append(&sempre);
    let d = dialogo(&t("Como deseja abrir este arquivo?"), 430, &c);
    d.set_content_height(580);
    let d2 = d.downgrade();
    q.connect_stop_search(move |_| if let Some(d) = d2.upgrade() { d.close(); });
    let (k, d1) = (j.clone(), d.downgrade());
    l.connect_row_activated(fr!(k, _, r => {
        let a = &apps[r.index() as usize].2;
        if sempre.is_active() {
            let _ = a.set_as_default_for_type(&ct);
        }
        k.lancar(a, &arqs);
        if let Some(d) = d1.upgrade() { d.close(); }
    }));
    d.present(Some(&j.win));
}

pub fn nuvem(j: &Rc<Janela>, p: &'static nv::Provedor) {
    let pag = adw::PreferencesPage::new();
    let g = adw::PreferencesGroup::builder().description(t(if p.oauth { "Abre o login no navegador; depois a nuvem aparece como uma pasta." } else { "Os dados ficam só neste computador, no rclone." })).build();
    let topo = adw::PreferencesGroup::new();
    let im = gtk::Image::builder().pixel_size(56).css_classes(["logo"]).build();
    if let Some(ic) = nv::icone(p.id) {
        im.set_from_gicon(&ic);
    }
    topo.add(&im);
    pag.add(&topo);
    pag.add(&g);
    let nome = adw::EntryRow::builder().title(t("Nome da pasta")).text(t(p.nome)).build();
    g.add(&nome);
    let esc = (!p.protocolos.is_empty()).then(|| {
        let r = adw::ComboRow::builder().title(t("Protocolo")).model(&gtk::StringList::new(&p.protocolos.iter().map(|x| x.nome).collect::<Vec<_>>())).build();
        g.add(&r);
        r
    });
    let campos: Rc<Vec<(&'static str, &'static str, adw::EntryRow)>> = Rc::new(p.campos.iter().map(|(k, r, segredo)| {
        let e: adw::EntryRow = if *segredo {
            let e = adw::PasswordEntryRow::builder().title(t(r)).build();
            // sem método de entrada: com o fcitx5 no Wayland o campo travava depois do 1º caractere
            if let Some(x) = e.delegate().and_downcast::<gtk::Text>() {
                x.set_im_module(Some("gtk-im-context-simple"));
            }
            e.upcast()
        } else {
            adw::EntryRow::builder().title(t(r)).build()
        };
        g.add(&e);
        (*k, *r, e)
    }).collect());
    if let Some(r) = &esc {
        let c = campos.clone();
        let troca = move |r: &adw::ComboRow| {
            let x = &p.protocolos[r.selected() as usize];
            r.set_subtitle(&t(x.dica));
            for (k, rot, e) in c.iter() {
                e.set_title(&if *k == "port" { tf!("Porta (vazio = %1)", x.porta) } else { nv::rotulo(x, k, rot) });
            }
        };
        troca(r);
        r.connect_selected_notify(troca);
    }
    let fim = adw::PreferencesGroup::new();
    let c = gtk::Box::new(gtk::Orientation::Vertical, 10);
    let b = gtk::Button::builder().label(t("Conectar")).css_classes(["suggested-action", "pill"]).halign(gtk::Align::Center).build();
    let est = gtk::Label::builder().wrap(true).css_classes(["fraco"]).visible(false).justify(gtk::Justification::Center).build();
    let link = gtk::LinkButton::builder().label(t("Abrir a página de login")).visible(false).build();
    [b.upcast_ref::<gtk::Widget>(), est.upcast_ref(), link.upcast_ref()].into_iter().for_each(|w| c.append(w));
    fim.add(&c);
    pag.add(&fim);
    let d = dialogo(&tf!("Conectar %1", t(p.nome)), 440, &pag);
    let (k, d1) = (j.clone(), d.downgrade());
    b.connect_clicked(fr!(k, b => {
        let tit = Some(nome.text().trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| t(p.nome));
        let v: HashMap<String, String> = campos.iter().map(|(k, _, e)| (k.to_string(), e.text().into())).collect();
        let prot = esc.as_ref().map(|r| r.selected() as usize);
        b.set_sensitive(false);
        b.set_label(&t("Conectando…"));
        est.set_visible(true);
        est.set_label(&if p.oauth { t("Faça o login na janela do navegador que abriu…") } else { t("Conectando…") });
        let l = link.downgrade();
        let senha = u::esperar(move |x: String| if let Some(l) = l.upgrade() { l.set_uri(&x); l.set_visible(true); });
        let (k, b, est, d, t1) = (k.clone(), b.clone(), est.clone(), d1.clone(), tit.clone());
        u::fundo(move || nv::conectar(p, &t1, v, prot, move |x| u::entregar(senha, x)), move |r| match r {
            Err(e) => {
                b.set_sensitive(true);
                b.set_label(&t("Tentar de novo"));
                est.set_label(&tf!("Não foi possível conectar: %1", e));
            }
            Ok(n) => {
                if let Some(d) = d.upgrade() { d.close(); }
                atualizar_laterais();
                k.aviso(&tf!("%1 conectado", tit), 2);
                k.ir(pasta(&nv::raiz().join(n).to_string_lossy()), None);
            }
        });
    }));
    d.present(Some(&j.win));
}

pub fn atalhos(w: &impl IsA<gtk::Widget>) {
    let d = adw::ShortcutsDialog::new();
    let s: [(&str, &[(&str, &str)]); 4] = [
        ("Navegação", &[("Voltar", "<Alt>Left"), ("Avançar", "<Alt>Right"), ("Subir um nível", "<Alt>Up"), ("Início", "<Alt>Home"), ("Ir para o endereço", "<Control>l"), ("Pesquisar", "<Control>f"), ("Atualizar", "F5"), ("Abrir seleção", "Return"), ("Abrir em nova aba", "<Control>Return")]),
        ("Abas e janelas", &[("Nova aba", "<Control>t"), ("Fechar aba", "<Control>w"), ("Reabrir aba fechada", "<Control><Shift>t"), ("Próxima aba", "<Control>Tab"), ("Aba anterior", "<Control><Shift>Tab"), ("Ir para a aba 1–9", "<Control>1"), ("Nova janela", "<Control>n"), ("Tela cheia", "F11")]),
        ("Arquivos", &[("Nova pasta", "<Control><Shift>n"), ("Renomear", "F2"), ("Recortar", "<Control>x"), ("Copiar", "<Control>c"), ("Colar", "<Control>v"), ("Desfazer", "<Control>z"), ("Mover para a Lixeira", "Delete"), ("Excluir permanentemente", "<Shift>Delete"), ("Propriedades", "<Alt>Return"), ("Copiar como caminho", "<Control><Shift>c"), ("Selecionar tudo", "<Control>a"), ("Abrir no Terminal", "<Control><Alt>t"), ("Menu de contexto", "<Shift>F10"), ("Shift + botão direito: converter, ferramentas e ações em círculo", "")]),
        ("Exibir", &[("Ícones extragrandes … Editorial", "<Control><Shift>1"), ("Aumentar ícones", "<Control>plus"), ("Diminuir ícones", "<Control>minus"), ("Itens ocultos", "<Control>h"), ("Painel de visualização", "<Alt>p"), ("Painel de detalhes", "<Alt><Shift>p"), ("Atalhos de teclado", "<Control>question")]),
    ];
    for (n, v) in s {
        let x = adw::ShortcutsSection::new(Some(&t(n)));
        v.iter().for_each(|(r, a)| x.add(adw::ShortcutsItem::new(&t(r), a)));
        d.add(x);
    }
    d.present(Some(w));
}
