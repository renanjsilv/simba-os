//! Captura de telas e janelas: fotos, gravadores, prévias da barra e o portal de compartilhamento
//! (simba-portal). Dois protocolos, um só caminho: cada pedido vira um `Pedido`, que
//! é atendido no fim de um quadro e só quando algo mudou desde a última cópia do mesmo cliente.

use crate::{desenho::Elem, estado::{Cliente, Simba}, saida::{Res, Saida}};
use smithay::{
    backend::{
        allocator::{dmabuf::Dmabuf, Buffer as _, Fourcc},
        renderer::{
            damage::OutputDamageTracker,
            element::{solid::SolidColorRenderElement, utils::{Relocate, RelocateRenderElement}, AsRenderElements, Id, Kind},
            gles::{GlesRenderer, GlesTexture}, utils::CommitCounter, Bind, ExportMem, Offscreen,
        },
    },
    delegate_foreign_toplevel_list,
    output::Output,
    reexports::{
        calloop::{generic::Generic, timer::{TimeoutAction, Timer}, Interest, Mode, PostAction},
        wayland_protocols::ext::{
            foreign_toplevel_list::v1::server::ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1 as AlcaExt,
            image_capture_source::v1::server::{
                ext_foreign_toplevel_image_capture_source_manager_v1::{self as fj, ExtForeignToplevelImageCaptureSourceManagerV1 as FonteJanelas},
                ext_image_capture_source_v1::{self as fo, ExtImageCaptureSourceV1 as Fonte},
                ext_output_image_capture_source_manager_v1::{self as ft, ExtOutputImageCaptureSourceManagerV1 as FonteTelas},
            },
            image_copy_capture::v1::server::{
                ext_image_copy_capture_cursor_session_v1::{self as cs, ExtImageCopyCaptureCursorSessionV1 as SessaoCursor},
                ext_image_copy_capture_frame_v1::{self as eq, ExtImageCopyCaptureFrameV1 as QuadroExt},
                ext_image_copy_capture_manager_v1::{self as eg, ExtImageCopyCaptureManagerV1 as GerenteExt},
                ext_image_copy_capture_session_v1::{self as es, ExtImageCopyCaptureSessionV1 as Sessao},
            },
        },
        wayland_protocols_wlr::{
            screencopy::v1::server::{
                zwlr_screencopy_frame_v1::{self as wq, ZwlrScreencopyFrameV1 as QuadroTela},
                zwlr_screencopy_manager_v1::{self as wg, ZwlrScreencopyManagerV1 as Copiador},
            },
        },
        wayland_server::{
            backend::{ClientId, ObjectId},
            protocol::{wl_buffer::WlBuffer, wl_output, wl_shm::Format},
            Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
        },
    },
    utils::{Logical, Physical, Point, Rectangle, Size, Transform},
    wayland::{
        dmabuf::get_dmabuf,
        foreign_toplevel_list::{ForeignToplevelHandle, ForeignToplevelListHandler, ForeignToplevelListState},
        shm::with_buffer_contents_mut,
    },
};
use std::{os::fd::OwnedFd, sync::Mutex, time::{Duration, Instant}};

const PAUSA: Duration = Duration::from_millis(250);

type R = Rectangle<i32, Physical>;

#[derive(Clone, PartialEq)]
pub enum Alvo { Tela(Output), Janela(u64), Nada }

/// O que o cliente vai receber: o pedaço (em pixels, com a tela em pé), girado por `giro`.
#[derive(Clone, PartialEq)]
struct Imagem { alvo: Alvo, regiao: R, giro: Transform, cursor: bool }
impl Imagem {
    fn tam(&self) -> Size<i32, Physical> { self.giro.transform_size(self.regiao.size) }
}

pub struct DadosQuadro { imagem: Imagem, usado: Mutex<bool> }
pub struct DadosSessao { alvo: Alvo, cursor: bool, tam: Mutex<Size<i32, Physical>> }
pub struct DadosQuadroExt { sessao: Sessao, buffer: Mutex<Option<WlBuffer>>, usado: Mutex<bool> }

enum Resposta { Tela(QuadroTela), Ext(QuadroExt) }
impl Resposta {
    fn vivo(&self) -> bool { match self { Self::Tela(q) => q.is_alive(), Self::Ext(q) => q.is_alive() } }
    fn falhou(&self) {
        match self { Self::Tela(q) => q.failed(), Self::Ext(q) => q.failed(eq::FailureReason::Unknown) }
    }
    fn pronto(&self, dano: &[R], t: Duration) {
        let (hi, lo, ns) = ((t.as_secs() >> 32) as u32, t.as_secs() as u32, t.subsec_nanos());
        let u = |d: &R| (d.loc.x as u32, d.loc.y as u32, d.size.w as u32, d.size.h as u32);
        match self {
            Self::Tela(q) => {
                q.flags(wq::Flags::empty());
                if q.version() >= 2 { for d in dano { let (x, y, w, h) = u(d); q.damage(x, y, w, h) } }
                q.ready(hi, lo, ns);
            }
            Self::Ext(q) => {
                q.transform(wl_output::Transform::Normal);
                for d in dano { q.damage(d.loc.x, d.loc.y, d.size.w, d.size.h) }
                q.presentation_time(hi, lo, ns);
                q.ready();
            }
        }
    }
}

struct Pedido { resposta: Resposta, imagem: Imagem, buffer: WlBuffer, espera_mudar: bool, chave: Chave }
/// Quem pede: o cliente, ou a sessão no protocolo que tem uma.
#[derive(Clone, PartialEq)]
enum Chave { Cliente(Option<ClientId>), Sessao(ObjectId) }

/// O que um cliente já viu de uma imagem, para dizer o que mudou desde então.
struct Rastro { chave: Chave, imagem: Imagem, dano: OutputDamageTracker, quadro: u64, uso: Instant, entregue: Instant, repetido: bool }

pub struct Capturas {
    pedidos: Vec<Pedido>,
    rastros: Vec<Rastro>,
    sessoes: Vec<Sessao>,
    /// Anda a cada quadro desenhado: igual ao do rastro = nada mudou, não precisa nem olhar.
    quadro: u64,
    /// Há um relógio armado para repetir a última imagem (`repetir_parada`).
    relogio: bool,
    preto: Id,
    lista: ForeignToplevelListState,
    pub alcas: Vec<(u64, ForeignToplevelHandle)>,
}
impl Capturas {
    pub fn nova(dh: &DisplayHandle) -> Self {
        dh.create_global::<Simba, Copiador, ()>(3, ());
        dh.create_global::<Simba, FonteTelas, ()>(1, ());
        dh.create_global::<Simba, FonteJanelas, ()>(1, ());
        dh.create_global::<Simba, GerenteExt, ()>(1, ());
        Capturas { pedidos: vec![], rastros: vec![], sessoes: vec![], quadro: 0, relogio: false, preto: Id::new(), alcas: vec![], lista: ForeignToplevelListState::new_with_filter::<Simba>(dh, liberado) }
    }
    pub fn janela_mudou(&mut self, id: u64, titulo: &str, classe: &str) {
        if let Some((_, a)) = self.alcas.iter().find(|(i, _)| *i == id) {
            if a.title() == titulo && a.app_id() == classe { return }
            a.send_title(titulo);
            a.send_app_id(classe);
            a.send_done();
        } else { self.alcas.push((id, self.lista.new_toplevel::<Simba>(titulo, classe))) }
    }
    pub fn janela_fechou(&mut self, id: u64) {
        self.alcas.retain(|(i, a)| { if *i == id { self.lista.remove_toplevel(a) } *i != id });
    }
}

/// App dentro de cercado (Flatpak) só captura pelo portal, que pergunta ao usuário.
fn liberado(c: &Client) -> bool { c.get_data::<Cliente>().is_none_or(|c| !c.restrito) }

impl Simba {
    fn tela_em_pe(&self, o: &Output) -> Option<Size<i32, Physical>> { Some(o.current_transform().transform_size(o.current_mode()?.size)) }

    fn escala_da_janela(&self, id: u64) -> f64 { self.mon_da_janela(&self.jans[&id]).map_or(1.0, |m| m.output.current_scale().fractional_scale()) }

    /// Tamanho atual do alvo em pixels; None quando ele não existe mais.
    fn tam_do_alvo(&self, a: &Alvo) -> Option<Size<i32, Physical>> {
        match a {
            Alvo::Tela(o) => self.mons.iter().any(|m| m.output == *o).then(|| self.tela_em_pe(o))?,
            Alvo::Janela(id) => {
                let j = self.jans.get(id).filter(|j| j.mapeada && !j.sem_captura)?;
                let t = j.window.geometry().size.to_f64().to_physical(self.escala_da_janela(*id)).to_i32_round();
                (t.w > 0 && t.h > 0).then_some(t)
            }
            Alvo::Nada => None,
        }
    }

    fn pedir_captura(&mut self, resposta: Resposta, imagem: Imagem, buffer: WlBuffer, espera_mudar: bool, chave: Chave) {
        // memória do tamanho errado nunca é escrita
        let t = imagem.tam();
        let certo = get_dmabuf(&buffer).map(|d| (d.width() as i32, d.height() as i32) == (t.w, t.h))
            .or_else(|_| smithay::wayland::shm::with_buffer_contents(&buffer, |_, _, d| (d.width, d.height) == (t.w, t.h))).unwrap_or(false);
        if !certo {
            return match &resposta { Resposta::Ext(q) => q.failed(eq::FailureReason::BufferConstraints), r => r.falhou() }
        }
        let visto = espera_mudar && self.capturas.rastros.iter().any(|r| r.quadro == self.capturas.quadro && r.chave == chave && r.imagem == imagem);
        if !visto { self.sujo = true }
        if let Alvo::Janela(id) = imagem.alvo { self.animar_escondida(id) }
        self.capturas.pedidos.push(Pedido { resposta, imagem, buffer, espera_mudar, chave });
        self.marcar_repeticao();
    }

    /// O pipewire reinicia o fluxo quando alguém entra e joga fora a imagem que já tinha: com a tela
    /// parada, quem assiste ficaria no escuro. A última imagem vai mais uma vez, e só uma.
    fn marcar_repeticao(&mut self) {
        let falta = self.capturas.pedidos.iter().any(|p| p.espera_mudar && self.capturas.rastros.iter().any(|r| !r.repetido && r.chave == p.chave && r.imagem == p.imagem));
        if !falta || std::mem::replace(&mut self.capturas.relogio, true) { return }
        let _ = self.laco.insert_source(Timer::from_duration(PAUSA), |_, _, e| {
            e.capturas.relogio = false;
            let c = &mut e.capturas;
            for p in &mut c.pedidos {
                let Some(r) = c.rastros.iter_mut().find(|r| !r.repetido && r.entregue.elapsed() >= PAUSA && r.chave == p.chave && r.imagem == p.imagem) else { continue };
                (r.repetido, p.espera_mudar) = (true, false);
                e.sujo = true;
            }
            e.marcar_repeticao();
            TimeoutAction::Drop
        });
    }

    /// Janela minimizada ou em outra área não recebe quadros da tela; enquanto alguém a captura,
    /// é a captura que dá o ritmo.
    fn animar_escondida(&self, id: u64) {
        let Some(j) = self.jans.get(&id).filter(|j| !self.visivel(j)) else { return };
        let Some(o) = self.mon_da_janela(j).map(|m| m.output.clone()) else { return };
        j.window.send_frame(&o, self.relogio.now(), None, |_, _| Some(o.clone()));
    }

    pub fn atender_capturas(&mut self) {
        self.capturas.quadro += 1;
        self.rever_sessoes();
        if self.capturas.pedidos.is_empty() { return }
        for p in std::mem::take(&mut self.capturas.pedidos) {
            if !p.resposta.vivo() { continue }
            // com a tela bloqueada nenhuma janela aparece em captura: espera desbloquear
            if self.trava.ativa && matches!(p.imagem.alvo, Alvo::Janela(_)) { self.capturas.pedidos.push(p); continue }
            if self.tam_do_alvo(&p.imagem.alvo).is_none() || !p.buffer.is_alive() { p.resposta.falhou(); continue }
            match self.copiar(&p) {
                Ok(Some((dano, cerca))) => self.entregar(p, dano, cerca),
                // nada mudou: continua esperando
                Ok(None) => { self.capturas.pedidos.push(p); self.marcar_repeticao() }
                Err(e) => { tracing::debug!("captura: {e}"); p.resposta.falhou() }
            }
        }
        let (agora, vivos) = (Instant::now(), &self.capturas.pedidos);
        self.capturas.rastros.retain(|r| agora.duration_since(r.uso) < Duration::from_secs(10) || vivos.iter().any(|p| p.chave == r.chave));
    }

    /// Só avisa quando a placa terminou de desenhar, sem parar o compositor para esperar.
    fn entregar(&mut self, p: Pedido, dano: Vec<R>, cerca: Option<OwnedFd>) {
        let t = Duration::from(self.relogio.now());
        let Some(fd) = cerca else { return p.resposta.pronto(&dano, t) };
        let r = std::rc::Rc::new(p.resposta);
        let r2 = r.clone();
        let posto = self.laco.insert_source(Generic::new(fd, Interest::READ, Mode::OneShot), move |_, _, _| {
            if r2.vivo() { r2.pronto(&dano, t) }
            Ok(PostAction::Remove)
        });
        if posto.is_err() { r.falhou() }
    }

    fn copiar(&mut self, p: &Pedido) -> Res<Option<(Vec<R>, Option<OwnedFd>)>> {
        let mut s = std::mem::replace(&mut self.saida, Saida::Nenhuma);
        let r = s.com_renderizador(|r| self.copiar_com(r, p));
        self.saida = s;
        r.ok_or("sem GPU")?
    }

    fn copiar_com(&mut self, r: &mut GlesRenderer, p: &Pedido) -> Res<Option<(Vec<R>, Option<OwnedFd>)>> {
        let im = &p.imagem;
        let (v, esc) = self.elementos_da_captura(r, im)?;
        let quadro = self.capturas.quadro;
        let i = match self.capturas.rastros.iter().position(|x| x.chave == p.chave && x.imagem == *im) {
            Some(i) => i,
            None => {
                let dano = OutputDamageTracker::new(im.regiao.size, esc, Transform::Normal);
                self.capturas.rastros.push(Rastro { chave: p.chave.clone(), imagem: im.clone(), dano, quadro, uso: Instant::now(), entregue: Instant::now(), repetido: false });
                self.capturas.rastros.len() - 1
            }
        };
        let x = &mut self.capturas.rastros[i];
        (x.quadro, x.uso) = (quadro, Instant::now());
        let mudou = x.dano.damage_output(1, &v).map_err(|e| e.to_string())?.0.cloned();
        if mudou.is_some() { x.repetido = false }
        if mudou.is_some() || !p.espera_mudar { x.entregue = Instant::now() }
        let tudo = Rectangle::from_size(im.tam());
        let dano = match mudou {
            None if p.espera_mudar => return Ok(None),
            Some(d) if im.giro == Transform::Normal && d.len() <= 4 => d,
            Some(d) if im.giro == Transform::Normal => vec![d.into_iter().reduce(|a, b| a.merge(b)).unwrap_or(tudo)],
            _ => vec![tudo],
        };
        let fundo = if matches!(im.alvo, Alvo::Janela(_)) { [0.0; 4] } else { crate::saida::FUNDO };
        // o app alterna entre várias memórias: cada cópia é inteira
        let mut pintor = OutputDamageTracker::new(im.tam(), esc, im.giro);
        if let Ok(d) = get_dmabuf(&p.buffer) {
            let mut d: Dmabuf = d.clone();
            let mut fb = r.bind(&mut d)?;
            let sinal = pintor.render_output(r, &mut fb, 0, &v, fundo)?.sync;
            let cerca = sinal.export();
            if cerca.is_none() { let _ = sinal.wait(); }
            return Ok(Some((dano, cerca)));
        }
        let t = im.tam();
        let mut tex: GlesTexture = r.create_buffer(Fourcc::Abgr8888, (t.w, t.h).into())?;
        let mut fb = r.bind(&mut tex)?;
        pintor.render_output(r, &mut fb, 0, &v, fundo)?;
        let mapa = r.copy_framebuffer(&fb, Rectangle::from_size((t.w, t.h).into()), Fourcc::Abgr8888)?;
        if !escrever(&p.buffer, r.map_texture(&mapa)?, t) { return Err("memória do app não serve".into()) }
        Ok(Some((dano, None)))
    }

    fn elementos_da_captura(&mut self, r: &mut GlesRenderer, im: &Imagem) -> Res<(Vec<RelocateRenderElement<Elem>>, f64)> {
        let mut v: Vec<Elem> = vec![];
        let (esc, desvio) = match &im.alvo {
            Alvo::Tela(o) => {
                let i = self.mons.iter().position(|m| m.output == *o).ok_or("tela sumiu")?;
                let esc = o.current_scale().fractional_scale();
                self.tapar_secretas(i, esc, &mut v);
                self.sem_vidro = !v.is_empty();
                v.extend(self.elementos(r, i, im.cursor));
                self.sem_vidro = false;
                (esc, Point::from((0, 0)) - im.regiao.loc)
            }
            Alvo::Janela(id) => {
                let j = self.jans.get(id).ok_or("janela sumiu")?;
                let (w, geo, visivel) = (j.window.clone(), j.geo, self.visivel(j));
                let esc = self.escala_da_janela(*id);
                let p = self.ponteiro.current_location();
                if im.cursor && visivel && matches!(self.alvo(p), crate::entrada::Alvo::Superficie { janela: Some(i), .. } if i == *id) {
                    if let Some(i) = self.mons.iter().position(|m| m.tela().to_f64().contains(p)) {
                        let mut c = vec![];
                        self.elementos_cursor(r, i, &mut c);
                        let de = (geo.loc - self.mons[i].tela().loc).to_f64().to_physical(esc).to_i32_round::<i32>();
                        // já no lugar certo dentro da janela
                        let c: Vec<_> = c.into_iter().map(|e| RelocateRenderElement::from_element(e, Point::from((0, 0)) - de, Relocate::Relative)).collect();
                        let mut t = c;
                        t.extend(elementos_da_janela(r, &w, esc));
                        return Ok((t, esc));
                    }
                }
                return Ok((elementos_da_janela(r, &w, esc), esc));
            }
            Alvo::Nada => return Err("nada para capturar".into()),
        };
        Ok((v.into_iter().map(|e| RelocateRenderElement::from_element(e, desvio, Relocate::Relative)).collect(), esc))
    }

    /// Janelas com a regra `no_screen_share` (gerenciadores de senha) saem pretas.
    fn tapar_secretas(&self, i: usize, esc: f64, v: &mut Vec<Elem>) {
        if self.trava.ativa { return }
        let m = &self.mons[i];
        for j in self.jans.values().filter(|j| j.sem_captura && self.visivel(j) && j.externa().overlaps(m.tela())) {
            let e = j.externa();
            let r = crate::geometria::Ret::new(e.loc - m.tela().loc, e.size).to_physical_precise_round(esc);
            v.push(SolidColorRenderElement::new(self.capturas.preto.clone(), r, CommitCounter::default(), [0.0, 0.0, 0.0, 1.0], Kind::Unspecified).into());
        }
    }

    // ── sessões do ext-image-copy-capture ──────────────────────────────────
    fn anunciar_sessao(&self, s: &Sessao, t: Size<i32, Physical>) {
        s.buffer_size(t.w as u32, t.h as u32);
        s.shm_format(Format::Argb8888);
        s.shm_format(Format::Xrgb8888);
        if let Some((no, mods)) = &self.gpu_captura {
            s.dmabuf_device(no.to_ne_bytes().to_vec());
            let m: Vec<u8> = mods.iter().flat_map(|m| m.to_ne_bytes()).collect();
            for f in [Fourcc::Xrgb8888, Fourcc::Argb8888] { s.dmabuf_format(f as u32, m.clone()) }
        }
        s.done();
    }
    /// Tela que mudou de modo, janela que mudou de tamanho ou fechou.
    fn rever_sessoes(&mut self) {
        let l = std::mem::take(&mut self.capturas.sessoes);
        self.capturas.sessoes = l.into_iter().filter(|s| {
            let Some(d) = s.data::<DadosSessao>().filter(|_| s.is_alive()) else { return false };
            let Some(t) = self.tam_do_alvo(&d.alvo) else { s.stopped(); return false };
            let mut antes = d.tam.lock().unwrap();
            if *antes == t { return true }
            *antes = t;
            self.anunciar_sessao(s, t);
            let (fora, ficam): (Vec<_>, Vec<_>) = std::mem::take(&mut self.capturas.pedidos).into_iter().partition(|p| p.chave == Chave::Sessao(s.id()));
            self.capturas.pedidos = ficam;
            for p in fora { if let Resposta::Ext(q) = p.resposta { q.failed(eq::FailureReason::BufferConstraints) } }
            true
        }).collect();
    }
    fn abrir_sessao(&mut self, novo: New<Sessao>, alvo: Alvo, cursor: bool, d: &mut DataInit<'_, Self>) {
        let t = self.tam_do_alvo(&alvo);
        let s = d.init(novo, DadosSessao { alvo, cursor, tam: Mutex::new(t.unwrap_or_default()) });
        match t { Some(t) => { self.anunciar_sessao(&s, t); self.capturas.sessoes.push(s) } None => s.stopped() }
    }

    /// O portal grava o que recebe sem desfazer o giro da tela; os outros seguem o protocolo, que
    /// manda a imagem como o monitor a mostra.
    fn cliente_portal(&self, c: &Client) -> bool {
        c.get_credentials(&self.dh).ok().and_then(|c| std::fs::read_to_string(format!("/proc/{}/comm", c.pid)).ok()).is_some_and(|n| n.starts_with("xdg-desktop-por"))
    }
}

fn elementos_da_janela(r: &mut GlesRenderer, w: &smithay::desktop::Window, esc: f64) -> Vec<RelocateRenderElement<Elem>> {
    let g = w.geometry().loc;
    let o = Point::<f64, Logical>::from((-g.x as f64, -g.y as f64)).to_physical(esc).to_i32_round();
    let v: Vec<smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement<GlesRenderer>> = w.render_elements(r, o, esc.into(), 1.0);
    v.into_iter().map(|e| RelocateRenderElement::from_element(e.into(), Point::from((0, 0)), Relocate::Relative)).collect()
}

/// RGBA da placa → ARGB do app.
fn escrever(b: &WlBuffer, px: &[u8], t: Size<i32, Physical>) -> bool {
    with_buffer_contents_mut(b, |p, tam, d| {
        let precisa = d.offset as i64 + d.stride as i64 * (d.height as i64 - 1) + d.width as i64 * 4;
        if !matches!(d.format, Format::Argb8888 | Format::Xrgb8888) || d.width != t.w || d.height != t.h
            || d.offset < 0 || d.stride < d.width * 4 || precisa > tam as i64 { return false }
        for (y, linha) in px.chunks_exact(d.width as usize * 4).take(d.height as usize).enumerate() {
            // Seguro: `precisa <= tam` garante que toda linha cabe na memória do app
            let para = unsafe { std::slice::from_raw_parts_mut(p.add(d.offset as usize + y * d.stride as usize), linha.len()) };
            for (a, b) in para.chunks_exact_mut(4).zip(linha.chunks_exact(4)) { a.copy_from_slice(&[b[2], b[1], b[0], b[3]]) }
        }
        true
    }).unwrap_or(false)
}

// ── zwlr_screencopy: telas ─────────────────────────────────────────────────

impl GlobalDispatch<Copiador, ()> for Simba {
    fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, r: New<Copiador>, _: &(), d: &mut DataInit<'_, Self>) { d.init(r, ()); }
    fn can_view(c: Client, _: &()) -> bool { liberado(&c) }
}
impl Dispatch<Copiador, ()> for Simba {
    fn request(e: &mut Self, c: &Client, _: &Copiador, r: wg::Request, _: &(), _: &DisplayHandle, d: &mut DataInit<'_, Self>) {
        let (frame, cursor, saida, pedaco) = match r {
            wg::Request::CaptureOutput { frame, overlay_cursor, output } => (frame, overlay_cursor, output, None),
            wg::Request::CaptureOutputRegion { frame, overlay_cursor, output, x, y, width, height } => (frame, overlay_cursor, output, Some((x, y, width, height))),
            _ => return,
        };
        let saida = Output::from_resource(&saida);
        let total = saida.as_ref().and_then(|o| e.tam_do_alvo(&Alvo::Tela(o.clone()))).unwrap_or_default();
        let mut regiao = Rectangle::from_size(total);
        let mut giro = Transform::Normal;
        if let Some(o) = &saida {
            if let Some((x, y, w, h)) = pedaco {
                let r = Rectangle::<i32, Logical>::new((x, y).into(), (w.max(0), h.max(0)).into());
                regiao = r.to_physical_precise_round(o.current_scale().fractional_scale()).intersection(regiao).unwrap_or_default();
            }
            let t = o.current_transform();
            if t != Transform::Normal {
                if !e.cliente_portal(c) { giro = t }
                // imagem inteira com os lados trocados: o portal marcaria "girar", e quem assiste
                // veria deitado. Duas linhas a menos e ele entende que já está em pé.
                else if pedaco.is_none() && t.transform_size(total) != total { regiao.size.h -= 2 }
            }
        }
        let imagem = Imagem { alvo: saida.map_or(Alvo::Nada, Alvo::Tela), regiao, giro, cursor: cursor != 0 };
        let t = imagem.tam();
        let q = d.init(frame, DadosQuadro { imagem, usado: Mutex::new(false) });
        if t.w <= 0 || t.h <= 0 { return q.failed() }
        q.buffer(Format::Argb8888, t.w as u32, t.h as u32, t.w as u32 * 4);
        if q.version() >= 3 { q.linux_dmabuf(Fourcc::Xrgb8888 as u32, t.w as u32, t.h as u32); q.buffer_done() }
    }
}
impl Dispatch<QuadroTela, DadosQuadro> for Simba {
    fn request(e: &mut Self, c: &Client, q: &QuadroTela, r: wq::Request, d: &DadosQuadro, _: &DisplayHandle, _: &mut DataInit<'_, Self>) {
        let (buffer, espera) = match r {
            wq::Request::Copy { buffer } => (buffer, false),
            // espera a tela mudar: gravador não gasta CPU com a tela parada
            wq::Request::CopyWithDamage { buffer } => (buffer, true),
            _ => return,
        };
        if std::mem::replace(&mut *d.usado.lock().unwrap(), true) { return q.post_error(wq::Error::AlreadyUsed, "quadro já usado") }
        e.pedir_captura(Resposta::Tela(q.clone()), d.imagem.clone(), buffer, espera, Chave::Cliente(Some(c.id())));
    }
}

// ── ext-image-copy-capture: o padrão novo (OBS e outros), telas e janelas ─────

impl ForeignToplevelListHandler for Simba { fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelListState { &mut self.capturas.lista } }
delegate_foreign_toplevel_list!(Simba);
impl Simba {
    fn janela_da_alca(&self, a: &AlcaExt) -> Option<u64> {
        let h = ForeignToplevelHandle::from_resource(a)?;
        self.capturas.alcas.iter().find(|(_, x)| x.identifier() == h.identifier()).map(|(i, _)| *i)
    }
}

impl GlobalDispatch<FonteTelas, ()> for Simba {
    fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, r: New<FonteTelas>, _: &(), d: &mut DataInit<'_, Self>) { d.init(r, ()); }
    fn can_view(c: Client, _: &()) -> bool { liberado(&c) }
}
impl Dispatch<FonteTelas, ()> for Simba {
    fn request(_: &mut Self, _: &Client, _: &FonteTelas, r: ft::Request, _: &(), _: &DisplayHandle, d: &mut DataInit<'_, Self>) {
        if let ft::Request::CreateSource { source, output } = r { d.init(source, Output::from_resource(&output).map_or(Alvo::Nada, Alvo::Tela)); }
    }
}
impl GlobalDispatch<FonteJanelas, ()> for Simba {
    fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, r: New<FonteJanelas>, _: &(), d: &mut DataInit<'_, Self>) { d.init(r, ()); }
    fn can_view(c: Client, _: &()) -> bool { liberado(&c) }
}
impl Dispatch<FonteJanelas, ()> for Simba {
    fn request(e: &mut Self, _: &Client, _: &FonteJanelas, r: fj::Request, _: &(), _: &DisplayHandle, d: &mut DataInit<'_, Self>) {
        if let fj::Request::CreateSource { source, toplevel_handle } = r { d.init(source, e.janela_da_alca(&toplevel_handle).map_or(Alvo::Nada, Alvo::Janela)); }
    }
}
impl Dispatch<Fonte, Alvo> for Simba {
    fn request(_: &mut Self, _: &Client, _: &Fonte, _: fo::Request, _: &Alvo, _: &DisplayHandle, _: &mut DataInit<'_, Self>) {}
}
impl GlobalDispatch<GerenteExt, ()> for Simba {
    fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, r: New<GerenteExt>, _: &(), d: &mut DataInit<'_, Self>) { d.init(r, ()); }
    fn can_view(c: Client, _: &()) -> bool { liberado(&c) }
}
impl Dispatch<GerenteExt, ()> for Simba {
    fn request(e: &mut Self, _: &Client, g: &GerenteExt, r: eg::Request, _: &(), _: &DisplayHandle, d: &mut DataInit<'_, Self>) {
        match r {
            eg::Request::CreateSession { session, source, options } => {
                let WEnum::Value(o) = options else { return g.post_error(eg::Error::InvalidOption, "opção desconhecida") };
                let alvo = source.data::<Alvo>().cloned().unwrap_or(Alvo::Nada);
                e.abrir_sessao(session, alvo, o.contains(eg::Options::PaintCursors), d);
            }
            // cursor em separado: aceito, mas a sessão dele já nasce encerrada
            eg::Request::CreatePointerCursorSession { session, .. } => { d.init(session, ()); }
            _ => {}
        }
    }
}
impl Dispatch<SessaoCursor, ()> for Simba {
    fn request(e: &mut Self, _: &Client, _: &SessaoCursor, r: cs::Request, _: &(), _: &DisplayHandle, d: &mut DataInit<'_, Self>) {
        if let cs::Request::GetCaptureSession { session } = r { e.abrir_sessao(session, Alvo::Nada, false, d) }
    }
}
impl Dispatch<Sessao, DadosSessao> for Simba {
    fn request(_: &mut Self, _: &Client, s: &Sessao, r: es::Request, _: &DadosSessao, _: &DisplayHandle, d: &mut DataInit<'_, Self>) {
        if let es::Request::CreateFrame { frame } = r { d.init(frame, DadosQuadroExt { sessao: s.clone(), buffer: Mutex::default(), usado: Mutex::new(false) }); }
    }
    fn destroyed(e: &mut Self, _: ClientId, s: &Sessao, _: &DadosSessao) { e.capturas.sessoes.retain(|x| x != s) }
}
impl Dispatch<QuadroExt, DadosQuadroExt> for Simba {
    fn request(e: &mut Self, _: &Client, q: &QuadroExt, r: eq::Request, d: &DadosQuadroExt, _: &DisplayHandle, _: &mut DataInit<'_, Self>) {
        match r {
            eq::Request::AttachBuffer { buffer } => *d.buffer.lock().unwrap() = Some(buffer),
            eq::Request::Capture => {
                if std::mem::replace(&mut *d.usado.lock().unwrap(), true) { return q.post_error(eq::Error::AlreadyCaptured, "quadro já usado") }
                let Some(b) = d.buffer.lock().unwrap().take() else { return q.post_error(eq::Error::NoBuffer, "sem memória") };
                let s = d.sessao.data::<DadosSessao>().filter(|_| d.sessao.is_alive() && e.capturas.sessoes.contains(&d.sessao));
                let Some(s) = s else { return q.failed(eq::FailureReason::Stopped) };
                let t = *s.tam.lock().unwrap();
                let im = Imagem { alvo: s.alvo.clone(), regiao: Rectangle::from_size(t), giro: Transform::Normal, cursor: s.cursor };
                e.pedir_captura(Resposta::Ext(q.clone()), im, b, true, Chave::Sessao(d.sessao.id()));
            }
            _ => {}
        }
    }
}
