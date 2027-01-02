//! Teclado, mouse e touchpad: atalhos, foco no clique, arrastar e redimensionar.

use crate::{
    config::{ler_teclas, minuscula, mods_de, Gatilho, SUPER},
    desenho::Botao,
    estado::Simba,
    foco::Foco,
    geometria::*,
};
use smithay::{
    backend::input::{
        AbsolutePositionEvent, Axis, AxisSource, ButtonState, Event, GestureBeginEvent, GestureEndEvent,
        GestureSwipeUpdateEvent as _, InputBackend, InputEvent, KeyState, KeyboardKeyEvent, PointerAxisEvent,
        PointerButtonEvent, PointerMotionEvent, SwitchState, SwitchToggleEvent,
    },
    desktop::{layer_map_for_output, WindowSurfaceType},
    input::{
        keyboard::{FilterResult, Keycode, Keysym},
        pointer::{
            AxisFrame, ButtonEvent, CursorIcon, CursorImageStatus, GestureHoldBeginEvent, GestureHoldEndEvent,
            GestureSwipeBeginEvent, GestureSwipeEndEvent, GestureSwipeUpdateEvent, MotionEvent, RelativeMotionEvent,
        },
    },
    reexports::{
        calloop::timer::{TimeoutAction, Timer},
        wayland_server::protocol::wl_surface::WlSurface,
    },
    utils::{Logical, Point, SERIAL_COUNTER},
    wayland::{
        keyboard_shortcuts_inhibit::KeyboardShortcutsInhibitorSeat,
        pointer_constraints::{with_pointer_constraint, PointerConstraint},
        shell::wlr_layer::Layer,
    },
};
use std::time::{Duration, Instant};

pub const ESQUERDO: u32 = 0x110;
const MEIO: u32 = 0x112;
pub const DIREITO: u32 = 0x111;
const BORDA: i32 = 6;

/// esquerda, direita, topo, base
pub type Lados = (bool, bool, bool, bool);

#[derive(Debug, Clone, Copy)]
pub enum TipoArrasto {
    /// Distância do cursor até o canto da janela.
    Mover { dx: f64, dy: f64 },
    Redimensionar { lados: Lados, geo: Ret },
    /// Botão apertado na barra: só vira arrasto depois de andar um pouco.
    Talvez,
}
#[derive(Debug, Clone, Copy)]
pub struct Arrasto {
    pub id: u64,
    pub tipo: TipoArrasto,
    pub inicio: Point<f64, Logical>,
    pub encaixe: Option<Modo>,
    /// Menu de layouts aberto no topo durante o arrasto e a miniatura escolhida (layout, zona).
    pub paleta: bool,
    pub escolha: Option<(usize, usize)>,
}

pub enum Alvo {
    Superficie { s: WlSurface, em: Point<f64, Logical>, janela: Option<u64>, painel: bool },
    Barra(u64, Option<Botao>),
    /// Aba de um grupo: a janela dela.
    Aba(u64),
    Borda(u64, Lados),
    Nada,
}

/// Atalhos que os apps registraram pelo portal (falar no Discord com a janela atrás, por exemplo).
/// Os da pessoa vêm antes; se o portal que os registrou sumir, deixam de valer.
#[derive(Default)]
pub struct Globais { pid: u32, lista: Vec<(String, u8, Gatilho)>, pub presos: Vec<(u32, String)> }
impl Globais {
    fn achar(&self, mods: u8, casa: impl Fn(&Gatilho) -> bool) -> Option<String> {
        let (id, ..) = self.lista.iter().find(|(_, m, g)| *m == mods && casa(g))?;
        std::path::Path::new(&format!("/proc/{}", self.pid)).exists().then(|| id.clone())
    }
}
impl Simba {
    pub fn trocar_globais(&mut self, pid: u32, l: Vec<(String, String)>) {
        self.globais.pid = pid;
        self.globais.lista = l.into_iter().filter_map(|(id, t)| { let (m, g) = ler_teclas(&t)?; matches!(g, Gatilho::Tecla(_)).then_some((id, m, g)) }).collect();
    }
}

impl Simba {
    pub fn alvo(&self, p: Point<f64, Logical>) -> Alvo {
        let Some(m) = self.mons.iter().find(|m| m.tela().to_f64().contains(p)) else { return Alvo::Nada };
        if self.trava.ativa {
            return match self.trava.telas.iter().find(|(o, _)| *o == m.output) {
                Some((_, s)) => Alvo::Superficie { s: s.wl_surface().clone(), em: m.tela().loc.to_f64(), janela: None, painel: false },
                None => Alvo::Nada,
            };
        }
        let local = p - m.tela().loc.to_f64();
        let camada = |qual: Layer| {
            let mapa = layer_map_for_output(&m.output);
            let r = mapa.layers_on(qual).rev().find_map(|l| {
                let g = mapa.layer_geometry(l)?;
                let (s, d) = l.surface_under(local - g.loc.to_f64(), WindowSurfaceType::ALL)?;
                Some(Alvo::Superficie { s, em: (m.tela().loc + g.loc + d).to_f64(), janela: None, painel: true })
            });
            r
        };
        if let Some(a) = camada(Layer::Overlay) { return a }
        let cheia = self.tela_cheia_em(m);
        if cheia.is_none() { if let Some(a) = camada(Layer::Top) { return a } }
        for id in self.ordem.iter().rev() {
            let j = &self.jans[id];
            if !self.visivel(j) { continue }
            // guia do Wine para prender o mouse do jogo: cobre a tela, não desenha nada e não pode segurar o clique
            if smithay::wayland::seat::WaylandFocus::wl_surface(&j.window).is_none() { continue }
            let origem = j.geo.loc - j.window.geometry().loc;
            if let Some((s, d)) = j.window.surface_under(p - origem.to_f64(), WindowSurfaceType::ALL) {
                return Alvo::Superficie { s, em: (origem + d).to_f64(), janela: Some(*id), painel: false };
            }
            let e = j.externa();
            if e.to_f64().contains(p) {
                if p.y < j.geo.loc.y as f64 {
                    if j.modo == Modo::Solta && p.y < (e.loc.y + 4) as f64 { return Alvo::Borda(*id, (false, false, true, false)) }
                    if p.y < (e.loc.y + j.alt_abas()) as f64 { return self.aba_em(*id, p.x).map_or(Alvo::Nada, Alvo::Aba) }
                    return Alvo::Barra(*id, Botao::em((e.loc.x + e.size.w) as f64 - p.x));
                }
                return Alvo::Nada;
            }
            if j.modo == Modo::Solta && j.barra && !j.cheia {
                let f = ret(e.loc.x - BORDA, e.loc.y - BORDA, e.size.w + 2 * BORDA, e.size.h + 2 * BORDA);
                if f.to_f64().contains(p) {
                    let c = 2.0 * BORDA as f64;
                    let (x, y) = (p.x - e.loc.x as f64, p.y - e.loc.y as f64);
                    return Alvo::Borda(*id, (x < c, x > e.size.w as f64 - c, y < c, y > e.size.h as f64 - c));
                }
            }
        }
        camada(Layer::Bottom).or_else(|| camada(Layer::Background)).unwrap_or(Alvo::Nada)
    }

    fn foco_do_ponteiro(&self, p: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        match self.alvo(p) { Alvo::Superficie { s, em, .. } => Some((s, em)), _ => None }
    }

    fn icone(&mut self, i: CursorIcon) {
        if !matches!(&self.cursor, CursorImageStatus::Named(a) if *a == i) { self.cursor = CursorImageStatus::Named(i) }
    }

    fn limitar(&self, p: Point<f64, Logical>) -> Point<f64, Logical> {
        if self.mons.iter().any(|m| m.tela().to_f64().contains(p)) { return p }
        // fora de todas as telas: o ponto mais perto dentro de alguma
        self.mons.iter().map(|m| {
            let t = m.tela().to_f64();
            Point::from((p.x.clamp(t.loc.x, t.loc.x + t.size.w - 1.0), p.y.clamp(t.loc.y, t.loc.y + t.size.h - 1.0)))
        }).min_by(|a: &Point<f64, Logical>, b| {
            let d = |q: &Point<f64, Logical>| (q.x - p.x).powi(2) + (q.y - p.y).powi(2);
            d(a).total_cmp(&d(b))
        }).unwrap_or(p)
    }

    /// A cena mudou (algo abriu, fechou ou andou) com o mouse parado: quem está embaixo dele precisa saber.
    pub fn rever_ponteiro(&mut self) {
        if self.arrasto.is_some() || self.ponteiro.is_grabbed() { return }
        let p = self.ponteiro.current_location();
        if self.foco_do_ponteiro(p) != self.foco_mouse { self.mover_ponteiro(p, self.agora_ms()) }
    }

    pub fn mover_ponteiro(&mut self, p: Point<f64, Logical>, tempo: u32) {
        let p = self.limitar(p);
        self.sujo = true;
        let ponteiro = self.ponteiro.clone();
        let foco = if self.arrasto.is_some() { None } else { self.foco_do_ponteiro(p) };
        let sem_superficie = foco.is_none();
        self.foco_mouse = foco.clone();
        ponteiro.motion(self, foco, &MotionEvent { location: p, serial: SERIAL_COUNTER.next_serial(), time: tempo });
        ponteiro.frame(self);
        if self.arrasto.is_some() { return self.seguir_arrasto(p) }
        let antes = self.sobre_botao;
        self.sobre_botao = None;
        if sem_superficie && !ponteiro.is_grabbed() {
            match self.alvo(p) {
                Alvo::Aba(_) => self.icone(CursorIcon::Default),
                Alvo::Barra(id, b) => { self.sobre_botao = b.map(|b| (id, b)); self.icone(CursorIcon::Default) }
                Alvo::Borda(_, l) => self.icone(icone_de(l)),
                _ => self.icone(CursorIcon::Default),
            }
        }
        if antes != self.sobre_botao { self.sujo = true; self.parou_no_maximizar() }
    }
    /// Mouse parado 450 ms no botão maximizar: a barra abre os layouts de encaixe.
    fn parou_no_maximizar(&mut self) {
        if let Some(t) = self.espera_layouts.take() { self.laco.remove(t) }
        let (Some((id, crate::desenho::Botao::Max)), Some(b)) = (self.sobre_botao, self.barra.clone()) else { return };
        let t = Timer::from_duration(std::time::Duration::from_millis(450));
        self.espera_layouts = self.laco.insert_source(t, move |_, _, e| {
            e.espera_layouts = None;
            if let Some(j) = e.jans.get(&id).filter(|_| e.botao_apertado.is_none()) {
                let (x, y) = (j.geo.loc.x + j.geo.size.w - 69, j.geo.loc.y);
                e.iniciar_programa(&format!("exec '{b}' layouts {} {x} {y}", e.jans[&id].endereco()));
            }
            TimeoutAction::Drop
        }).ok();
    }

    pub fn arrastar_mover(&mut self, id: u64) {
        let p = self.ponteiro.current_location();
        let ponteiro = self.ponteiro.clone();
        ponteiro.unset_grab(self, SERIAL_COUNTER.next_serial(), 0);
        self.botoes_no_app.clear();
        self.arrasto = Some(Arrasto { id, tipo: TipoArrasto::Talvez, inicio: p, encaixe: None, paleta: false, escolha: None });
        self.icone(CursorIcon::Default);
    }
    pub fn arrastar_redimensionar(&mut self, id: u64, lados: Lados) {
        let ponteiro = self.ponteiro.clone();
        ponteiro.unset_grab(self, SERIAL_COUNTER.next_serial(), 0);
        self.botoes_no_app.clear();
        let geo = self.jans[&id].geo;
        self.arrasto = Some(Arrasto { id, tipo: TipoArrasto::Redimensionar { lados, geo }, inicio: ponteiro.current_location(), encaixe: None, paleta: false, escolha: None });
        self.icone(icone_de(lados));
    }

    fn seguir_arrasto(&mut self, p: Point<f64, Logical>) {
        let Some(mut a) = self.arrasto else { return };
        let Some(j) = self.jans.get(&a.id) else { self.arrasto = None; return };
        let d = p - a.inicio;
        match a.tipo {
            TipoArrasto::Talvez => {
                if d.x.abs() < 6.0 && d.y.abs() < 6.0 { return }
                let e = j.externa();
                // solta: conta desde onde apertou, para a janela não pular os pixels da folga
                let mut base = a.inicio;
                if j.modo != Modo::Solta {
                    base = p;
                    let Some(util) = self.mon_da_janela(j).map(|m| m.util()) else { return };
                    let fx = ((a.inicio.x - e.loc.x as f64) / e.size.w as f64).clamp(0.0, 1.0);
                    let fy = (a.inicio.y - e.loc.y as f64).max(0.0);
                    let g = soltar_sob_cursor(j.solta, util, j.alt_barra(), (p.x, p.y), fx, fy);
                    let j = self.jans.get_mut(&a.id).unwrap();
                    (j.modo, j.geo, j.anim) = (Modo::Solta, g, None);
                    self.aplicar(a.id, None);
                    self.lista_mudou(a.id);
                }
                let g = self.jans[&a.id].geo.loc.to_f64();
                a.tipo = TipoArrasto::Mover { dx: base.x - g.x, dy: base.y - g.y };
                self.ultimo_clique_barra = None; // foi arrasto, não meio clique duplo
            }
            TipoArrasto::Mover { dx, dy } => {
                let util_y = self.mon_ativo().map(|m| m.util().loc.y).unwrap_or(0);
                let j = self.jans.get_mut(&a.id).unwrap();
                let hb = j.alt_barra();
                j.geo.loc = ((p.x - dx).round() as i32, ((p.y - dy).round() as i32).max(util_y + hb)).into();
                if let Some(x) = j.window.x11_surface() { let _ = x.configure(j.geo); }
                self.colocar_no_espaco(a.id);
                if j_pode_encaixar(self, a.id) {
                    let tela = self.mon_ativo().map(|m| m.tela());
                    let cursor = (p.x, p.y);
                    let aberta = tela.is_some_and(|t| paleta_aberta(t, cursor, a.paleta));
                    let escolha = tela.filter(|_| aberta).and_then(|t| escolha_na_paleta(t, cursor));
                    a.paleta = aberta;
                    a.escolha = escolha;
                    a.encaixe = match escolha {
                        Some((l, z)) => Some(Modo::Zona(LAYOUTS[l][z])),
                        None => tela.and_then(|t| encaixe_da_borda(t, cursor)),
                    };
                } else {
                    a.paleta = false;
                    a.escolha = None;
                    a.encaixe = None;
                }
            }
            TipoArrasto::Redimensionar { lados: (e, dr, t, b), geo } => {
                let (min, max) = limites(self, a.id);
                let mut w = geo.size.w + if dr { d.x as i32 } else if e { -d.x as i32 } else { 0 };
                let mut h = geo.size.h + if b { d.y as i32 } else if t { -d.y as i32 } else { 0 };
                w = w.clamp(min.0, max.0);
                h = h.clamp(min.1, max.1);
                let j = self.jans.get_mut(&a.id).unwrap();
                j.modo = Modo::Solta;
                j.ancora = (e.then_some(geo.loc.x + geo.size.w), t.then_some(geo.loc.y + geo.size.h));
                if let Some(top) = j.window.toplevel() {
                    top.with_pending_state(|s| s.size = Some((w, h).into()));
                    top.send_pending_configure();
                } else if let Some(x) = j.window.x11_surface() {
                    if let Some(d) = j.ancora.0 { j.geo.loc.x = d - w }
                    if let Some(d) = j.ancora.1 { j.geo.loc.y = d - h }
                    j.geo.size = (w, h).into();
                    let _ = x.configure(j.geo);
                    self.colocar_no_espaco(a.id);
                }
            }
        }
        self.arrasto = Some(a);
    }

    fn soltar_arrasto(&mut self) {
        let Some(a) = self.arrasto.take() else { return };
        if !self.jans.contains_key(&a.id) { return }
        self.sujo = true;
        // solta em outro monitor: passa a ser da área que está nele
        let p = self.ponteiro.current_location();
        if let (TipoArrasto::Mover { .. }, Some(area)) = (a.tipo, self.mons.iter().find(|m| m.tela().to_f64().contains(p)).map(|m| m.area.clone())) {
            self.jans.get_mut(&a.id).unwrap().area = area;
        }
        let encaixa = !self.e_android(a.id);
        if let Some((l, z)) = a.escolha.filter(|_| encaixa) {
            self.encaixar(a.id, LAYOUTS[l], z);
        } else {
            match a.encaixe.filter(|_| encaixa) {
                Some(Modo::Max) => self.maximizar(a.id),
                Some(Modo::Zona(z)) => self.encaixar(a.id, &[z], 0),
                _ => {}
            }
        }
        self.mover_ponteiro(p, self.agora_ms());
    }

    pub fn agora_ms(&self) -> u32 { Duration::from(self.relogio.now()).as_millis() as u32 }

    pub fn botao(&mut self, botao: u32, estado: ButtonState, tempo: u32) {
        let serial = SERIAL_COUNTER.next_serial();
        let p = self.ponteiro.current_location();
        let ponteiro = self.ponteiro.clone();
        self.super_armado = None;
        let aperta = estado == ButtonState::Pressed;
        if !aperta {
            if self.arrasto.is_some() { return self.soltar_arrasto() }
            if let Some((id, b)) = self.botao_apertado.take() {
                self.sujo = true;
                if self.sobre_botao == Some((id, b)) && self.jans.contains_key(&id) {
                    match b { Botao::Fechar => self.pedir_fechar(id), Botao::Max => self.alternar(id), Botao::Min => self.minimizar(id) }
                }
                return;
            }
        }
        if aperta && !ponteiro.is_grabbed() && !self.trava.ativa {
            let mods = self.seat.get_keyboard().map(|t| mods_de(&t.modifier_state())).unwrap_or(0);
            let alvo = self.alvo(p);
            let janela = match &alvo { Alvo::Superficie { janela, .. } => *janela, Alvo::Barra(i, _) | Alvo::Borda(i, _) => Some(*i), Alvo::Aba(i) if botao == ESQUERDO => Some(*i), _ => None };
            if let Some(id) = janela {
                if self.ativa != Some(id) || self.ordem.last() != Some(&id) || !matches!(self.seat.get_keyboard().and_then(|t| t.current_focus()), Some(Foco::Janela(_))) {
                    self.focar(Some(id));
                }
                if mods == SUPER && !self.jans[&id].cheia {
                    match botao {
                        ESQUERDO => return self.arrastar_mover(id),
                        DIREITO => {
                            let e = self.jans[&id].externa();
                            let (dir, baixo) = (p.x > (e.loc.x + e.size.w / 2) as f64, p.y > (e.loc.y + e.size.h / 2) as f64);
                            return self.arrastar_redimensionar(id, (!dir, dir, !baixo, baixo));
                        }
                        _ => {}
                    }
                }
            }
            match alvo {
                Alvo::Barra(id, Some(b)) if botao == ESQUERDO => { self.botao_apertado = Some((id, b)); self.sujo = true; return }
                Alvo::Aba(id) if botao == ESQUERDO => return self.arrastar_mover(id),
                Alvo::Aba(id) if botao == MEIO => return self.pedir_fechar(id),
                Alvo::Barra(id, None) if botao == ESQUERDO => {
                    let duplo = self.ultimo_clique_barra.is_some_and(|(i, t)| i == id && t.elapsed() < Duration::from_millis(400));
                    self.ultimo_clique_barra = if duplo { None } else { Some((id, Instant::now())) };
                    return if duplo { self.alternar(id) } else { self.arrastar_mover(id) };
                }
                Alvo::Borda(id, l) if botao == ESQUERDO => return self.arrastar_redimensionar(id, l),
                Alvo::Superficie { ref s, painel: true, .. } => {
                    let quer = self.camada_da_superficie(&Self::raiz(s)).filter(|(_, l)| l.can_receive_keyboard_focus());
                    if let (Some((_, l)), Some(t)) = (quer, self.seat.get_keyboard()) {
                        t.set_focus(self, Some(Foco::Superficie(l.wl_surface().clone())), serial);
                    }
                }
                _ => {}
            }
            if let Some(i) = self.achar_atalho(mods, |g| matches!(g, Gatilho::Botao(b) if *b == botao)) { return self.disparar(i) }
        }
        // o app só vê o soltar de um botão que ele viu apertar
        if aperta { self.botoes_no_app.push(botao) }
        else if let Some(i) = self.botoes_no_app.iter().position(|b| *b == botao) { self.botoes_no_app.remove(i); }
        else { return }
        ponteiro.button(self, &ButtonEvent { button: botao, state: estado, serial, time: tempo });
        ponteiro.frame(self);
    }

    fn achar_atalho(&self, mods: u8, casa: impl Fn(&Gatilho) -> bool) -> Option<usize> {
        self.config.atalhos.iter().rev().find(|a| a.mods == mods && !a.soltar && casa(&a.gatilho)).map(|a| a.indice)
    }
    /// Só fica com o gesto se a configuração pede (`simba.gesture`); senão ele segue para o app.
    pub fn gesto_comecou(&mut self, dedos: u32) -> bool {
        if self.trava.ativa || !self.config.gestos.iter().any(|g| g.dedos == dedos) { return false }
        self.gesto = Some((dedos, 0.0, 0.0));
        true
    }
    pub fn gesto_acabou(&mut self, desistiu: bool) {
        let Some((dedos, x, y)) = self.gesto.take() else { return };
        // curto demais = desistiu
        if desistiu || self.trava.ativa || x.abs().max(y.abs()) < 80.0 { return }
        let (eixo, lado) = if x.abs() > y.abs() { ("horizontal", if x < 0.0 { "left" } else { "right" }) } else { ("vertical", if y < 0.0 { "up" } else { "down" }) };
        let Some(g) = self.config.gestos.iter().find(|g| g.dedos == dedos && [eixo, lado, &lado[..1], "swipe"].contains(&g.direcao.as_str())).cloned() else { return };
        if g.area {
            // o conteúdo acompanha os dedos: para a esquerda vem a próxima
            if let Some(a) = self.resolver_area(if lado == "left" || lado == "up" { "+1" } else { "-1" }) { self.ir_para(&a) }
        } else {
            self.retratar();
            if let Err(e) = self.config.disparar_gesto(g.indice) { tracing::warn!("gesto: {e}") }
            self.executar_pendentes();
        }
    }
    fn disparar(&mut self, indice: usize) {
        self.retratar();
        if let Err(e) = self.config.disparar_atalho(indice) { tracing::warn!("atalho: {e}") }
        self.executar_pendentes();
    }

    pub fn tecla(&mut self, codigo: Keycode, estado: KeyState, tempo: u32) {
        let Some(teclado) = self.seat.get_keyboard() else { return };
        let serial = SERIAL_COUNTER.next_serial();
        let aperta = estado == KeyState::Pressed;
        let cru = codigo.raw();
        if let Some(t) = self.repeticao.take() { self.laco.remove(t) }
        // jogo ou máquina virtual pediu todas as teclas
        let inibido = teclado.current_focus().and_then(|f| smithay::wayland::seat::WaylandFocus::wl_surface(&f).map(|s| s.into_owned()))
            .and_then(|s| self.seat.keyboard_shortcuts_inhibitor_for_surface(&s)).is_some_and(|i| i.is_active());

        // Super sozinho (apertar e soltar em menos de 0,9 s) abre o Iniciar
        const SUPERS: [u32; 2] = [133, 134];
        let mut iniciar = false;
        if SUPERS.contains(&cru) {
            if aperta { self.super_armado = Some(Instant::now()) }
            else { iniciar = self.super_armado.take().is_some_and(|t| t.elapsed() < Duration::from_millis(900)) && !self.trava.ativa && !inibido }
        } else if aperta { self.super_armado = None }

        let achados = teclado.input(self, codigo, estado, serial, tempo, |e, m, tecla| {
            let sym = tecla.modified_sym();
            // Ctrl+Alt+F1..F12: outro terminal, funciona até com a tela bloqueada
            if aperta && (Keysym::XF86_Switch_VT_1.raw()..=Keysym::XF86_Switch_VT_12.raw()).contains(&sym.raw()) {
                e.saida.trocar_vt((sym.raw() - Keysym::XF86_Switch_VT_1.raw() + 1) as i32);
                return FilterResult::Intercept(vec![]);
            }
            let mods = mods_de(m);
            let bases: Vec<Keysym> = tecla.raw_syms().iter().map(|s| minuscula(*s)).collect();
            let trava = e.trava.ativa;
            let casa = |g: &Gatilho| match g { Gatilho::Tecla(s) => bases.contains(s), Gatilho::Codigo(c) => *c == cru, _ => false };
            let l: Vec<_> = e.config.atalhos.iter()
                .filter(|a| a.soltar != aperta && (a.mods == mods || (a.soltar && a.mods & !mods == 0)) && casa(&a.gatilho) && (!trava || a.bloqueado) && !inibido)
                .cloned().collect();
            if aperta && l.is_empty() && !trava && !inibido {
                if let Some(id) = e.globais.achar(mods, |g| casa(g) || *g == Gatilho::Tecla(minuscula(sym))) {
                    e.globais.presos.push((cru, id.clone()));
                    e.teclas_presas.push(cru);
                    e.avisar("atalhoglobal", &format!("1,{id}"));
                    return FilterResult::Intercept(vec![]);
                }
            }
            if !aperta {
                if let Some(i) = e.globais.presos.iter().position(|p| p.0 == cru) {
                    let id = e.globais.presos.remove(i).1;
                    e.avisar("atalhoglobal", &format!("0,{id}"));
                }
            }
            if aperta {
                if l.iter().any(|a| !a.deixa_passar) { e.teclas_presas.push(cru); return FilterResult::Intercept(l) }
                e.teclas_presas.retain(|c| *c != cru);
                if !l.is_empty() { e.pendentes_da_tecla(l) }
                FilterResult::Forward
            } else if e.teclas_presas.contains(&cru) {
                e.teclas_presas.retain(|c| *c != cru);
                FilterResult::Intercept(l)
            } else {
                if !l.is_empty() { e.pendentes_da_tecla(l) }
                FilterResult::Forward
            }
        });
        for a in achados.into_iter().flatten() {
            self.disparar(a.indice);
            if a.repete && aperta {
                let i = a.indice;
                let passo = Duration::from_millis(1000 / self.config.numero("input:repeat_rate", 40.0).max(1.0) as u64);
                let atraso = Duration::from_millis(self.config.numero("input:repeat_delay", 250.0) as u64);
                self.repeticao = self.laco.insert_source(Timer::from_duration(atraso), move |_, _, e| { e.disparar(i); TimeoutAction::ToDuration(passo) }).ok();
            }
        }
        if iniciar { self.iniciar_programa("/usr/bin/configuracoes menu-iniciar") }
    }

    /// Atalhos que deixam a tecla passar para o app: rodam depois que ela for entregue.
    fn pendentes_da_tecla(&mut self, l: Vec<crate::config::Atalho>) {
        self.laco.insert_idle(move |e| for a in l { e.disparar(a.indice) });
    }

    /// Tecla sintética para a janela em foco (copiar/colar universal), sem passar pelos atalhos.
    pub fn simular_tecla(&mut self, mods: &str, tecla: &str, aperta: bool) {
        let Some(t) = self.seat.get_keyboard() else { return };
        let Some((_, Gatilho::Tecla(alvo))) = ler_teclas(tecla) else { return };
        let achar = |e: &mut Self, s: Keysym| t.with_xkb_state(e, |c| {
            let x = c.xkb().lock().unwrap();
            // Seguro: o mapa só é lido durante o empréstimo
            let k = unsafe { x.keymap() };
            (k.min_keycode().raw()..=k.max_keycode().raw()).map(Keycode::new).find(|k2| k.key_get_syms_by_level(*k2, 0, 0).contains(&s))
        });
        let mut codigos = vec![];
        for m in mods.split_whitespace() {
            let s = match m.to_ascii_uppercase().as_str() { "CTRL" => Keysym::Control_L, "SHIFT" => Keysym::Shift_L, "ALT" => Keysym::Alt_L, _ => continue };
            codigos.extend(achar(self, s));
        }
        codigos.extend(achar(self, alvo));
        if !aperta { codigos.reverse() }
        // o Super que disparou o atalho não pode chegar junto no app
        let supers: Vec<Keycode> = t.pressed_keys().into_iter().filter(|k| [133, 134].contains(&k.raw())).collect();
        let tempo = self.agora_ms();
        let st = if aperta { KeyState::Pressed } else { KeyState::Released };
        let mandar = |e: &mut Self, k, s| { t.input::<(), _>(e, k, s, SERIAL_COUNTER.next_serial(), tempo, |_, _, _| FilterResult::Forward); };
        if aperta { for k in &supers { mandar(self, *k, KeyState::Released) } }
        for c in codigos { mandar(self, c, st) }
    }

    pub fn atividade(&mut self) {
        let s = self.seat.clone();
        self.ocioso_state.notify_activity(&s);
        self.saida.acordar();
    }

    pub fn tratar<B: InputBackend>(&mut self, ev: InputEvent<B>) {
        use smithay::backend::input::KeyState;
        // soltar a tecla do atalho que apagou a tela não pode reacendê-la
        let acende = match &ev {
            InputEvent::Keyboard { event } => event.state() == KeyState::Pressed && self.config.ligado("misc:key_press_enables_dpms", true),
            InputEvent::PointerMotion { .. } | InputEvent::PointerMotionAbsolute { .. } | InputEvent::PointerAxis { .. } => self.config.ligado("misc:mouse_move_enables_dpms", true),
            InputEvent::PointerButton { event } => event.state() == ButtonState::Pressed,
            _ => false,
        };
        // alguém usando o computador ao vivo (mouse, clique, rolagem ou teclado); os aparelhos do Simba Remoto não contam
        use smithay::backend::input::{Device, Event};
        let fisico = match &ev {
            InputEvent::PointerMotion { .. } | InputEvent::PointerMotionAbsolute { .. } => true,
            InputEvent::Keyboard { event } => event.state() == KeyState::Pressed && !event.device().name().starts_with("Simba Remoto"),
            InputEvent::PointerButton { event } => !event.device().name().starts_with("Simba Remoto"),
            InputEvent::PointerAxis { event } => !event.device().name().starts_with("Simba Remoto"),
            _ => false,
        };
        if fisico { self.mouse_fisico = Some(std::time::Instant::now()) }
        if acende { self.acender(None) }
        if !matches!(ev, InputEvent::DeviceAdded { .. } | InputEvent::DeviceRemoved { .. }) { self.atividade() }
        match ev {
            InputEvent::Keyboard { event } => {
                self.teclado_em_uso(&smithay::backend::input::Device::name(&smithay::backend::input::Event::device(&event)));
                self.tecla(event.key_code(), event.state(), event.time_msec())
            }
            InputEvent::PointerMotion { event } => {
                let d = event.delta();
                let p = self.ponteiro.current_location();
                let ponteiro = self.ponteiro.clone();
                let foco = self.foco_do_ponteiro(p);
                ponteiro.relative_motion(self, foco.clone(), &RelativeMotionEvent { delta: d, delta_unaccel: event.delta_unaccel(), utime: event.time() });
                // jogo prendeu o mouse?
                let mut novo = p + d;
                if let Some((s, em)) = &foco {
                    let mut preso = false;
                    with_pointer_constraint(s, &ponteiro, |c| match c.as_deref().filter(|c| c.is_active()) {
                        Some(PointerConstraint::Locked(_)) => preso = true,
                        Some(PointerConstraint::Confined(_)) => {
                            let t = smithay::backend::renderer::utils::with_renderer_surface_state(s, |r| r.surface_size()).flatten().unwrap_or_default().to_f64();
                            novo.x = novo.x.clamp(em.x, em.x + t.w - 1.0);
                            novo.y = novo.y.clamp(em.y, em.y + t.h - 1.0);
                        }
                        None => {}
                    });
                    if preso { ponteiro.frame(self); return }
                }
                self.mover_ponteiro(novo, event.time_msec());
                if let Some(s) = ponteiro.current_focus() {
                    with_pointer_constraint(&s, &ponteiro, |c| if let Some(c) = c { if !c.is_active() { c.activate() } });
                }
            }
            InputEvent::PointerMotionAbsolute { event } => {
                let Some(t) = self.mons.first().map(|m| m.tela()) else { return };
                self.mover_ponteiro(event.position_transformed(t.size) + t.loc.to_f64(), event.time_msec());
            }
            InputEvent::PointerButton { event } => self.botao(event.button_code(), event.state(), event.time_msec()),
            InputEvent::PointerAxis { event } => self.rolar::<B>(event),
            InputEvent::GestureSwipeBegin { event } => {
                if self.gesto_comecou(event.fingers()) { return }
                let p = self.ponteiro.clone();
                p.gesture_swipe_begin(self, &GestureSwipeBeginEvent { serial: SERIAL_COUNTER.next_serial(), time: event.time_msec(), fingers: event.fingers() });
            }
            InputEvent::GestureSwipeUpdate { event } => {
                if let Some(g) = &mut self.gesto { let d = event.delta(); (g.1, g.2) = (g.1 + d.x, g.2 + d.y); return }
                let p = self.ponteiro.clone();
                p.gesture_swipe_update(self, &GestureSwipeUpdateEvent { time: event.time_msec(), delta: event.delta() });
            }
            InputEvent::GestureSwipeEnd { event } => {
                if self.gesto.is_some() { return self.gesto_acabou(event.cancelled()) }
                let p = self.ponteiro.clone();
                p.gesture_swipe_end(self, &GestureSwipeEndEvent { serial: SERIAL_COUNTER.next_serial(), time: event.time_msec(), cancelled: event.cancelled() });
            }
            InputEvent::GestureHoldBegin { event } => {
                let p = self.ponteiro.clone();
                p.gesture_hold_begin(self, &GestureHoldBeginEvent { serial: SERIAL_COUNTER.next_serial(), time: event.time_msec(), fingers: event.fingers() });
            }
            InputEvent::GestureHoldEnd { event } => {
                let p = self.ponteiro.clone();
                p.gesture_hold_end(self, &GestureHoldEndEvent { serial: SERIAL_COUNTER.next_serial(), time: event.time_msec(), cancelled: event.cancelled() });
            }
            InputEvent::SwitchToggle { event } => {
                let fechou = event.state() == SwitchState::On;
                let i = self.config.atalhos.iter().find(|a| a.gatilho == Gatilho::Interruptor(fechou)).map(|a| a.indice);
                if let Some(i) = i { self.disparar(i) }
            }
            _ => {}
        }
    }

    fn rolar<B: InputBackend>(&mut self, ev: B::PointerAxisEvent) {
        let v120 = ev.amount_v120(Axis::Vertical);
        let passo = |a| ev.amount(a).unwrap_or_else(|| ev.amount_v120(a).unwrap_or(0.0) * 15.0 / 120.0);
        let dy = passo(Axis::Vertical);
        let mods = self.seat.get_keyboard().map(|t| mods_de(&t.modifier_state())).unwrap_or(0);
        if dy != 0.0 && mods != 0 && !self.trava.ativa {
            let cima = dy < 0.0;
            let a = self.config.atalhos.iter().find(|a| a.mods == mods && a.gatilho == Gatilho::Roda(cima)).cloned();
            // no touchpad a rolagem vem em dezenas de pedacinhos: só a roda do mouse troca de área
            if let Some(a) = a.filter(|a| v120.is_some() || !a.deixa_passar) {
                if v120.is_some() { self.disparar(a.indice) }
                if !a.deixa_passar { return }
            }
        }
        let fator = if ev.source() == AxisSource::Finger { self.config.numero("input:touchpad:scroll_factor", 1.0) } else { 1.0 };
        let mut q = AxisFrame::new(ev.time_msec()).source(ev.source());
        for a in [Axis::Horizontal, Axis::Vertical] {
            let v = passo(a) * fator;
            if v != 0.0 {
                q = q.relative_direction(a, ev.relative_direction(a)).value(a, v);
                if let Some(d) = ev.amount_v120(a) { q = q.v120(a, d as i32) }
            } else if ev.source() == AxisSource::Finger && ev.amount(a) == Some(0.0) { q = q.stop(a) }
        }
        let p = self.ponteiro.clone();
        p.axis(self, q);
        p.frame(self);
    }
}

fn j_pode_encaixar(e: &Simba, id: u64) -> bool { !e.jans[&id].flutua }

fn icone_de((e, d, t, b): Lados) -> CursorIcon {
    match (e, d, t, b) {
        (true, _, true, _) => CursorIcon::NwResize,
        (_, true, true, _) => CursorIcon::NeResize,
        (true, _, _, true) => CursorIcon::SwResize,
        (_, true, _, true) => CursorIcon::SeResize,
        (true, ..) | (_, true, ..) => CursorIcon::EwResize,
        _ => CursorIcon::NsResize,
    }
}

fn limites(e: &Simba, id: u64) -> ((i32, i32), (i32, i32)) {
    use smithay::wayland::{compositor::with_states, shell::xdg::SurfaceCachedState};
    let w = &e.jans[&id].window;
    let (min, max) = if let Some(t) = w.toplevel() {
        with_states(t.wl_surface(), |s| { let mut c = s.cached_state.get::<SurfaceCachedState>(); (c.current().min_size, c.current().max_size) })
    } else {
        let x = w.x11_surface().unwrap();
        (x.min_size().unwrap_or_default(), x.max_size().unwrap_or_default())
    };
    let teto = |v: i32| if v > 0 { v } else { i32::MAX };
    let min = (min.w.max(120), min.h.max(40));
    (min, (teto(max.w).max(min.0), teto(max.h).max(min.1)))
}
