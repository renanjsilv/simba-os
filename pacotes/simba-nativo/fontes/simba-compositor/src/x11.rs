//! Programas antigos (X11, Wine, jogos): cada janela entra na mesma gestão das outras.

use crate::{estado::Simba, geometria::ret};
use smithay::{
    desktop::Window,
    utils::{Logical, Rectangle},
    wayland::{
        compositor::CompositorHandler,
        selection::{
            data_device::{clear_data_device_selection, current_data_device_selection_userdata, request_data_device_client_selection, set_data_device_selection},
            primary_selection::{clear_primary_selection, current_primary_selection_userdata, request_primary_client_selection, set_primary_selection},
            SelectionTarget,
        },
        xwayland_shell::{XWaylandShellHandler, XWaylandShellState},
    },
    xwayland::{xwm::{Reorder, ResizeEdge, WmWindowProperty, XwmId}, X11Surface, X11Wm, XWayland, XWaylandEvent, XwmHandler},
};
use std::{os::fd::OwnedFd, process::Stdio};

impl Simba {
    pub fn iniciar_xwayland(&mut self) {
        let vazio = std::iter::empty::<(String, String)>();
        let (x, cliente) = match XWayland::spawn(&self.dh, None, vazio, true, Stdio::null(), Stdio::null(), |_| ()) {
            Ok(r) => r,
            Err(e) => return tracing::warn!("sem XWayland: {e}"),
        };
        // o soquete já aceita conexões: quem abrir antes de o XWayland terminar só espera
        self.tela_x = Some(x.display_number());
        let r = self.laco.insert_source(x, move |ev, _, e| match ev {
            XWaylandEvent::Ready { x11_socket, .. } => {
                e.client_compositor_state(&cliente).set_client_scale(1.0);
                match X11Wm::start_wm(e.laco.clone(), x11_socket, cliente.clone()) {
                    Ok(wm) => e.xwm = Some(wm),
                    Err(err) => tracing::warn!("XWayland: {err}"),
                }
            }
            XWaylandEvent::Error => { e.tela_x = None; tracing::warn!("XWayland caiu ao iniciar") }
        });
        if let Err(e) = r { tracing::warn!("XWayland: {e}") }
    }
    fn id_x11(&self, w: &X11Surface) -> Option<u64> {
        self.jans.values().find(|j| j.window.x11_surface() == Some(w)).map(|j| j.id)
    }
}

impl XWaylandShellHandler for Simba {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState { &mut self.xwayland_shell_state }
}

impl XwmHandler for Simba {
    fn xwm_state(&mut self, _: XwmId) -> &mut X11Wm { self.xwm.as_mut().unwrap() }
    fn new_window(&mut self, _: XwmId, _: X11Surface) {}
    fn new_override_redirect_window(&mut self, _: XwmId, _: X11Surface) {}
    fn map_window_request(&mut self, _: XwmId, w: X11Surface) {
        if w.set_mapped(true).is_err() { return }
        let id = self.nova_janela(Window::new_x11_window(w.clone()));
        self.jans.get_mut(&id).unwrap().barra = !w.is_decorated();
        self.decidir_janela(id);
        self.mapear(id);
    }
    /// Menus e dicas: o app escolhe o lugar, sem barra e sem tomar o foco.
    fn mapped_override_redirect_window(&mut self, _: XwmId, w: X11Surface) {
        let g = w.geometry();
        let id = self.nova_janela(Window::new_x11_window(w));
        let j = self.jans.get_mut(&id).unwrap();
        (j.geo, j.flutua, j.sem_foco, j.decidida, j.mapeada) = (g, true, true, true, true);
        self.ordem.push(id);
        self.colocar_no_espaco(id);
    }
    fn unmapped_window(&mut self, _: XwmId, w: X11Surface) {
        if let Some(id) = self.id_x11(&w) { self.remover_janela(id) }
        if !w.is_override_redirect() { let _ = w.set_mapped(false); }
    }
    fn destroyed_window(&mut self, _: XwmId, w: X11Surface) {
        if let Some(id) = self.id_x11(&w) { self.remover_janela(id) }
    }
    fn configure_request(&mut self, _: XwmId, w: X11Surface, x: Option<i32>, y: Option<i32>, l: Option<u32>, a: Option<u32>, _: Option<Reorder>) {
        let mut g = w.geometry();
        if let Some(l) = l { g.size.w = l as i32 }
        if let Some(a) = a { g.size.h = a as i32 }
        match self.id_x11(&w).and_then(|i| self.jans.get(&i)) {
            // maximizada/encaixada/tela cheia: o lugar é nosso
            Some(j) if j.modo != crate::geometria::Modo::Solta || j.cheia => { let _ = w.configure(j.geo); }
            Some(j) => {
                g.loc = (x.unwrap_or(j.geo.loc.x), y.unwrap_or(j.geo.loc.y)).into();
                let id = j.id;
                let _ = w.configure(g);
                self.jans.get_mut(&id).unwrap().geo = g;
                self.colocar_no_espaco(id);
            }
            None => {
                g.loc = (x.unwrap_or(g.loc.x), y.unwrap_or(g.loc.y)).into();
                let _ = w.configure(g);
            }
        }
    }
    fn configure_notify(&mut self, _: XwmId, w: X11Surface, g: Rectangle<i32, Logical>, _: Option<u32>) {
        let Some(id) = self.id_x11(&w) else { return };
        if w.is_override_redirect() {
            self.jans.get_mut(&id).unwrap().geo = ret(g.loc.x, g.loc.y, g.size.w, g.size.h);
            self.colocar_no_espaco(id);
        }
    }
    fn property_notify(&mut self, _: XwmId, w: X11Surface, p: WmWindowProperty) {
        let Some(id) = self.id_x11(&w) else { return };
        match p {
            WmWindowProperty::Title | WmWindowProperty::Class => self.titulo_mudou(id),
            WmWindowProperty::MotifHints => self.mudar_barra(id, !w.is_decorated()),
            _ => {}
        }
    }
    fn maximize_request(&mut self, _: XwmId, w: X11Surface) { if let Some(i) = self.id_x11(&w) { self.maximizar(i) } }
    fn unmaximize_request(&mut self, _: XwmId, w: X11Surface) { if let Some(i) = self.id_x11(&w) { self.restaurar(i) } }
    fn fullscreen_request(&mut self, _: XwmId, w: X11Surface) { if let Some(i) = self.id_x11(&w) { self.tela_cheia(i, true) } }
    fn unfullscreen_request(&mut self, _: XwmId, w: X11Surface) { if let Some(i) = self.id_x11(&w) { self.tela_cheia(i, false) } }
    fn minimize_request(&mut self, _: XwmId, w: X11Surface) { if let Some(i) = self.id_x11(&w) { self.minimizar(i) } }
    fn move_request(&mut self, _: XwmId, w: X11Surface, _: u32) { if let Some(i) = self.id_x11(&w) { self.arrastar_mover(i) } }
    fn resize_request(&mut self, _: XwmId, w: X11Surface, _: u32, b: ResizeEdge) {
        use ResizeEdge::*;
        let Some(i) = self.id_x11(&w) else { return };
        self.arrastar_redimensionar(i, (matches!(b, Left | TopLeft | BottomLeft), matches!(b, Right | TopRight | BottomRight),
            matches!(b, Top | TopLeft | TopRight), matches!(b, Bottom | BottomLeft | BottomRight)));
    }
    fn allow_selection_access(&mut self, _: XwmId, _: SelectionTarget) -> bool {
        // só a janela X11 em foco lê a área de transferência
        self.ativa.and_then(|i| self.jans.get(&i)).is_some_and(|j| j.window.is_x11())
    }
    fn send_selection(&mut self, _: XwmId, t: SelectionTarget, mime: String, fd: OwnedFd) {
        let r = match t {
            SelectionTarget::Clipboard => request_data_device_client_selection(&self.seat, mime, fd).map_err(|e| e.to_string()),
            SelectionTarget::Primary => request_primary_client_selection(&self.seat, mime, fd).map_err(|e| e.to_string()),
        };
        if let Err(e) = r { tracing::debug!("seleção para X11: {e}") }
    }
    fn new_selection(&mut self, _: XwmId, t: SelectionTarget, mimes: Vec<String>) {
        match t {
            SelectionTarget::Clipboard => set_data_device_selection(&self.dh, &self.seat, mimes, ()),
            SelectionTarget::Primary => set_primary_selection(&self.dh, &self.seat, mimes, ()),
        }
    }
    fn cleared_selection(&mut self, _: XwmId, t: SelectionTarget) {
        match t {
            SelectionTarget::Clipboard => if current_data_device_selection_userdata(&self.seat).is_some() { clear_data_device_selection(&self.dh, &self.seat) },
            SelectionTarget::Primary => if current_primary_selection_userdata(&self.seat).is_some() { clear_primary_selection(&self.dh, &self.seat) },
        }
    }
}
