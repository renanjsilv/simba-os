//! Lista de janelas da barra de tarefas (o Smithay não traz pronta). A captura fica em `captura.rs`.

use crate::{estado::Simba, geometria::Modo};
use smithay::{
    reexports::{
        wayland_protocols_wlr::{
            foreign_toplevel::v1::server::{
                zwlr_foreign_toplevel_handle_v1::{self as alca, ZwlrForeignToplevelHandleV1 as Alca},
                zwlr_foreign_toplevel_manager_v1::{self as gerente, ZwlrForeignToplevelManagerV1 as Gerente},
            },
        },
        wayland_server::{Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource},
    },
};

// ── lista de janelas ───────────────────────────────────────────────────────

pub struct ListaJanelas { dh: DisplayHandle, gerentes: Vec<Gerente>, alcas: Vec<(u64, Gerente, Alca)> }
impl ListaJanelas {
    pub fn nova(dh: &DisplayHandle) -> Self {
        dh.create_global::<Simba, Gerente, ()>(3, ());
        ListaJanelas { dh: dh.clone(), gerentes: vec![], alcas: vec![] }
    }
    pub fn fechou(&mut self, id: u64) {
        self.alcas.retain(|(i, _, a)| { if *i == id { a.closed() } *i != id });
    }
}

impl Simba {
    pub fn lista_mudou(&mut self, id: u64) {
        let Some(j) = self.jans.get(&id).filter(|j| j.mapeada && !j.sem_foco) else { return };
        let saida = self.mon_da_janela(j).map(|m| m.output.clone());
        let mut est = vec![];
        for (liga, e) in [(j.modo == Modo::Max, alca::State::Maximized), (j.minimizada, alca::State::Minimized), (self.ativa == Some(id), alca::State::Activated), (j.cheia, alca::State::Fullscreen)] {
            if liga { est.extend((e as u32).to_ne_bytes()) }
        }
        self.capturas.janela_mudou(id, &j.titulo, &j.classe);
        let l = &mut self.lista_janelas;
        for g in &l.gerentes {
            if l.alcas.iter().any(|(i, x, _)| *i == id && x == g) { continue }
            let Some(a) = g.client().and_then(|c| c.create_resource::<Alca, u64, Simba>(&l.dh, g.version(), id).ok().map(|a| (c, a))) else { continue };
            let (c, a) = a;
            g.toplevel(&a);
            for o in saida.iter().flat_map(|o| o.client_outputs(&c)) { a.output_enter(&o) }
            l.alcas.push((id, g.clone(), a));
        }
        for (_, _, a) in l.alcas.iter().filter(|(i, ..)| *i == id) {
            a.title(j.titulo.clone());
            a.app_id(j.classe.clone());
            a.state(est.clone());
            a.done();
        }
    }
}

impl GlobalDispatch<Gerente, ()> for Simba {
    fn bind(e: &mut Self, _: &DisplayHandle, _: &Client, r: New<Gerente>, _: &(), d: &mut DataInit<'_, Self>) {
        e.lista_janelas.gerentes.push(d.init(r, ()));
        let mut ids: Vec<u64> = e.jans.keys().copied().collect();
        ids.sort();
        for i in ids { e.lista_mudou(i) }
    }
}
impl Dispatch<Gerente, ()> for Simba {
    fn request(e: &mut Self, _: &Client, g: &Gerente, r: gerente::Request, _: &(), _: &DisplayHandle, _: &mut DataInit<'_, Self>) {
        if let gerente::Request::Stop = r { e.lista_janelas.gerentes.retain(|x| x != g); g.finished() }
    }
    fn destroyed(e: &mut Self, _: smithay::reexports::wayland_server::backend::ClientId, g: &Gerente, _: &()) {
        e.lista_janelas.gerentes.retain(|x| x != g);
        e.lista_janelas.alcas.retain(|(_, x, _)| x != g);
    }
}
impl Dispatch<Alca, u64> for Simba {
    fn request(e: &mut Self, _: &Client, _: &Alca, r: alca::Request, id: &u64, _: &DisplayHandle, _: &mut DataInit<'_, Self>) {
        use alca::Request::*;
        let id = *id;
        if !e.jans.get(&id).is_some_and(|j| j.mapeada) { return }
        match r {
            SetMaximized => e.maximizar(id),
            UnsetMaximized => e.restaurar(id),
            SetMinimized => e.minimizar(id),
            UnsetMinimized | Activate { .. } => e.trazer(id),
            Close => e.fechar(id),
            SetFullscreen { .. } => e.tela_cheia(id, true),
            UnsetFullscreen => e.tela_cheia(id, false),
            _ => {}
        }
    }
    fn destroyed(e: &mut Self, _: smithay::reexports::wayland_server::backend::ClientId, a: &Alca, _: &u64) {
        e.lista_janelas.alcas.retain(|(_, _, x)| x != a);
    }
}
