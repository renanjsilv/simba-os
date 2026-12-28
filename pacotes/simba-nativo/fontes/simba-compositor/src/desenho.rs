//! O que aparece na tela, de cima para baixo: cursor, painéis, janelas com a barra de título
//! do Simba, fundo.

use crate::{
    desfoque::{Dono, Pedido},
    animacao::{formar, Lugar},
    entrada::TipoArrasto,
    estado::Simba,
    geometria::*,
    janelas::{Jan, Mon},
};
use smithay::{
    reexports::wayland_server::Resource,
    backend::{
        allocator::Fourcc,
        renderer::{
            element::{
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
                render_elements,
                solid::SolidColorRenderElement,
                texture::TextureRenderElement,
                surface::{render_elements_from_surface_tree, WaylandSurfaceRenderElement},
                utils::{CropRenderElement, RescaleRenderElement},
                AsRenderElements, Id, Kind,
            },
            gles::{GlesRenderer, GlesTexture},
            utils::CommitCounter,
            Color32F,
        },
    },
    desktop::layer_map_for_output,
    input::pointer::{CursorIcon, CursorImageStatus, CursorImageSurfaceData},
    utils::{Physical, Point, Transform},
    wayland::{compositor::with_states, shell::wlr_layer::Layer},
};
use std::{cell::RefCell, collections::HashMap};

render_elements! {
    pub Elem<=GlesRenderer>;
    Sup = WaylandSurfaceRenderElement<GlesRenderer>,
    SupCorte = CropRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>,
    SupEsc = RescaleRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>,
    Cor = SolidColorRenderElement,
    CorEsc = RescaleRenderElement<SolidColorRenderElement>,
    Img = MemoryRenderBufferRenderElement<GlesRenderer>,
    ImgEsc = RescaleRenderElement<MemoryRenderBufferRenderElement<GlesRenderer>>,
    Tex = TextureRenderElement<GlesTexture>,
    TexEsc = RescaleRenderElement<TextureRenderElement<GlesTexture>>,
    Vidro = CropRenderElement<TextureRenderElement<GlesTexture>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Botao { Fechar, Max, Min }
impl Botao {
    /// Distância até a borda direita da barra → botão.
    pub fn em(da_direita: f64) -> Option<Botao> {
        match (da_direita / LARGURA_BOTAO as f64) as i32 { 0 => Some(Botao::Fechar), 1 => Some(Botao::Max), 2 => Some(Botao::Min), _ => None }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Tema { pub fundo: [f32; 3], pub frente: [f32; 3], pub realce: [f32; 3], pub claro: bool }
impl Tema {
    pub fn ler() -> Self {
        let mut t = Tema { fundo: [0.12; 3], frente: [0.9; 3], realce: [0.4, 0.6, 0.9], claro: false };
        let arq = std::env::var("HOME").unwrap_or_default() + "/.local/state/simba/current/theme/colors.toml";
        let mut modo = None;
        for l in std::fs::read_to_string(arq).unwrap_or_default().lines() {
            let Some((k, v)) = l.split_once('=') else { continue };
            let v = v.trim().trim_matches('"');
            let cor = || {
                let n = u32::from_str_radix(v.trim_start_matches('#').get(..6)?, 16).ok()?;
                Some([(n >> 16) as u8, (n >> 8) as u8, n as u8].map(|c| c as f32 / 255.0))
            };
            match k.trim() {
                "mode" => modo = Some(v == "light"),
                "background" => t.fundo = cor().unwrap_or(t.fundo),
                "foreground" => t.frente = cor().unwrap_or(t.frente),
                "accent" => t.realce = cor().unwrap_or(t.realce),
                _ => {}
            }
        }
        t.claro = modo.unwrap_or(0.2126 * t.fundo[0] + 0.7152 * t.fundo[1] + 0.0722 * t.fundo[2] > 0.5);
        t
    }
}

type ChaveGlifo = (Botao, bool, [u8; 4], i32);

#[derive(Default)]
pub struct Cursores {
    tema: Option<xcursor::CursorTheme>,
    imagens: HashMap<(CursorIcon, i32), (MemoryRenderBuffer, Point<i32, Physical>)>,
    glifos: RefCell<HashMap<ChaveGlifo, MemoryRenderBuffer>>,
    pub letreiro: RefCell<crate::grupos::Letreiro>,
    ids: RefCell<HashMap<(u64, u8), (Id, CommitCounter, [u32; 4], Ret)>>,
}

impl Cursores {
    fn imagem(&mut self, i: CursorIcon, escala: i32) -> Option<(MemoryRenderBuffer, Point<i32, Physical>)> {
        if let Some(r) = self.imagens.get(&(i, escala)) { return Some(r.clone()) }
        let tema = self.tema.get_or_insert_with(|| xcursor::CursorTheme::load(&std::env::var("XCURSOR_THEME").unwrap_or("default".into())));
        let arq = std::iter::once(i.name()).chain(i.alt_names().iter().copied()).chain(["default", "left_ptr"]).find_map(|n| tema.load_icon(n))?;
        let lista = xcursor::parser::parse_xcursor(&std::fs::read(arq).ok()?)?;
        let quer = std::env::var("XCURSOR_SIZE").ok().and_then(|s| s.parse().ok()).unwrap_or(24) * escala;
        let f = lista.iter().min_by_key(|f| (f.size as i32 - quer).abs())?;
        let b = MemoryRenderBuffer::from_slice(&f.pixels_rgba, Fourcc::Abgr8888, (f.width as i32, f.height as i32), 1, Transform::Normal, None);
        let r = (b, Point::from((f.xhot as i32, f.yhot as i32)));
        self.imagens.insert((i, escala), r.clone());
        Some(r)
    }

    /// Retângulo de cor. O contador só anda quando algo muda, para não redesenhar à toa.
    pub fn cor(&self, dono: u64, parte: u8, r: Ret, m: &Mon, cor: [f32; 4]) -> SolidColorRenderElement {
        let e = m.output.current_scale().fractional_scale();
        let bits = cor.map(f32::to_bits);
        let mut ids = self.ids.borrow_mut();
        let x = ids.entry((dono, parte)).or_insert_with(|| (Id::new(), CommitCounter::default(), bits, r));
        if (x.2, x.3) != (bits, r) { x.1.increment(); (x.2, x.3) = (bits, r) }
        // premultiplicada, como o renderizador espera
        let [vr, vg, vb, a] = cor;
        let r = Ret::new(r.loc - m.tela().loc, r.size).to_physical_precise_round(e);
        SolidColorRenderElement::new(x.0.clone(), r, x.1, Color32F::new(vr * a, vg * a, vb * a, a), Kind::Unspecified)
    }
    pub fn esquecer(&self, dono: u64) { self.ids.borrow_mut().retain(|k, _| k.0 != dono) }

    fn glifo(&self, b: Botao, restaurar: bool, cor: [f32; 4], escala: f64) -> (MemoryRenderBuffer, i32) {
        let lado = ((8.0 * escala).round() as i32).max(8);
        let tam = lado + 4;
        let c = cor.map(|v| (v * 255.0).round() as u8);
        let buf = self.glifos.borrow_mut().entry((b, restaurar, c, lado)).or_insert_with(|| {
            let px = desenhar_glifo(b, restaurar, c, lado, (escala.round() as i32).max(1));
            MemoryRenderBuffer::from_slice(&px, Fourcc::Abgr8888, (tam, tam), 1, Transform::Normal, None)
        }).clone();
        (buf, tam)
    }
}

/// Traços de 1 px (na escala 1) dos botões, como os do Windows 11.
fn desenhar_glifo(b: Botao, restaurar: bool, cor: [u8; 4], l: i32, traco: i32) -> Vec<u8> {
    let tam = l + 4;
    let mut px = vec![0u8; (tam * tam * 4) as usize];
    let mut por = |x: i32, y: i32, f: f32| {
        if x < 0 || y < 0 || x >= tam || y >= tam { return }
        let i = ((y * tam + x) * 4) as usize;
        let a = cor[3] as f32 / 255.0 * f.clamp(0.0, 1.0);
        if (a * 255.0) as u8 <= px[i + 3] { return }
        for k in 0..3 { px[i + k] = (cor[k] as f32 * a) as u8 }
        px[i + 3] = (a * 255.0) as u8;
    };
    let mut quadro = |x0: i32, y0: i32, n: i32, so_canto: bool| {
        for k in 0..n {
            for t in 0..traco {
                por(x0 + k, y0 + t, 1.0);
                por(x0 + n - 1 - t, y0 + k, 1.0);
                if !so_canto { por(x0 + k, y0 + n - 1 - t, 1.0); por(x0 + t, y0 + k, 1.0) }
            }
        }
    };
    match b {
        Botao::Max if restaurar => {
            let d = (l / 4).max(2);
            quadro(2, 2 + d, l - d, false);
            quadro(2 + d, 2, l - d, true);
        }
        Botao::Max => quadro(2, 2, l, false),
        Botao::Min => for x in 0..l { for t in 0..traco { por(2 + x, 2 + l / 2 + t, 1.0) } },
        Botao::Fechar => {
            // distância até as diagonais, com borda suave
            let m = 2.0 + (l as f32 - 1.0) / 2.0;
            for y in 0..tam {
                for x in 0..tam {
                    let (dx, dy) = (x as f32 - m, y as f32 - m);
                    if dx.abs().max(dy.abs()) > l as f32 / 2.0 { continue }
                    let d = ((dx - dy).abs().min((dx + dy).abs())) * std::f32::consts::FRAC_1_SQRT_2;
                    por(x, y, traco as f32 * 0.55 + 0.5 - d);
                }
            }
        }
    }
    px
}

fn misturar(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t) }

pub fn por<T>(v: &mut Vec<Elem>, itens: impl IntoIterator<Item = T>, def: Option<(Point<i32, Physical>, f64, f64)>)
where T: smithay::backend::renderer::element::Element, Elem: From<T> + From<RescaleRenderElement<T>> {
    for i in itens {
        v.push(match def {
            None => i.into(),
            Some((o, sx, sy)) => RescaleRenderElement::from_element(i, o, (sx, sy)).into(),
        });
    }
}

impl Simba {
    pub fn anima(&self) -> bool { self.jans.values().any(|j| j.anim.is_some()) || self.mortas_ou_camadas_animam() || self.lupa.anima() }

    /// Tira as animações que acabaram; a janela minimizada some de vez só aqui.
    pub fn passar_animacoes(&mut self) {
        let fim: Vec<u64> = self.jans.values().filter(|j| j.anim.is_some_and(|a| a.acabou())).map(|j| j.id).collect();
        for id in fim { self.jans.get_mut(&id).unwrap().anim = None; self.sujo = true }
        self.passar_mortas();
        self.rever_lupa();
        if self.anima() { self.sujo = true }
    }

    pub fn janela(&self, r: &mut GlesRenderer, m: &Mon, j: &Jan, v: &mut Vec<Elem>) {
        let tela = m.tela();
        let esc = m.output.current_scale().fractional_scale();
        let ativa = self.ativa == Some(j.id);
        let mut alfa = if j.cheia { 1.0 } else if ativa { j.opacidade.0 } else { j.opacidade.1 };
        let mut desloca = Point::<f64, smithay::utils::Logical>::default();
        let mut def = None;
        if let Some(f) = j.anim.map(|a| formar(&a, j.externa(), j.geo, tela)) {
            alfa *= f.alfa;
            desloca = f.desvio;
            let o = (f.origem + desloca - tela.loc.to_f64()).to_physical(esc).to_i32_round();
            def = Some((o, f.escala.0, f.escala.1));
        }
        let d = desloca.to_i32_round::<i32>();
        let origem = (j.geo.loc - j.window.geometry().loc - tela.loc + d).to_f64().to_physical(esc).to_i32_round();
        let sup: Vec<WaylandSurfaceRenderElement<GlesRenderer>> = j.window.render_elements(r, origem, esc.into(), alfa);
        // o Android demora a acompanhar a janela: o que sobrar da tela dele não vaza para fora
        if def.is_none() && !j.cheia && self.e_android(j.id) {
            let caixa = smithay::utils::Rectangle::new(j.geo.loc - tela.loc + d, j.geo.size).to_physical_precise_round(esc);
            v.extend(sup.into_iter().filter_map(|e| CropRenderElement::from_element(e, esc, caixa)).map(Elem::from));
        } else { por(v, sup, def) }

        if j.alt_barra() == 0 { return }
        let t = &self.tema;
        let mut e = j.externa();
        e.loc += d;
        if j.alt_abas() > 0 {
            self.abas(r, m, j, e, alfa, def, v);
            e.loc.y += j.alt_abas();
        }
        if !j.barra { return }
        let glifo = |cor: [f32; 3], a: f32| [cor[0], cor[1], cor[2], a * alfa];
        for (i, b) in [Botao::Fechar, Botao::Max, Botao::Min].into_iter().enumerate() {
            let caixa = ret(e.loc.x + e.size.w - LARGURA_BOTAO * (i as i32 + 1), e.loc.y, LARGURA_BOTAO, ALTURA_BARRA);
            if caixa.loc.x < e.loc.x { break }
            let sobre = self.sobre_botao == Some((j.id, b)) && self.botao_apertado.is_none_or(|x| x == (j.id, b));
            let aperta = sobre && self.botao_apertado.is_some();
            let mut tinta = glifo(t.frente, if ativa { 1.0 } else { 0.45 });
            let mut fundo = None;
            if sobre && b == Botao::Fechar {
                fundo = Some(if aperta { [0.702, 0.149, 0.102] } else { [0.769, 0.169, 0.110] });
                tinta = glifo([1.0; 3], 1.0);
            } else if sobre {
                fundo = Some(misturar(t.fundo, t.frente, if aperta { 0.06 } else if t.claro { 0.09 } else { 0.11 }));
                if aperta { tinta[3] *= 0.8 }
            }
            let (buf, tam) = self.cursores.glifo(b, j.modo == Modo::Max, tinta, esc);
            let c = Ret::new(caixa.loc - tela.loc, caixa.size).to_physical_precise_round::<_, i32>(esc);
            let p: Point<i32, Physical> = c.loc + Point::from(((c.size.w - tam) / 2, (c.size.h - tam) / 2));
            // a imagem já está em pixels da tela: desfaz a escala do elemento
            let tl = smithay::utils::Size::from((((tam as f64) / esc).round() as i32, ((tam as f64) / esc).round() as i32));
            if let Ok(x) = MemoryRenderBufferRenderElement::from_buffer(r, p.to_f64(), &buf, None, None, Some(tl), Kind::Unspecified) {
                por(v, [x], def);
            }
            if let Some(f) = fundo {
                let x = self.cursores.cor(j.id, 1 + i as u8, caixa, m, glifo(f, 1.0));
                por(v, [x], def);
            }
        }
        let x = self.cursores.cor(j.id, 0, ret(e.loc.x, e.loc.y, e.size.w, ALTURA_BARRA), m, glifo(t.fundo, 1.0));
        por(v, [x], def);
    }

    /// Menu de layouts do encaixe: cinco miniaturas no topo da tela, com a zona escolhida em destaque.
    fn desenhar_paleta(&self, m: &Mon, escolha: Option<(usize, usize)>, v: &mut Vec<Elem>) {
        const DONO: u64 = u64::MAX;
        let t = &self.tema;
        let tela = m.tela();
        let p = paleta(tela);
        let mut parte = 0u8;
        let mut cor = |v: &mut Vec<Elem>, r: Ret, c: [f32; 4]| {
            v.push(self.cursores.cor(DONO, parte, r, m, c).into());
            parte = parte.wrapping_add(1);
        };
        for (l, zonas) in LAYOUTS.iter().enumerate() {
            let o = opcao_da_paleta(tela, l);
            let da_vez = escolha.is_some_and(|(el, _)| el == l);
            for (i, z) in zonas.iter().enumerate() {
                let r = zona_da_opcao(o, *z);
                let (preenche, borda) = if escolha == Some((l, i)) {
                    ([t.realce[0], t.realce[1], t.realce[2], 1.0], [t.realce[0], t.realce[1], t.realce[2], 0.95])
                } else if da_vez {
                    ([t.realce[0], t.realce[1], t.realce[2], 0.38], [t.realce[0], t.realce[1], t.realce[2], 0.55])
                } else {
                    ([t.frente[0], t.frente[1], t.frente[2], 0.13], [t.frente[0], t.frente[1], t.frente[2], 0.25])
                };
                cor(v, r, preenche);
                cor(v, ret(r.loc.x - 1, r.loc.y - 1, r.size.w + 2, r.size.h + 2), borda);
            }
            if da_vez {
                cor(v, ret(o.loc.x - 4, o.loc.y - 4, o.size.w + 8, o.size.h + 8), [t.realce[0], t.realce[1], t.realce[2], 0.10]);
            }
        }
        // fundo por baixo das miniaturas, borda e sombra
        let f = t.fundo;
        cor(v, p, [f[0], f[1], f[2], 0.97]);
        let fr = t.frente;
        cor(v, ret(p.loc.x - 1, p.loc.y - 1, p.size.w + 2, p.size.h + 2), [fr[0], fr[1], fr[2], 0.18]);
        cor(v, ret(p.loc.x - 2, p.loc.y, p.size.w + 4, p.size.h + 5), [0.0, 0.0, 0.0, 0.12]);
    }

    /// O vidro da janela, se dá para ver através dela: a caixa na tela, já com a animação.
    fn vidro_da_janela(&self, m: &Mon, j: &Jan, de: usize, v: &[Elem]) -> Option<Pedido> {
        if j.sem_desfoque || j.cheia || v.len() == de { return None }
        let (tela, esc) = (m.tela(), m.output.current_scale().fractional_scale());
        let mut alfa = 1.0;
        let mut c = j.externa().to_f64();
        c.loc -= tela.loc.to_f64();
        if let Some(f) = j.anim.map(|a| formar(&a, j.externa(), j.geo, tela)) {
            let o = f.origem - tela.loc.to_f64();
            c.loc = Point::from((o.x + (c.loc.x - o.x) * f.escala.0, o.y + (c.loc.y - o.y) * f.escala.1)) + f.desvio;
            c.size = (c.size.w * f.escala.0, c.size.h * f.escala.1).into();
            alfa = f.alfa;
        }
        let regiao = c.to_physical(esc).to_i32_round();
        // cantos arredondados não contam: só vale a pena com um pedaço de verdade transparente
        // (entrando em cena tudo é transparente: aí vale só a opacidade pedida)
        let opaca = if self.ativa == Some(j.id) { j.opacidade.0 } else { j.opacidade.1 } >= 1.0;
        if opaca && (alfa < 1.0 || crate::desfoque::vazado(&v[de..], regiao, esc) < 0.05) { return None }
        // solta e sem a nossa barra, o app desenha a própria borda: segue o contorno dele
        let corte = (!j.barra && j.modo == Modo::Solta).then_some(0.2);
        Some(Pedido { dono: Dono::Janela(j.id), de, ate: v.len(), regiao, alfa, corte })
    }

    fn camadas(&self, r: &mut GlesRenderer, m: &Mon, qual: Layer, v: &mut Vec<Elem>, vidros: &mut Vec<Pedido>) {
        let esc = m.output.current_scale().fractional_scale();
        self.elementos_mortas(r, m, |l| *l == Lugar::Camada(qual), |_| Some((Point::default(), 1.0)), v);
        let mapa = layer_map_for_output(&m.output);
        // a tela congelada (capturas) fica sob as outras: quem marca a área pode ter aberto antes dela
        let fundo = |l: &&smithay::desktop::LayerSurface| matches!(l.namespace(), "simba-congelar" | "simba-pipeta");
        for l in mapa.layers_on(qual).rev().filter(|l| !fundo(l)).chain(mapa.layers_on(qual).rev().filter(fundo)) {
            let Some(g) = mapa.layer_geometry(l) else { continue };
            let (mut alfa, mut def, mut onde) = (1.0, None, g.loc.to_f64());
            if let Some(a) = self.anim_da_camada(l.wl_surface()) {
                let f = formar(&a, g, g, Ret::from_size(m.tela().size));
                (alfa, onde) = (f.alfa, onde + f.desvio);
                if f.escala != (1.0, 1.0) { def = Some(((f.origem + f.desvio).to_physical(esc).to_i32_round(), f.escala.0, f.escala.1)) }
            }
            let e: Vec<WaylandSurfaceRenderElement<GlesRenderer>> = l.render_elements(r, onde.to_physical(esc).to_i32_round(), esc.into(), alfa);
            let de = v.len();
            por(v, e, def);
            let regra = |c| self.config.regra_camada(l.namespace(), c);
            if v.len() > de && def.is_none() && regra("blur").and_then(serde_json::Value::as_bool) == Some(true) {
                let corte = regra("ignore_alpha").and_then(serde_json::Value::as_f64).unwrap_or(0.05) as f32;
                let regiao = Ret::new(onde.to_i32_round(), g.size).to_physical_precise_round(esc);
                vidros.push(Pedido { dono: Dono::Camada(l.wl_surface().id()), de, ate: v.len(), regiao, alfa: 1.0, corte: Some(corte * alfa) });
            }
        }
    }

    /// Tudo o que aparece nesta tela, do que está na frente para o que está atrás.
    pub fn elementos(&mut self, r: &mut GlesRenderer, i: usize, com_cursor: bool) -> Vec<Elem> {
        let mut v = Vec::with_capacity(32);
        if com_cursor { self.elementos_cursor(r, i, &mut v) }
        let mut vidros = vec![];
        let mut desfoque = std::mem::take(&mut self.desfoque);
        self.montar_cena(r, i, &mut v, &mut vidros);
        let m = &self.mons[i];
        let t = crate::monitores::em_pe(&m.output);
        // janela secreta numa captura: nem a mancha dela pode aparecer
        let raio = self.raio_do_desfoque().filter(|_| !self.sem_vidro);
        if raio.is_none() { vidros.clear() }
        desfoque.aplicar(r, &m.output.name(), smithay::utils::Rectangle::from_size((t.w, t.h).into()), m.output.current_scale().fractional_scale(), raio.unwrap_or(1.0), vidros, &mut v);
        self.desfoque = desfoque;
        v
    }

    fn montar_cena(&self, r: &mut GlesRenderer, i: usize, v: &mut Vec<Elem>, vidros: &mut Vec<Pedido>) {
        let m = &self.mons[i];
        let esc = m.output.current_scale().fractional_scale();
        if self.trava.ativa {
            if let Some((_, s)) = self.trava.telas.iter().find(|(o, _)| *o == m.output) {
                v.extend(render_elements_from_surface_tree::<_, Elem>(r, s.wl_surface(), (0, 0), esc, 1.0, Kind::Unspecified));
                // onde a tela de bloqueio é transparente aparece o papel de parede (animado), e nada mais da sessão
                self.camadas(r, m, Layer::Background, v, vidros);
            }
            return;
        }
        self.elementos_mortas(r, m, |l| *l == Lugar::Trava, |_| Some((Point::default(), 1.0)), v);
        self.camadas(r, m, Layer::Overlay, v, vidros);
        let cheia = self.tela_cheia_em(m).filter(|i| self.jans[i].anim.is_none());
        if cheia.is_none() { self.camadas(r, m, Layer::Top, v, vidros) }
        if let Some(a) = self.arrasto.filter(|a| a.paleta && matches!(a.tipo, TipoArrasto::Mover { .. })) {
            if self.mon_ativo().is_some_and(|x| x.id == m.id) { self.desenhar_paleta(m, a.escolha, v) }
        }
        let tela = m.tela();
        let na_area = |a: &str| m.area == a || m.especial.as_deref() == Some(a);
        let mut acima = 0;
        for id in self.ordem.iter().rev() {
            let j = &self.jans[id];
            if self.visivel(j) {
                self.elementos_mortas(r, m, |l| matches!(l, Lugar::Janela(a, n) if *n == acima && na_area(a)), |_| Some((Point::default(), 1.0)), v);
                acima += 1;
            }
            let saindo = j.minimizada && j.anim.is_some();
            if (self.visivel(j) || saindo) && (j.externa().overlaps(tela) || j.anim.is_some()) { 
                let de = v.len();
                self.janela(r, m, j, v);
                vidros.extend(self.vidro_da_janela(m, j, de, v));
            }
            if cheia == Some(*id) { return } // nada aparece atrás da tela cheia
            if let Some(a) = self.arrasto.filter(|a| a.id == *id && matches!(a.tipo, TipoArrasto::Mover { .. })) {
                if let (Some(modo), true) = (a.encaixe, self.mon_ativo().is_some_and(|x| x.id == m.id)) {
                    let c = caixa(m.util(), match modo { Modo::Zona(z) => Some(z), _ => None }, 0);
                    let [x, y, z] = self.tema.realce;
                    let c = ret(c.loc.x + 6, c.loc.y + 6, c.size.w - 12, c.size.h - 12);
                    v.push(self.cursores.cor(0, 0, c, m, [x, y, z, 0.28]).into());
                }
            }
        }
        self.elementos_mortas(r, m, |l| matches!(l, Lugar::Janela(a, n) if *n >= acima && na_area(a)), |_| Some((Point::default(), 1.0)), v);
        self.camadas(r, m, Layer::Bottom, v, vidros);
        self.camadas(r, m, Layer::Background, v, vidros);
    }

    pub fn elementos_cursor(&mut self, r: &mut GlesRenderer, i: usize, v: &mut Vec<Elem>) {
        let m = &self.mons[i];
        let esc = m.output.current_scale().fractional_scale();
        let p = self.ponteiro.current_location() - m.tela().loc.to_f64();
        if !m.tela().to_f64().contains(self.ponteiro.current_location()) { return }
        if matches!(&self.cursor, CursorImageStatus::Surface(s) if !smithay::utils::IsAlive::alive(s)) { self.cursor = CursorImageStatus::default_named() }
        match &self.cursor {
            CursorImageStatus::Hidden => {}
            CursorImageStatus::Surface(s) => {
                let h = with_states(s, |st| st.data_map.get::<CursorImageSurfaceData>().map(|d| d.lock().unwrap().hotspot).unwrap_or_default());
                let l = (p - h.to_f64()).to_physical(esc).to_i32_round();
                v.extend(render_elements_from_surface_tree::<_, Elem>(r, s, l, esc, 1.0, Kind::Cursor));
            }
            CursorImageStatus::Named(n) => {
                if let Some((b, h)) = self.cursores.imagem(*n, esc.ceil() as i32) {
                    let l = p.to_physical(esc) - h.to_f64();
                    if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(r, l, &b, None, None, None, Kind::Cursor) { v.push(e.into()) }
                }
            }
        }
        if let Some((s, d)) = &self.icone_dnd {
            let l = (p + d.to_f64()).to_physical(esc).to_i32_round();
            v.extend(render_elements_from_surface_tree::<_, Elem>(r, s, l, esc, 0.85, Kind::Unspecified));
        }
    }

    /// Avisa os apps que o quadro saiu, para desenharem o próximo.
    pub fn quadro_saiu(&mut self, i: usize) {
        let o = self.mons[i].output.clone();
        let t = self.relogio.now();
        let quem = |_: &_, _: &_| Some(o.clone());
        for id in &self.ordem {
            let j = &self.jans[id];
            if self.visivel(j) && self.mon_da_janela(j).is_some_and(|m| m.output == o) { j.window.send_frame(&o, t, None, quem) }
        }
        for l in layer_map_for_output(&o).layers() { l.send_frame(&o, t, None, quem) }
        let mut soltas: Vec<_> = self.trava.telas.iter().filter(|(x, _)| *x == o).map(|(_, s)| s.wl_surface().clone()).collect();
        if let CursorImageStatus::Surface(s) = &self.cursor { soltas.push(s.clone()) }
        if let Some((s, _)) = &self.icone_dnd { soltas.push(s.clone()) }
        for s in soltas { smithay::desktop::utils::send_frames_surface_tree(&s, &o, t, None, quem) }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn botao_pela_distancia_da_direita() {
        assert_eq!(Botao::em(5.0), Some(Botao::Fechar));
        assert_eq!(Botao::em(40.0), Some(Botao::Max));
        assert_eq!(Botao::em(100.0), Some(Botao::Min));
        assert_eq!(Botao::em(110.0), None);
    }
    #[test]
    fn glifos_tem_tinta_e_sao_diferentes() {
        let c = [255; 4];
        let v: Vec<_> = [(Botao::Fechar, false), (Botao::Max, false), (Botao::Max, true), (Botao::Min, false)]
            .map(|(b, r)| desenhar_glifo(b, r, c, 8, 1)).into();
        for (i, a) in v.iter().enumerate() {
            assert!(a.iter().skip(3).step_by(4).filter(|x| **x > 100).count() >= 8);
            for b in &v[i + 1..] { assert_ne!(a, b) }
        }
    }
}
