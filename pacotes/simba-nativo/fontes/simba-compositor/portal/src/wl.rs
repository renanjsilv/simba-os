//! O lado do compositor: pede cópias da tela, de uma janela ou de um pedaço da tela.

use crate::sessao::{Escolha, Res};
use std::{fs::File, io::{Seek, SeekFrom}, os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd, RawFd}};
use wayland_client::{
    delegate_noop, event_created_child,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_buffer::WlBuffer, wl_output::{self, WlOutput}, wl_registry::WlRegistry, wl_shm::{self, WlShm}, wl_shm_pool::WlShmPool},
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
};
use wayland_protocols::{
    ext::{
        foreign_toplevel_list::v1::client::{ext_foreign_toplevel_handle_v1::{self as ej, ExtForeignToplevelHandleV1 as Alca}, ext_foreign_toplevel_list_v1::{self as el, ExtForeignToplevelListV1 as Lista}},
        image_capture_source::v1::client::{
            ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1 as FonteJanela, ext_image_capture_source_v1::ExtImageCaptureSourceV1 as Fonte,
            ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1 as FonteTela,
        },
        image_copy_capture::v1::client::{
            ext_image_copy_capture_frame_v1::{self as eq, ExtImageCopyCaptureFrameV1 as Quadro}, ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1 as Copia, Options},
            ext_image_copy_capture_session_v1::{self as es, ExtImageCopyCaptureSessionV1 as Sessao},
        },
    },
    wp::linux_dmabuf::zv1::client::{zwp_linux_buffer_params_v1::{Flags, ZwpLinuxBufferParamsV1 as Params}, zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1 as Dmabuf},
};
use wayland_protocols_wlr::screencopy::v1::client::{zwlr_screencopy_frame_v1::{self as wq, ZwlrScreencopyFrameV1 as QuadroPedaco}, zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1 as Pedacos};

const XR24: u32 = u32::from_le_bytes(*b"XR24");
const AR24: u32 = u32::from_le_bytes(*b"AR24");
/// I915_FORMAT_MOD_Y_TILED: a disposição que o conversor de vídeo das placas Intel lê.
pub const LADRILHO: u64 = 0x0100_0000_0000_0002;

#[derive(Clone, Copy)]
pub enum Resposta { Pronto, Falhou }

enum Alvo { Fonte(Fonte), Pedaco(WlOutput, [i32; 4]) }

/// A tela, a janela ou o pedaço que está sendo compartilhado.
pub struct Cena {
    qh: QueueHandle<Cena>, saidas: Vec<(WlOutput, String, (i32, i32))>, janelas: Vec<(Alca, String)>,
    copia: Option<Copia>, pedacos: Option<Pedacos>, alvo: Option<Alvo>, cursor: bool,
    sessao: Option<Sessao>, quadro: Option<Quadro>, quadro_p: Option<QuadroPedaco>, a_copiar: Option<WlBuffer>, primeiro: bool,
    medida: (u32, u32), placa_id: Option<u64>, placa_ok: bool, shm: WlShm, dmabuf: Option<Dmabuf>,
    pub tam: (u32, u32), pub lugar: (i32, i32), pub resposta: Option<Resposta>, pub acabou: bool,
}

pub struct Fila(Connection, EventQueue<Cena>);
impl Fila {
    pub fn descritor(&self) -> OwnedFd { self.0.as_fd().try_clone_to_owned().expect("descritor") }
    pub fn enviar(&self) -> Res<()> { Ok(self.1.flush()?) }
    /// Lê o que chegou, sem esperar.
    pub fn receber(&mut self, c: &mut Cena) -> Res<()> {
        self.1.dispatch_pending(c)?;
        if let Some(g) = self.1.prepare_read() {
            match g.read() { Ok(_) => {} Err(wayland_client::backend::WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {} Err(e) => return Err(e.into()) }
        }
        self.1.dispatch_pending(c)?;
        Ok(())
    }
}

impl Cena {
    pub fn abrir(e: Escolha, cursor: bool) -> Res<(Cena, Fila)> {
        let con = Connection::connect_to_env()?;
        let (g, mut fila) = registry_queue_init::<Cena>(&con)?;
        let qh = fila.handle();
        let saidas = g.contents().with_list(|l| l.iter().filter(|x| x.interface == "wl_output").map(|x| (g.registry().bind(x.name, x.version.min(4), &qh, ()), String::new(), (0, 0))).collect());
        let mut c = Cena {
            saidas, janelas: vec![], copia: g.bind(&qh, 1..=1, ()).ok(), pedacos: g.bind(&qh, 3..=3, ()).ok(), alvo: None, cursor,
            sessao: None, quadro: None, quadro_p: None, a_copiar: None, primeiro: true, medida: (0, 0), placa_id: None, placa_ok: false,
            shm: g.bind(&qh, 1..=1, ())?, dmabuf: g.bind(&qh, 3..=3, ()).ok(), tam: (0, 0), lugar: (0, 0), resposta: None, acabou: false, qh: qh.clone(),
        };
        let _lista: Option<Lista> = g.bind(&qh, 1..=1, ()).ok();
        fila.roundtrip(&mut c)?;
        fila.roundtrip(&mut c)?;
        let saida = |c: &Cena, n: &str| c.saidas.iter().find(|s| s.1 == n).map(|s| (s.0.clone(), s.2)).ok_or(format!("não há a tela {n}"));
        match e {
            Escolha::Tela(n) => {
                let (o, l) = saida(&c, &n)?;
                c.lugar = l;
                let m: FonteTela = g.bind(&qh, 1..=1, ())?;
                c.alvo = Some(Alvo::Fonte(m.create_source(&o, &qh, ())));
            }
            Escolha::Janela(id) => {
                let a = c.janelas.iter().find(|j| j.1 == id).map(|j| j.0.clone()).ok_or("a janela já fechou")?;
                let m: FonteJanela = g.bind(&qh, 1..=1, ())?;
                c.alvo = Some(Alvo::Fonte(m.create_source(&a, &qh, ())));
            }
            Escolha::Pedaco(n, r) => { let (o, l) = saida(&c, &n)?; c.lugar = (l.0 + r[0], l.1 + r[1]); c.alvo = Some(Alvo::Pedaco(o, r)) }
        }
        c.recomecar();
        if matches!(c.alvo, Some(Alvo::Pedaco(..))) { c.pedir_pedaco() }
        for _ in 0..50 { if c.tam.0 > 0 || c.acabou { break } fila.roundtrip(&mut c)?; }
        if c.tam.0 == 0 || c.acabou { return Err("nada para mostrar".into()) }
        if let Some(q) = c.quadro_p.take() { q.destroy() }
        Ok((c, Fila(con, fila)))
    }

    /// Esquece o que já mandou: a próxima cópia vem na hora, sem esperar mudança.
    pub fn recomecar(&mut self) {
        self.largar();
        self.primeiro = true;
        if let Some(s) = self.sessao.take() { s.destroy() }
        if let (Some(Alvo::Fonte(f)), Some(m)) = (&self.alvo, &self.copia) {
            self.sessao = Some(m.create_session(f, if self.cursor { Options::PaintCursors } else { Options::empty() }, &self.qh, ()));
        }
    }
    pub fn largar(&mut self) {
        if let Some(q) = self.quadro.take() { q.destroy() }
        if let Some(q) = self.quadro_p.take() { q.destroy() }
        (self.resposta, self.a_copiar) = (None, None);
    }
    fn pedir_pedaco(&mut self) {
        if let (Some(Alvo::Pedaco(o, [x, y, w, h])), Some(p)) = (&self.alvo, &self.pedacos) {
            self.quadro_p = Some(p.capture_output_region(self.cursor as i32, o, *x, *y, *w, *h, &self.qh, ()));
        }
    }
    pub fn capturar(&mut self, m: &Memoria) {
        self.largar();
        match &self.sessao {
            Some(s) => {
                let q = s.create_frame(&self.qh, ());
                q.attach_buffer(&m.buffer);
                q.damage_buffer(0, 0, i32::MAX, i32::MAX);
                q.capture();
                self.quadro = Some(q);
            }
            None => { self.a_copiar = Some(m.buffer.clone()); self.pedir_pedaco() }
        }
    }
    pub fn fabrica(&self) -> Fabrica {
        let gbm = self.placa_id.filter(|_| self.placa_ok && self.dmabuf.is_some() && std::env::var_os("SIMBA_PORTAL_SEM_PLACA").is_none()).and_then(abrir_placa);
        // confere uma vez que a placa faz mesmo memória linear
        let gbm = gbm.filter(|g| na_placa(g, (64, 64), 0).is_ok());
        Fabrica { gbm, shm: self.shm.clone(), dmabuf: self.dmabuf.clone(), qh: self.qh.clone() }
    }
    fn anotar(&mut self) { if self.medida.0 > 0 { self.tam = self.medida } }
}

fn abrir_placa(id: u64) -> Option<gbm::Device<File>> {
    let (ma, mi) = (libc::major(id), libc::minor(id));
    // o nó de desenho da mesma placa (não precisa de permissão especial)
    let d = std::fs::read_dir(format!("/sys/dev/char/{ma}:{mi}/device/drm")).ok()?.flatten().find(|e| e.file_name().to_string_lossy().starts_with("renderD"))?;
    let f = File::options().read(true).write(true).open(std::path::Path::new("/dev/dri").join(d.file_name())).ok()?;
    gbm::Device::new(f).ok()
}
/// Memória da placa numa disposição certa (0 = linear).
fn na_placa(g: &gbm::Device<File>, t: (u32, u32), m: u64) -> std::io::Result<gbm::BufferObject<()>> {
    if m == 0 { return g.create_buffer_object(t.0, t.1, gbm::Format::Xrgb8888, gbm::BufferObjectFlags::RENDERING | gbm::BufferObjectFlags::LINEAR) }
    let b = g.create_buffer_object_with_modifiers2(t.0, t.1, gbm::Format::Argb8888, [gbm::Modifier::from(m)].into_iter(), gbm::BufferObjectFlags::RENDERING)?;
    if u64::from(b.modifier()) == m && b.plane_count() == 1 { Ok(b) } else { Err(std::io::ErrorKind::Unsupported.into()) }
}

/// Cria as memórias que o app e o compositor dividem.
pub struct Fabrica { gbm: Option<gbm::Device<File>>, shm: WlShm, dmabuf: Option<Dmabuf>, qh: QueueHandle<Cena> }
pub struct Memoria { pub buffer: WlBuffer, pub linha: u32, pub bytes: u32, fd: OwnedFd, _bo: Option<gbm::BufferObject<()>> }
impl Memoria { pub fn fd(&self) -> RawFd { self.fd.as_raw_fd() } }
impl Drop for Memoria { fn drop(&mut self) { self.buffer.destroy() } }
impl Fabrica {
    pub fn tem_placa(&self) -> bool { self.gbm.is_some() }
    pub fn linha(&self, t: (u32, u32), placa: Option<u64>) -> Res<u32> {
        match (&self.gbm, placa) { (Some(g), Some(m)) => Ok(na_placa(g, t, m)?.stride()), _ => Ok(t.0 * 4) }
    }
    pub fn tem_ladrilho(&self, t: (u32, u32)) -> bool { self.gbm.as_ref().is_some_and(|g| na_placa(g, t, LADRILHO).is_ok()) }
    pub fn criar(&self, t: (u32, u32), placa: Option<u64>) -> Res<Memoria> {
        if let (Some(m), Some(g), Some(d)) = (placa, &self.gbm, &self.dmabuf) {
            let bo = na_placa(g, t, m)?;
            let (fd, linha) = (bo.fd()?, bo.stride());
            // em ladrilhos a altura é arredondada para cima: vale o tamanho real
            let bytes = File::from(fd.try_clone()?).seek(SeekFrom::End(0))? as u32;
            let p = d.create_params(&self.qh, ());
            p.add(fd.as_fd(), 0, bo.offset(0), linha, (m >> 32) as u32, m as u32);
            let buffer = p.create_immed(t.0 as i32, t.1 as i32, if m == LADRILHO { AR24 } else { XR24 }, Flags::empty(), &self.qh, ());
            p.destroy();
            return Ok(Memoria { buffer, linha, bytes, fd, _bo: Some(bo) });
        }
        let (linha, n) = (t.0 * 4, t.0 as i64 * 4 * t.1 as i64);
        // Seguro: descritor novo, só nosso
        let fd = unsafe {
            let f = libc::memfd_create(c"simba-tela".as_ptr(), libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING);
            if f < 0 || libc::ftruncate(f, n) < 0 { return Err(std::io::Error::last_os_error().into()) }
            // sem encolher: quem lê nunca é derrubado
            libc::fcntl(f, libc::F_ADD_SEALS, libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL);
            OwnedFd::from_raw_fd(f)
        };
        let pool = self.shm.create_pool(fd.as_fd(), n as i32, &self.qh, ());
        let buffer = pool.create_buffer(0, t.0 as i32, t.1 as i32, linha as i32, wl_shm::Format::Xrgb8888, &self.qh, ());
        pool.destroy();
        Ok(Memoria { buffer, linha, bytes: n as u32, fd, _bo: None })
    }
}

/// Uma foto só, em RGB. Para o "Screenshot" dos apps.
pub fn foto(e: Escolha) -> Res<(u32, u32, Vec<u8>)> {
    let (mut c, mut f) = Cena::abrir(e, false)?;
    let fab = Fabrica { gbm: None, ..c.fabrica() };
    let t = c.tam;
    let m = fab.criar(t, None)?;
    c.capturar(&m);
    for _ in 0..200 {
        f.1.roundtrip(&mut c)?;
        match c.resposta { Some(Resposta::Pronto) => {
            let mut b = vec![0u8; (m.linha * t.1) as usize];
            std::os::unix::fs::FileExt::read_exact_at(&File::from(m.fd.try_clone()?), &mut b, 0)?;
            return Ok((t.0, t.1, b.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect()));
        } Some(Resposta::Falhou) => return Err("a captura falhou".into()), None => std::thread::sleep(std::time::Duration::from_millis(10)) }
    }
    Err("a captura não respondeu".into())
}

// ── respostas do compositor ─────────────────────────────────────────────────
delegate_noop!(Cena: ignore WlShm);
delegate_noop!(Cena: ignore WlBuffer);
delegate_noop!(Cena: ignore Dmabuf);
delegate_noop!(Cena: ignore Params);
delegate_noop!(Cena: WlShmPool);
delegate_noop!(Cena: Copia);
delegate_noop!(Cena: Pedacos);
delegate_noop!(Cena: Fonte);
delegate_noop!(Cena: FonteTela);
delegate_noop!(Cena: FonteJanela);
impl Dispatch<WlRegistry, GlobalListContents> for Cena {
    fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<WlOutput, ()> for Cena {
    fn event(c: &mut Self, o: &WlOutput, e: wl_output::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some(s) = c.saidas.iter_mut().find(|s| s.0 == *o) else { return };
        match e { wl_output::Event::Name { name } => s.1 = name, wl_output::Event::Geometry { x, y, .. } => s.2 = (x, y), _ => {} }
    }
}
impl Dispatch<Lista, ()> for Cena {
    fn event(c: &mut Self, _: &Lista, e: el::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) { if let el::Event::Toplevel { toplevel } = e { c.janelas.push((toplevel, String::new())) } }
    event_created_child!(Cena, Lista, [el::EVT_TOPLEVEL_OPCODE => (Alca, ())]);
}
impl Dispatch<Alca, ()> for Cena {
    fn event(c: &mut Self, a: &Alca, e: ej::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let (ej::Event::Identifier { identifier }, Some(j)) = (e, c.janelas.iter_mut().find(|j| j.0 == *a)) { j.1 = identifier }
    }
}
impl Dispatch<Sessao, ()> for Cena {
    fn event(c: &mut Self, s: &Sessao, e: es::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if c.sessao.as_ref().is_some_and(|x| x != s) { return }
        match e {
            es::Event::BufferSize { width, height } => c.medida = (width, height),
            es::Event::DmabufDevice { device } => c.placa_id = device.try_into().ok().map(u64::from_ne_bytes),
            es::Event::DmabufFormat { format, .. } => c.placa_ok |= format == XR24,
            es::Event::Done => c.anotar(),
            es::Event::Stopped => c.acabou = true,
            _ => {}
        }
    }
}
impl Dispatch<Quadro, ()> for Cena {
    fn event(c: &mut Self, q: &Quadro, e: eq::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if c.quadro.as_ref() != Some(q) { return }
        match e {
            eq::Event::Ready => c.resposta = Some(Resposta::Pronto),
            eq::Event::Failed { reason } => { c.acabou |= matches!(reason, WEnum::Value(eq::FailureReason::Stopped)); c.resposta = Some(Resposta::Falhou) }
            _ => {}
        }
    }
}
impl Dispatch<QuadroPedaco, ()> for Cena {
    fn event(c: &mut Self, q: &QuadroPedaco, e: wq::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if c.quadro_p.as_ref() != Some(q) { return }
        match e {
            wq::Event::Buffer { width, height, .. } => c.medida = (width, height),
            wq::Event::BufferDone => {
                c.anotar();
                // a primeira vem já; as outras esperam a tela mudar
                if let Some(b) = c.a_copiar.take() { if std::mem::take(&mut c.primeiro) { q.copy(&b) } else { q.copy_with_damage(&b) } }
            }
            wq::Event::Ready { .. } => c.resposta = Some(Resposta::Pronto),
            wq::Event::Failed => c.resposta = Some(Resposta::Falhou),
            _ => {}
        }
    }
}
