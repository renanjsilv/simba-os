//! Escala quebrada nítida (1,25×, 1,5×…): desenha no tamanho exato da tela e diz o tamanho lógico pelo viewport.
//! Sem o protocolo no compositor, vale a escala inteira de sempre.

use smithay_client_toolkit::{
    dispatch2::Dispatch2,
    reexports::{
        client::{globals::GlobalList, protocol::wl_surface::WlSurface, Connection, Dispatch, Proxy, QueueHandle},
        protocols::wp::{
            fractional_scale::v1::client::{wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1 as Gerente, wp_fractional_scale_v1::{self as fracao, WpFractionalScaleV1 as Fracao}},
            viewporter::client::{wp_viewport::WpViewport as Vp, wp_viewporter::WpViewporter as Viewporter},
        },
    },
};

/// Quem tem superfícies com escala: recebe a escala nova de uma delas.
pub trait ComEscala { fn escala(&mut self, s: &WlSurface, n: f32); }
/// Pixels de tela de um tamanho lógico (o protocolo manda arredondar meio para cima).
pub fn px(l: u32, esc: f32) -> i32 { (l as f32 * esc).round() as i32 }

pub struct Mudo;
macro_rules! mudo { ($($t:ty),*) => { $(impl<D> Dispatch2<$t, D> for Mudo { fn event(&self, _: &mut D, _: &$t, _: <$t as Proxy>::Event, _: &Connection, _: &QueueHandle<D>) {} })* } }
mudo!(Gerente, Viewporter, Vp);
pub struct Dona(WlSurface);
impl<D: ComEscala> Dispatch2<Fracao, D> for Dona {
    fn event(&self, d: &mut D, _: &Fracao, e: fracao::Event, _: &Connection, _: &QueueHandle<D>) {
        if let fracao::Event::PreferredScale { scale } = e { d.escala(&self.0, (scale as f32 / 120.0).max(0.5)) }
    }
}

#[derive(Clone, Default)]
pub struct Fina(Option<(Gerente, Viewporter)>);
impl Fina {
    pub fn nova<D: Dispatch<Gerente, Mudo> + Dispatch<Viewporter, Mudo> + 'static>(g: &GlobalList, qh: &QueueHandle<D>) -> Fina {
        Fina(g.bind(qh, 1..=1, Mudo).ok().zip(g.bind(qh, 1..=1, Mudo).ok()))
    }
    /// Chamar depois de dar o papel à superfície (camada, janela, bloqueio): o compositor já sabe em que tela ela está.
    pub fn vista<D: Dispatch<Fracao, Dona> + Dispatch<Vp, Mudo> + 'static>(&self, s: &WlSurface, qh: &QueueHandle<D>) -> Vista {
        Vista(self.0.as_ref().map(|(g, v)| (g.get_fractional_scale(s, qh, Dona(s.clone())), v.get_viewport(s, qh, Mudo))))
    }
}
/// O viewport de uma superfície; morre antes dela.
#[derive(Default)]
pub struct Vista(Option<(Fracao, Vp)>);
impl Vista {
    pub fn fina(&self) -> bool { self.0.is_some() }
    /// Diz ao compositor como mostrar um quadro de `w`×`h` lógicos desenhado na escala `esc`.
    pub fn aplicar(&self, s: &WlSurface, w: u32, h: u32, esc: f32) {
        match &self.0 { Some((_, v)) => { s.set_buffer_scale(1); v.set_destination(w as i32, h as i32) } None => s.set_buffer_scale(esc as i32) }
    }
}
impl Drop for Vista { fn drop(&mut self) { if let Some((f, v)) = self.0.take() { f.destroy(); v.destroy() } } }
