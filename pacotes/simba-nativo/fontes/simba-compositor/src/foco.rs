//! Quem recebe o teclado: uma janela (Wayland ou X11) ou uma superfície solta (painel, bloqueio).

use crate::estado::Simba;
use smithay::{
    desktop::{PopupKind, Window, WindowSurface},
    input::{
        keyboard::{KeyboardTarget, KeysymHandle, ModifiersState},
        Seat,
    },
    backend::input::KeyState,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{IsAlive, Serial},
    wayland::seat::WaylandFocus,
};
use std::borrow::Cow;

#[derive(Debug, Clone, PartialEq)]
pub enum Foco {
    Janela(Window),
    Superficie(WlSurface),
}

impl Foco {
    fn com(&self, f: impl FnOnce(&dyn Alvo)) {
        match self {
            Foco::Superficie(s) => f(s),
            Foco::Janela(w) => match w.underlying_surface() {
                WindowSurface::Wayland(t) => f(t.wl_surface()),
                WindowSurface::X11(x) => f(x),
            },
        }
    }
}

/// KeyboardTarget tem métodos genéricos demais para `dyn`; este tem só o que usamos.
trait Alvo {
    fn entrar(&self, seat: &Seat<Simba>, e: &mut Simba, k: Vec<KeysymHandle<'_>>, s: Serial);
    fn sair(&self, seat: &Seat<Simba>, e: &mut Simba, s: Serial);
    fn tecla(&self, seat: &Seat<Simba>, e: &mut Simba, k: KeysymHandle<'_>, st: KeyState, s: Serial, t: u32);
    fn mods(&self, seat: &Seat<Simba>, e: &mut Simba, m: ModifiersState, s: Serial);
}
impl<T: KeyboardTarget<Simba>> Alvo for T {
    fn entrar(&self, seat: &Seat<Simba>, e: &mut Simba, k: Vec<KeysymHandle<'_>>, s: Serial) { KeyboardTarget::enter(self, seat, e, k, s) }
    fn sair(&self, seat: &Seat<Simba>, e: &mut Simba, s: Serial) { KeyboardTarget::leave(self, seat, e, s) }
    fn tecla(&self, seat: &Seat<Simba>, e: &mut Simba, k: KeysymHandle<'_>, st: KeyState, s: Serial, t: u32) { KeyboardTarget::key(self, seat, e, k, st, s, t) }
    fn mods(&self, seat: &Seat<Simba>, e: &mut Simba, m: ModifiersState, s: Serial) { KeyboardTarget::modifiers(self, seat, e, m, s) }
}

impl KeyboardTarget<Simba> for Foco {
    fn enter(&self, seat: &Seat<Simba>, e: &mut Simba, k: Vec<KeysymHandle<'_>>, s: Serial) { self.com(|a| a.entrar(seat, e, k, s)) }
    fn leave(&self, seat: &Seat<Simba>, e: &mut Simba, s: Serial) { self.com(|a| a.sair(seat, e, s)) }
    fn key(&self, seat: &Seat<Simba>, e: &mut Simba, k: KeysymHandle<'_>, st: KeyState, s: Serial, t: u32) { self.com(|a| a.tecla(seat, e, k, st, s, t)) }
    fn modifiers(&self, seat: &Seat<Simba>, e: &mut Simba, m: ModifiersState, s: Serial) { self.com(|a| a.mods(seat, e, m, s)) }
}
impl IsAlive for Foco {
    fn alive(&self) -> bool {
        match self { Foco::Janela(w) => w.alive(), Foco::Superficie(s) => s.alive() }
    }
}
impl WaylandFocus for Foco {
    fn wl_surface(&self) -> Option<Cow<'_, WlSurface>> {
        match self { Foco::Janela(w) => w.wl_surface(), Foco::Superficie(s) => Some(Cow::Borrowed(s)) }
    }
}
impl From<PopupKind> for Foco {
    fn from(p: PopupKind) -> Self { Foco::Superficie(p.wl_surface().clone()) }
}
impl From<Foco> for WlSurface {
    fn from(f: Foco) -> Self { f.wl_surface().map(|s| s.into_owned()).expect("menu sem superfície") }
}
