//! `simba-capturar`: fotografa a tela, uma área ou um monitor em PNG ou PPM. A barra usa a mesma foto por dentro.
//! `simba-capturar [-g "X,Y LxA"] [-o tela] [-s escala] [-t png|ppm] [-l 0-9] [-c] [arquivo|-]`

use smithay_client_toolkit::{
    delegate_dispatch2, delegate_registry,
    dispatch2::Dispatch2,
    output::{OutputHandler, OutputState},
    reexports::{
        calloop::EventLoop,
        calloop_wayland_source::WaylandSource,
        client::{globals::registry_queue_init, protocol::{wl_output::{Transform, WlOutput}, wl_shm::Format}, Connection, QueueHandle},
        protocols_wlr::screencopy::v1::client::{zwlr_screencopy_frame_v1::{self as quadro, ZwlrScreencopyFrameV1 as Quadro}, zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1 as Copiador},
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    shm::{slot::{Buffer, SlotPool}, Shm, ShmHandler},
};
use std::{io::Write, time::{Duration, Instant}};
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform as Forma};

/// x, y, largura e altura no espaço de todas as telas.
pub type Area = (i32, i32, i32, i32);
#[derive(Default)]
pub struct Pedido { pub area: Option<Area>, pub tela: Option<String>, pub escala: Option<f32>, pub cursor: bool }

struct Parte { quadro: Quadro, area: Area, giro: Transform, mem: Option<(SlotPool, Buffer, u32, u32)>, foto: Option<Pixmap>, fim: bool }
struct Fotos { registro: RegistryState, saidas: OutputState, shm: Shm, partes: Vec<Parte> }
struct Vez(usize);

/// "X,Y LxA", o formato do `simba-marcar`.
pub fn ler_area(s: &str) -> Option<Area> {
    let (p, t) = s.trim().split_once(' ')?;
    let ((x, y), (w, h)) = (p.split_once(',')?, t.split_whitespace().next()?.split_once('x')?);
    let n = |s: &str| s.trim().parse::<f32>().ok().map(|v| v.round() as i32);
    Some((n(x)?, n(y)?, n(w)?, n(h)?)).filter(|a| a.2 > 0 && a.3 > 0)
}
fn cruzar(a: Area, b: Area) -> Option<Area> {
    let (x, y) = (a.0.max(b.0), a.1.max(b.1));
    let (w, h) = ((a.0 + a.2).min(b.0 + b.2) - x, (a.1 + a.3).min(b.1 + b.3) - y);
    (w > 0 && h > 0).then_some((x, y, w, h))
}
/// BGRA deitado como o painel → RGBA em pé como a pessoa vê.
fn endireitar(px: &[u8], w: u32, h: u32, g: Transform) -> Option<Pixmap> {
    if px.len() < (w * h * 4) as usize { return None }
    let trocado = matches!(g, Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270);
    let (tw, th) = if trocado { (h, w) } else { (w, h) };
    let mut r = Pixmap::new(tw, th)?;
    for (i, d) in r.data_mut().chunks_exact_mut(4).enumerate() {
        let (x, y) = (i as u32 % tw, i as u32 / tw);
        let (sx, sy) = match g {
            Transform::_90 => (y, h - 1 - x),
            Transform::_180 => (w - 1 - x, h - 1 - y),
            Transform::_270 => (w - 1 - y, x),
            Transform::Flipped => (w - 1 - x, y),
            Transform::Flipped90 => (y, x),
            Transform::Flipped180 => (x, h - 1 - y),
            Transform::Flipped270 => (w - 1 - y, h - 1 - x),
            _ => (x, y),
        };
        let s = ((sy * w + sx) * 4) as usize;
        d.copy_from_slice(&[px[s + 2], px[s + 1], px[s], 255]);
    }
    Some(r)
}
/// Reduz pela média de tudo que cada ponto novo cobre: letra pequena continua legível.
pub fn reduzir(p: &Pixmap, tw: u32, th: u32) -> Option<Pixmap> {
    let (w, h, d) = (p.width() as usize, p.height() as usize, p.data());
    let mut r = Pixmap::new(tw, th)?;
    let faixa = |i: usize, de: usize, para: u32| { let a = i * de / para as usize; (a, ((i + 1) * de).div_ceil(para as usize).clamp(a + 1, de)) };
    for (i, q) in r.data_mut().chunks_exact_mut(4).enumerate() {
        let ((x0, x1), (y0, y1)) = (faixa(i % tw as usize, w, tw), faixa(i / tw as usize, h, th));
        let (mut s, n) = ([0u64; 3], ((x1 - x0) * (y1 - y0)) as u64);
        for y in y0..y1 { for c in d[(y * w + x0) * 4..(y * w + x1) * 4].chunks_exact(4) { for k in 0..3 { s[k] += c[k] as u64 } } }
        q.copy_from_slice(&[(s[0] / n) as u8, (s[1] / n) as u8, (s[2] / n) as u8, 255]);
    }
    Some(r)
}
fn no_tamanho(p: Pixmap, w: u32, h: u32) -> Option<Pixmap> {
    // um ponto de diferença é só arredondamento de escala quebrada: não vale borrar a foto
    if p.width().abs_diff(w) <= 1 && p.height().abs_diff(h) <= 1 { return Some(p) }
    if w <= p.width() && h <= p.height() { return reduzir(&p, w, h) }
    let mut r = Pixmap::new(w, h)?;
    let t = Forma::from_scale(w as f32 / p.width() as f32, h as f32 / p.height() as f32);
    r.draw_pixmap(0, 0, p.as_ref(), &PixmapPaint { quality: FilterQuality::Bicubic, ..Default::default() }, t, None);
    Some(r)
}

pub fn fotografar(p: &Pedido) -> Result<Pixmap, String> {
    let e = |e: &dyn std::fmt::Display| e.to_string();
    let con = Connection::connect_to_env().map_err(|x| e(&x))?;
    let (globais, fila) = registry_queue_init::<Fotos>(&con).map_err(|x| e(&x))?;
    let qh = fila.handle();
    let mut laco: EventLoop<Fotos> = EventLoop::try_new().map_err(|x| e(&x))?;
    let mut f = Fotos { registro: RegistryState::new(&globais), saidas: OutputState::new(&globais, &qh), shm: Shm::bind(&globais, &qh).map_err(|x| e(&x))?, partes: vec![] };
    let copiador: Copiador = globais.bind(&qh, 1..=1, crate::escala::Mudo).map_err(|_| "o compositor não deixa fotografar a tela".to_string())?;
    WaylandSource::new(con, fila).insert(laco.handle()).map_err(|x| e(&x))?;
    let prazo = Instant::now() + Duration::from_secs(8);
    let mut esperar = |f: &mut Fotos, pronto: &dyn Fn(&Fotos) -> bool| loop {
        if pronto(f) { return Ok(()) }
        let falta = prazo.saturating_duration_since(Instant::now());
        if falta.is_zero() { return Err("a tela não respondeu a tempo".to_string()) }
        laco.dispatch(Some(falta), f).map_err(|x| x.to_string())?;
    };
    esperar(&mut f, &|f| f.saidas.outputs().next().is_some() && f.saidas.outputs().all(|o| f.saidas.info(&o).is_some_and(|i| i.logical_size.is_some_and(|t| t.0 > 0))))?;

    let telas: Vec<_> = f.saidas.outputs().filter_map(|o| { let i = f.saidas.info(&o)?; let ((x, y), (w, h)) = (i.logical_position?, i.logical_size?); Some((o, i.name.unwrap_or_default(), (x, y, w, h), i.transform, i.modes.iter().find(|m| m.current).map(|m| m.dimensions))) }).collect();
    let mut total = p.area;
    if let Some(n) = &p.tela { total = Some(telas.iter().find(|t| t.1 == *n).ok_or(format!("não há tela chamada {n}"))?.2) }
    let total = total.or_else(|| telas.iter().map(|t| t.2).reduce(|a, b| { let (x, y) = (a.0.min(b.0), a.1.min(b.1)); (x, y, (a.0 + a.2).max(b.0 + b.2) - x, (a.1 + a.3).max(b.1 + b.3) - y) })).ok_or("nenhuma tela ligada")?;
    let mut maior = 0.0f32;
    for (o, nome, tela, giro, modo) in &telas {
        if p.tela.as_ref().is_some_and(|n| n != nome) { continue }
        let Some(a) = cruzar(total, *tela) else { continue };
        let deitada = matches!(giro, Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270);
        maior = maior.max(modo.map_or(1.0, |(w, h)| if deitada { h } else { w } as f32 / tela.2 as f32));
        let (v, c) = (Vez(f.partes.len()), p.cursor as i32);
        let quadro = if a == *tela { copiador.capture_output(c, o, &qh, v) } else { copiador.capture_output_region(c, o, a.0 - tela.0, a.1 - tela.1, a.2, a.3, &qh, v) };
        f.partes.push(Parte { quadro, area: a, giro: *giro, mem: None, foto: None, fim: false });
    }
    if f.partes.is_empty() { return Err("a área está fora das telas".into()) }
    esperar(&mut f, &|f| f.partes.iter().all(|p| p.fim))?;

    let esc = p.escala.unwrap_or(maior);
    let px = |v: i32| (v as f32 * esc).round().max(0.0) as u32;
    let (w, h) = (px(total.2).max(1), px(total.3).max(1));
    if w > 32768 || h > 32768 { return Err("a foto ficaria grande demais".into()) }
    let mut prontas = vec![];
    for q in &mut f.partes { prontas.push((q.area, q.foto.take().ok_or("o compositor não entregou a foto")?)) }
    // uma tela só: a foto já é o resultado, sem outra cópia
    if let [(a, _)] = prontas[..] { if a == total { let f = no_tamanho(prontas.pop().unwrap().1, w, h).ok_or("sem memória")?; return Ok(f) } }
    let mut r = Pixmap::new(w, h).ok_or("sem memória")?;
    for (a, f) in prontas {
        let f = no_tamanho(f, px(a.2).max(1), px(a.3).max(1)).ok_or("sem memória")?;
        r.draw_pixmap(px(a.0 - total.0) as i32, px(a.1 - total.1) as i32, f.as_ref(), &PixmapPaint::default(), Forma::identity(), None);
    }
    Ok(r)
}
/// Foto de um monitor, para as telas da própria barra.
pub fn tela(nome: &str, escala: Option<f32>) -> Option<Pixmap> { fotografar(&Pedido { tela: Some(nome.into()), escala, ..Default::default() }).ok() }

impl Dispatch2<Quadro, Fotos> for Vez {
    fn event(&self, f: &mut Fotos, q: &Quadro, e: quadro::Event, _: &Connection, _: &QueueHandle<Fotos>) {
        let Some(p) = f.partes.get_mut(self.0) else { return };
        match e {
            quadro::Event::Buffer { format, width: w, height: h, stride } => {
                let t = format.into_result().ok().filter(|t| matches!(t, Format::Argb8888 | Format::Xrgb8888) && w > 0 && h > 0 && stride == w * 4);
                p.mem = t.and_then(|t| { let mut m = SlotPool::new((stride * h) as usize, &f.shm).ok()?; let b = m.create_buffer(w as i32, h as i32, stride as i32, t).ok()?.0; Some((m, b, w, h)) });
                match &p.mem { Some(m) => q.copy(m.1.wl_buffer()), None => p.fim = true }
            }
            quadro::Event::Ready { .. } => {
                p.foto = p.mem.take().and_then(|(mut m, b, w, h)| endireitar(b.canvas(&mut m)?, w, h, p.giro));
                p.fim = true;
            }
            quadro::Event::Failed => p.fim = true,
            _ => {}
        }
        if p.fim { p.quadro.destroy() }
    }
}
impl OutputHandler for Fotos {
    fn output_state(&mut self) -> &mut OutputState { &mut self.saidas }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
}
impl ShmHandler for Fotos { fn shm_state(&mut self) -> &mut Shm { &mut self.shm } }
impl ProvidesRegistryState for Fotos { fn registry(&mut self) -> &mut RegistryState { &mut self.registro } registry_handlers![OutputState]; }
delegate_registry!(Fotos);
delegate_dispatch2!(Fotos);

fn gravar(p: &Pixmap, ppm: bool, nivel: Option<u8>, mut s: impl Write) -> std::io::Result<()> {
    let rgb: Vec<u8> = p.data().chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect();
    if ppm { write!(s, "P6\n{} {}\n255\n", p.width(), p.height())?; s.write_all(&rgb)?; return s.flush() }
    let mut e = png::Encoder::new(s, p.width(), p.height());
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(match nivel { Some(0..=3) => png::Compression::Fast, Some(7..) => png::Compression::Best, _ => png::Compression::Default });
    if nivel == Some(0) { e.set_filter(png::FilterType::NoFilter) } else { e.set_adaptive_filter(png::AdaptiveFilterType::Adaptive) }
    let mut w = e.write_header()?;
    w.write_image_data(&rgb)?;
    w.finish()?;
    Ok(())
}
const USO: &str = "uso: simba-capturar [-g \"X,Y LxA\"] [-o tela] [-s escala] [-t png|ppm] [-l 0-9] [-c] [arquivo|-]";
pub fn rodar(a: &[String]) -> i32 {
    match tentar(a) { Ok(()) => 0, Err(e) => { eprintln!("simba-capturar: {e}"); 1 } }
}
fn tentar(a: &[String]) -> Result<(), String> {
    let (mut p, mut ppm, mut nivel, mut arq) = (Pedido::default(), false, None, None);
    let mut i = a.iter();
    while let Some(o) = i.next() {
        let mut valor = || i.next().cloned().ok_or(USO);
        match o.as_str() {
            "-g" => { let mut v = valor()?; if v == "-" { v.clear(); std::io::stdin().read_line(&mut v).map_err(|e| e.to_string())?; } p.area = Some(ler_area(&v).ok_or(format!("área inválida: {v}"))?) }
            "-o" => p.tela = Some(valor()?),
            "-s" => p.escala = Some(valor()?.parse().ok().filter(|e| *e > 0.0 && *e <= 16.0).ok_or("escala inválida")?),
            "-t" => ppm = match valor()?.as_str() { "png" => false, "ppm" => true, t => return Err(format!("tipo desconhecido: {t}")) },
            "-l" => nivel = Some(valor()?.parse().map_err(|_| USO)?),
            "-c" => p.cursor = true,
            "-h" | "--help" => { println!("{USO}"); return Ok(()) }
            _ if arq.is_none() && (o == "-" || !o.starts_with('-')) => arq = Some(o.clone()),
            _ => return Err(USO.into()),
        }
    }
    let f = fotografar(&p)?;
    let arq = arq.unwrap_or_else(|| {
        let d = crate::dados::agora();
        let pasta = std::env::var("XDG_PICTURES_DIR").unwrap_or(".".into());
        format!("{pasta}/{:04}{:02}{:02}_{:02}h{:02}m{:02}s.{}", d.tm_year + 1900, d.tm_mon + 1, d.tm_mday, d.tm_hour, d.tm_min, d.tm_sec, if ppm { "ppm" } else { "png" })
    });
    if arq == "-" { gravar(&f, ppm, nivel, std::io::stdout().lock()) } else { std::fs::File::create(&arq).and_then(|s| gravar(&f, ppm, nivel, std::io::BufWriter::new(s))) }.map_err(|e| format!("{arq}: {e}"))
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn areas() {
        assert_eq!(ler_area("-10,20 300x40\n"), Some((-10, 20, 300, 40)));
        assert!(ler_area("10,20").is_none() && ler_area("1,2 0x4").is_none() && ler_area("").is_none());
        assert_eq!(cruzar((0, 0, 10, 10), (5, -5, 10, 10)), Some((5, 0, 5, 5)));
        assert_eq!(cruzar((0, 0, 10, 10), (10, 0, 5, 5)), None);
    }
    #[test]
    fn reduz_pela_media() {
        let mut p = Pixmap::new(4, 2).unwrap();
        for (i, c) in p.data_mut().chunks_exact_mut(4).enumerate() { let v = if i % 4 < 2 { 0 } else { 200 }; c.copy_from_slice(&[v, v, v, 255]) }
        assert_eq!(reduzir(&p, 2, 1).unwrap().data(), [0, 0, 0, 255, 200, 200, 200, 255]);
        assert_eq!(reduzir(&p, 1, 1).unwrap().data(), [100, 100, 100, 255]);
    }
}
