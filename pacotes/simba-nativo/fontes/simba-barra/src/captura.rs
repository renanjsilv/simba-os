//! Fotos de pedaços da tela pelo Wayland (wlr-screencopy): o vidro do Menu Iniciar.
//! Sem o protocolo no compositor, `Fotografo` diz que não dá e quem pediu se vira.

use smithay_client_toolkit::{
    dispatch2::Dispatch2,
    reexports::{
        client::{globals::GlobalList, protocol::{wl_output::WlOutput, wl_shm::Format}, Connection, Dispatch, Proxy, QueueHandle},
        protocols_wlr::screencopy::v1::client::{zwlr_screencopy_frame_v1::{self as quadro, ZwlrScreencopyFrameV1 as Quadro}, zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1 as Copiador},
    },
    shm::{slot::{Buffer, SlotPool}, ShmHandler},
};
use std::sync::Mutex;
use tiny_skia::Pixmap;


pub trait ComCaptura { fn fotografada(&mut self, vez: u64, foto: Option<Pixmap>); }

/// O que cada foto carrega até ficar pronta: quem pediu, o tamanho máximo e a memória onde o compositor escreve.
pub struct Pedido { vez: u64, max: (u32, u32), mem: Mutex<Option<(SlotPool, Buffer, u32, u32)>> }
impl Pedido {
    fn novo(vez: u64, max: (u32, u32)) -> Pedido { Pedido { vez, max, mem: Mutex::new(None) } }
    fn preparar(&self, d: &mut impl ShmHandler, f: Format, w: u32, h: u32, linha: u32) {
        if !matches!(f, Format::Argb8888 | Format::Xrgb8888) || w == 0 || h == 0 || w > 16384 || h > 16384 || linha != w * 4 { return }
        let Ok(mut p) = SlotPool::new((linha * h) as usize, d.shm_state()) else { return };
        let Ok((b, _)) = p.create_buffer(w as i32, h as i32, linha as i32, f) else { return };
        *self.mem.lock().unwrap() = Some((p, b, w, h));
    }
    fn copiar(&self, f: impl FnOnce(&Buffer)) -> bool { match &*self.mem.lock().unwrap() { Some(m) => { f(&m.1); true } None => false } }
    fn pronta(&self) -> Option<Pixmap> {
        let (mut p, b, w, h) = self.mem.lock().unwrap().take()?;
        let (tw, th) = self.max ;
        let px = b.canvas(&mut p)?;
        reduzir(px, w, h, tw, th)
    }
}
/// BGRA → RGBA opaco, menor: média de até 4×4 pontos espalhados em cada pixel novo.
fn reduzir(px: &[u8], w: u32, h: u32, tw: u32, th: u32) -> Option<Pixmap> {
    if px.len() < (w * h * 4) as usize { return None }
    let mut r = Pixmap::new(tw, th)?;
    let pontos = |i: u32, de: u32, para: u32| { let (a, b) = (i * de / para, ((i + 1) * de / para).max(i * de / para + 1)); let n = (b - a).min(4); (0..n).map(move |k| (a + (b - a) * k / n).min(de - 1)).collect::<Vec<_>>() };
    let colunas: Vec<Vec<u32>> = (0..tw).map(|x| pontos(x, w, tw)).collect();
    for (y, linha) in r.data_mut().chunks_exact_mut(tw as usize * 4).enumerate() {
        let ys = pontos(y as u32, h, th);
        for (xs, d) in colunas.iter().zip(linha.chunks_exact_mut(4)) {
            let (mut s, n) = ([0u32; 3], (xs.len() * ys.len()) as u32);
            for y in &ys { for x in xs { let i = ((y * w + x) * 4) as usize; for k in 0..3 { s[k] += px[i + 2 - k] as u32 } } }
            d.copy_from_slice(&[(s[0] / n) as u8, (s[1] / n) as u8, (s[2] / n) as u8, 255]);
        }
    }
    Some(r)
}
/// Desfoque de vidro: três passadas de média (quase um gaussiano). `raio` em pixels desta imagem.
pub fn desfocar(p: &mut Pixmap, raio: usize) {
    if raio == 0 { return }
    let (w, h) = (p.width() as usize, p.height() as usize);
    let mut l = vec![0u8; w.max(h) * 4];
    let mut passar = |d: &mut [u8], ini: usize, passo: usize, n: usize| {
        for i in 0..n { let o = ini + i * passo; l[i * 4..i * 4 + 4].copy_from_slice(&d[o..o + 4]) }
        for k in 0..3 {
            let em = |i: isize| l[i.clamp(0, n as isize - 1) as usize * 4 + k] as u32;
            let (r, t) = (raio as isize, 2 * raio as u32 + 1);
            let mut s: u32 = (-r..=r).map(em).sum();
            for i in 0..n { d[ini + i * passo + k] = (s / t) as u8; s = s + em(i as isize + r + 1) - em(i as isize - r) }
        }
    };
    for _ in 0..3 {
        for y in 0..h { passar(p.data_mut(), y * w * 4, 4, w) }
        for x in 0..w { passar(p.data_mut(), x * 4, w * 4, h) }
    }
}

macro_rules! mudo { ($($t:ty),*) => { $(impl<D> Dispatch2<$t, D> for crate::escala::Mudo { fn event(&self, _: &mut D, _: &$t, _: <$t as Proxy>::Event, _: &Connection, _: &QueueHandle<D>) {} })* } }
mudo!(Copiador);
impl<D: ComCaptura + ShmHandler> Dispatch2<Quadro, D> for Pedido {
    fn event(&self, d: &mut D, q: &Quadro, e: quadro::Event, _: &Connection, _: &QueueHandle<D>) {
        match e {
            quadro::Event::Buffer { format, width, height, stride } => {
                if let Ok(f) = format.into_result() { self.preparar(d, f, width, height, stride) }
                if !self.copiar(|b| q.copy(b.wl_buffer())) { q.destroy(); d.fotografada(self.vez, None) }
            }
            quadro::Event::Ready { .. } => { q.destroy(); d.fotografada(self.vez, self.pronta()) }
            quadro::Event::Failed => { q.destroy(); d.fotografada(self.vez, None) }
            _ => {}
        }
    }
}

pub struct Fotografo { tela: Option<Copiador> }
impl Fotografo {
    pub fn novo<D: Dispatch<Copiador, crate::escala::Mudo> + 'static>(g: &GlobalList, qh: &QueueHandle<D>) -> Fotografo {
        Fotografo { tela: g.bind(qh, 1..=1, crate::escala::Mudo).ok() }
    }
    /// Pede um pedaço da tela (em pontos lógicos), reduzido para `tam` pixels.
    pub fn pedaco<D: Dispatch<Quadro, Pedido> + 'static>(&self, qh: &QueueHandle<D>, vez: u64, o: &WlOutput, r: (i32, i32, i32, i32), tam: (u32, u32)) -> bool {
        let Some(g) = &self.tela else { return false };
        g.capture_output_region(0, o, r.0, r.1, r.2, r.3, qh, Pedido::novo(vez, tam));
        true
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn reduz_e_desfoca() {
        // metade esquerda vermelha, metade direita azul (BGRA)
        let px: Vec<u8> = (0..64 * 32).flat_map(|i| if i % 64 < 32 { [0, 0, 255, 0] } else { [255, 0, 0, 0] }).collect();
        let mut p = reduzir(&px, 64, 32, 16, 8).unwrap();
        assert_eq!(&p.data()[..4], &[255, 0, 0, 255]);
        assert_eq!(&p.data()[15 * 4..16 * 4], &[0, 0, 255, 255]);
        desfocar(&mut p, 2);
        let m = &p.data()[7 * 4..8 * 4];
        assert!(m[0] > 60 && m[2] > 60 && m[3] == 255, "o meio mistura as duas cores: {m:?}");
        assert!(reduzir(&px[..8], 64, 32, 16, 8).is_none());
    }
}
