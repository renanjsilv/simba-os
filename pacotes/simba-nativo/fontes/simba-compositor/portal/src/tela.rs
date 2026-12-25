//! Uma transmissão: o compositor desenha direto na memória que o PipeWire entrega ao app.
//! Memória da placa de vídeo quando o app aceita (nada é copiado), memória comum quando não.

use crate::{sessao::{Escolha, Res}, wl::{Cena, Memoria, Resposta, LADRILHO}};
use pipewire as pw;
use pw::{
    spa::{
        self,
        param::{format::{FormatProperties, MediaSubtype, MediaType}, video::{VideoFormat, VideoInfoRaw}, ParamType},
        pod::{ChoiceValue, Object, Pod, Property, PropertyFlags, Value},
        sys as spa_sys,
        utils::{Choice, ChoiceEnum, ChoiceFlags, Direction, Fraction, Id, Rectangle, SpaTypes},
    },
    stream::{StreamFlags, StreamState},
    sys as pw_sys,
};
use std::{cell::{Cell, RefCell}, collections::HashMap, rc::Rc, sync::mpsc, time::{Duration, Instant}};

/// O que o app escolheu receber.
#[derive(Clone, Copy, PartialEq)]
struct Trato { tam: (u32, u32), /** disposição na memória da placa; `None` = memória comum */ placa: Option<u64>, intervalo: Duration }

#[derive(Default)]
struct Estado {
    trato: Option<Trato>,
    /// O trato mudou: falta dizer quais memórias queremos.
    responder: bool,
    no_ar: bool,
    recomecar: bool,
    mems: HashMap<usize, Memoria>,
    falhou: Option<String>,
}

pub struct Transmissao { pub no: u32, pub tam: (i32, i32), pub lugar: (i32, i32), /** oferece a disposição que a placa Intel converte direto */ pub ladrilho: bool, parar: pw::channel::Sender<()> }
impl Transmissao { pub fn parar(&self) { let _ = self.parar.send(()); } }

/// Abre a transmissão numa linha própria. `fim` roda quando ela acaba (janela fechada, app saiu, erro).
pub fn abrir(e: Escolha, cursor: bool, fim: impl FnOnce() + Send + 'static) -> Res<Transmissao> {
    let (tx, rx) = mpsc::channel();
    let (parar, parada) = pw::channel::channel::<()>();
    std::thread::Builder::new().name("transmissao".into()).spawn(move || {
        let t2 = tx.clone();
        if let Err(e) = rodar(e, cursor, parada, move |no, tam, lugar, ladrilho| { let _ = tx.send(Ok((no, tam, lugar, ladrilho))); }) {
            eprintln!("simba-portal: transmissão: {e}");
            let _ = t2.send(Err(e.to_string()));
        }
        fim();
    })?;
    let (no, tam, lugar, ladrilho) = rx.recv_timeout(Duration::from_secs(8)).map_err(|_| "a transmissão não começou")??;
    Ok(Transmissao { no, tam, lugar, ladrilho, parar })
}

fn prop(k: u32, value: Value) -> Property { Property { key: k, flags: PropertyFlags::empty(), value } }
fn bytes(o: Object) -> Vec<u8> {
    spa::pod::serialize::PodSerializer::serialize(std::io::Cursor::new(vec![]), &Value::Object(o)).expect("pod").0.into_inner()
}
fn formato(tam: (u32, u32), placa: Option<u64>) -> Vec<u8> {
    let mut p = vec![
        prop(FormatProperties::MediaType.as_raw(), Value::Id(Id(MediaType::Video.as_raw()))),
        prop(FormatProperties::MediaSubtype.as_raw(), Value::Id(Id(MediaSubtype::Raw.as_raw()))),
        prop(FormatProperties::VideoFormat.as_raw(), Value::Id(Id(if placa == Some(LADRILHO) { VideoFormat::BGRA } else { VideoFormat::BGRx }.as_raw()))),
    ];
    // uma disposição por oferta: quem pede escolhe a oferta, e não há o que negociar
    if let Some(m) = placa { p.push(Property { key: FormatProperties::VideoModifier.as_raw(), flags: PropertyFlags::MANDATORY, value: Value::Long(m as i64) }) }
    let (zero, max) = (Fraction { num: 0, denom: 1 }, Fraction { num: 60, denom: 1 });
    p.extend([
        prop(FormatProperties::VideoSize.as_raw(), Value::Rectangle(Rectangle { width: tam.0, height: tam.1 })),
        prop(FormatProperties::VideoFramerate.as_raw(), Value::Fraction(zero)),
        prop(FormatProperties::VideoMaxFramerate.as_raw(), Value::Choice(ChoiceValue::Fraction(Choice(ChoiceFlags::empty(), ChoiceEnum::Range { default: max, min: Fraction { num: 1, denom: 1 }, max: Fraction { num: 240, denom: 1 } })))),
    ]);
    bytes(Object { type_: SpaTypes::ObjectParamFormat.as_raw(), id: ParamType::EnumFormat.as_raw(), properties: p })
}
fn memorias(t: &Trato, linha: u32) -> [Vec<u8>; 2] {
    let tipo = if t.placa.is_some() { spa_sys::SPA_DATA_DmaBuf } else { spa_sys::SPA_DATA_MemFd };
    let int = |k, v| prop(k, Value::Int(v));
    let b = Object { type_: SpaTypes::ObjectParamBuffers.as_raw(), id: ParamType::Buffers.as_raw(), properties: vec![
        prop(spa_sys::SPA_PARAM_BUFFERS_buffers, Value::Choice(ChoiceValue::Int(Choice(ChoiceFlags::empty(), ChoiceEnum::Range { default: 4, min: 2, max: 8 })))),
        int(spa_sys::SPA_PARAM_BUFFERS_blocks, 1),
        int(spa_sys::SPA_PARAM_BUFFERS_size, (linha * t.tam.1) as i32),
        int(spa_sys::SPA_PARAM_BUFFERS_stride, linha as i32),
        prop(spa_sys::SPA_PARAM_BUFFERS_dataType, Value::Choice(ChoiceValue::Int(Choice(ChoiceFlags::empty(), ChoiceEnum::Flags { default: 1 << tipo, flags: vec![] })))),
    ] };
    let m = Object { type_: SpaTypes::ObjectParamMeta.as_raw(), id: ParamType::Meta.as_raw(), properties: vec![
        prop(spa_sys::SPA_PARAM_META_type, Value::Id(Id(spa_sys::SPA_META_Header))),
        int(spa_sys::SPA_PARAM_META_size, std::mem::size_of::<spa_sys::spa_meta_header>() as i32),
    ] };
    [bytes(b), bytes(m)]
}

fn rodar(e: Escolha, cursor: bool, parada: pw::channel::Receiver<()>, pronto: impl FnOnce(u32, (i32, i32), (i32, i32), bool)) -> Res<()> {
    let (mut cena, mut fila) = Cena::abrir(e, cursor)?;
    let laco = pw::main_loop::MainLoopRc::new(None)?;
    let sair = Rc::new(Cell::new(false));
    let s2 = sair.clone();
    let _p = parada.attach(laco.loop_(), move |_| s2.set(true));
    // só para acordar o laço quando o compositor responde; a leitura é feita embaixo
    let fd = fila.descritor();
    let _w = laco.loop_().add_io(fd, spa::support::system::IoFlags::IN, |_| {});
    let ctx = pw::context::ContextRc::new(&laco, None)?;
    let core = ctx.connect_rc(None)?;
    let est = Rc::new(RefCell::new(Estado::default()));
    let caiu = est.clone();
    let _c = core.add_listener_local().error(move |id, _, r, m| if id == 0 { if let Ok(mut e) = caiu.try_borrow_mut() { e.falhou = Some(format!("pipewire: {m} ({r})")) } }).register();
    let fluxo = pw::stream::StreamRc::new(core.clone(), "simba-portal", pw::properties::properties! {
        *pw::keys::MEDIA_CLASS => "Video/Source", *pw::keys::MEDIA_ROLE => "Screen", *pw::keys::NODE_NAME => "simba-tela",
    })?;
    let fabrica = Rc::new(cena.fabrica());
    let f2 = fabrica.clone();
    let (a, b, c, d) = (est.clone(), est.clone(), est.clone(), est.clone());
    let _l = fluxo.add_local_listener::<()>()
        .state_changed(move |_, _, _, novo| {
            let mut e = a.borrow_mut();
            let no_ar = matches!(novo, StreamState::Streaming);
            // quem acabou de chegar precisa de um quadro já, mesmo com a tela parada
            e.recomecar |= no_ar && !e.no_ar;
            e.no_ar = no_ar;
            if let StreamState::Error(m) = novo { e.falhou = Some(m) }
        })
        .param_changed(move |_, _, id, p| {
            let Some(p) = p.filter(|_| id == ParamType::Format.as_raw()) else { return };
            let mut i = VideoInfoRaw::new();
            if i.parse(p).is_err() { return }
            let placa = p.as_object().is_ok_and(|o| o.find_prop(Id(FormatProperties::VideoModifier.as_raw())).is_some()).then(|| i.modifier());
            let q = i.max_framerate();
            let mut e = b.borrow_mut();
            e.trato = Some(Trato { tam: (i.size().width, i.size().height), placa, intervalo: if q.num > 0 { Duration::from_secs_f64(q.denom as f64 / q.num as f64) } else { Duration::ZERO } });
            e.responder = true;
        })
        .add_buffer(move |_, _, b| {
            let mut e = c.borrow_mut();
            let Some(t) = e.trato else { return };
            let r = f2.criar(t.tam, t.placa).map(|m| {
                // Seguro: o PipeWire entrega aqui um buffer vivo, com um bloco, à espera de memória
                unsafe {
                    let x = &mut *(*(*b).buffer).datas;
                    x.type_ = if t.placa.is_some() { spa_sys::SPA_DATA_DmaBuf } else { spa_sys::SPA_DATA_MemFd };
                    x.flags = spa_sys::SPA_DATA_FLAG_READWRITE;
                    x.fd = m.fd() as i64;
                    x.mapoffset = 0;
                    x.maxsize = m.bytes;
                    x.data = std::ptr::null_mut();
                    (*x.chunk).offset = 0;
                    (*x.chunk).stride = m.linha as i32;
                    (*x.chunk).size = 0;
                }
                m
            });
            match r { Ok(m) => { e.mems.insert(b as usize, m); } Err(x) => e.falhou = Some(format!("memória: {x}")) }
        })
        .remove_buffer(move |_, _, b| { d.borrow_mut().mems.remove(&(b as usize)); })
        .register()?;

    let oferecer = |tam: (u32, u32), so_comum: bool| {
        let mut v = vec![];
        if fabrica.tem_placa() && !so_comum {
            v.push(formato(tam, Some(0)));          // linear: todo app sabe ler
            // a que o conversor de vídeo da Intel lê: o Simba Remoto codifica sem passar pela CPU
            if fabrica.tem_ladrilho(tam) { v.push(formato(tam, Some(LADRILHO))) }
        }
        v.push(formato(tam, None));
        v
    };
    let mut tam = cena.tam;
    let of = oferecer(tam, false);
    let mut ps: Vec<&Pod> = of.iter().map(|b| Pod::from_bytes(b).unwrap()).collect();
    fluxo.connect(Direction::Output, None, StreamFlags::DRIVER | StreamFlags::ALLOC_BUFFERS, &mut ps)?;

    let mut pronto = Some(pronto);
    // o buffer que já é nosso: esperando a vez ou sendo desenhado
    let (mut nosso, mut voando): (Option<usize>, bool) = (None, false);
    let (mut vez, mut seq) = (Instant::now() - Duration::from_secs(1), 0u64);
    let mut espera = Duration::from_secs(5);
    loop {
        fila.enviar()?;
        laco.loop_().iterate(espera);
        fila.receber(&mut cena)?;
        if sair.get() { break }
        if let Some(e) = est.borrow_mut().falhou.take() { return Err(e.into()) }
        if cena.acabou { break }
        espera = Duration::from_secs(5);
        if pronto.is_some() && fluxo.node_id() != u32::MAX && !matches!(fluxo.state(), StreamState::Connecting | StreamState::Unconnected) {
            pronto.take().unwrap()(fluxo.node_id(), (tam.0 as i32, tam.1 as i32), cena.lugar, fabrica.tem_placa() && fabrica.tem_ladrilho(tam));
        }
        // janela mudou de tamanho: propõe de novo
        if cena.tam != tam && cena.tam.0 > 0 {
            tam = cena.tam;
            let of = oferecer(tam, false);
            fluxo.update_params(&mut of.iter().map(|b| Pod::from_bytes(b).unwrap()).collect::<Vec<_>>())?;
        }
        let responder = std::mem::take(&mut est.borrow_mut().responder);
        if responder {
            let t = est.borrow().trato.unwrap();
            let linha = fabrica.linha(t.tam, t.placa)?;
            let p = memorias(&t, linha);
            fluxo.update_params(&mut p.iter().map(|b| Pod::from_bytes(b).unwrap()).collect::<Vec<_>>())?;
        }
        // memória retirada enquanto era nossa
        if nosso.is_some_and(|b| !est.borrow().mems.contains_key(&b)) { nosso = None; voando = false; cena.largar() }
        if std::mem::take(&mut est.borrow_mut().recomecar) { cena.recomecar(); voando = false }
        if voando {
            match cena.resposta.take() {
                Some(Resposta::Pronto) => {
                    voando = false;
                    let b = nosso.take().unwrap() as *mut pw_sys::pw_buffer;
                    seq += 1;
                    let t = est.borrow().trato.unwrap();
                    // Seguro: o buffer ainda está em `mems`, logo continua vivo e fora da fila
                    unsafe {
                        let bb = (*b).buffer;
                        let x = &mut *(*bb).datas;
                        (*x.chunk).size = (*x.chunk).stride as u32 * t.tam.1;
                        for i in 0..(*bb).n_metas {
                            let m = &*(*bb).metas.add(i as usize);
                            if m.type_ == spa_sys::SPA_META_Header && m.size as usize >= std::mem::size_of::<spa_sys::spa_meta_header>() {
                                let h = &mut *(m.data as *mut spa_sys::spa_meta_header);
                                (h.pts, h.flags, h.seq, h.dts_offset) = (agora(), 0, seq, 0);
                            }
                        }
                        fluxo.queue_raw_buffer(b);
                    }
                    vez = (vez + t.intervalo).max(Instant::now() - FOLGA);
                }
                // tamanho mudou ou a janela ainda não tem imagem: tenta de novo com a mesma memória
                Some(Resposta::Falhou) => { voando = false; espera = Duration::from_millis(30); continue }
                None => {}
            }
        }
        let e = est.borrow();
        let Some(t) = e.trato.filter(|t| e.no_ar && !voando && t.tam == cena.tam) else { continue };
        // a imagem fica pronta uns 7 ms depois do desenho da tela, e o pedido seguinte precisa chegar antes
        // do próximo desenho: esperar o intervalo a partir da resposta perdia um quadro sim, um não. A
        // média pedida pelo app é mantida pela conta em `vez`.
        let falta = (vez + t.intervalo).saturating_duration_since(Instant::now() + FOLGA);
        if falta > Duration::from_millis(1) { espera = falta; continue }
        drop(e);
        if nosso.is_none() {
            let b = unsafe { fluxo.dequeue_raw_buffer() };
            // o app ainda está com todos: volta daqui a pouco
            if b.is_null() { espera = Duration::from_millis(6); continue }
            nosso = Some(b as usize);
        }
        let e = est.borrow();
        let Some(m) = nosso.and_then(|b| e.mems.get(&b)) else { continue };
        cena.capturar(m);
        voando = true;
    }
    let _ = fluxo.disconnect();
    Ok(())
}

/// Quanto antes da hora o quadro seguinte pode ser pedido.
const FOLGA: Duration = Duration::from_millis(14);

fn agora() -> i64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    t.tv_sec * 1_000_000_000 + t.tv_nsec
}
