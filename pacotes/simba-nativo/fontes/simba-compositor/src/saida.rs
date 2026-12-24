//! Para onde os quadros vão: invisível (testes), uma janela (experimentar dentro de outra
//! sessão) ou o vídeo de verdade.

use crate::{drm::Drm, estado::Simba};
use smithay::{
    backend::{
        allocator::{dmabuf::Dmabuf, gbm::GbmDevice, Fourcc},
        egl::{EGLContext, EGLDevice, EGLDisplay},
        renderer::{damage::OutputDamageTracker, element::AsRenderElements, gles::{GlesRenderer, GlesTexture}, Bind, ExportMem, ImportDma, ImportMemWl, Offscreen, Frame, Renderer},
        winit::{self, WinitEvent, WinitGraphicsBackend},
    },
    input::keyboard::LedState,
    output::{Mode as Modo, Output, PhysicalProperties, Subpixel},
    reexports::calloop::{timer::{TimeoutAction, Timer}, LoopHandle},
    utils::{Point, Rectangle, Transform},
    wayland::dmabuf::DmabufFeedbackBuilder,
};
use std::time::{Duration, Instant};

pub struct Invisivel { r: GlesRenderer, telas: Vec<Vidro>, quadros: u64 }
/// O "vidro" de um monitor invisível: o que o monitor de verdade mostraria, já girado.
struct Vidro { nome: String, tam: (i32, i32), tex: GlesTexture, dano: OutputDamageTracker }
pub struct Janela { b: WinitGraphicsBackend<GlesRenderer>, dano: OutputDamageTracker, inteiro: bool }

pub enum Saida { Nenhuma, Invisivel(Box<Invisivel>), Janela(Box<Janela>), Drm(Box<Drm>) }

pub const FUNDO: [f32; 4] = [0.09, 0.09, 0.10, 1.0];

pub type Res<T> = Result<T, Box<dyn std::error::Error>>;

impl Saida {
    pub fn invisivel(w: i32, h: i32) -> Res<(Saida, Output)> {
        let no = std::env::var("SIMBA_GPU").unwrap_or("/dev/dri/renderD128".into());
        let gbm = GbmDevice::new(std::fs::OpenOptions::new().read(true).write(true).open(no)?)?;
        // Seguro: o dispositivo vive dentro do display EGL
        let r = unsafe { GlesRenderer::new(EGLContext::new(&EGLDisplay::new(gbm)?)?)? };
        let o = nova_output("TESTE-1", "Simba", "invisível", (340, 190), Modo { size: (w, h).into(), refresh: 60_000 }, Transform::Normal);
        Ok((Saida::Invisivel(Box::new(Invisivel { r, telas: vec![], quadros: 0 })), o))
    }
    pub fn janela(laco: &LoopHandle<'static, Simba>) -> Res<(Saida, Output)> {
        let (b, ev) = winit::init::<GlesRenderer>()?;
        b.window().set_title("Simba (teste)");
        b.window().set_cursor_visible(false);
        let o = nova_output("JANELA-1", "Simba", "janela", (0, 0), Modo { size: b.window_size(), refresh: 60_000 }, Transform::Flipped180);
        let dano = OutputDamageTracker::from_output(&o);
        laco.insert_source(ev, |ev, _, e| match ev {
            WinitEvent::Resized { size, .. } => {
                let m = Modo { size, refresh: 60_000 };
                e.mons[0].output.change_current_state(Some(m), None, None, None);
                e.mons[0].output.set_preferred(m);
                if let Saida::Janela(j) = &mut e.saida { j.inteiro = true }
                e.telas_mudaram();
            }
            WinitEvent::Input(i) => e.tratar(i),
            WinitEvent::CloseRequested => e.sinal.stop(),
            WinitEvent::Redraw => e.sujo = true,
            WinitEvent::Focus(_) => {}
        }).map_err(|e| e.to_string())?;
        Ok((Saida::Janela(Box::new(Janela { b, dano, inteiro: true })), o))
    }

    pub fn de_teste(&self) -> bool { matches!(self, Saida::Invisivel(_)) }
    pub fn quadros(&self) -> u64 { if let Saida::Invisivel(i) = self { i.quadros } else { 0 } }
    pub fn com_renderizador<T>(&mut self, f: impl FnOnce(&mut GlesRenderer) -> T) -> Option<T> {
        match self {
            Saida::Nenhuma => None,
            Saida::Invisivel(i) => Some(f(&mut i.r)),
            Saida::Janela(j) => Some(f(j.b.renderer())),
            Saida::Drm(d) => Some(f(&mut d.r)),
        }
    }
    pub fn importar(&mut self, d: &Dmabuf) -> bool { self.com_renderizador(|r| r.import_dmabuf(d, None).is_ok()).unwrap_or(false) }
    pub fn leds(&mut self, l: LedState) { if let Saida::Drm(d) = self { d.leds(l) } }
    pub fn trocar_vt(&mut self, n: i32) { if let Saida::Drm(d) = self { d.trocar_vt(n) } }
    pub fn acordar(&mut self) {}
}

pub fn nova_output(nome: &str, marca: &str, modelo: &str, mm: (i32, i32), modo: Modo, t: Transform) -> Output {
    let o = Output::new(nome.into(), PhysicalProperties { size: mm.into(), subpixel: Subpixel::Unknown, make: marca.into(), model: modelo.into() });
    o.change_current_state(Some(modo), Some(t), None, None);
    o.set_preferred(modo);
    o
}

/// Temperatura sem efeito nenhum na cor.
pub const NEUTRA: u32 = 6500;
/// Kelvin → quanto de vermelho, verde e azul (aproximação de Tanner Helland).
pub fn cor_da_luz(k: u32) -> [f64; 3] {
    if k == NEUTRA { return [1.0; 3] }
    let t = k as f64 / 100.0;
    let r = if t <= 66.0 { 255.0 } else { 329.698727446 * (t - 60.0).powf(-0.1332047592) };
    let g = if t <= 66.0 { 99.4708025861 * t.ln() - 161.1195681661 } else { 288.1221695283 * (t - 60.0).powf(-0.0755148492) };
    let b = if t >= 66.0 { 255.0 } else if t <= 19.0 { 0.0 } else { 138.5177312231 * (t - 10.0).ln() - 305.0447927307 };
    [r, g, b].map(|v| (v / 255.0).clamp(0.0, 1.0))
}

fn gravar_png(p: &std::path::Path, px: &[u8], w: i32, h: i32) -> Res<()> {
    let mut e = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(p)?), w as u32, h as u32);
    e.set_color(png::ColorType::Rgba);
    Ok(e.write_header()?.write_image_data(px)?)
}

impl Simba {
    /// Registra os formatos da GPU para os apps mandarem quadros sem cópia.
    pub fn preparar_gpu(&mut self) {
        let Some((shm, dma, no)) = self.saida.com_renderizador(|r| {
            let no = EGLDevice::device_for_display(r.egl_context().display()).and_then(|d| d.try_get_render_node()).ok().flatten();
            (r.shm_formats().collect::<Vec<_>>(), r.dmabuf_formats(), no)
        }) else { return };
        self.shm_state.update_formats(shm);
        self.gpu_captura = no.and_then(|n| {
            let m = self.saida.com_renderizador(|r| r.egl_context().dmabuf_render_formats().iter().filter(|f| f.code == Fourcc::Xrgb8888).map(|f| u64::from(f.modifier)).collect::<Vec<_>>())?;
            (!m.is_empty()).then_some((n.dev_id(), m))
        });
        let no = no.or(if let Saida::Drm(d) = &self.saida { d.placa } else { None });
        // sem placa conhecida o protocolo cairia na versão 3, que derruba alguns apps: eles
        // usam memória comum
        if let Some(f) = no.and_then(|n| DmabufFeedbackBuilder::new(n.dev_id(), dma).build().ok()) {
            self.dmabuf_state.create_global_with_default_feedback::<Self>(&self.dh, &f);
            if let (Saida::Drm(d), Some(n)) = (&mut self.saida, no) { d.base = Some((f, n.dev_id())) }
        }
    }

    pub fn telas_mudaram(&mut self) {
        for m in &self.mons { smithay::desktop::layer_map_for_output(&m.output).arrange(); }
        for id in self.ordem.clone() { self.colocar_no_espaco(id) }
        self.reajustar();
        self.sujo = true;
    }

    /// O monitor `i` já tem o que mostrar? (papel de parede, barra); a tela de senha vale pelos dois.
    pub fn completa(&self, i: usize) -> (bool, bool) {
        use smithay::{backend::renderer::utils::with_renderer_surface_state, wayland::shell::wlr_layer::Layer};
        let com_imagem = |s: &smithay::reexports::wayland_server::protocol::wl_surface::WlSurface| with_renderer_surface_state(s, |s| s.buffer().is_some()).unwrap_or(false);
        let o = &self.mons[i].output;
        if self.trava.ativa { let p = self.trava.telas.iter().any(|(t, s)| t == o && com_imagem(s.wl_surface())); return (p, p) }
        if self.barra.is_none() { return (false, false) }
        let mapa = smithay::desktop::layer_map_for_output(o);
        let tem = |c: Layer| mapa.layers().any(|l| l.layer() == c && l.namespace() != "simba-area" && com_imagem(l.wl_surface()));
        (tem(Layer::Background), tem(Layer::Top) || i > 0)
    }
    /// O primeiro quadro está no monitor: a tela de entrada, que ficou atrás, já pode fechar.
    pub fn chegou_a_tela(&self) { if self.barra.is_some() { std::thread::spawn(|| crate::dizer_a_entrada("mostrou")); } }

    /// Marca o próximo quadro. Tela parada = nenhum quadro, nenhum processador acordado.
    pub fn agendar(&mut self) {
        if !self.sujo || self.quadro_marcado || self.mons.is_empty() { return }
        self.quadro_marcado = true;
        let espera = match &self.saida { Saida::Drm(d) => d.espera(), _ => Duration::from_micros(16_600).saturating_sub(self.ultimo_quadro.elapsed()) };
        let _ = self.laco.insert_source(Timer::from_duration(espera), |_, _, e| { e.quadro(); TimeoutAction::Drop });
    }

    fn quadro(&mut self) {
        self.quadro_marcado = false;
        self.rever_ponteiro();
        self.sujo = false;
        self.ultimo_quadro = Instant::now();
        self.passar_animacoes();
        let mut s = std::mem::replace(&mut self.saida, Saida::Nenhuma);
        for i in 0..self.mons.len() {
            // tela apagada não desenha; os programas ficam esperando, sem gastar nada
            if !self.apagadas.is_empty() && self.apagadas.contains(&self.mons[i].output.name()) { continue }
            let r = match &mut s {
                Saida::Nenhuma => Ok(true),
                Saida::Invisivel(x) => x.desenhar(self, i).map(|_| true),
                Saida::Janela(j) => j.desenhar(self, i).map(|_| true),
                Saida::Drm(d) => d.desenhar(self, i),
            };
            match r {
                Ok(true) => self.quadro_saiu(i),
                Ok(false) => {} // o quadro anterior ainda não foi para a tela
                Err(e) => tracing::warn!("quadro: {e}"),
            }
        }
        for k in 0..self.extras.len() {
            let Some(i) = self.fonte_do_espelho(&self.extras[k]) else { continue };
            let o = self.extras[k].output.clone();
            if self.apagadas.contains(&o.name()) { continue }
            let r = match &mut s {
                Saida::Invisivel(x) => x.espelhar(self, i, &o),
                Saida::Drm(d) => d.espelhar(self, i, &o),
                _ => Ok(()),
            };
            if let Err(e) = r { tracing::warn!("espelho: {e}") }
        }
        self.saida = s;
        self.atender_capturas();
    }

    pub fn apagar(&mut self, tela: Option<String>) {
        for n in self.mons.iter().map(|m| m.output.name()).chain(self.extras.iter().filter(|x| x.espelha.is_some()).map(|x| x.output.name())).filter(|n| tela.as_ref().is_none_or(|t| t == n)).collect::<Vec<_>>() {
            if self.apagadas.contains(&n) { continue }
            if let Saida::Drm(d) = &mut self.saida { d.apagar(&n) }
            self.apagadas.push(n);
        }
    }
    pub fn acender(&mut self, tela: Option<String>) {
        if self.apagadas.is_empty() { return }
        self.apagadas.retain(|n| tela.as_ref().is_some_and(|t| t != n));
        self.sujo = true;
        // acender refaz o modo de vídeo: a cor volta junto
        self.aplicar_luz();
    }
    pub fn aplicar_luz(&mut self) { let c = cor_da_luz(self.temperatura); if let Saida::Drm(d) = &mut self.saida { d.luz(c) } }

    /// Desenha a tela `i` fora da tela e devolve os pixels RGBA.
    pub fn capturar(&mut self, i: usize, cursor: bool) -> Res<(Vec<u8>, i32, i32)> {
        let m = &self.mons[i];
        let modo = crate::monitores::em_pe(&m.output);
        let esc = m.output.current_scale().fractional_scale();
        let mut s = std::mem::replace(&mut self.saida, Saida::Nenhuma);
        let r = s.com_renderizador(|r| -> Res<Vec<u8>> {
            let v = self.elementos(r, i, cursor);
            let mut tex: GlesTexture = r.create_buffer(Fourcc::Abgr8888, (modo.w, modo.h).into())?;
            let mut fb = r.bind(&mut tex)?;
            OutputDamageTracker::new(modo, esc, Transform::Normal).render_output(r, &mut fb, 0, &v, FUNDO)?;
            let map = r.copy_framebuffer(&fb, Rectangle::from_size((modo.w, modo.h).into()), Fourcc::Abgr8888)?;
            // textura desenhada de cima para baixo: as linhas já saem na ordem certa
            Ok(r.map_texture(&map)?.to_vec())
        });
        self.saida = s;
        Ok((r.ok_or("sem GPU")??, modo.w, modo.h))
    }
    /// Janela inteira reduzida, mesmo coberta ou minimizada. RGBA cru: 4+4 bytes de tamanho e os pixels.
    pub fn miniatura(&mut self, arg: &str) -> Res<()> {
        let p: Vec<&str> = arg.splitn(4, ' ').collect();
        let [e, lw, lh, arq] = p[..] else { return Err("miniatura <endereço> <largura> <altura> <arquivo>".into()) };
        let (lw, lh): (f64, f64) = (lw.parse()?, lh.parse()?);
        let j = &self.jans[&self.por_endereco(e).ok_or("janela não encontrada")?];
        let g = j.window.geometry();
        if g.size.w <= 0 || g.size.h <= 0 || !(1.0..=2048.0).contains(&lw) || !(1.0..=2048.0).contains(&lh) { return Err("tamanho inválido".into()) }
        let k = (lw / g.size.w as f64).min(lh / g.size.h as f64).min(1.0);
        let tam = ((g.size.w as f64 * k).round().max(1.0) as i32, (g.size.h as f64 * k).round().max(1.0) as i32);
        let w = j.window.clone();
        let mut s = std::mem::replace(&mut self.saida, Saida::Nenhuma);
        let r = s.com_renderizador(|r| -> Res<Vec<u8>> {
            // a escala menor já encolhe a árvore inteira, com popups e subsuperfícies
            let o = Point::<f64, smithay::utils::Logical>::from((-g.loc.x as f64, -g.loc.y as f64)).to_physical(k).to_i32_round();
            let v: Vec<smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement<GlesRenderer>> = w.render_elements(r, o, k.into(), 1.0);
            let mut tex: GlesTexture = r.create_buffer(Fourcc::Abgr8888, tam.into())?;
            let mut fb = r.bind(&mut tex)?;
            OutputDamageTracker::new(tam, k, Transform::Normal).render_output(r, &mut fb, 0, &v, [0.0; 4])?;
            let map = r.copy_framebuffer(&fb, Rectangle::from_size(tam.into()), Fourcc::Abgr8888)?;
            Ok(r.map_texture(&map)?.to_vec())
        });
        self.saida = s;
        let px = r.ok_or("sem GPU")??;
        let mut b = Vec::with_capacity(px.len() + 8);
        b.extend((tam.0 as u32).to_le_bytes()); b.extend((tam.1 as u32).to_le_bytes()); b.extend(px);
        Ok(std::fs::write(arq, b)?)
    }
    pub fn capturar_png(&mut self, p: &std::path::Path) -> Res<()> {
        let (px, w, h) = self.capturar(0, true)?;
        gravar_png(p, &px, w, h)
    }
}

impl Invisivel {
    fn pintar<E: smithay::backend::renderer::element::RenderElement<GlesRenderer>>(&mut self, o: &Output, v: &[E]) -> Res<()> {
        let m = o.current_mode().ok_or("sem modo")?.size;
        let (nome, tam) = (o.name(), (m.w, m.h));
        self.telas.retain(|t| t.nome != nome || t.tam == tam);
        let i = match self.telas.iter().position(|t| t.nome == nome) {
            Some(i) => i,
            None => {
                let tex = self.r.create_buffer(Fourcc::Abgr8888, tam.into())?;
                self.telas.push(Vidro { nome, tam, tex, dano: OutputDamageTracker::from_output(o) });
                self.telas.len() - 1
            }
        };
        let t = &mut self.telas[i];
        let mut fb = self.r.bind(&mut t.tex)?;
        if t.dano.render_output(&mut self.r, &mut fb, 1, v, FUNDO)?.damage.is_some() { self.quadros += 1 }
        Ok(())
    }
    fn desenhar(&mut self, e: &mut Simba, i: usize) -> Res<()> {
        let v = e.cena(&mut self.r, i);
        self.pintar(&e.mons[i].output, &v)
    }
    fn espelhar(&mut self, e: &mut Simba, i: usize, o: &Output) -> Res<()> {
        let v = e.elementos_espelho(&mut self.r, i, o);
        self.pintar(o, &v)
    }
    /// Para os testes: o quadro como o monitor o recebeu.
    pub fn vidro(&mut self, nome: &str, arq: &str) -> Res<()> {
        let t = self.telas.iter_mut().find(|t| t.nome == nome).ok_or("monitor sem quadro")?;
        let fb = self.r.bind(&mut t.tex)?;
        let map = self.r.copy_framebuffer(&fb, Rectangle::from_size(t.tam.into()), Fourcc::Abgr8888)?;
        gravar_png(std::path::Path::new(arq), self.r.map_texture(&map)?, t.tam.0, t.tam.1)
    }
}
impl Janela {
    fn desenhar(&mut self, e: &mut Simba, i: usize) -> Res<()> {
        let v = e.cena(self.b.renderer(), i);
        // importar imagens solta a superfície, e a idade do quadro só pode ser lida com ela
        // presa: quem prende é o início de um desenho, não o bind
        let tam = self.b.window_size();
        {
            let (r, mut fb) = self.b.bind()?;
            let _ = r.render(&mut fb, tam, Transform::Normal)?.finish()?;
        }
        let idade = if std::mem::take(&mut self.inteiro) { 0 } else { self.b.buffer_age().unwrap_or(0) };
        let dano = {
            let (r, mut fb) = self.b.bind()?;
            self.dano.render_output(r, &mut fb, idade, &v, FUNDO)?.damage.cloned()
        };
        if let Some(d) = dano { self.b.submit(Some(&d))? }
        Ok(())
    }
}

#[cfg(test)]
mod testes_luz {
    use super::*;
    #[test]
    fn luz_noturna_tira_azul() {
        assert_eq!(cor_da_luz(NEUTRA), [1.0; 3]);
        let [r, g, b] = cor_da_luz(4000);
        assert!(r == 1.0 && g > b && (0.55..0.75).contains(&b) && (0.75..0.9).contains(&g), "{r} {g} {b}");
        assert_eq!(cor_da_luz(1000)[2], 0.0);
        assert!(cor_da_luz(9000)[0] < 1.0);
    }
}
