//! Desfoque atrás do que é translúcido, e a lupa (zoom do cursor).
//!
//! O fundo borrado é uma imagem guardada: só é refeita quando algo atrás dela muda, e nada
//! disto roda se não houver janela ou painel translúcido na tela.

use crate::{animacao::fotografar, desenho::Elem, estado::Simba, Res};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            damage::OutputDamageTracker,
            element::{
                texture::TextureRenderElement,
                utils::{CropRenderElement, Relocate, RelocateRenderElement, RescaleRenderElement},
                Element, Id, Kind,
            },
            gles::{ffi, GlesRenderer, GlesTexProgram, GlesTexture, Uniform, UniformName, UniformType, UniformValue},
            utils::CommitCounter,
            Bind, Frame, Offscreen, Renderer,
        },
    },
    reexports::wayland_server::backend::ObjectId,
    utils::{Physical, Point, Rectangle, Transform},
};
use std::{collections::HashMap, time::Instant};

type Fis = Rectangle<i32, Physical>;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Dono { Janela(u64), Camada(ObjectId) }

/// Um item que quer o que está atrás dele borrado. Os elementos do item são `v[de..ate]`; atrás dele, `v[ate..]`.
pub struct Pedido { pub dono: Dono, pub de: usize, pub ate: usize, pub regiao: Fis, pub alfa: f32, pub corte: Option<f32> }

type Marca = (Id, CommitCounter, Fis, u32);

struct Guardado { fundo: Vec<Marca>, forma: Vec<Marca>, regiao: Fis, corte: Option<f32>, area: Fis, borrado: GlesTexture, recorte: Option<GlesTexture>, id: Id, vez: u64 }

struct Programas { desce: GlesTexProgram, sobe: GlesTexProgram, recorta: GlesTexProgram }

#[derive(Default)]
pub struct Desfoque { progs: Option<Option<Programas>>, guardados: HashMap<(String, Dono), Guardado>, vez: u64, pub feitos: u64 }

const CABECA: &str = "#version 100\n//_DEFINES_\nprecision highp float;\nuniform sampler2D tex;\nuniform float alpha;\nvarying vec2 v_coords;\n";
const DESCE: &str = "uniform vec2 passo;
void main() {
    vec4 s = texture2D(tex, v_coords) * 4.0;
    s += texture2D(tex, v_coords - passo) + texture2D(tex, v_coords + passo);
    s += texture2D(tex, v_coords + vec2(passo.x, -passo.y)) + texture2D(tex, v_coords + vec2(-passo.x, passo.y));
    gl_FragColor = vec4((s / 8.0).rgb, 1.0);
}";
const SOBE: &str = "uniform vec2 passo;
void main() {
    vec4 s = texture2D(tex, v_coords + vec2(-2.0 * passo.x, 0.0)) + texture2D(tex, v_coords + vec2(2.0 * passo.x, 0.0));
    s += texture2D(tex, v_coords + vec2(0.0, -2.0 * passo.y)) + texture2D(tex, v_coords + vec2(0.0, 2.0 * passo.y));
    s += (texture2D(tex, v_coords + passo) + texture2D(tex, v_coords - passo)) * 2.0;
    s += (texture2D(tex, v_coords + vec2(passo.x, -passo.y)) + texture2D(tex, v_coords + vec2(-passo.x, passo.y))) * 2.0;
    gl_FragColor = vec4((s / 12.0).rgb, 1.0);
}";
const RECORTA: &str = "uniform sampler2D forma;
uniform vec4 mapa;
uniform float corte;
void main() {
    float a = smoothstep(corte, corte + 0.08, texture2D(forma, v_coords * mapa.xy + mapa.zw).a);
    gl_FragColor = vec4(texture2D(tex, v_coords).rgb, 1.0) * a;
}";

impl Programas {
    fn montar(r: &mut GlesRenderer) -> Res<Self> {
        let passo = [UniformName::new("passo", UniformType::_2f)];
        Ok(Programas {
            desce: r.compile_custom_texture_shader(format!("{CABECA}{DESCE}"), &passo)?,
            sobe: r.compile_custom_texture_shader(format!("{CABECA}{SOBE}"), &passo)?,
            recorta: r.compile_custom_texture_shader(format!("{CABECA}{RECORTA}"), &[UniformName::new("forma", UniformType::_1i), UniformName::new("mapa", UniformType::_4f), UniformName::new("corte", UniformType::_1f)])?,
        })
    }
}

fn marcas<'a>(v: impl Iterator<Item = &'a Elem>, esc: f64) -> Vec<Marca> {
    v.map(|e| (e.id().clone(), e.current_commit(), e.geometry(esc.into()), e.alpha().to_bits())).collect()
}

/// O que aparece dentro de `area`, até o primeiro elemento que a tapa inteira.
fn atras(v: &[Elem], area: Fis, esc: f64) -> Vec<&Elem> {
    let mut s = vec![];
    for e in v {
        let g = e.geometry(esc.into());
        if !g.overlaps(area) { continue }
        s.push(e);
        if e.opaque_regions(esc.into()).iter().any(|o| Rectangle::new(o.loc + g.loc, o.size).contains_rect(area)) { break }
    }
    s
}

/// Quanto de `regiao` não é coberto por nada opaco do próprio item (0 a 1).
pub fn vazado(v: &[Elem], regiao: Fis, esc: f64) -> f64 {
    let opacos: Vec<Fis> = v.iter().flat_map(|e| { let l = e.geometry(esc.into()).loc; e.opaque_regions(esc.into()).iter().map(|o| Rectangle::new(o.loc + l, o.size)).collect::<Vec<_>>() }).collect();
    let falta: i64 = Rectangle::subtract_rects_many([regiao], opacos).iter().map(|r| r.size.w as i64 * r.size.h as i64).sum();
    falta as f64 / (regiao.size.w as i64 * regiao.size.h as i64).max(1) as f64
}

/// Textura para desenhar em cima; fora dela repete a borda (o padrão do GL é dar a volta).
fn tela_nova(r: &mut GlesRenderer, tam: (i32, i32)) -> Res<GlesTexture> {
    let t: GlesTexture = r.create_buffer(Fourcc::Abgr8888, tam.into())?;
    let id = t.tex_id();
    // SAFETY: só muda parâmetros da textura que acabamos de criar
    r.with_context(|gl| unsafe {
        gl.BindTexture(ffi::TEXTURE_2D, id);
        gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_WRAP_S, ffi::CLAMP_TO_EDGE as i32);
        gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_WRAP_T, ffi::CLAMP_TO_EDGE as i32);
        gl.BindTexture(ffi::TEXTURE_2D, 0);
    })?;
    Ok(t)
}

/// Desenha `de` inteira numa textura nova de tamanho `tam`, passando pelo programa.
fn passar(r: &mut GlesRenderer, p: &GlesTexProgram, de: &GlesTexture, pedaco: Rectangle<f64, smithay::utils::Buffer>, tam: (i32, i32), forma: Option<&GlesTexture>, u: &[Uniform<'_>]) -> Res<GlesTexture> {
    let mut t = tela_nova(r, tam)?;
    let mut fb = r.bind(&mut t)?;
    let tudo = Rectangle::from_size(tam.into());
    let mut q = r.render(&mut fb, tam.into(), Transform::Normal)?;
    if let Some(f) = forma {
        let id = f.tex_id();
        // SAFETY: a textura vive até o fim da função e a unidade 0, a única que o smithay usa, volta a ser a ativa
        q.with_context(|gl| unsafe {
            gl.ActiveTexture(ffi::TEXTURE1);
            gl.BindTexture(ffi::TEXTURE_2D, id);
            gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_MIN_FILTER, ffi::LINEAR as i32);
            gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_MAG_FILTER, ffi::LINEAR as i32);
            gl.ActiveTexture(ffi::TEXTURE0);
        })?;
    }
    q.render_texture_from_to(de, pedaco, tudo, &[tudo], &[tudo], Transform::Normal, 1.0, Some(p), u)?;
    let _ = q.finish()?;
    drop(fb);
    Ok(t)
}

fn inteira(t: &GlesTexture) -> Rectangle<f64, smithay::utils::Buffer> { use smithay::backend::renderer::Texture; Rectangle::from_size(t.size().to_f64()) }

/// Raio total → quantas reduções pela metade e o passo entre as amostras.
fn receita(raio: f64) -> (u32, f32) {
    let mut n = 1;
    while raio / 2f64.powi(n + 1) > 2.0 && n < 6 { n += 1 }
    (n as u32, (raio / 2f64.powi(n + 1)).max(0.5) as f32)
}

/// A cena atrás do item, já pela metade do tamanho, borrada descendo e subindo de resolução.
fn borrar(r: &mut GlesRenderer, p: &Programas, v: &[&Elem], area: Fis, esc: f64, raio: f64) -> Res<GlesTexture> {
    use smithay::backend::renderer::Texture;
    let zero = Point::<i32, Physical>::from((0, 0));
    let v: Vec<_> = v.iter().map(|e| RelocateRenderElement::from_element(RescaleRenderElement::from_element(*e, area.loc, 0.5), zero - area.loc, Relocate::Relative)).collect();
    let tam = ((area.size.w + 1) / 2, (area.size.h + 1) / 2);
    let mut t = tela_nova(r, tam)?;
    let mut fb = r.bind(&mut t)?;
    OutputDamageTracker::new(tam, esc, Transform::Normal).render_output(r, &mut fb, 0, &v, crate::saida::FUNDO)?;
    drop(fb);
    let (n, passo) = receita(raio);
    let uni = |t: &GlesTexture| { let s = t.size(); [Uniform::new("passo", UniformValue::_2f(0.5 * passo / s.w as f32, 0.5 * passo / s.h as f32))] };
    let mut tams = vec![tam];
    for _ in 0..n {
        let (w, h) = *tams.last().unwrap();
        if w < 4 || h < 4 { break }
        let novo = ((w + 1) / 2, (h + 1) / 2);
        t = passar(r, &p.desce, &t, inteira(&t), novo, None, &uni(&t))?;
        tams.push(novo);
    }
    tams.pop();
    while let Some(tam) = tams.pop() { t = passar(r, &p.sobe, &t, inteira(&t), tam, None, &uni(&t))? }
    Ok(t)
}

impl Desfoque {
    /// Põe em `v` o fundo borrado de cada pedido, logo atrás do item. Os pedidos vêm da frente para trás.
    pub fn aplicar(&mut self, r: &mut GlesRenderer, tela: &str, tam: Fis, esc: f64, raio: f64, pedidos: Vec<Pedido>, v: &mut Vec<Elem>) {
        self.vez += 1;
        let vez = self.vez;
        if !pedidos.is_empty() {
            let progs = self.progs.get_or_insert_with(|| Programas::montar(r).map_err(|e| tracing::warn!("sem desfoque: {e}")).ok());
            if let Some(progs) = progs {
                // do mais fundo para o mais alto: quem está na frente borra também o vidro de trás
                for p in pedidos.into_iter().rev() {
                    let Some(regiao) = p.regiao.intersection(tam).filter(|x| x.size.w > 1 && x.size.h > 1) else { continue };
                    let chave = (tela.to_string(), p.dono.clone());
                    let velho = self.guardados.remove(&chave);
                    match um(r, progs, &p, regiao, tam, esc, raio, velho, v, &mut self.feitos) {
                        Ok((mut g, e)) => { g.vez = vez; self.guardados.insert(chave, g); if let Some(e) = e { v.insert(p.ate, e) } }
                        Err(e) => tracing::warn!("desfoque: {e}"),
                    }
                }
            }
        }
        self.guardados.retain(|k, g| g.vez == vez || k.0 != tela);
    }
}

#[allow(clippy::too_many_arguments)]
fn um(r: &mut GlesRenderer, progs: &Programas, p: &Pedido, regiao: Fis, tam: Fis, esc: f64, raio: f64, velho: Option<Guardado>, v: &[Elem], feitos: &mut u64) -> Res<(Guardado, Option<Elem>)> {
    let m = raio.ceil() as i32;
    let area = Rectangle::new(regiao.loc - Point::from((m, m)), (regiao.size.w + 2 * m, regiao.size.h + 2 * m).into()).intersection(tam).unwrap_or(regiao);
    let fundo_v = atras(&v[p.ate..], area, esc);
    let fundo = marcas(fundo_v.iter().copied(), esc);
    let forma = if p.corte.is_some() { marcas(v[p.de..p.ate].iter(), esc) } else { vec![] };
    let mut g = match velho {
        Some(g) if g.fundo == fundo && g.area == area => g,
        _ => {
            *feitos += 1;
            let borrado = borrar(r, progs, &fundo_v, area, esc, raio)?;
            Guardado { fundo, forma: vec![], regiao, corte: None, area, borrado, recorte: None, id: Id::new(), vez: 0 }
        }
    };
    if let Some(corte) = p.corte.filter(|c| g.recorte.is_none() || g.forma != forma || g.regiao != regiao || g.corte != Some(*c)) {
        let molde = fotografar(r, &v[p.de..p.ate].iter().collect::<Vec<_>>(), regiao, esc)?;
        let (aw, ah) = (area.size.w as f32, area.size.h as f32);
        let (rw, rh) = (regiao.size.w as f32, regiao.size.h as f32);
        let d = regiao.loc - area.loc;
        let mapa = UniformValue::_4f(aw / rw, ah / rh, -d.x as f32 / rw, -d.y as f32 / rh);
        let u = [Uniform::new("forma", UniformValue::_1i(1)), Uniform::new("mapa", mapa), Uniform::new("corte", UniformValue::_1f(corte))];
        let pedaco = dentro(&g.borrado, area, regiao);
        g.recorte = Some(passar(r, &progs.recorta, &g.borrado, pedaco, (regiao.size.w, regiao.size.h), Some(&molde), &u)?);
        (g.forma, g.corte, g.id) = (forma, Some(corte), Id::new());
    }
    g.regiao = regiao;
    let (tex, src) = match &g.recorte { Some(t) => (t, inteira(t)), None => (&g.borrado, dentro(&g.borrado, area, regiao)) };
    let opaco = g.recorte.is_none().then(|| vec![inteira(&g.borrado).to_i32_up()]);
    // o tamanho é em pontos: arredonda para cima e corta no pixel exato
    let pontos = ((regiao.size.w as f64 / esc).ceil() as i32, (regiao.size.h as f64 / esc).ceil() as i32);
    let src = Rectangle::new((src.loc.x, src.loc.y).into(), (src.size.w, src.size.h).into());
    let e = TextureRenderElement::from_static_texture(g.id.clone(), r.context_id(), regiao.loc.to_f64(), tex.clone(), 1, Transform::Normal, Some(p.alfa), Some(src), Some(pontos.into()), opaco, Kind::Unspecified);
    let e = CropRenderElement::from_element(e, esc, regiao).map(Elem::from);
    Ok((g, e))
}

/// O pedaço de `borrado` (que cobre `area`) correspondente a `regiao`.
fn dentro(t: &GlesTexture, area: Fis, regiao: Fis) -> Rectangle<f64, smithay::utils::Buffer> {
    let s = inteira(t).size;
    let (kx, ky) = (s.w / area.size.w as f64, s.h / area.size.h as f64);
    let d = regiao.loc - area.loc;
    Rectangle::new((d.x as f64 * kx, d.y as f64 * ky).into(), (regiao.size.w as f64 * kx, regiao.size.h as f64 * ky).into())
}

// ── lupa ───────────────────────────────────────────────────────────────────

#[derive(Default)]
pub struct Lupa { de: f64, para: f64, desde: Option<Instant>, foto: Option<(String, Vec<Marca>, GlesTexture, Id, Fis)> }
const TEMPO_LUPA: f64 = 0.16;

impl Lupa {
    pub fn agora(&self) -> f64 {
        let Some(t) = self.desde else { return self.para.max(1.0) };
        let k = (t.elapsed().as_secs_f64() / TEMPO_LUPA).min(1.0);
        (self.de + (self.para - self.de) * (1.0 - (1.0 - k).powi(3))).max(1.0)
    }
    pub fn anima(&self) -> bool { self.desde.is_some() }
}

impl Simba {
    /// Raio do desfoque em pixels, ou nada se ele estiver desligado.
    pub fn raio_do_desfoque(&self) -> Option<f64> {
        if !self.config.ligado("decoration.blur.enabled", false) { return None }
        let raio = self.config.numero("decoration.blur.size", 8.0) * 2f64.powi(self.config.numero("decoration.blur.passes", 1.0).clamp(1.0, 6.0) as i32 - 1);
        (raio >= 1.0).then_some(raio.min(160.0))
    }

    /// A configuração mandou aproximar ou afastar?
    pub fn rever_lupa(&mut self) {
        let z = self.config.numero("cursor.zoom_factor", 1.0).clamp(1.0, 12.0);
        if self.lupa.para.max(1.0) != z {
            self.lupa = Lupa { de: self.lupa.agora(), para: z, desde: self.animacoes.then(Instant::now), foto: self.lupa.foto.take() };
            self.sujo = true;
        }
        if self.lupa.desde.is_some_and(|t| t.elapsed().as_secs_f64() >= TEMPO_LUPA) { self.lupa.desde = None; self.sujo = true }
    }

    /// O que vai para o monitor: a cena, aumentada em volta do cursor quando a lupa está ligada.
    pub fn cena(&mut self, r: &mut GlesRenderer, i: usize) -> Vec<Elem> {
        let v = self.elementos(r, i, true);
        let z = self.lupa.agora();
        if z <= 1.0 { self.lupa.foto = None; return v }
        let m = &self.mons[i];
        let p = self.ponteiro.current_location() - m.tela().loc.to_f64();
        if !m.tela().to_f64().contains(self.ponteiro.current_location()) { return v }
        let esc = m.output.current_scale().fractional_scale();
        let t = crate::monitores::em_pe(&m.output);
        let (nome, tudo) = (m.output.name(), Rectangle::from_size((t.w, t.h).into()));
        // o ponto sob o cursor fica parado
        let p = p.to_physical(esc);
        let src = Rectangle::new((p.x - p.x / z, p.y - p.y / z).into(), (t.w as f64 / z, t.h as f64 / z).into());
        let marca = marcas(v.iter(), esc);
        let visto = Rectangle::new(Point::from(((src.loc.x * 64.0) as i32, (src.loc.y * 64.0) as i32)), ((src.size.w * 64.0) as i32, (src.size.h * 64.0) as i32).into());
        let (tex, id) = match self.lupa.foto.take() {
            Some((n, q, t, id, s)) if n == nome && q == marca => (t, if s == visto { id } else { Id::new() }),
            _ => match fotografar(r, &v.iter().collect::<Vec<_>>(), tudo, esc) { Ok(t) => (t, Id::new()), Err(e) => { tracing::warn!("lupa: {e}"); return v } },
        };
        self.lupa.foto = Some((nome, marca, tex.clone(), id.clone(), visto));
        let pontos = ((t.w as f64 / esc).ceil() as i32, (t.h as f64 / esc).ceil() as i32);
        let e = TextureRenderElement::from_static_texture(id, r.context_id(), (0.0, 0.0), tex, 1, Transform::Normal, None, Some(src), Some(pontos.into()), None, Kind::Unspecified);
        CropRenderElement::from_element(e, esc, tudo).map(Elem::from).into_iter().collect()
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn receita_cresce_com_o_raio() {
        assert_eq!(receita(1.0), (1, 0.5));
        assert_eq!(receita(48.0), (4, 1.5));
        assert!(receita(160.0).0 <= 6);
    }
}
