// Camada de fundo do Wayland (wlr-layer-shell): uma superfície por monitor, um único buffer
// shm por superfície (reaproveitado: só as linhas que mudaram são reescritas).

use crate::cenas;
use crate::compositor;
use crate::pixel::Tela;
use crate::saida::{escala_para, Ampliador};
use crate::video::Video;

use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_registry,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    shell::{
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
        WaylandSurface,
    },
    shm::{
        slot::{Buffer, SlotPool},
        Shm, ShmHandler,
    },
};
use std::os::fd::{AsFd, AsRawFd};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use wayland_client::{
    globals::registry_queue_init,
    protocol::{wl_output, wl_shm, wl_surface},
    Connection, QueueHandle,
};

#[derive(Clone)]
pub enum Fonte {
    Cena(String),
    Video(String),
}

enum Conteudo {
    Cena { cena: Box<dyn cenas::Cena>, tela: Tela, mostrado: Vec<u32>, amps: [Ampliador; 2] },
    Video(Video),
}

struct Sup {
    output: wl_output::WlOutput,
    nome: String,
    layer: LayerSurface,
    w: i32,
    h: i32,
    esc_saida: i32,
    /// Dois, em rodízio: o compositor pode só devolver um quadro quando recebe o seguinte.
    buffers: [Option<Buffer>; 2],
    vez: usize,
    conteudo: Option<Conteudo>,
    pausado: bool,
}

struct App {
    registry: RegistryState,
    outputs: OutputState,
    compositor: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    pool: SlotPool,
    sups: Vec<Sup>,
    fonte: Fonte,
    fps_max: f32,
    inicio: Instant,
    /// Hora comum a todos os fundos: o da área de trabalho começa no mesmo ponto em que está o da tela de entrada.
    base: f32,
    ult: Instant,
    sair: bool,
}

/// Segundos desde que o computador ligou.
fn ligado_ha() -> f64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // Seguro: só preenche a estrutura
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    t.tv_sec as f64 + t.tv_nsec as f64 / 1e9
}

pub fn rodar(fonte: Fonte, fps_max: f32) {
    let conn = Connection::connect_to_env().expect("sem Wayland");
    let (globals, mut fila) = registry_queue_init(&conn).expect("registro");
    let qh = fila.handle();
    let compositor = CompositorState::bind(&globals, &qh).expect("wl_compositor");
    let layer_shell = LayerShell::bind(&globals, &qh).expect("layer-shell indisponível");
    let shm = Shm::bind(&globals, &qh).expect("wl_shm");
    let pool = SlotPool::new(1024 * 1024, &shm).expect("pool");
    let mut app = App {
        registry: RegistryState::new(&globals),
        outputs: OutputState::new(&globals, &qh),
        compositor,
        layer_shell,
        shm,
        pool,
        sups: Vec::new(),
        fonte,
        fps_max,
        inicio: Instant::now(),
        base: (ligado_ha() % 3600.0) as f32,
        ult: Instant::now(),
        sair: false,
    };
    let cob = compositor::vigiar();
    let mut versao = u64::MAX;
    fila.roundtrip(&mut app).ok();

    let mut prox = Instant::now();
    while !app.sair {
        // pausa/retoma conforme as janelas cobrem cada monitor
        let v = cob.versao.load(Ordering::Relaxed);
        if v != versao {
            versao = v;
            for s in &mut app.sups {
                let p = cob.coberto(&s.nome);
                if p != s.pausado {
                    if std::env::var_os("SIMBA_FUNDO_DEBUG").is_some() {
                        eprintln!("{}: {}", s.nome, if p { "pausado" } else { "animando" });
                    }
                    s.pausado = p;
                    if let Some(Conteudo::Video(vid)) = &s.conteudo {
                        vid.pausado.store(p, Ordering::Relaxed);
                    }
                }
            }
        }
        let todos_pausados = !app.sups.is_empty() && app.sups.iter().all(|s| s.pausado);
        let periodo = Duration::from_secs_f32(1.0 / app.fps_atual());
        fila.flush().ok();
        if fila.dispatch_pending(&mut app).is_err() { break } // o compositor saiu
        let espera = if todos_pausados { Duration::from_millis(400) } else { prox.saturating_duration_since(Instant::now()) };
        if let Some(guarda) = fila.prepare_read() {
            let fd = guarda.connection_fd().as_raw_fd();
            let mut pfd = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
            let ms = espera.as_millis().min(1000) as i32;
            let r = unsafe { libc::poll(&mut pfd, 1, ms) };
            if r > 0 {
                if let Err(wayland_client::backend::WaylandError::Protocol(_)) = guarda.read() { break }
                if pfd.revents & (libc::POLLHUP | libc::POLLERR) != 0 { break }
            }
        }
        if fila.dispatch_pending(&mut app).is_err() { break } // o compositor saiu
        let agora = Instant::now();
        if !todos_pausados && agora >= prox {
            app.desenhar(&qh);
            prox += periodo;
            if prox < agora {
                prox = agora + periodo;
            }
        }
    }
    let _ = conn.as_fd();
}

impl App {
    fn fps_atual(&self) -> f32 {
        for s in &self.sups {
            match &s.conteudo {
                Some(Conteudo::Cena { cena, .. }) => return cena.fps().min(self.fps_max),
                Some(Conteudo::Video(v)) => return v.fps,
                None => {}
            }
        }
        10.0
    }

    fn criar_sup(&mut self, qh: &QueueHandle<Self>, output: wl_output::WlOutput) {
        let info = self.outputs.info(&output);
        let nome = info.as_ref().and_then(|i| i.name.clone()).unwrap_or_default();
        let esc_saida = info.as_ref().map(|i| i.scale_factor).unwrap_or(1).max(1);
        let surface = self.compositor.create_surface(qh);
        let layer = self.layer_shell.create_layer_surface(qh, surface, Layer::Background, Some("simba-fundo"), Some(&output));
        layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.set_size(0, 0);
        layer.wl_surface().set_buffer_scale(esc_saida);
        // cliques passam direto (a área de trabalho e o fundo do shell cuidam deles)
        if let Ok(reg) = smithay_client_toolkit::compositor::Region::new(&self.compositor) {
            layer.wl_surface().set_input_region(Some(reg.wl_region()));
        }
        layer.commit();
        self.sups.push(Sup { output, nome, layer, w: 0, h: 0, esc_saida, buffers: [None, None], vez: 0, conteudo: None, pausado: false });
    }

    fn desenhar(&mut self, _qh: &QueueHandle<Self>) {
        let t = self.base + self.inicio.elapsed().as_secs_f32();
        let dt = self.ult.elapsed().as_secs_f32().min(0.25);
        self.ult = Instant::now();
        for s in &mut self.sups {
            if s.pausado || s.w == 0 {
                continue;
            }
            let (bw, bh) = (s.w * s.esc_saida, s.h * s.esc_saida);
            let stride = bw * 4;
            // o que estiver livre; os dois em uso pelo compositor: pula este quadro
            let mut livre = None;
            for k in [s.vez, 1 - s.vez] {
                if s.buffers[k].is_none() {
                    let Ok((b, _)) = self.pool.create_buffer(bw, bh, stride, wl_shm::Format::Xrgb8888) else { continue };
                    s.buffers[k] = Some(b);
                    if let Some(Conteudo::Cena { amps, .. }) = &mut s.conteudo {
                        amps[k].esquecer();
                    }
                }
                if s.buffers[k].as_ref().is_some_and(|b| b.canvas(&mut self.pool).is_some()) {
                    livre = Some(k);
                    break;
                }
            }
            let Some(k) = livre else { continue };
            let buffer = s.buffers[k].as_ref().unwrap();
            let Some(canvas) = buffer.canvas(&mut self.pool) else { continue };
            let faixas: Vec<(i32, i32)> = match &mut s.conteudo {
                Some(Conteudo::Cena { cena, tela, mostrado, amps }) => {
                    cena.quadro(t, dt, tela);
                    amps[k].ampliar(tela, canvas, stride as usize, bw, bh);
                    // o que muda na tela é contra o quadro que está nela, não contra o que havia neste buffer
                    amps[k].mudou(tela, mostrado, bh)
                }
                Some(Conteudo::Video(v)) => {
                    if v.copiar(canvas, stride as usize, bw, bh) {
                        vec![(0, bh)]
                    } else {
                        vec![]
                    }
                }
                None => vec![],
            };
            if faixas.is_empty() {
                continue;
            }
            let sf = s.layer.wl_surface();
            for (y0, y1) in faixas {
                sf.damage_buffer(0, y0, bw, y1 - y0);
            }
            buffer.attach_to(sf).ok();
            s.layer.commit();
            s.vez = 1 - k;
        }
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &wl_surface::WlSurface, f: i32) {
        for s in &mut self.sups {
            if s.layer.wl_surface() == surface && s.esc_saida != f {
                s.esc_saida = f.max(1);
                surface.set_buffer_scale(s.esc_saida);
                s.buffers = [None, None];
                s.conteudo = None;
            }
        }
    }
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, qh: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.criar_sup(qh, output);
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        let info = self.outputs.info(&output);
        for s in &mut self.sups {
            if s.output == output {
                if let Some(n) = info.as_ref().and_then(|i| i.name.clone()) {
                    s.nome = n;
                }
            }
        }
    }
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.sups.retain(|s| s.output != output);
    }
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        self.sups.retain(|s| &s.layer != layer);
        if self.sups.is_empty() {
            self.sair = true;
        }
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface, cfg: LayerSurfaceConfigure, _: u32) {
        let fonte = self.fonte.clone();
        let fps_max = self.fps_max;
        for s in &mut self.sups {
            if &s.layer != layer {
                continue;
            }
            let (w, h) = (cfg.new_size.0 as i32, cfg.new_size.1 as i32);
            if w == s.w && h == s.h && s.conteudo.is_some() {
                continue;
            }
            s.w = w;
            s.h = h;
            s.buffers = [None, None];
            let (bw, bh) = (w * s.esc_saida, h * s.esc_saida);
            s.conteudo = match &fonte {
                Fonte::Cena(nome) => {
                    let e = escala_para(bw, bh);
                    let (lw, lh) = ((bw + e - 1) / e, (bh + e - 1) / e);
                    cenas::criar(nome, lw, lh).map(|cena| Conteudo::Cena { cena, tela: Tela::new(lw, lh, 0), mostrado: Vec::new(), amps: [Ampliador::new(e), Ampliador::new(e)] })
                }
                Fonte::Video(arq) => match Video::abrir(arq, bw, bh, fps_max) {
                    Ok(v) => Some(Conteudo::Video(v)),
                    Err(e) => {
                        eprintln!("simba-fundo: não abriu o vídeo: {e}");
                        None
                    }
                },
            };
        }
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

delegate_registry!(App);
impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState];
}
smithay_client_toolkit::delegate_dispatch2!(App);
