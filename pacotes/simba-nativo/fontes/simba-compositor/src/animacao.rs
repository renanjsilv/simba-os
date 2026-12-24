//! Animações da configuração (simba.curve, simba.animation) e as janelas e painéis que já fecharam mas ainda estão sumindo da tela.

use crate::{
    config::Config,
    desenho::Elem,
    estado::Simba,
    geometria::Ret,
    saida::{Res, Saida},
};
use serde_json::Value;
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            damage::OutputDamageTracker,
            element::{texture::TextureRenderElement, utils::{Relocate, RelocateRenderElement}, Id, Kind},
            gles::{GlesRenderer, GlesTexture},
            Bind, Offscreen, Renderer,
        },
    },
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Physical, Point, Rectangle, Transform},
    wayland::shell::wlr_layer::Layer,
};
use std::{collections::HashMap, time::Instant};

/// Pontos de controle da curva de Bézier: x1, y1, x2, y2.
pub type Curva = [f64; 4];
/// Dispara e desacelera no fim: o que o Simba usa sem configuração.
pub const FREIO: Curva = [0.16, 1.0, 0.3, 1.0];

/// Tempo (0 a 1) → quanto da animação já andou.
pub fn na_curva([x1, y1, x2, y2]: Curva, t: f64) -> f64 {
    if t <= 0.0 { return 0.0 }
    if t >= 1.0 { return 1.0 }
    let b = |a: f64, c: f64, s: f64| { let r = 1.0 - s; 3.0 * r * r * s * a + 3.0 * r * s * s * c + s * s * s };
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..20 { let m = (lo + hi) / 2.0; if b(x1, x2, m) < t { lo = m } else { hi = m } }
    b(y1, y2, (lo + hi) / 2.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Estilo {
    /// Só a opacidade muda.
    Esmaecer,
    /// Cresce a partir desta escala.
    Surgir(f64),
    /// Entra pela borda mais próxima (ou a pedida: 't', 'b', 'l', 'r').
    Deslizar(Option<char>),
}
fn estilo_de(t: &str, padrao: Estilo) -> Estilo {
    let mut p = t.split_whitespace();
    let nome = p.next().unwrap_or("");
    let resto = p.next();
    match nome {
        "popin" => Estilo::Surgir(resto.and_then(|r| r.trim_end_matches('%').parse::<f64>().ok()).map_or(0.8, |v| (v / 100.0).clamp(0.0, 1.0))),
        "slide" => Estilo::Deslizar(resto.and_then(|r| r.chars().next()).filter(|c| "tblr".contains(*c))),
        "fade" => Estilo::Esmaecer,
        _ => padrao,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TipoAnim {
    Abrir,
    Fechar,
    Minimizar,
    Restaurar,
    Mover(Ret),
    /// Área especial (rascunho) entrando ou saindo por cima.
    Especial(bool),
}
#[derive(Debug, Clone, Copy)]
pub struct Anim {
    pub tipo: TipoAnim,
    pub inicio: Instant,
    ms: (f64, f64),
    curva: (Curva, Curva),
    pub estilo: Estilo,
}
impl Anim {
    pub fn acabou(&self) -> bool { self.inicio.elapsed().as_secs_f64() * 1000.0 >= self.ms.0.max(self.ms.1) }
    fn em(&self, ms: f64, c: Curva) -> f64 { if ms <= 0.0 { 1.0 } else { na_curva(c, self.inicio.elapsed().as_secs_f64() * 1000.0 / ms) } }
    /// 0 → 1: tamanho e lugar.
    pub fn passo(&self) -> f64 { self.em(self.ms.0, self.curva.0) }
    /// 0 → 1: opacidade, que pode ter tempo próprio.
    pub fn luz(&self) -> f64 { self.em(self.ms.1, self.curva.1) }
    /// Só um tempo e uma curva (troca de área, zoom).
    pub fn simples(ms: f64, curva: Curva) -> Self { Anim { tipo: TipoAnim::Abrir, inicio: Instant::now(), ms: (ms, ms), curva: (curva, curva), estilo: Estilo::Esmaecer } }
}

#[derive(Debug, Clone)]
pub struct Folha { pub ligada: bool, pub ms: f64, pub curva: Curva, pub estilo: String }

fn pai(n: &str) -> Option<&'static str> {
    Some(match n {
        "global" => return None,
        "windowsIn" | "windowsOut" | "windowsMove" => "windows",
        "layersIn" | "layersOut" => "layers",
        "fadeLayersIn" | "fadeLayersOut" => "fadeLayers",
        n if n.starts_with("fade") && n != "fade" => "fade",
        "workspacesIn" | "workspacesOut" | "specialWorkspace" => "workspaces",
        "specialWorkspaceIn" | "specialWorkspaceOut" => "specialWorkspace",
        _ => "global",
    })
}

/// Junta o que `simba.curve` e `simba.animation` registraram.
pub fn ler_folhas(curvas: &Value, lista: &Value) -> HashMap<String, Folha> {
    let curva = |nome: &str| -> Curva {
        if nome == "linear" && curvas.get(nome).is_none() { return [0.0, 0.0, 1.0, 1.0] }
        let p = &curvas[nome]["points"];
        let n = |i: usize, j: usize| p[i][j].as_f64();
        match (n(0, 0), n(0, 1), n(1, 0), n(1, 1)) { (Some(a), Some(b), Some(c), Some(d)) => [a.clamp(0.0, 1.0), b, c.clamp(0.0, 1.0), d], _ => [0.0, 0.75, 0.15, 1.0] }
    };
    lista.as_array().into_iter().flatten().filter_map(|a| Some((a["leaf"].as_str()?.to_string(), Folha {
        ligada: a["enabled"].as_bool().unwrap_or(true),
        ms: a["speed"].as_f64().unwrap_or(8.0).clamp(0.0, 100.0) * 100.0,
        curva: curva(a["bezier"].as_str().unwrap_or("default")),
        estilo: a["style"].as_str().unwrap_or("").to_string(),
    }))).collect()
}

impl Config {
    /// A animação pedida ou a mais próxima acima dela na árvore do compositor.
    pub fn folha(&self, nome: &str) -> Option<&Folha> {
        self.folhas.get(nome).or_else(|| self.folha(pai(nome)?))
    }
    /// None = desligada.
    fn montar(&self, tipo: TipoAnim, folha: &str, luz: &str, padrao: (f64, Estilo), estilo: Option<&str>) -> Option<Anim> {
        let um = |n: &str| match self.folha(n) { Some(f) => (if f.ligada { f.ms } else { 0.0 }, f.curva), None => (padrao.0, FREIO) };
        let ((a, ca), (b, cb)) = (um(folha), um(luz));
        if a.max(b) <= 0.0 || estilo == Some("none") { return None }
        let texto = estilo.or(self.folha(folha).map(|f| f.estilo.as_str())).unwrap_or("");
        Some(Anim { tipo, inicio: Instant::now(), ms: (a, b), curva: (ca, cb), estilo: estilo_de(texto, padrao.1) })
    }
    pub fn anim_janela(&self, tipo: TipoAnim, estilo: Option<&str>) -> Option<Anim> {
        match tipo {
            TipoAnim::Abrir => self.montar(tipo, "windowsIn", "fadeIn", (220.0, Estilo::Surgir(0.92)), estilo),
            TipoAnim::Fechar => self.montar(tipo, "windowsOut", "fadeOut", (160.0, Estilo::Surgir(0.92)), estilo),
            TipoAnim::Mover(_) => self.montar(tipo, "windowsMove", "windowsMove", (200.0, Estilo::Esmaecer), None),
            TipoAnim::Especial(_) => self.montar(tipo, "specialWorkspace", "specialWorkspace", (250.0, Estilo::Esmaecer), None),
            // ida e volta da barra de tarefas: não existe no compositor, o tempo é do Simba
            TipoAnim::Minimizar | TipoAnim::Restaurar => {
                let ms = if tipo == TipoAnim::Minimizar { 160.0 } else { 200.0 };
                Some(Anim { tipo, ..Anim::simples(ms, [0.17, 0.84, 0.44, 1.0]) })
            }
        }
    }
    pub fn regra_camada(&self, espaco: &str, campo: &str) -> Option<&Value> {
        self.camadas.iter().rev().filter(|(r, _)| r.is_match(espaco)).find_map(|(_, v)| v.get(campo))
    }
    fn anim_camada(&self, espaco: &str, abre: bool) -> Option<Anim> {
        if self.regra_camada(espaco, "no_anim").and_then(Value::as_bool) == Some(true) { return None }
        // os painéis da barra nativa já entram animados por conta própria
        if abre && espaco.starts_with("simba-") { return None }
        let estilo = self.regra_camada(espaco, "animation").and_then(Value::as_str);
        if abre { self.montar(TipoAnim::Abrir, "layersIn", "fadeLayersIn", (200.0, Estilo::Esmaecer), estilo) }
        else { self.montar(TipoAnim::Fechar, "layersOut", "fadeLayersOut", (140.0, Estilo::Esmaecer), estilo) }
    }
}

/// O que a animação faz com uma caixa agora.
pub struct Forma { pub origem: Point<f64, Logical>, pub escala: (f64, f64), pub alfa: f32, pub desvio: Point<f64, Logical> }

/// `cx` = caixa inteira do que se move; `geo` = de onde sai o cálculo de "Mover".
pub fn formar(a: &Anim, cx: Ret, geo: Ret, tela: Ret) -> Forma {
    let (p, luz) = (a.passo(), a.luz());
    let e = cx.to_f64();
    let t = tela.to_f64();
    let meio = Point::<f64, Logical>::from((e.loc.x + e.size.w / 2.0, e.loc.y + e.size.h / 2.0));
    let nada = Point::<f64, Logical>::default();
    match a.tipo {
        TipoAnim::Abrir | TipoAnim::Fechar => {
            let (q, alfa) = if a.tipo == TipoAnim::Abrir { (p, luz) } else { (1.0 - p, 1.0 - luz) };
            match a.estilo {
                Estilo::Esmaecer => Forma { origem: meio, escala: (1.0, 1.0), alfa: alfa as f32, desvio: nada },
                Estilo::Surgir(de) => { let s = de + (1.0 - de) * q; Forma { origem: meio, escala: (s, s), alfa: alfa as f32, desvio: nada } }
                Estilo::Deslizar(lado) => {
                    let (cima, baixo) = (e.loc.y - t.loc.y, t.loc.y + t.size.h - e.loc.y - e.size.h);
                    let (esq, dir) = (e.loc.x - t.loc.x, t.loc.x + t.size.w - e.loc.x - e.size.w);
                    let perto = [('b', baixo), ('t', cima), ('l', esq), ('r', dir)].into_iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap().0;
                    let d = match lado.unwrap_or(perto) { 't' => (0.0, -cima - e.size.h), 'b' => (0.0, baixo + e.size.h), 'l' => (-esq - e.size.w, 0.0), _ => (dir + e.size.w, 0.0) };
                    Forma { origem: meio, escala: (1.0, 1.0), alfa: alfa as f32, desvio: (d.0 * (1.0 - q), d.1 * (1.0 - q)).into() }
                }
            }
        }
        TipoAnim::Minimizar | TipoAnim::Restaurar => {
            // some em direção à barra de tarefas, embaixo no centro
            let q = if a.tipo == TipoAnim::Minimizar { 1.0 - p } else { p };
            let s = 0.7 + 0.3 * q;
            Forma { origem: meio, escala: (s, s), alfa: q as f32, desvio: (0.0, (t.loc.y + t.size.h - meio.y) * 0.35 * (1.0 - q)).into() }
        }
        TipoAnim::Mover(de) => {
            let (g, de) = (geo.to_f64(), de.to_f64());
            let em = |a: f64, b: f64| a + (b - a) * p;
            Forma { origem: g.loc, escala: (em(de.size.w, g.size.w) / g.size.w, em(de.size.h, g.size.h) / g.size.h), alfa: 1.0,
                desvio: (em(de.loc.x, g.loc.x) - g.loc.x, em(de.loc.y, g.loc.y) - g.loc.y).into() }
        }
        TipoAnim::Especial(entra) => {
            let q = if entra { p } else { 1.0 - p };
            Forma { origem: meio, escala: (1.0, 1.0), alfa: q.min(1.0) as f32, desvio: (0.0, -t.size.h * (1.0 - q)).into() }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Lugar {
    /// Área de trabalho e quantas janelas havia por cima.
    Janela(String, usize),
    Camada(Layer),
    /// Por cima de tudo: a tela de bloqueio que acabou de sair.
    Trava,
}
/// Último retrato de algo que já fechou, enquanto a animação de saída não termina.
pub struct Morta { id: Id, foto: GlesTexture, caixa: Ret, tela: String, pub lugar: Lugar, pub anim: Anim }

/// Desenha um pedaço da cena numa textura nova, com fundo transparente. Os elementos vêm da frente para trás.
pub fn fotografar(r: &mut GlesRenderer, v: &[&Elem], pedaco: Rectangle<i32, Physical>, esc: f64) -> Res<GlesTexture> {
    let zero = Point::<i32, Physical>::from((0, 0));
    let v: Vec<_> = v.iter().map(|e| RelocateRenderElement::from_element(*e, zero - pedaco.loc, Relocate::Relative)).collect();
    let mut tex: GlesTexture = r.create_buffer(Fourcc::Abgr8888, (pedaco.size.w, pedaco.size.h).into())?;
    let mut fb = r.bind(&mut tex)?;
    OutputDamageTracker::new(pedaco.size, esc, Transform::Normal).render_output(r, &mut fb, 0, &v, [0.0; 4])?;
    drop(fb);
    Ok(tex)
}

impl Simba {
    /// Troca a saída por um instante para poder desenhar com o resto do estado à mão.
    fn com_gpu<T>(&mut self, f: impl FnOnce(&mut Self, &mut GlesRenderer) -> T) -> Option<T> {
        let mut s = std::mem::replace(&mut self.saida, Saida::Nenhuma);
        let r = s.com_renderizador(|r| f(self, r));
        self.saida = s;
        r
    }

    fn guardar_morta(&mut self, tela: usize, caixa: Ret, lugar: Lugar, anim: Anim, cena: impl FnOnce(&mut Self, &mut GlesRenderer) -> Vec<Elem>) {
        let m = &self.mons[tela];
        let (nome, canto, esc) = (m.output.name(), m.tela().loc, m.output.current_scale().fractional_scale());
        let pedaco = Ret::new(caixa.loc - canto, caixa.size).to_physical_precise_round(esc);
        let foto = self.com_gpu(|e, r| { let v = cena(e, r); if v.is_empty() { return None } fotografar(r, &v.iter().collect::<Vec<_>>(), pedaco, esc).ok() }).flatten();
        if let Some(foto) = foto {
            // o relógio só anda depois da foto
            let anim = Anim { inicio: Instant::now(), ..anim };
            self.mortas.push(Morta { id: Id::new(), foto, caixa, tela: nome, lugar, anim });
            self.sujo = true;
        }
    }

    /// A janela vai sumir: guarda a imagem dela enquanto ainda existe.
    pub fn janela_morrendo(&mut self, id: u64) {
        if !self.animacoes || self.trava.ativa { return }
        let Some(j) = self.jans.get(&id).filter(|j| self.visivel(j) && !j.fotografada && !j.sem_captura) else { return };
        if j.window.x11_surface().is_some_and(|x| x.is_override_redirect()) { return }
        let Some(m) = self.mon_da_janela(j).map(|m| m.id).and_then(|i| self.mons.iter().position(|m| m.id == i)) else { return };
        if self.apagadas.contains(&self.mons[m].output.name()) { return }
        let Some(anim) = self.config.anim_janela(TipoAnim::Fechar, j.estilo_anim.as_deref()) else { return };
        let acima = self.ordem.iter().rev().take_while(|i| **i != id).filter(|i| self.visivel(&self.jans[i])).count();
        let (caixa, lugar) = (j.externa(), Lugar::Janela(j.area.clone(), acima));
        let j = self.jans.get_mut(&id).unwrap();
        (j.anim, j.fotografada) = (None, true);
        self.guardar_morta(m, caixa, lugar, anim, |e, r| { let mut v = vec![]; e.janela(r, &e.mons[m], &e.jans[&id], &mut v); v });
    }

    /// A tela foi liberada: o último retrato do bloqueio se desfaz sobre a área de trabalho, e o papel animado segue por baixo sem parar.
    pub fn trava_saindo(&mut self) {
        if !self.animacoes { return }
        for (o, s) in self.trava.telas.iter().map(|(o, s)| (o.clone(), s.wl_surface().clone())).collect::<Vec<_>>() {
            let Some(m) = self.mons.iter().position(|m| m.output == o && !self.apagadas.contains(&o.name())) else { continue };
            let (caixa, esc) = (self.mons[m].tela(), o.current_scale().fractional_scale());
            let anim = Anim { tipo: TipoAnim::Fechar, ..Anim::simples(420.0, [0.33, 0.0, 0.4, 1.0]) };
            self.guardar_morta(m, caixa, Lugar::Trava, anim, |_, r| smithay::backend::renderer::element::surface::render_elements_from_surface_tree(r, &s, (0, 0), esc, 1.0, Kind::Unspecified));
        }
    }

    /// Painel mostrou o primeiro quadro (anima a entrada) ou perdeu a imagem.
    pub fn camada_mudou(&mut self, s: &WlSurface, tem: bool) {
        let visto = self.camadas_vistas.iter().position(|(x, _)| x == s);
        match (tem, visto) {
            (true, None) => {
                let Some((_, l)) = self.camada_da_superficie(s) else { return };
                let a = if self.animacoes && matches!(l.layer(), Layer::Top | Layer::Overlay) { self.config.anim_camada(l.namespace(), true) } else { None };
                self.camadas_vistas.push((s.clone(), a));
            }
            (false, Some(_)) => self.camada_morrendo(s),
            _ => {}
        }
    }
    pub fn camada_morrendo(&mut self, s: &WlSurface) {
        let Some(i) = self.camadas_vistas.iter().position(|(x, _)| x == s) else { return };
        self.camadas_vistas.remove(i);
        if !self.animacoes || self.trava.ativa { return }
        let Some((saida, l)) = self.camada_da_superficie(s).filter(|(_, l)| matches!(l.layer(), Layer::Top | Layer::Overlay)) else { return };
        let Some(anim) = self.config.anim_camada(l.namespace(), false) else { return };
        let Some(m) = self.mons.iter().position(|m| m.output == saida && !self.apagadas.contains(&m.output.name())) else { return };
        let Some(g) = smithay::desktop::layer_map_for_output(&saida).layer_geometry(&l).filter(|g| g.size.w > 0 && g.size.h > 0) else { return };
        let (tela, esc) = (self.mons[m].tela(), saida.current_scale().fractional_scale());
        self.guardar_morta(m, Ret::new(tela.loc + g.loc, g.size), Lugar::Camada(l.layer()), anim, |_, r| {
            use smithay::backend::renderer::element::{surface::WaylandSurfaceRenderElement, AsRenderElements};
            let v: Vec<WaylandSurfaceRenderElement<GlesRenderer>> = l.render_elements(r, g.loc.to_physical_precise_round(esc), esc.into(), 1.0);
            v.into_iter().map(Elem::from).collect()
        });
    }
    pub fn anim_da_camada(&self, s: &WlSurface) -> Option<Anim> { self.camadas_vistas.iter().find(|(x, _)| x == s).and_then(|x| x.1) }

    /// Põe na lista as que estão sumindo neste lugar.
    pub fn elementos_mortas(&self, r: &GlesRenderer, m: &crate::janelas::Mon, vale: impl Fn(&Lugar) -> bool, desvio: impl Fn(&Lugar) -> Option<(Point<f64, Logical>, f32)>, v: &mut Vec<Elem>) {
        if self.mortas.is_empty() { return }
        let (nome, tela, esc) = (m.output.name(), m.tela(), m.output.current_scale().fractional_scale());
        for x in self.mortas.iter().rev().filter(|x| x.tela == nome && !x.anim.acabou() && vale(&x.lugar)) {
            let Some((extra, luz)) = desvio(&x.lugar) else { continue };
            let f = formar(&x.anim, x.caixa, x.caixa, tela);
            let d = f.desvio + extra;
            let onde = (x.caixa.loc.to_f64() + d - tela.loc.to_f64()).to_physical(esc).to_i32_round::<i32>();
            let e = TextureRenderElement::from_static_texture(x.id.clone(), r.context_id(), onde.to_f64(), x.foto.clone(), 1, Transform::Normal, Some(f.alfa * luz), None, Some(x.caixa.size), None, Kind::Unspecified);
            let o = (f.origem + d - tela.loc.to_f64()).to_physical(esc).to_i32_round();
            crate::desenho::por(v, [e], (f.escala != (1.0, 1.0)).then_some((o, f.escala.0, f.escala.1)));
        }
    }

    /// Chamado a cada quadro: tira o que terminou.
    pub fn passar_mortas(&mut self) {
        let antes = self.mortas.len();
        self.mortas.retain(|m| !m.anim.acabou());
        self.sujo |= antes != self.mortas.len();
        for c in &mut self.camadas_vistas { if c.1.is_some_and(|a| a.acabou()) { c.1 = None; self.sujo = true } }
    }
    pub fn mortas_ou_camadas_animam(&self) -> bool { !self.mortas.is_empty() || self.camadas_vistas.iter().any(|c| c.1.is_some()) }
}

#[cfg(test)]
mod testes {
    use super::*;
    use serde_json::json;
    #[test]
    fn curva_de_bezier() {
        for t in [0.1, 0.5, 0.9] { assert!((na_curva([0.0, 0.0, 1.0, 1.0], t) - t).abs() < 1e-3) }
        assert!(na_curva(FREIO, 0.3) > 0.8);
        assert!(na_curva([0.4, 0.0, 0.9, 0.4], 0.5) < 0.25);
        assert_eq!((na_curva(FREIO, -1.0), na_curva(FREIO, 2.0)), (0.0, 1.0));
    }
    #[test]
    fn folhas_herdam_da_de_cima() {
        let f = ler_folhas(&json!({"c": {"points": [[0.4, 0], [0.9, 0.4]]}}), &json!([
            {"leaf": "global", "speed": 10, "bezier": "default"}, {"leaf": "windowsOut", "speed": 1.6, "bezier": "c", "style": "popin 92%"}, {"leaf": "fade", "enabled": false}]));
        assert_eq!((f["windowsOut"].ms, f["windowsOut"].curva), (160.0, [0.4, 0.0, 0.9, 0.4]));
        assert_eq!(pai("fadeLayersOut").and_then(pai), Some("fade"));
        assert_eq!(estilo_de("popin 92%", Estilo::Esmaecer), Estilo::Surgir(0.92));
        assert_eq!(estilo_de("slide bottom", Estilo::Esmaecer), Estilo::Deslizar(Some('b')));
    }
}
