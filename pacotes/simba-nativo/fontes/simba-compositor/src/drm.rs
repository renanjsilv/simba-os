//! Vídeo de verdade: monitores pelo DRM/KMS, teclado e mouse pelo libinput, sessão pelo libseat.

use crate::{
    desenho::Elem,
    estado::Simba,
    saida::{nova_output, Res, Saida},
};
use smithay::{
    backend::{
        allocator::{format::FormatSet, gbm::{GbmAllocator, GbmBufferFlags, GbmDevice}, Fourcc},
        drm::{
            compositor::{FrameFlags, PrimaryPlaneElement},
            exporter::gbm::GbmFramebufferExporter,
            output::{DrmOutput, DrmOutputManager, DrmOutputRenderElements},
            DrmDevice, DrmDeviceFd, DrmEvent, DrmNode, NodeType,
        },
        egl::{context::ContextPriority, EGLContext, EGLDisplay},
        input::InputEvent,
        libinput::{LibinputInputBackend, LibinputSessionInterface},
        renderer::{element::RenderElement, gles::GlesRenderer, ImportDma},
        session::{libseat::LibSeatSession, Event as EvSessao, Session},
        udev::{all_gpus, primary_gpu, UdevBackend, UdevEvent},
    },
    input::keyboard::LedState,
    output::{Mode as Modo, Output},
    reexports::{
        calloop::LoopHandle,
        drm::control::{self as drm_control, connector, crtc, Device as _, ModeTypeFlags},
        wayland_protocols::wp::linux_dmabuf::zv1::server::zwp_linux_dmabuf_feedback_v1::TrancheFlags,
        input::{Device as DispEntrada, DeviceCapability, Libinput},
        rustix::fs::OFlags,
    },
    utils::{DeviceFd, Transform},
    wayland::dmabuf::{DmabufFeedback, DmabufFeedbackBuilder},
};
use serde_json::Value;
use std::{path::PathBuf, time::{Duration, Instant}};

type Gerente = DrmOutputManager<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, (), DrmDeviceFd>;
type Tela = DrmOutput<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, (), DrmDeviceFd>;

struct Superficie { nome: String, con: connector::Handle, crtc: crtc::Handle, tela: Tela, esperando: bool, sujo: bool,
    modos: Vec<drm_control::Mode>, modo: drm_control::Mode,
    /// Formatos que o monitor lê direto da memória do app, para as janelas em tela cheia.
    direta: Option<DmabufFeedback>, cheia: Option<u64>, direto: bool,
    /// Ainda não mandou nenhum quadro.
    nova: bool }

pub struct Drm {
    pub r: GlesRenderer,
    sessao: LibSeatSession,
    gerente: Gerente,
    sups: Vec<Superficie>,
    pub entradas: Vec<DispEntrada>,
    pub base: Option<(DmabufFeedback, u64)>,
    ligado: bool,
    vazio_em: Option<Instant>,
    pub placa: Option<DrmNode>,
    /// Algum quadro já chegou ao monitor.
    pub mostrou: bool,
    /// Até quando a imagem de quem estava na tela antes (logo, tela de entrada) pode ficar esperando a nossa ficar completa.
    segura: Option<Instant>, so_um: bool,
    /// Preparando tudo com a tela de entrada ainda à frente: os monitores já existem para os programas, mas o vídeo é dela.
    atras: bool, pediu: bool, falta_seat: Option<(Libinput, String)>, adiantadas: Vec<(connector::Handle, Output)>,
    cor: [f64; 3],
}

/// Papel de parede e barra costumam chegar em menos de 1 s; passado isto, mostra o que houver.
// menor que a proteção de 25 s de proteger_tela (main.rs)
const SEGURA: Duration = Duration::from_millis(15000);

impl Drm {
    pub fn abrir(laco: &LoopHandle<'static, Simba>, segurar: bool, atras: bool) -> Res<Saida> {
        let (mut sessao, avisos) = LibSeatSession::new()?;
        // se a frente chegou neste meio-tempo o aviso dela já passou
        let atras = atras && !sessao.is_active();
        let seat = sessao.seat();
        let caminho = std::env::var("SIMBA_GPU").ok().map(PathBuf::from)
            .or(primary_gpu(&seat)?).or_else(|| all_gpus(&seat).ok()?.into_iter().next()).ok_or("nenhuma placa de vídeo")?;
        // o nó de render não controla monitores: usa o principal da mesma placa
        let caminho = DrmNode::from_path(&caminho).ok().and_then(|n| n.dev_path_with_type(NodeType::Primary)).unwrap_or(caminho);
        tracing::info!("vídeo: {}", caminho.display());
        let fd = sessao.open(&caminho, OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK)?;
        let fd = DrmDeviceFd::new(DeviceFd::from(fd));
        // sem desligar os monitores: a imagem anterior fica até o nosso primeiro quadro, sem tela preta no meio
        let (drm, eventos) = DrmDevice::new(fd.clone(), false)?;
        let gbm = GbmDevice::new(fd)?;
        // Seguro: o gbm clonado vive dentro do display
        let r = unsafe {
            let d = EGLDisplay::new(gbm.clone())?;
            GlesRenderer::new(EGLContext::new_with_priority(&d, ContextPriority::High)?)?
        };
        let formatos = r.egl_context().dmabuf_render_formats().clone();
        let no = DrmNode::from_path(&caminho).ok().and_then(|n| n.node_with_type(NodeType::Render)?.ok());
        let mut gerente = DrmOutputManager::new(drm, GbmAllocator::new(gbm.clone(), GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT),
            GbmFramebufferExporter::new(gbm.clone(), no), Some(gbm), [Fourcc::Xrgb8888, Fourcc::Argb8888, Fourcc::Abgr8888], formatos);
        gerente.defer_first_frame = segurar;
        if atras { gerente.pause() }

        laco.insert_source(eventos, |ev, _, e| match ev {
            DrmEvent::VBlank(c) => {
                let Saida::Drm(d) = &mut e.saida else { return };
                let Some(s) = d.sups.iter_mut().find(|s| s.crtc == c) else { return };
                s.esperando = false;
                let primeiro = !std::mem::replace(&mut d.mostrou, true);
                let entradas = if primeiro { d.falta_seat.take() } else { None };
                if let Err(err) = s.tela.frame_submitted() { tracing::warn!("vblank: {err}") }
                if std::mem::take(&mut s.sujo) { e.sujo = true }
                let t0 = Instant::now();
                if let Some((mut li, s)) = entradas { if li.udev_assign_seat(&s).is_err() { tracing::error!("libinput sem seat") } }
                if primeiro {
                    let t1 = t0.elapsed();
                    e.chegou_a_tela();
                    if std::mem::take(&mut e.falta_inicio) { e.config.evento("compositor.start"); e.executar_pendentes() }
                    tracing::info!("entradas {t1:?}, programas de início {:?}", t0.elapsed() - t1);
                }
            }
            DrmEvent::Error(err) => tracing::error!("drm: {err}"),
        }).map_err(|e| e.to_string())?;

        let mut li = Libinput::new_with_udev(LibinputSessionInterface::from(sessao.clone()));
        // atrás da tela de entrada teclado e mouse ainda são dela: abrem quando a frente chegar
        let falta_seat = atras.then(|| (li.clone(), seat.clone()));
        if !atras { li.udev_assign_seat(&seat).map_err(|_| "libinput sem seat")? }
        laco.insert_source(LibinputInputBackend::new(li.clone()), |ev, _, e| {
            match &ev {
                InputEvent::DeviceAdded { device } => {
                    let mut d = device.clone();
                    e.ajustar_entrada(&mut d);
                    if let Saida::Drm(x) = &mut e.saida { x.entradas.push(d) }
                }
                InputEvent::DeviceRemoved { device } => if let Saida::Drm(x) = &mut e.saida { x.entradas.retain(|d| d != device) },
                _ => {}
            }
            e.tratar(ev)
        }).map_err(|e| e.to_string())?;

        laco.insert_source(avisos, move |ev, _, e| {
            let Saida::Drm(d) = &mut e.saida else { return };
            match ev {
                EvSessao::PauseSession => { li.suspend(); d.gerente.pause(); d.ligado = false }
                EvSessao::ActivateSession => {
                    // vindo de trás, teclado e mouse abrem depois do primeiro quadro: abrir um por um demora
                    if !d.atras && li.resume().is_err() { tracing::error!("libinput não voltou") }
                    if let Err(err) = d.gerente.activate(!d.atras) { tracing::error!("vídeo não voltou: {err}") }
                    d.ligado = true;
                    for s in &mut d.sups { s.esperando = false; s.sujo = false; s.tela.reset_buffers() }
                    let cor = d.cor;
                    d.luz(cor);
                    let vinha_de_tras = std::mem::take(&mut d.atras);
                    e.apagadas.clear();
                    e.sujo = true;
                    if vinha_de_tras { tracing::info!("vídeo à frente"); e.procurar_monitores() }
                }
            }
        }).map_err(|e| e.to_string())?;

        laco.insert_source(UdevBackend::new(&seat)?, |ev, _, e| if let UdevEvent::Changed { .. } = ev { e.procurar_monitores() }).map_err(|e| e.to_string())?;
        Ok(Saida::Drm(Box::new(Drm { r, sessao, gerente, sups: vec![], entradas: vec![], base: None, ligado: true, vazio_em: None, mostrou: false, segura: segurar.then(|| Instant::now() + SEGURA), so_um: false, atras, falta_seat, pediu: false, adiantadas: vec![], cor: [1.0; 3], placa: no.or(DrmNode::from_path(&caminho).ok()) })))
    }

    pub fn esta_atras(&self) -> bool { self.atras }
    pub fn leds(&mut self, l: LedState) {
        for d in self.entradas.iter_mut().filter(|d| d.has_capability(DeviceCapability::Keyboard)) { d.led_update(l.into()) }
    }
    pub fn trocar_vt(&mut self, n: i32) { if let Err(e) = self.sessao.change_vt(n) { tracing::warn!("terminal {n}: {e}") } }

    /// Depois de um quadro sem mudança não há vblank: espera um período para não girar à toa.
    pub fn espera(&self) -> Duration {
        self.vazio_em.map(|t| Duration::from_millis(16).saturating_sub(t.elapsed())).unwrap_or_default()
    }

    pub fn desenhar(&mut self, e: &mut Simba, i: usize) -> Res<bool> {
        let (fundo, barra) = if self.segura.is_some() { e.completa(i) } else { (true, true) };
        // com um dos dois pronto o outro vem logo; barra escondida ou pessoa sem papel de parede, ele não vem
        if fundo != barra && !self.so_um { self.so_um = true; let curto = Instant::now() + Duration::from_millis(if fundo { 600 } else { 1500 }); self.segura = self.segura.map(|s| s.min(curto)) }
        if self.segura.is_some_and(|ate| Instant::now() < ate) && !(fundo && barra) {
            // os programas recebem o aviso de quadro e continuam desenhando
            self.vazio_em = Some(Instant::now());
            e.sujo = true;
            return Ok(true);
        }
        if self.atras {
            self.segura = None;
            if !std::mem::replace(&mut self.pediu, true) {
                // desenha uma vez na memória: imagens e programas da placa ficam prontos e o quadro de verdade sai na hora
                let (v, m) = (e.cena(&mut self.r, i), &e.mons[i]);
                let esc = m.output.current_scale().fractional_scale();
                if let Err(err) = crate::animacao::fotografar(&mut self.r, &v.iter().collect::<Vec<_>>(), crate::geometria::Ret::from_size(m.tela().size).to_physical_precise_round(esc), esc) { tracing::warn!("ensaio: {err}") }
                tracing::info!("pronta atrás da tela de entrada (fundo {fundo}, barra {barra}): pede a frente");
                std::thread::spawn(|| if !crate::dizer_a_entrada("vez") { tracing::warn!("a tela de entrada não respondeu") });
            }
            self.vazio_em = Some(Instant::now());
            e.sujo = true;
            return Ok(true);
        }
        if self.segura.take().is_some() {
            let v: Vec<String> = smithay::desktop::layer_map_for_output(&e.mons[i].output).layers().map(|l| format!("{} {:?}", l.namespace(), l.layer())).collect();
            tracing::info!("primeiro quadro: fundo {fundo}, barra {barra}, camadas {v:?}");
        }
        let o = e.mons[i].output.clone();
        let Some(k) = self.livre(&o.name()) else { return Ok(false) };
        let v = e.cena(&mut self.r, i);
        let r = self.mandar(k, &v)?;
        if !r { e.sujo = true }
        // o app em tela cheia escolhe uma memória que o monitor lê direto, sem passar pela placa de novo
        let (s, cheia) = (&mut self.sups[k], e.tela_cheia_em(&e.mons[i]));
        if let (Some(direta), Some((padrao, _))) = (&s.direta, &self.base) {
            let dizer = |id: Option<u64>, f: &DmabufFeedback| if let Some(j) = id.and_then(|i| e.jans.get(&i)) { j.window.send_dmabuf_feedback(&o, |_, _| Some(o.clone()), |_, _| f) };
            if s.cheia != cheia { dizer(s.cheia, padrao) }
            dizer(cheia, direta);
        }
        s.cheia = cheia;
        Ok(r)
    }
    pub fn espelhar(&mut self, e: &mut Simba, i: usize, o: &Output) -> Res<()> {
        let Some(k) = self.livre(&o.name()) else { return Ok(()) };
        let v = e.elementos_espelho(&mut self.r, i, o);
        self.mandar(k, &v).map(|_| ())
    }
    /// Superfície pronta para outro quadro; a que ainda espera o monitor redesenha depois.
    fn livre(&mut self, nome: &str) -> Option<usize> {
        let i = self.sups.iter().position(|s| s.nome == nome).filter(|_| self.ligado)?;
        if self.sups[i].esperando { self.sups[i].sujo = true; return None }
        Some(i)
    }
    fn mandar<E: RenderElement<GlesRenderer>>(&mut self, i: usize, v: &[E]) -> Res<bool> {
        let s = &mut self.sups[i];
        let (vazio, direto) = {
            let q = s.tela.render_frame(&mut self.r, v, [0.0, 0.0, 0.0, 1.0], if s.nova { FrameFlags::empty() } else { FrameFlags::DEFAULT }).map_err(|e| e.to_string())?;
            // placa que não avisa quando terminou (máquinas virtuais): espera aqui, senão aparece o quadro pela metade
            if q.needs_sync() { if let PrimaryPlaneElement::Swapchain(x) = &q.primary_element { let _ = x.sync.wait(); } }
            (q.is_empty, matches!(q.primary_element, PrimaryPlaneElement::Element(_)))
        };
        if vazio { self.vazio_em = Some(Instant::now()); return Ok(true) }
        if s.direto != direto { tracing::debug!("{}: quadro {}", s.nome, if direto { "direto do app" } else { "composto" }) }
        s.direto = direto;
        self.vazio_em = None;
        let nova = std::mem::take(&mut s.nova);
        if let Err(e) = s.tela.queue_frame(()) {
            if !nova { return Err(e.to_string().into()) }
            // o que ficou de quem usou a tela antes atrapalha: começa do zero e tenta de novo
            tracing::warn!("{}: {e}; reiniciando os monitores", s.nome);
            self.gerente.device_mut().reset_state()?;
            for s in &mut self.sups { s.esperando = false; s.tela.reset_buffers() }
            self.vazio_em = Some(Instant::now());
            return Ok(false);
        }
        s.esperando = true;
        Ok(true)
    }
    /// Janela cujos quadros vão sem cópia para o monitor.
    pub fn direto(&self, nome: &str) -> Option<u64> { self.sups.iter().find(|s| s.nome == nome && s.direto)?.cheia }

    /// Troca de modo pedida na configuração; None se já é o que está valendo.
    pub fn trocar_modo(&mut self, nome: &str, regra: &Value) -> Res<Option<Modo>> {
        let Some(s) = self.sups.iter_mut().find(|s| s.nome == nome) else { return Ok(None) };
        let m = escolher_modo(&s.modos, regra);
        if m == s.modo { return Ok(None) }
        s.tela.use_mode::<_, Elem>(m, &mut self.r, &DrmOutputRenderElements::default()).map_err(|e| e.to_string())?;
        s.modo = m;
        (s.esperando, s.sujo) = (false, false);
        Ok(Some(Modo::from(m)))
    }

    pub fn apagar(&mut self, nome: &str) {
        let Some(s) = self.sups.iter_mut().find(|s| s.nome == nome) else { return };
        if let Err(e) = s.tela.with_compositor(|c| c.clear()) { tracing::warn!("apagar {nome}: {e}") }
        (s.esperando, s.sujo) = (false, false);
    }
    /// Cor da tela inteira pela tabela da placa: não custa nada por quadro.
    pub fn luz(&mut self, cor: [f64; 3]) {
        self.cor = cor;
        if !self.ligado { return }
        let d = self.gerente.device();
        for s in &self.sups {
            let n = d.get_crtc(s.crtc).map_or(0, |c| c.gamma_length() as usize);
            if n < 2 { tracing::warn!("{}: placa sem ajuste de cor", s.nome); continue }
            let [r, g, b] = cor.map(|k| (0..n).map(|i| (i as f64 / (n - 1) as f64 * k * 65535.0).round() as u16).collect::<Vec<_>>());
            if let Err(e) = d.set_gamma(s.crtc, &r, &g, &b) { tracing::warn!("luz em {}: {e}", s.nome) }
        }
    }

    fn conectados(&self) -> Vec<connector::Info> {
        let d = self.gerente.device();
        let Ok(r) = d.resource_handles() else { return vec![] };
        r.connectors().iter().filter_map(|c| d.get_connector(*c, true).ok()).filter(|c| c.state() == connector::State::Connected && !c.modes().is_empty()).collect()
    }
    fn crtc_livre(&self, c: &connector::Info) -> Option<crtc::Handle> {
        let d = self.gerente.device();
        let r = d.resource_handles().ok()?;
        let livre = |c: crtc::Handle| self.sups.iter().all(|s| s.crtc != c);
        // a que já alimenta este monitor: a troca de imagem sai sem reiniciar o painel
        if let Some(c) = c.current_encoder().and_then(|e| d.get_encoder(e).ok()?.crtc()).filter(|c| livre(*c)) { return Some(c) }
        c.encoders().iter().filter_map(|e| d.get_encoder(*e).ok()).flat_map(|e| r.filter_crtcs(e.possible_crtcs()))
            .find(|c| livre(*c))
    }
    /// Marca e modelo direto do EDID (sem depender da libdisplay-info).
    fn quem(&self, c: connector::Handle) -> (String, String) {
        let d = self.gerente.device();
        let ler = || -> Option<Vec<u8>> {
            let p = d.get_properties(c).ok()?;
            let (ids, vals) = p.as_props_and_values();
            let i = ids.iter().position(|h| d.get_property(*h).is_ok_and(|i| i.name().to_bytes() == b"EDID"))?;
            d.get_property_blob(vals[i]).ok()
        };
        ler().and_then(|b| edid(&b)).unwrap_or(("Desconhecido".into(), "Monitor".into()))
    }
}

impl Drop for Drm {
    /// A próxima tela (login) não herda a luz noturna.
    fn drop(&mut self) { if self.cor != [1.0; 3] { self.luz([1.0; 3]) } }
}

/// EDID → (fabricante de 3 letras, nome do monitor ou código do produto).
pub fn edid(b: &[u8]) -> Option<(String, String)> {
    if b.len() < 128 || b[..8] != [0, 255, 255, 255, 255, 255, 255, 0] { return None }
    let n = u16::from_be_bytes([b[8], b[9]]);
    let marca = [n >> 10, n >> 5, n].map(|v| (b'@' + (v & 31) as u8) as char).iter().collect();
    let nome = b[54..126].chunks_exact(18).find(|d| d[..4] == [0, 0, 0, 0xFC])
        .map(|d| String::from_utf8_lossy(&d[5..]).split('\n').next().unwrap_or("").trim().to_string());
    Some((marca, nome.unwrap_or_else(|| format!("0x{:02X}{:02X}", b[11], b[10]))))
}

/// "1920x1080@60", "highres", "highrr" da configuração; senão o preferido pelo monitor.
fn escolher_modo(ms: &[drm_control::Mode], regra: &Value) -> drm_control::Mode {
    let pede = regra["mode"].as_str().unwrap_or("");
    let area = |m: &drm_control::Mode| m.size().0 as u32 * m.size().1 as u32;
    let quer = || {
        let (t, hz) = pede.split_once('@').unwrap_or((pede, "0"));
        let (w, h) = t.split_once('x')?;
        let (t, hz) = ((w.parse::<u16>().ok()?, h.parse::<u16>().ok()?), hz.trim_end_matches("Hz").parse::<f64>().ok()?);
        ms.iter().filter(|m| m.size() == t).min_by_key(|m| if hz > 0.0 { ((m.vrefresh() as f64 - hz).abs() * 100.0) as i64 } else { -(m.vrefresh() as i64) })
    };
    let m = match pede { "highres" => ms.iter().max_by_key(|m| (area(m), m.vrefresh())), "highrr" => ms.iter().max_by_key(|m| (m.vrefresh(), area(m))), _ => quer() };
    m.or_else(|| ms.iter().find(|m| m.mode_type().contains(ModeTypeFlags::PREFERRED))).copied().unwrap_or(ms[0])
}

impl Simba {
    pub fn direto_em(&self, m: &crate::janelas::Mon) -> Option<String> {
        let Saida::Drm(d) = &self.saida else { return None };
        d.direto(&m.output.name()).and_then(|i| self.jans.get(&i)).map(|j| j.endereco().trim_start_matches("0x").to_string())
    }

    pub fn procurar_monitores(&mut self) {
        let Saida::Drm(d) = &mut self.saida else { return };
        let lista = d.conectados();
        let sairam: Vec<String> = d.sups.iter().filter(|s| lista.iter().all(|c| c.handle() != s.con)).map(|s| s.nome.clone()).collect();
        d.sups.retain(|s| !sairam.contains(&s.nome));
        let mut sairam = sairam;
        d.adiantadas.retain(|(c, o)| { let fica = lista.iter().any(|x| x.handle() == *c); if !fica { sairam.push(o.name()) } fica });
        for n in sairam { self.remover_tela(&n) }
        for c in lista {
            let nome = format!("{}-{}", c.interface().as_str(), c.interface_id());
            match self.ligar_monitor(&c, &nome) {
                Ok(Some(o)) => { tracing::info!("monitor {nome}"); self.adicionar_tela(o) }
                Ok(None) => {}
                Err(e) => tracing::error!("monitor {nome}: {e}"),
            }
        }
        // já com o vídeo: o que não ligou não fica como tela fantasma
        if let Saida::Drm(d) = &mut self.saida { if !d.atras { for (_, o) in std::mem::take(&mut d.adiantadas) { self.remover_tela(&o.name()) } } }
        self.sujo = true;
    }

    fn ligar_monitor(&mut self, c: &connector::Info, nome: &str) -> Res<Option<Output>> {
        let quem = if let Saida::Drm(d) = &self.saida { d.quem(c.handle()) } else { return Ok(None) };
        let regra = self.regra_de(nome, &format!("{} {}", quem.0, quem.1));
        let Saida::Drm(d) = &mut self.saida else { return Ok(None) };
        if d.sups.iter().any(|s| s.con == c.handle()) { return Ok(None) }
        let ms = c.modes();
        let modo = escolher_modo(ms, &regra);
        let pronta = d.adiantadas.iter().position(|(h, _)| *h == c.handle());
        let o = match pronta {
            Some(_) if d.atras => return Ok(None),
            Some(i) => d.adiantadas[i].1.clone(),
            None => {
                let (marca, modelo) = quem;
                let mm = c.size().unwrap_or((0, 0));
                let o = nova_output(nome, &marca, &modelo, (mm.0 as i32, mm.1 as i32), Modo::from(modo), Transform::Normal);
                for m in ms { o.add_mode(Modo::from(*m)) }
                o
            }
        };
        if d.atras { d.adiantadas.push((c.handle(), o.clone())); return Ok(Some(o)) }
        let crtc = d.crtc_livre(c).ok_or("sem saída de vídeo livre")?;
        let ligar = |d: &mut Drm| d.gerente.initialize_output::<_, Elem>(crtc, modo, &[c.handle()], &o, None, &mut d.r, &DrmOutputRenderElements::default()).map_err(|e| e.to_string());
        let tela = match ligar(d) {
            // o que ficou de quem usou a tela antes atrapalha: aí sim começa do zero
            Err(e) if d.sups.is_empty() => { tracing::warn!("{nome}: {e}; reiniciando os monitores"); d.gerente.device_mut().reset_state()?; ligar(d)? }
            r => r?,
        };
        let direta = d.base.as_ref().and_then(|(_, no)| {
            let todos: FormatSet = d.r.dmabuf_formats();
            let plano = tela.with_compositor(|c| c.surface().plane_info().formats.clone());
            let bons: Vec<_> = plano.iter().filter(|f| todos.contains(f)).copied().collect();
            if bons.is_empty() { return None }
            DmabufFeedbackBuilder::new(*no, todos).add_preference_tranche(*no, Some(TrancheFlags::Scanout), bons).build().ok()
        });
        if d.sups.is_empty() && d.segura.is_some() { d.segura = Some(Instant::now() + SEGURA) }
        d.sups.push(Superficie { modos: ms.to_vec(), modo, direta, cheia: None, direto: false, nome: nome.into(), con: c.handle(), crtc, tela, esperando: false, sujo: false, nova: true });
        let cor = d.cor;
        if cor != [1.0; 3] { d.luz(cor) }
        if let Some(i) = pronta { d.adiantadas.remove(i); return Ok(None) }
        Ok(Some(o))
    }

}

#[cfg(test)]
mod testes {
    use super::edid;
    #[test]
    fn le_o_edid() {
        let mut b = vec![0u8; 128];
        b[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
        b[8..12].copy_from_slice(&[0x0D, 0xAE, 0xDC, 0x15]);
        assert_eq!(edid(&b), Some(("CMN".into(), "0x15DC".into())));
        b[54..72].copy_from_slice(b"\0\0\0\xFC\0Simba HD\n    ");
        assert_eq!(edid(&b).unwrap().1, "Simba HD");
        assert_eq!(edid(&b[..50]), None);
    }
}
