//! Lista viva de uma pasta. Existe porque o gtk::DirectoryList (visto no 4.24) para de acompanhar a pasta
//! assim que um arquivo temporário nasce e é renomeado depressa: jeito como zip, navegadores e editores salvam.
use crate::util as u;
use gtk::{gio, glib, prelude::*};
use std::{cell::{Cell, RefCell}, collections::{HashMap, HashSet}, path::PathBuf, rc::Rc};

type Guarda = Box<dyn Fn() -> Box<dyn FnOnce()>>;
pub struct Pasta {
    gfile: gio::File,
    pub loja: gio::ListStore,
    pub carregando: Cell<bool>,
    pub erro: RefCell<Option<String>>,
    pub mudou: RefCell<Option<Box<dyn Fn()>>>,
    /// Anota a seleção antes de trocar itens e devolve a função que a refaz.
    pub guarda: RefCell<Option<Guarda>>,
    vigia: RefCell<Option<gio::FileMonitor>>,
    sujos: RefCell<HashSet<PathBuf>>,
    marcado: Cell<bool>,
    cancela: RefCell<gio::Cancellable>,
}
impl Drop for Pasta {
    fn drop(&mut self) {
        self.cancela.borrow().cancel();
        if let Some(v) = self.vigia.take() {
            v.cancel();
        }
    }
}
fn nota(i: &gio::FileInfo, f: &gio::File) {
    i.set_attribute_object("standard::file", f);
}
impl Pasta {
    pub fn nova(f: &gio::File) -> Rc<Self> {
        Rc::new(Pasta {
            gfile: f.clone(), loja: gio::ListStore::new::<gio::FileInfo>(), carregando: Cell::new(true), erro: RefCell::default(), mudou: RefCell::default(), guarda: RefCell::default(),
            vigia: RefCell::default(), sujos: RefCell::default(), marcado: Cell::new(false), cancela: RefCell::default(),
        })
    }
    fn avisa(&self) {
        if let Some(f) = &*self.mudou.borrow() {
            f();
        }
    }
    fn trocando(&self, f: impl FnOnce()) {
        let volta = self.guarda.borrow().as_ref().map(|g| g());
        f();
        if let Some(v) = volta {
            v();
        }
    }
    pub fn recarregar(self: &Rc<Self>) {
        self.cancela.replace(gio::Cancellable::new()).cancel();
        self.erro.take();
        self.carregando.set(true);
        self.avisa();
        // vigia antes de ler: o que mudar durante a leitura não se perde
        if let Ok(m) = self.gfile.monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE) {
            m.set_rate_limit(200);
            let w = Rc::downgrade(self);
            m.connect_changed(move |_, a, b, e| if let Some(p) = w.upgrade() {
                if a.equal(&p.gfile) {
                    if e == gio::FileMonitorEvent::Deleted {
                        p.recarregar(); // a própria pasta sumiu: a leitura diz o motivo
                    }
                    return;
                }
                p.sujos.borrow_mut().extend([Some(a), b].into_iter().flatten().filter_map(|f| f.basename()));
                p.marcar();
            });
            if let Some(v) = self.vigia.replace(Some(m)) {
                v.cancel();
            }
        }
        let (w, c, d) = (Rc::downgrade(self), self.cancela.borrow().clone(), self.gfile.clone());
        glib::spawn_future_local(async move {
            // pasta nova enche aos poucos; recarregada, troca tudo de uma vez (não pisca)
            let primeira = w.upgrade().is_some_and(|p| p.loja.n_items() == 0);
            let mut todos = vec![];
            let lida = async {
                let e = d.enumerate_children_future(u::ATRIBUTOS, gio::FileQueryInfoFlags::NONE, glib::Priority::DEFAULT).await?;
                loop {
                    let l = e.next_files_future(400, glib::Priority::DEFAULT).await?;
                    if l.is_empty() || c.is_cancelled() {
                        return Ok::<(), glib::Error>(());
                    }
                    l.iter().for_each(|i| nota(i, &e.child(i)));
                    let Some(p) = w.upgrade() else { return Ok(()) };
                    if primeira { p.loja.extend_from_slice(&l) } else { todos.extend(l) }
                }
            };
            let r = lida.await;
            let Some(p) = w.upgrade().filter(|_| !c.is_cancelled()) else { return };
            match r {
                Ok(()) if primeira => {}
                Ok(()) => p.trocando(|| p.loja.splice(0, p.loja.n_items(), &todos)),
                Err(e) => {
                    p.loja.remove_all();
                    *p.erro.borrow_mut() = Some(e.message().into());
                }
            }
            p.carregando.set(false);
            p.avisa();
            if !p.sujos.borrow().is_empty() {
                p.marcar();
            }
        });
    }
    fn marcar(self: &Rc<Self>) {
        if !self.carregando.get() && !self.marcado.replace(true) {
            let w = Rc::downgrade(self);
            u::daqui(80, move || if let Some(p) = w.upgrade() { p.conferir(); });
        }
    }
    /// Relê só os nomes que mudaram.
    fn conferir(self: &Rc<Self>) {
        let nomes = self.sujos.take();
        let (d, w, c) = (self.gfile.clone(), Rc::downgrade(self), self.cancela.borrow().clone());
        glib::spawn_future_local(async move {
            let l = u::Leva::nova((d, nomes));
            let r = gio::spawn_blocking(move || {
                let (d, nomes) = l.tira();
                u::Leva::nova(nomes.into_iter().map(|n| { let i = u::info_de(&d.child(&n)); (n, i) }).collect::<Vec<_>>())
            }).await;
            let Some(p) = w.upgrade() else { return };
            p.marcado.set(false);
            // recarregou no meio do caminho: a leitura nova já traz tudo
            if let (Ok(r), false) = (r, c.is_cancelled()) {
                p.aplicar(r.tira());
            }
            if !p.sujos.borrow().is_empty() {
                p.marcar();
            }
        });
    }
    fn aplicar(&self, v: Vec<(PathBuf, Option<gio::FileInfo>)>) {
        let onde: HashMap<PathBuf, u32> = self.loja.iter::<gio::FileInfo>().flatten().enumerate().map(|(n, i)| (i.name(), n as u32)).collect();
        self.trocando(|| {
            let (mut sai, mut entra) = (vec![], vec![]);
            for (n, i) in v {
                match (onde.get(&n), i) {
                    (Some(p), Some(i)) => self.loja.splice(*p, 1, &[i]),
                    (None, Some(i)) => entra.push(i),
                    (Some(p), None) => sai.push(*p),
                    _ => {}
                }
            }
            sai.sort_by(|a, b| b.cmp(a));
            sai.into_iter().for_each(|p| self.loja.remove(p));
            self.loja.extend_from_slice(&entra);
        });
        self.avisa();
    }
}
