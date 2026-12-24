//! Base comum dos programas com janelas próprias (área de trabalho, pedido de senha):
//! conexão, superfícies que só desenham quando o compositor pede e os tratadores repetitivos.

use crate::{escala::{px, Vista}, dados::Tema, tela::*, ui::*};
use smithay_client_toolkit::{
    compositor::{CompositorState, FrameCallbackData},
    output::OutputState,
    reexports::client::{protocol::{wl_callback, wl_keyboard, wl_pointer, wl_shm}, Dispatch, QueueHandle},
    registry::RegistryState,
    seat::{keyboard::Modifiers, SeatState},
    shell::{wlr_layer::{LayerShell, LayerSurface}, WaylandSurface},
    shm::{slot::SlotPool, Shm},
};

pub struct Base<D> {
    pub fina: crate::escala::Fina,
    pub registro: RegistryState, pub assentos: SeatState, pub saidas: OutputState, pub shm: Shm, pub comp: CompositorState, pub camadas: LayerShell,
    pub qh: QueueHandle<D>, pub teclado: Option<wl_keyboard::WlKeyboard>, pub ponteiro: Option<wl_pointer::WlPointer>, pub mods: Modifiers,
}
/// Base::nova sem limites genéricos: os tipos concretos já têm todos os tratadores.
#[macro_export]
macro_rules! base {
    ($g:expr, $qh:expr) => {{
        use smithay_client_toolkit::{compositor::CompositorState, output::OutputState, registry::RegistryState, seat::SeatState, shell::wlr_layer::LayerShell, shm::Shm};
        $crate::janela::Base { fina: $crate::escala::Fina::nova($g, $qh), registro: RegistryState::new($g), assentos: SeatState::new($g, $qh), saidas: OutputState::new($g, $qh), shm: Shm::bind($g, $qh)?,
            comp: CompositorState::bind($g, $qh)?, camadas: LayerShell::bind($g, $qh)?, qh: $qh.clone(), teclado: None, ponteiro: None, mods: Default::default() }
    }};
}

pub struct Sup { pub vista: Vista, pub camada: LayerSurface, pub w: u32, pub h: u32, pub esc: f32, pub pool: Option<SlotPool>, pub zonas: Vec<(Ret, Acao)>, pub pronta: bool, pub sujo: bool, pub esperando: bool }
impl Sup {
    pub fn nova(camada: LayerSurface, vista: Vista, esc: f32) -> Sup { Sup { vista, camada, w: 0, h: 0, esc, pool: None, zonas: vec![], pronta: false, sujo: true, esperando: false } }
    pub fn e(&self, s: &smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface) -> bool { self.camada.wl_surface() == s }
    pub fn em(&self, p: (f32, f32)) -> Option<&(Ret, Acao)> { self.zonas.iter().rev().find(|z| z.0.tem(p)) }
}

/// Manda um quadro de w×h pixels se a superfície estiver pronta e precisar.
pub fn enviar<D>(s: &mut Sup, shm: &Shm, qh: &QueueHandle<D>, w: i32, h: i32, pintar: impl FnOnce(&mut [u8])) -> bool
where D: Dispatch<wl_callback::WlCallback, FrameCallbackData> + 'static {
    if !s.pronta || !s.sujo || s.esperando || w <= 0 || h <= 0 { return false }
    if s.pool.as_ref().is_some_and(|p| p.len() < (w * h * 4) as usize) { s.pool = None }
    if s.pool.is_none() { s.pool = SlotPool::new((w * h * 4) as usize, shm).ok() }
    let Some(p) = &mut s.pool else { return false };
    let Ok((b, tela)) = p.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return false };
    pintar(tela);
    let ws = s.camada.wl_surface();
    s.vista.aplicar(ws, s.w, s.h, s.esc);
    ws.damage_buffer(0, 0, w, h);
    ws.frame(qh, FrameCallbackData(ws.clone()));
    if b.attach_to(ws).is_err() { return false }
    s.camada.commit();
    (s.sujo, s.esperando) = (false, true);
    true
}

/// Quadro desenhado com a interface imediata; as áreas tocáveis ficam guardadas na superfície.
#[allow(clippy::too_many_arguments)]
pub fn quadro<D>(s: &mut Sup, shm: &Shm, qh: &QueueHandle<D>, letras: &Letras, imagens: &mut Imagens, c: &Tema, mouse: Option<(f32, f32)>, apertado: bool, f: impl FnOnce(&mut Ui))
where D: Dispatch<wl_callback::WlCallback, FrameCallbackData> + 'static {
    let (w, h, e) = (px(s.w, s.esc), px(s.h, s.esc), s.esc);
    let mut z = std::mem::take(&mut s.zonas);
    enviar(s, shm, qh, w, h, |buf| {
        let Some(pm) = tiny_skia::Pixmap::new(w as u32, h as u32) else { return };
        let mut t = Tela { pm, esc: e, letras, imagens, corte: None };
        z.clear();
        f(&mut Ui { t: &mut t, zonas: &mut z, mouse, apertado, c });
        copiar(buf, t.pm.data());
    });
    s.zonas = z;
}

/// O que cada programa responde; o resto dos tratadores vem do `cliente!`.
pub trait Cliente: Sized + 'static {
    fn base(&mut self) -> &mut Base<Self>;
    fn sup(&mut self, s: &smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface) -> Option<&mut Sup>;
    fn tecla(&mut self, _e: smithay_client_toolkit::seat::keyboard::KeyEvent, _repetida: bool) {}
    fn mouse(&mut self, _e: &smithay_client_toolkit::seat::pointer::PointerEvent) {}
    fn nova_saida(&mut self, _o: smithay_client_toolkit::reexports::client::protocol::wl_output::WlOutput) {}
    fn saida_foi(&mut self, _o: smithay_client_toolkit::reexports::client::protocol::wl_output::WlOutput) {}
    fn fechada(&mut self, _s: &smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface) {}
    fn novo_assento(&mut self, _s: &smithay_client_toolkit::reexports::client::protocol::wl_seat::WlSeat) {}
    fn configurada(&mut self, _s: &smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface) {}
}

#[macro_export]
macro_rules! cliente {
    ($t:ty) => {
        use smithay_client_toolkit::{
            compositor::CompositorHandler as _CH, output::OutputHandler as _OH, shell::wlr_layer::LayerShellHandler as _LH,
            seat::{SeatHandler as _SH, keyboard::KeyboardHandler as _KH, pointer::PointerHandler as _PH}, shm::ShmHandler as _ShH, registry::ProvidesRegistryState as _PR,
        };
        use smithay_client_toolkit::reexports::client::{protocol::{wl_output as _wo, wl_surface as _ws, wl_seat as _wst, wl_keyboard as _wk, wl_pointer as _wp}, Connection as _Con, QueueHandle as _QH};
        impl $crate::escala::ComEscala for $t {
            fn escala(&mut self, s: &_ws::WlSurface, n: f32) { if let Some(x) = self.sup(s) { if x.esc != n { x.esc = n; x.pool = None; x.sujo = true } } self.configurada(s) }
        }
        impl _CH for $t {
            fn scale_factor_changed(&mut self, _: &_Con, _: &_QH<Self>, s: &_ws::WlSurface, n: i32) { if let Some(x) = self.sup(s) { if !x.vista.fina() && x.esc != n as f32 { x.esc = n.max(1) as f32; x.pool = None; x.sujo = true } } }
            fn transform_changed(&mut self, _: &_Con, _: &_QH<Self>, _: &_ws::WlSurface, _: _wo::Transform) {}
            fn frame(&mut self, _: &_Con, _: &_QH<Self>, s: &_ws::WlSurface, _: u32) { if let Some(x) = self.sup(s) { x.esperando = false } }
            fn surface_enter(&mut self, _: &_Con, _: &_QH<Self>, _: &_ws::WlSurface, _: &_wo::WlOutput) {}
            fn surface_leave(&mut self, _: &_Con, _: &_QH<Self>, _: &_ws::WlSurface, _: &_wo::WlOutput) {}
        }
        impl _OH for $t {
            fn output_state(&mut self) -> &mut smithay_client_toolkit::output::OutputState { &mut self.base().saidas }
            fn new_output(&mut self, _: &_Con, _: &_QH<Self>, o: _wo::WlOutput) { self.nova_saida(o) }
            fn update_output(&mut self, _: &_Con, _: &_QH<Self>, _: _wo::WlOutput) {}
            fn output_destroyed(&mut self, _: &_Con, _: &_QH<Self>, o: _wo::WlOutput) { self.saida_foi(o) }
        }
        impl _LH for $t {
            fn closed(&mut self, _: &_Con, _: &_QH<Self>, l: &smithay_client_toolkit::shell::wlr_layer::LayerSurface) { let s = l.wl_surface().clone(); self.fechada(&s) }
            fn configure(&mut self, _: &_Con, _: &_QH<Self>, l: &smithay_client_toolkit::shell::wlr_layer::LayerSurface, c: smithay_client_toolkit::shell::wlr_layer::LayerSurfaceConfigure, _: u32) {
                let s = l.wl_surface().clone();
                let Some(x) = self.sup(&s) else { return };
                let n = (if c.new_size.0 > 0 { c.new_size.0 } else { x.w }, if c.new_size.1 > 0 { c.new_size.1 } else { x.h });
                if n != (x.w, x.h) { (x.w, x.h) = n; x.pool = None }
                (x.pronta, x.sujo, x.esperando) = (true, true, false);
                self.configurada(&s);
            }
        }
        impl _SH for $t {
            fn seat_state(&mut self) -> &mut smithay_client_toolkit::seat::SeatState { &mut self.base().assentos }
            fn new_seat(&mut self, _: &_Con, _: &_QH<Self>, s: _wst::WlSeat) { self.novo_assento(&s) }
            fn new_capability(&mut self, _: &_Con, qh: &_QH<Self>, s: _wst::WlSeat, c: smithay_client_toolkit::seat::Capability) {
                let b = self.base();
                if c == smithay_client_toolkit::seat::Capability::Keyboard && b.teclado.is_none() { b.teclado = b.assentos.get_keyboard(qh, &s, None).ok() }
                if c == smithay_client_toolkit::seat::Capability::Pointer && b.ponteiro.is_none() { b.ponteiro = b.assentos.get_pointer(qh, &s).ok() }
            }
            fn remove_capability(&mut self, _: &_Con, _: &_QH<Self>, _: _wst::WlSeat, c: smithay_client_toolkit::seat::Capability) {
                let b = self.base();
                if c == smithay_client_toolkit::seat::Capability::Keyboard { if let Some(k) = b.teclado.take() { k.release() } }
                if c == smithay_client_toolkit::seat::Capability::Pointer { if let Some(p) = b.ponteiro.take() { p.release() } }
            }
            fn remove_seat(&mut self, _: &_Con, _: &_QH<Self>, _: _wst::WlSeat) {}
        }
        impl _KH for $t {
            fn enter(&mut self, _: &_Con, _: &_QH<Self>, _: &_wk::WlKeyboard, _: &_ws::WlSurface, _: u32, _: &[u32], _: &[smithay_client_toolkit::seat::keyboard::Keysym]) {}
            fn leave(&mut self, _: &_Con, _: &_QH<Self>, _: &_wk::WlKeyboard, _: &_ws::WlSurface, _: u32) {}
            fn press_key(&mut self, _: &_Con, _: &_QH<Self>, _: &_wk::WlKeyboard, _: u32, e: smithay_client_toolkit::seat::keyboard::KeyEvent) { self.tecla(e, false) }
            fn repeat_key(&mut self, _: &_Con, _: &_QH<Self>, _: &_wk::WlKeyboard, _: u32, e: smithay_client_toolkit::seat::keyboard::KeyEvent) { self.tecla(e, true) }
            fn release_key(&mut self, _: &_Con, _: &_QH<Self>, _: &_wk::WlKeyboard, _: u32, _: smithay_client_toolkit::seat::keyboard::KeyEvent) {}
            fn update_modifiers(&mut self, _: &_Con, _: &_QH<Self>, _: &_wk::WlKeyboard, _: u32, m: smithay_client_toolkit::seat::keyboard::Modifiers, _: smithay_client_toolkit::seat::keyboard::RawModifiers, _: u32) { self.base().mods = m }
        }
        impl _PH for $t {
            fn pointer_frame(&mut self, _: &_Con, _: &_QH<Self>, _: &_wp::WlPointer, ev: &[smithay_client_toolkit::seat::pointer::PointerEvent]) { for e in ev { self.mouse(e) } }
        }
        impl _ShH for $t { fn shm_state(&mut self) -> &mut smithay_client_toolkit::shm::Shm { &mut self.base().shm } }
        impl _PR for $t {
            fn registry(&mut self) -> &mut smithay_client_toolkit::registry::RegistryState { &mut self.base().registro }
            smithay_client_toolkit::registry_handlers![smithay_client_toolkit::output::OutputState, smithay_client_toolkit::seat::SeatState];
        }
        smithay_client_toolkit::delegate_registry!($t);
        smithay_client_toolkit::delegate_dispatch2!($t);
    };
}
