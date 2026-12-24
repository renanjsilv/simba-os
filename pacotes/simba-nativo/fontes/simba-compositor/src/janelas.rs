//! Gestão de janelas estilo Windows 11: toda janela abre maximizada, encaixa em zonas,
//! restaura para onde estava, e existe uma única ordem de empilhamento.

use crate::{
    animacao::{Anim, TipoAnim},
    config::{mudar_etiqueta, Acao},
    estado::{classe_titulo, tem_buffer, Simba},
    foco::Foco,
    geometria::*,
};
use serde_json::Value;
use smithay::{
    desktop::{layer_map_for_output, Window},
    input::keyboard::KeyboardHandle,
    output::Output,
    reexports::{
        calloop::timer::{TimeoutAction, Timer},
        wayland_protocols::xdg::shell::server::xdg_toplevel::State as Est,
        wayland_server::{Resource, protocol::wl_surface::WlSurface},
    },
    utils::{IsAlive, SERIAL_COUNTER},
    wayland::{
        compositor::with_states,
        input_method::InputMethodKeyboardGrab,
        seat::WaylandFocus,
        shell::{wlr_layer::{KeyboardInteractivity, Layer}, xdg::SurfaceCachedState},
    },
};
use std::time::Duration;

pub const MINIMIZADAS: &str = "special:minimizadas";

pub struct Jan {
    pub id: u64,
    pub window: Window,
    pub modo: Modo,
    /// Conteúdo do app na tela, sem a barra de título.
    pub geo: Ret,
    pub solta: Option<Ret>,
    pub area: String,
    pub minimizada: bool,
    pub cheia: bool,
    pub fixa: bool,
    pub flutua: bool,
    pub barra: bool,
    /// Barra imposta por regra do usuário, acima do que o app negociar.
    pub barra_imposta: Option<bool>,
    pub mapeada: bool,
    pub decidida: bool,
    pub pediu_max: bool,
    pub sem_foco: bool,
    /// Regra `no_screen_share`: nunca aparece em captura nem compartilhamento.
    pub sem_captura: bool,
    /// Regra `no_blur`: nada de desfoque atrás.
    pub sem_desfoque: bool,
    pub classe: String,
    pub titulo: String,
    pub inicial: (String, String),
    pub etiquetas: Vec<String>,
    pub opacidade: (f32, f32),
    /// A opacidade da regra, enquanto a pessoa pediu a janela opaca.
    pub opaca: Option<(f32, f32)>,
    pub foco_em: u64,
    pub anim: Option<Anim>,
    /// Lado que fica parado enquanto redimensiona pela esquerda/topo: (direita, base).
    pub ancora: (Option<i32>, Option<i32>),
    /// Centralizar quando o app disser o tamanho dele.
    pub centrar: bool,
    /// Regra `move`: a janela mora ali (e continua encostada se mudar de tamanho).
    pub lugar: Option<(String, String)>,
    pub sem_foco_inicial: bool,
    /// A imagem de despedida já foi guardada (app soltou a imagem antes de fechar).
    pub fotografada: bool,
    pub grupo: Option<u64>,
    /// Aba escondida: outra janela do grupo está na frente.
    pub atras: bool,
    pub estilo_anim: Option<String>,
}
impl Jan {
    pub fn numero(&self) -> u64 { 0x51ba_0000 + self.id }
    pub fn endereco(&self) -> String { format!("0x{:x}", self.numero()) }
    /// O que fica acima do conteúdo: abas do grupo e barra de título.
    pub fn alt_barra(&self) -> i32 { if self.cheia { 0 } else { self.alt_abas() + if self.barra { ALTURA_BARRA } else { 0 } } }
    pub fn alt_abas(&self) -> i32 { if self.grupo.is_some() && !self.cheia { crate::grupos::ALTURA_ABAS } else { 0 } }
    pub fn externa(&self) -> Ret { externa(self.geo, self.alt_barra()) }
    pub fn pid(&self, dh: &smithay::reexports::wayland_server::DisplayHandle) -> i32 {
        if let Some(x) = self.window.x11_surface() { return x.pid().unwrap_or(0) as i32 }
        self.window.wl_surface().and_then(|s| s.client()).and_then(|c| c.get_credentials(dh).ok()).map(|c| c.pid).unwrap_or(0)
    }
}

pub struct Mon {
    pub id: i32,
    pub output: Output,
    pub area: String,
    pub especial: Option<String>,
    pub anterior: String,
}
impl Mon {
    pub fn tela(&self) -> Ret {
        let m = self.output.current_mode().map(|m| m.size).unwrap_or((1, 1).into());
        let m = self.output.current_transform().transform_size(m);
        let e = self.output.current_scale().fractional_scale();
        let l = self.output.current_location();
        ret(l.x, l.y, (m.w as f64 / e).round() as i32, (m.h as f64 / e).round() as i32)
    }
    /// Tela menos as barras.
    pub fn util(&self) -> Ret {
        let z = layer_map_for_output(&self.output).non_exclusive_zone();
        let t = self.tela();
        if z.size.w <= 0 || z.size.h <= 0 { return t }
        Ret::new(t.loc + z.loc, z.size)
    }
}

impl Simba {
    // ── consultas ──────────────────────────────────────────────────────────
    pub fn mon_ativo(&self) -> Option<&Mon> {
        let p = self.ponteiro.current_location();
        self.mons.iter().find(|m| m.tela().to_f64().contains(p)).or(self.mons.first())
    }
    pub fn mon_da_area(&self, a: &str) -> Option<&Mon> {
        self.mons.iter().find(|m| m.area == a || m.especial.as_deref() == Some(a))
    }
    pub fn mon_da_janela(&self, j: &Jan) -> Option<&Mon> {
        let c = smithay::utils::Point::<f64, smithay::utils::Logical>::from((j.geo.loc.x as f64 + j.geo.size.w as f64 / 2.0, j.geo.loc.y as f64 + j.geo.size.h as f64 / 2.0));
        self.mon_da_area(&j.area)
            .or_else(|| self.mons.iter().find(|m| m.tela().to_f64().contains(c)))
            .or(self.mons.first())
    }
    pub fn visivel(&self, j: &Jan) -> bool {
        j.mapeada && !j.minimizada && !j.atras && (j.fixa || self.mon_da_area(&j.area).is_some())
    }
    pub fn por_endereco(&self, e: &str) -> Option<u64> {
        self.jans.values().find(|j| j.endereco() == e).map(|j| j.id)
    }
    /// Endereço puro, "address:0x..", "class:.." ou nada (janela ativa).
    pub fn escolher(&self, v: Option<&Value>) -> Option<u64> {
        let Some(t) = v.and_then(Value::as_str).filter(|t| !t.is_empty()) else { return self.ativa };
        if t == "activewindow" { return self.ativa }
        if let Some(c) = t.strip_prefix("class:") {
            let re = regex::Regex::new(&format!("^(?:{c})$")).ok()?;
            return self.jans.values().filter(|j| j.mapeada && re.is_match(&j.classe)).max_by_key(|j| j.foco_em).map(|j| j.id);
        }
        self.por_endereco(t.strip_prefix("address:").unwrap_or(t))
    }
    pub fn tela_cheia_em(&self, m: &Mon) -> Option<u64> {
        self.ordem.iter().rev().copied().find(|i| {
            let j = &self.jans[i];
            j.cheia && self.visivel(j) && m.area == j.area
        })
    }

    // ── nascer e morrer ────────────────────────────────────────────────────
    pub fn nova_janela(&mut self, window: Window) -> u64 {
        let id = self.prox_id;
        self.prox_id += 1;
        let area = self.mon_ativo().map(|m| m.especial.clone().unwrap_or(m.area.clone())).unwrap_or("1".into());
        self.jans.insert(id, Jan {
            id, window, modo: Modo::Solta, geo: ret(0, 0, 1, 1), solta: None, area, minimizada: false, cheia: false,
            fixa: false, flutua: false, barra: false, barra_imposta: None, mapeada: false, decidida: false, pediu_max: false, sem_foco: false, sem_captura: false, sem_desfoque: false,
            classe: String::new(), titulo: String::new(), inicial: Default::default(), etiquetas: vec![],
            opacidade: (1.0, 1.0), opaca: None, foco_em: 0, anim: None, ancora: (None, None), centrar: false, lugar: None, sem_foco_inicial: false, fotografada: false, grupo: None, atras: false, estilo_anim: None,
        });
        id
    }

    /// Escolhe estado, tamanho e lugar antes de o app desenhar o primeiro quadro.
    pub fn decidir_janela(&mut self, id: u64) {
        let Some(util) = self.mon_ativo().map(|m| m.util()) else { return };
        let j = &self.jans[&id];
        let (classe, titulo, dialogo, x11) = if let Some(t) = j.window.toplevel() {
            let (c, n) = classe_titulo(t);
            let (min, max) = with_states(t.wl_surface(), |s| {
                let mut c = s.cached_state.get::<SurfaceCachedState>();
                (c.current().min_size, c.current().max_size)
            });
            let fixo = max.w > 0 && max.h > 0 && min == max;
            (c, n, t.parent().is_some() || fixo, None)
        } else {
            let x = j.window.x11_surface().unwrap();
            let fixo = matches!((x.min_size(), x.max_size()), (Some(a), Some(b)) if a == b && a.w > 0);
            (x.class(), x.title(), x.is_popup() || x.is_transient_for().is_some() || fixo, Some(x.geometry()))
        };
        let d = self.config.decidir(&classe, &titulo, x11.is_some());
        let flutua = d.flutua.unwrap_or(dialogo);
        let j = self.jans.get_mut(&id).unwrap();
        j.decidida = true;
        j.sem_captura = d.sem_captura;
        j.sem_desfoque = d.sem_desfoque;
        (j.lugar, j.sem_foco_inicial) = (d.lugar, d.sem_foco_inicial);
        j.estilo_anim = d.estilo_anim;
        j.inicial = (classe.clone(), titulo.clone());
        (j.classe, j.titulo) = (classe, titulo);
        (j.etiquetas, j.opacidade) = (d.etiquetas, d.opacidade);
        (j.fixa, j.sem_foco, j.flutua) = (d.fixa, d.sem_foco, flutua);
        if let Some(a) = d.area { j.area = a }
        j.barra_imposta = d.barra;
        if let Some(b) = d.barra { j.barra = b }
        let hb = j.alt_barra();
        // janela do Android nasce do tamanho da tela dele, mesmo pedindo para maximizar (é como o Waydroid mede a tela)
        if j.classe == "Waydroid" || j.classe.starts_with("waydroid.") { j.pediu_max = false }
        if flutua && !j.pediu_max {
            j.modo = Modo::Solta;
            j.centrar = true;
            if let Some((w, h)) = d.tamanho {
                j.geo = conteudo(centralizar(util, w, h + hb), hb);
                j.centrar = false;
            } else if let Some(g) = x11 {
                let c = centralizar(util, g.size.w, g.size.h + hb);
                // janela X11 que já escolheu um lugar na tela fica nele
                j.geo = if g.loc.x > 0 && g.loc.y > 0 { conteudo(manter_na_area(externa(g, hb), util), hb) } else { conteudo(c, hb) };
                j.centrar = false;
            }
        } else {
            j.modo = Modo::Max;
            j.geo = conteudo(util, hb);
        }
        if d.tela_cheia { j.cheia = true }
        self.aplicar(id, None);
    }

    pub fn commit_janela(&mut self, id: u64) {
        let j = &self.jans[&id];
        let Some(s) = j.window.wl_surface().map(|s| s.into_owned()) else { return };
        if let Some(t) = j.window.toplevel() {
            if !t.is_initial_configure_sent() {
                self.decidir_janela(id);
                self.jans[&id].window.toplevel().unwrap().send_configure();
                return;
            }
        }
        match (tem_buffer(&s), self.jans[&id].mapeada) {
            (true, false) => self.mapear(id),
            (false, true) => self.esconder_de_vez(id),
            (true, true) => self.acompanhar_tamanho(id),
            _ => {}
        }
    }

    /// Janela solta: o tamanho é do app. As outras seguem o lugar que nós demos.
    fn acompanhar_tamanho(&mut self, id: u64) {
        let arrastando = self.arrasto.as_ref().is_some_and(|a| a.id == id);
        let util = self.mon_da_janela(&self.jans[&id]).map(|m| m.util());
        let j = self.jans.get_mut(&id).unwrap();
        if j.window.x11_surface().is_some() || j.modo != Modo::Solta || j.cheia { return }
        let t = j.window.geometry().size;
        if t.w < 1 || t == j.geo.size { return }
        // ainda está onde a regra pôs (ninguém arrastou): continua encostada no mesmo canto
        let hb = j.alt_barra();
        let na_regra = |g: Ret| { let e = externa(g, hb); no_lugar(j.lugar.as_ref()?, util?, e.size.w, e.size.h).map(|r| conteudo(r, hb)) };
        let nova = na_regra(j.geo).filter(|r| r.loc == j.geo.loc).and_then(|_| na_regra(Ret::new(j.geo.loc, t)));
        j.geo.size = t;
        if let Some(n) = nova { j.geo.loc = n.loc }
        if let Some(d) = j.ancora.0 { j.geo.loc.x = d - t.w }
        if let Some(b) = j.ancora.1 { j.geo.loc.y = b - t.h }
        if !arrastando { j.ancora = (None, None) }
        self.colocar_no_espaco(id);
    }

    pub fn mapear(&mut self, id: u64) {
        let util = self.mon_da_janela(&self.jans[&id]).map(|m| m.util()).unwrap_or(ret(0, 0, 800, 600));
        let animar = self.animacoes;
        let android = self.e_android(id);
        // Loja instalando pela Google Play: o Android trabalha escondido desde o primeiro quadro
        let oculto = self.android(id) == Some("Waydroid") && std::env::var_os("HOME").is_some_and(|h| std::path::Path::new(&h).join(".local/state/simba-android/play-oculto").exists());
        let j = self.jans.get_mut(&id).unwrap();
        if oculto { (j.area, j.sem_foco) = ("special:simba-android".into(), true) }
        j.mapeada = true;
        let hb = j.alt_barra();
        if j.modo == Modo::Solta && j.window.is_wayland() {
            let t = j.window.geometry().size;
            if j.centrar { j.geo = conteudo(centralizar(util, t.w, t.h + hb), hb) }
            j.geo.size = t;
            j.centrar = false;
            if !j.cheia && (j.pediu_max || (j.flutua && !android && cobre(j.externa(), util))) {
                j.modo = Modo::Max;
                j.geo = conteudo(util, hb);
            }
        }
        if j.modo == Modo::Solta && !j.cheia {
            let e = j.externa();
            if let Some(r) = j.lugar.as_ref().and_then(|l| no_lugar(l, util, e.size.w, e.size.h)) { j.geo = conteudo(r, hb) }
        }
        if animar { j.anim = self.config.anim_janela(TipoAnim::Abrir, j.estilo_anim.as_deref()) }
        let (e, a, c, t, sem) = (j.endereco(), j.area.clone(), j.classe.clone(), j.titulo.clone(), j.sem_foco);
        self.ordem.push(id);
        self.aplicar(id, None);
        self.avisar("openwindow", &format!("{},{a},{c},{t}", &e[2..]));
        // com um grupo em foco, a janela nova entra nele
        if let (false, Some(g), true) = (sem || self.jans[&id].flutua, self.ativa.and_then(|i| self.jans.get(&i)).filter(|j| j.area == a).and_then(|j| j.grupo), self.config.ligado("group.auto_group", true)) {
            self.entrar_no_grupo(id, g);
        }
        if !sem && !self.jans[&id].sem_foco_inicial { self.focar(Some(id)) } else { self.subir(id) }
        self.lista_mudou(id);
    }

    fn esconder_de_vez(&mut self, id: u64) {
        self.janela_morrendo(id);
        self.sair_do_grupo(id);
        let j = self.jans.get_mut(&id).unwrap();
        j.fotografada = false;
        (j.mapeada, j.decidida, j.anim) = (false, false, None);
        let (w, e) = (j.window.clone(), j.endereco());
        self.espaco.unmap_elem(&w);
        self.ordem.retain(|i| *i != id);
        self.lista_janelas.fechou(id);
        self.capturas.janela_fechou(id);
        self.avisar("closewindow", &e[2..]);
        if self.arrasto.as_ref().is_some_and(|a| a.id == id) { self.arrasto = None }
        if self.ativa == Some(id) { self.ativa = None; self.refocar() }
        self.sujo = true;
    }
    pub fn remover_janela(&mut self, id: u64) {
        if self.jans.get(&id).is_some_and(|j| j.mapeada) { self.esconder_de_vez(id) }
        self.jans.remove(&id);
        self.rever_inibidores();
    }

    pub fn titulo_mudou(&mut self, id: u64) {
        let j = self.jans.get_mut(&id).unwrap();
        let (c, t) = match (j.window.toplevel(), j.window.x11_surface()) {
            (Some(t), _) => classe_titulo(t),
            (_, Some(x)) => (x.class(), x.title()),
            _ => return,
        };
        if (&c, &t) == (&j.classe, &j.titulo) { return }
        (j.classe, j.titulo) = (c.clone(), t.clone());
        if !j.mapeada { return }
        let e = j.endereco();
        self.avisar("windowtitle", &e[2..]);
        self.avisar("windowtitlev2", &format!("{},{t}", &e[2..]));
        if self.ativa == Some(id) { self.avisar("activewindow", &format!("{c},{t}")) }
        self.sujo |= self.jans[&id].grupo.is_some();
        self.lista_mudou(id);
    }

    pub fn mudar_barra(&mut self, id: u64, tem: bool) {
        let Some(j) = self.jans.get_mut(&id) else { return };
        let tem = j.barra_imposta.unwrap_or(tem);
        if j.barra == tem { return }
        let fora = j.externa();
        j.barra = tem;
        j.geo = conteudo(fora, j.alt_barra());
        if j.decidida { self.aplicar(id, None) }
    }

    // ── lugar na tela ──────────────────────────────────────────────────────
    fn vao(&self) -> i32 {
        let v = self.config.opcao("general:gaps_in");
        v.and_then(Value::as_i64).or_else(|| v?.get("left")?.as_i64()).unwrap_or(0) as i32
    }

    /// Recalcula a caixa pelo estado da janela, avisa o app e põe na tela.
    /// `de` = de onde animar.
    pub fn aplicar(&mut self, id: u64, de: Option<Ret>) {
        let vao = self.vao();
        let Some((tela, util)) = self.mon_da_janela(&self.jans[&id]).map(|m| (m.tela(), m.util())) else { return };
        let animar = self.animacoes;
        let ativa = self.ativa == Some(id);
        let j = self.jans.get_mut(&id).unwrap();
        let hb = j.alt_barra();
        if j.cheia {
            j.geo = tela;
        } else {
            match j.modo {
                Modo::Max => j.geo = conteudo(caixa(util, None, vao), hb),
                Modo::Zona(z) => j.geo = conteudo(caixa(util, Some(z), vao), hb),
                Modo::Solta => {}
            }
        }
        if let Some(d) = de.filter(|d| animar && *d != j.geo) { j.anim = self.config.anim_janela(TipoAnim::Mover(d), None) }
        let max = j.modo == Modo::Max;
        mudar_etiqueta(&mut j.etiquetas, if max { "+janelas-max" } else { "-janelas-max" });
        if !j.flutua { mudar_etiqueta(&mut j.etiquetas, "+janelas-app") }
        if let Some(t) = j.window.toplevel() {
            let tam = (j.geo.size.w > 1).then_some(j.geo.size);
            let (cheia, modo) = (j.cheia, j.modo);
            t.with_pending_state(|e| {
                e.size = tam;
                e.bounds = Some(util.size);
                let mut por = |est, liga: bool| { if liga { e.states.set(est); } else { e.states.unset(est); } };
                por(Est::Fullscreen, cheia);
                por(Est::Maximized, modo == Modo::Max && !cheia);
                let zona = matches!(modo, Modo::Zona(_)) && !cheia;
                for x in [Est::TiledLeft, Est::TiledRight, Est::TiledTop, Est::TiledBottom] { por(x, zona) }
                por(Est::Activated, ativa);
            });
            if t.is_initial_configure_sent() { t.send_pending_configure(); }
        } else if let Some(x) = j.window.x11_surface() {
            let _ = x.set_maximized(max);
            let _ = x.set_fullscreen(j.cheia);
            let _ = x.configure(j.geo);
        }
        self.colocar_no_espaco(id);
        self.sujo = true;
    }

    pub fn colocar_no_espaco(&mut self, id: u64) {
        let j = &self.jans[&id];
        if !j.mapeada { return }
        let (w, l, v) = (j.window.clone(), j.geo.loc, self.visivel(j));
        if self.mons.len() > 1 { self.avisar_escala(j) }
        if v { self.espaco.map_element(w, l, false) } else { self.espaco.unmap_elem(&w) }
        self.sujo = true;
    }

    /// A área útil mudou (barra, monitor): maximizadas e encaixadas acompanham.
    pub fn reajustar(&mut self) {
        for id in self.jans.values().filter(|j| j.mapeada).map(|j| j.id).collect::<Vec<_>>() {
            if self.jans[&id].modo != Modo::Solta || self.jans[&id].cheia { self.aplicar(id, None) }
        }
    }

    fn lembrar(j: &mut Jan) { if j.modo == Modo::Solta && !j.cheia { j.solta = Some(j.geo) } }

    // ── ações ──────────────────────────────────────────────────────────────
    fn por_modo(&mut self, id: u64, modo: Modo) {
        let j = self.jans.get_mut(&id).unwrap();
        let de = j.geo;
        Self::lembrar(j);
        (j.modo, j.cheia) = (modo, false);
        let visivel = !std::mem::replace(&mut j.minimizada, false);
        if !self.ordem.contains(&id) { return }
        self.aplicar(id, visivel.then_some(de));
    }
    pub fn maximizar(&mut self, id: u64) { self.por_modo(id, Modo::Max); self.trazer(id) }

    /// Põe a janela na zona `n` e preenche as outras zonas com as usadas por último.
    pub fn encaixar(&mut self, id: u64, zonas: &[Zona], n: usize) {
        let Some(z) = zonas.get(n) else { return };
        let area = self.jans[&id].area.clone();
        let mut outras: Vec<&Jan> = self.jans.values()
            .filter(|j| j.id != id && j.mapeada && !j.atras && !j.flutua && !j.cheia && j.area == area).collect();
        outras.sort_by_key(|j| std::cmp::Reverse(j.foco_em));
        let outras: Vec<u64> = outras.iter().map(|j| j.id).collect();
        let resto = zonas.iter().enumerate().filter(|(k, _)| *k != n).map(|(_, z)| *z);
        for (z, o) in resto.zip(outras) {
            self.por_modo(o, Modo::Zona(z));
            self.subir(o);
            self.lista_mudou(o);
        }
        self.por_modo(id, Modo::Zona(*z));
        self.trazer(id);
    }

    pub fn lado(&mut self, id: u64, esquerda: bool) {
        let Modo::Zona(z) = self.jans[&id].modo else { return self.encaixar(id, &zonas_de(METADES), !esquerda as usize) };
        let encostada = if esquerda { z.x <= 0.001 } else { z.x + z.w >= 0.999 };
        let vizinho = self.mon_da_janela(&self.jans[&id]).map(|m| m.tela()).and_then(|t| {
            self.mons.iter().filter(|m| {
                let o = m.tela();
                if esquerda { o.loc.x + o.size.w <= t.loc.x + 1 } else { o.loc.x >= t.loc.x + t.size.w - 1 }
            }).min_by_key(|m| (m.tela().loc.x - t.loc.x).abs()).map(|m| m.area.clone())
        });
        match vizinho {
            // já encostada nesse lado: passa para o monitor vizinho, no lado de entrada
            Some(a) if encostada && z.w < 0.999 => {
                self.jans.get_mut(&id).unwrap().area = a;
                self.por_modo(id, Modo::Zona(zonas_de(METADES)[esquerda as usize]));
                self.trazer(id);
            }
            _ => self.encaixar(id, &zonas_de(METADES), !esquerda as usize),
        }
    }

    pub fn restaurar(&mut self, id: u64) {
        let Some(util) = self.mon_da_janela(&self.jans[&id]).map(|m| m.util()) else { return };
        let j = self.jans.get_mut(&id).unwrap();
        if j.modo == Modo::Solta { return }
        let de = j.geo;
        j.modo = Modo::Solta;
        j.geo = restaurada(j.solta, util, j.alt_barra());
        self.aplicar(id, Some(de));
        self.trazer(id);
    }
    pub fn alternar(&mut self, id: u64) {
        if self.pedir_android(id, "maximizar") { return }
        if self.jans[&id].modo == Modo::Solta { self.maximizar(id) } else { self.restaurar(id) }
    }
    pub fn baixo(&mut self, id: u64) {
        if self.jans[&id].modo == Modo::Solta { self.minimizar(id) } else { self.restaurar(id) }
    }
    pub fn minimizar(&mut self, id: u64) {
        let animar = self.animacoes;
        let j = self.jans.get_mut(&id).unwrap();
        if j.minimizada || !j.mapeada { return }
        j.minimizada = true;
        j.anim = if animar { self.config.anim_janela(TipoAnim::Minimizar, None) } else { None };
        let e = j.endereco();
        self.avisar("movewindow", &format!("{},{MINIMIZADAS}", &e[2..]));
        self.avisar("minimized", &format!("{},1", &e[2..]));
        self.colocar_no_espaco(id);
        self.lista_mudou(id);
        if self.ativa == Some(id) { self.ativa = None; self.refocar() }
    }
    pub fn tela_cheia(&mut self, id: u64, liga: bool) {
        let j = self.jans.get_mut(&id).unwrap();
        if j.cheia == liga { return }
        let de = j.geo;
        if liga { Self::lembrar(j) }
        j.cheia = liga;
        if !liga && j.modo == Modo::Solta { if let Some(s) = j.solta { j.geo = s } }
        let mapeada = j.mapeada;
        self.aplicar(id, mapeada.then_some(de));
        if mapeada {
            self.avisar("fullscreen", if liga { "1" } else { "0" });
            self.lista_mudou(id);
        }
    }
    // ── apps Android (Waydroid) ──
    // A janela tem de ter sempre o tamanho exato da tela do Android, e fechá-la à força derruba o próximo
    // app: por isso não encaixa, e maximizar/fechar vão para o simba-android-janelas.
    fn android(&self, id: u64) -> Option<&str> {
        let c = self.jans.get(&id)?.classe.as_str();
        if c == "Waydroid" { Some(c) } else { c.strip_prefix("waydroid.") }
    }
    pub fn e_android(&self, id: u64) -> bool { self.android(id).is_some() }
    fn pedir_android(&mut self, id: u64, acao: &str) -> bool {
        // o nome vai para uma linha de comando: só o que um pacote Android pode ter
        let Some(p) = self.android(id).filter(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')).map(String::from) else { return false };
        self.iniciar_programa(&if acao == "fechar" { format!("python3 -I /usr/share/simba-apps/apk/janelas.py fechar {p}") } else { format!("python3 -I /usr/share/simba-apps/apk/janelas.py {acao}") });
        true
    }
    /// Fechar pedido pela pessoa (botão, atalho, barra).
    pub fn pedir_fechar(&mut self, id: u64) { if !self.pedir_android(id, "fechar") { self.fechar(id) } }

    /// Mostrar a área de trabalho: guarda o que está na tela; chamado de novo, devolve na mesma ordem.
    pub fn mostrar_area(&mut self) {
        let v: Vec<u64> = self.ordem.iter().copied().filter(|i| self.visivel(&self.jans[i]) && !self.jans[i].fixa).collect();
        if !v.is_empty() {
            let foco = self.ativa.filter(|a| v.contains(a));
            for i in &v { self.minimizar(*i) }
            self.guardadas = (v, foco);
            return;
        }
        let (v, foco) = std::mem::take(&mut self.guardadas);
        for i in v.into_iter().filter(|i| Some(*i) != foco).chain(foco) { if self.jans.get(&i).is_some_and(|j| j.minimizada) { self.trazer(i) } }
    }
    pub fn fechar(&mut self, id: u64) {
        let j = &self.jans[&id];
        if let Some(t) = j.window.toplevel() { t.send_close() } else if let Some(x) = j.window.x11_surface() { let _ = x.close(); }
    }

    // ── foco e ordem ───────────────────────────────────────────────────────
    pub fn subir(&mut self, id: u64) {
        self.ordem.retain(|i| *i != id);
        self.ordem.push(id);
        let jans = &self.jans;
        self.ordem.sort_by_key(|i| jans[i].fixa); // fixas sempre por cima
        self.sujo = true;
    }

    /// Mostra e foca: tira da minimizada, troca de área de trabalho se for preciso.
    pub fn trazer(&mut self, id: u64) {
        self.trazer_aba(id);
        let animar = self.animacoes;
        let ativa = self.mon_ativo().map(|m| m.area.clone());
        let Some(j) = self.jans.get_mut(&id).filter(|j| j.mapeada) else { return };
        if std::mem::replace(&mut j.minimizada, false) {
            // volta para a área de trabalho que está na tela, como a barra de tarefas pede
            if let Some(a) = ativa { j.area = a }
            j.anim = if animar { self.config.anim_janela(TipoAnim::Restaurar, None) } else { None };
            let (e, a) = (j.endereco(), j.area.clone());
            self.avisar("movewindow", &format!("{},{a}", &e[2..]));
            self.avisar("minimized", &format!("{},0", &e[2..]));
            self.aplicar(id, None);
        }
        let area = self.jans[&id].area.clone();
        if self.mon_da_area(&area).is_none() { self.ir_para(&area) }
        self.focar(Some(id));
    }

    pub fn focar(&mut self, id: Option<u64>) {
        if let Some(id) = id { self.trazer_aba(id); self.subir(id) }
        if self.ativa != id {
            let antes = std::mem::replace(&mut self.ativa, id);
            for (i, liga) in [(antes, false), (id, true)] {
                let Some(j) = i.and_then(|i| self.jans.get(&i)) else { continue };
                if j.window.set_activated(liga) { if let Some(t) = j.window.toplevel() { t.send_pending_configure(); } }
                if let (true, Some(x), Some(wm)) = (liga, j.window.x11_surface(), self.xwm.as_mut()) { let _ = wm.raise_window(x); }
            }
            for i in [antes, id].into_iter().flatten() { self.lista_mudou(i) }
            if let Some(j) = id.and_then(|i| self.jans.get_mut(&i)) {
                self.conta_foco += 1;
                j.foco_em = self.conta_foco;
                let (e, c, t) = (j.endereco(), j.classe.clone(), j.titulo.clone());
                self.avisar("activewindow", &format!("{c},{t}"));
                self.avisar("activewindowv2", &e[2..]);
            } else {
                self.avisar("activewindow", ",");
                self.avisar("activewindowv2", "");
            }
        }
        self.dar_teclado();
        self.sujo = true;
    }

    fn camada_exclusiva(&self) -> Option<WlSurface> {
        for camada in [Layer::Overlay, Layer::Top] {
            for m in &self.mons {
                let mapa = layer_map_for_output(&m.output);
                let l = mapa.layers_on(camada).rev()
                    .find(|l| l.cached_state().keyboard_interactivity == KeyboardInteractivity::Exclusive && tem_buffer(l.wl_surface()));
                if let Some(l) = l { return Some(l.wl_surface().clone()) }
            }
        }
        None
    }

    /// Teclado: bloqueio > painel exclusivo > janela ativa.
    fn dar_teclado(&mut self) {
        let Some(t) = self.seat.get_keyboard() else { return };
        let foco = if self.trava.ativa {
            self.trava.telas.first().map(|(_, s)| Foco::Superficie(s.wl_surface().clone()))
        } else if let Some(s) = self.camada_exclusiva() {
            Some(Foco::Superficie(s))
        } else {
            self.ativa.and_then(|i| self.jans.get(&i)).filter(|j| j.window.alive()).map(|j| Foco::Janela(j.window.clone()))
        };
        if t.current_focus() != foco { t.set_focus(self, foco, SERIAL_COUNTER.next_serial()) }
    }

    /// Painéis abriram, fecharam ou mudaram o pedido de teclado.
    pub fn foco_das_camadas(&mut self) {
        let Some(t) = self.seat.get_keyboard() else { return };
        // um painel "sob demanda" que ganhou o teclado no clique fica com ele até sumir ou o clique sair
        if let Some(Foco::Superficie(s)) = t.current_focus() {
            let segue = self.camada_da_superficie(&Self::raiz(&s))
                .is_some_and(|(_, l)| l.can_receive_keyboard_focus() && tem_buffer(l.wl_surface()));
            if segue && self.camada_exclusiva().is_none() { return }
        }
        if !menu_com_teclado(&t) { self.dar_teclado() }
    }

    /// Foca a usada por último entre as que estão à vista.
    pub fn refocar(&mut self) {
        let id = self.jans.values().filter(|j| self.visivel(j) && !j.sem_foco).max_by_key(|j| j.foco_em).map(|j| j.id);
        self.focar(id);
    }

    // ── áreas de trabalho ──────────────────────────────────────────────────
    pub fn areas(&self) -> Vec<String> {
        let mut l: Vec<String> = self.mons.iter().flat_map(|m| std::iter::once(m.area.clone()).chain(m.especial.clone()))
            .chain(self.jans.values().filter(|j| j.mapeada).map(|j| if j.minimizada { MINIMIZADAS.into() } else { j.area.clone() })).collect();
        l.sort_by_key(|a| (a.parse::<i32>().unwrap_or(i32::MAX), a.clone()));
        l.dedup();
        l
    }

    /// "3", "e+1", "e-1", "previous", nome.
    pub fn resolver_area(&self, pedido: &str) -> Option<String> {
        let m = self.mon_ativo()?;
        if pedido == "previous" { return Some(m.anterior.clone()) }
        let (rel, soma) = match pedido.strip_prefix(['e', 'm', 'r']) { Some(r) => (true, r), None => (pedido.starts_with(['+', '-']), pedido) };
        if rel {
            let n: i32 = soma.parse().ok()?;
            let atual: i32 = m.area.parse().unwrap_or(1);
            if !pedido.starts_with(['e', 'm']) { return Some((atual + n).max(1).to_string()) }
            let l: Vec<i32> = self.areas().iter().filter_map(|a| a.parse().ok()).collect();
            let i = l.iter().position(|a| *a == atual)? as i32;
            return Some(l[(i + n).rem_euclid(l.len() as i32) as usize].to_string());
        }
        Some(pedido.strip_prefix("name:").unwrap_or(pedido).to_string())
    }

    pub fn ir_para(&mut self, area: &str) {
        if let Some(n) = area.strip_prefix("special:") { return self.alternar_especial(n) }
        if self.mon_da_area(area).is_some() { return }
        let Some(i) = self.mon_ativo().map(|m| m.id) else { return };
        let m = self.mons.iter_mut().find(|m| m.id == i).unwrap();
        m.anterior = std::mem::replace(&mut m.area, area.to_string());
        m.especial = None;
        self.areas_mudaram();
        self.avisar("workspace", area);
        self.avisar("workspacev2", &format!("{},{area}", crate::ipc::id_area(area)));
    }
    pub fn alternar_especial(&mut self, nome: &str) {
        let nome = format!("special:{nome}");
        let Some(i) = self.mon_ativo().map(|m| m.id) else { return };
        let m = self.mons.iter_mut().find(|m| m.id == i).unwrap();
        m.especial = if m.especial.as_ref() == Some(&nome) { None } else { Some(nome) };
        self.areas_mudaram();
    }
    fn areas_mudaram(&mut self) {
        for id in self.ordem.clone() { self.colocar_no_espaco(id) }
        self.ativa.filter(|i| !self.jans.get(i).is_some_and(|j| self.visivel(j))).inspect(|_| ()).map(|_| self.refocar());
        if self.ativa.is_none() { self.refocar() }
    }
    pub fn mandar_para(&mut self, id: u64, area: &str, seguir: bool) {
        if area == MINIMIZADAS { return self.minimizar(id) }
        let animar = self.animacoes;
        let j = self.jans.get_mut(&id).unwrap();
        j.area = area.to_string();
        if std::mem::replace(&mut j.minimizada, false) && animar { j.anim = self.config.anim_janela(TipoAnim::Restaurar, None) }
        let e = j.endereco();
        self.aplicar(id, None);
        self.avisar("movewindow", &format!("{},{area}", &e[2..]));
        self.lista_mudou(id);
        if seguir { self.ir_para(area); self.focar(Some(id)) } else if self.ativa == Some(id) && !self.visivel(&self.jans[&id]) {
            self.ativa = None;
            self.refocar();
        }
    }

    // ── ações vindas de atalhos, da barra e do simbactl ─────────────────────
    pub fn executar_pendentes(&mut self) {
        self.retratar();
        self.rever_lupa();
        for a in self.config.tomar_acoes() { self.executar(a) }
        for (id, ms, _) in self.config.tomar_timers() {
            let espera = Duration::from_millis(ms);
            let _ = self.laco.insert_source(Timer::from_duration(espera), move |_, _, e| {
                e.retratar();
                let segue = e.config.disparar_timer(id);
                e.executar_pendentes();
                if segue { TimeoutAction::ToDuration(espera) } else { TimeoutAction::Drop }
            });
        }
        for e in self.config.erros.drain(..) { tracing::warn!("configuração: {e}") }
    }

    pub fn executar(&mut self, a: Acao) {
        let num = |v: Option<&Value>| v.and_then(|v| v.as_f64().or_else(|| v.as_str()?.parse().ok()));
        let texto = |v: Option<&Value>| v.map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()));
        let nome = a.nome.as_str();
        if let Some(f) = nome.strip_prefix("janelas.").or(nome.strip_prefix("foco.")) {
            if f == "mostrar_area" { return self.mostrar_area() }
            let Some(id) = self.escolher(a.args.first()) else { return };
            let f = if f == "pedido" { a.texto(1).unwrap_or("") } else { f };
            if self.e_android(id) {
                match f {
                    "encaixar" | "lado" => return,
                    "maximizar" | "alternar" | "girar" => { self.pedir_android(id, if f == "girar" { f } else { "maximizar" }); return }
                    _ => {}
                }
            }
            return match f {
                "encaixar" => self.encaixar(id, &zonas_de(a.texto(1).unwrap_or("")), num(a.args.get(2)).unwrap_or(1.0).max(1.0) as usize - 1),
                "lado" => self.lado(id, a.texto(1) == Some("esquerda")),
                "maximizar" => self.maximizar(id),
                "alternar" => self.alternar(id),
                "minimizar" => self.minimizar(id),
                "restaurar" => self.restaurar(id),
                "baixo" => self.baixo(id),
                "fechar" => self.pedir_fechar(id),
                "reajustar" => self.reajustar(),
                "janela" => {
                    if let Some(ws) = texto(a.args.get(1)).filter(|w| !w.is_empty() && w != "null") { self.mandar_para(id, &ws, false) }
                    self.trazer(id)
                }
                _ => {}
            };
        }
        let alvo = self.escolher(a.campo("window"));
        match nome {
            "exec_cmd" => if let Some(c) = a.texto(0) { self.iniciar_programa(c) },
            "exit" => self.sinal.stop(),
            "focus" => {
                if a.campo("window").is_some() { if let Some(id) = alvo { self.trazer(id) } }
                else if let Some(w) = texto(a.campo("workspace")).and_then(|w| self.resolver_area(&w)) { self.ir_para(&w) }
                else if let Some(d) = a.campo("direction").and_then(Value::as_str) { self.focar_direcao(d) }
            }
            "workspace.toggle_special" => self.alternar_especial(a.texto(0).unwrap_or("scratchpad")),
            "send_key_state" => {
                let v = |c| a.campo(c).and_then(Value::as_str).unwrap_or("").to_string();
                self.simular_tecla(&v("mods"), &v("key"), v("state") == "down");
            }
            "dpms" => {
                let tela = a.campo("monitor").and_then(Value::as_str).map(str::to_string);
                match a.campo("action").and_then(Value::as_str).or(a.texto(0)).unwrap_or("") {
                    "disable" | "off" => self.apagar(tela),
                    "enable" | "on" => self.acender(tela),
                    _ => if self.apagadas.is_empty() { self.apagar(tela) } else { self.acender(tela) },
                }
            }
            "window.close" => if let Some(id) = alvo { self.fechar(id) },
            "window.cycle_next" => {
                let volta = a.campo("next").and_then(Value::as_bool) == Some(false) || a.campo("prev").is_some();
                let l: Vec<u64> = self.ordem.iter().copied().filter(|i| self.visivel(&self.jans[i])).collect();
                // de baixo para cima: a próxima é a do fundo; a anterior, a logo abaixo da ativa
                let id = if volta { l.len().checked_sub(2).map(|i| l[i]) } else { l.first().copied() };
                if let Some(id) = id { self.focar(Some(id)) }
            }
            "window.bring_to_top" => if let Some(id) = alvo { self.subir(id) },
            "window.alter_zorder" => if let Some(id) = alvo {
                if a.campo("mode").and_then(Value::as_str) == Some("bottom") {
                    self.ordem.retain(|i| *i != id);
                    self.ordem.insert(0, id);
                    self.sujo = true;
                } else { self.subir(id) }
            },
            "window.fullscreen" => if let Some(id) = alvo {
                if a.campo("mode").and_then(Value::as_str) == Some("maximized") { self.alternar(id) }
                else { let c = self.jans[&id].cheia; self.tela_cheia(id, !c) }
            },
            "window.fullscreen_state" => if let Some(id) = alvo {
                match num(a.campo("internal")).unwrap_or(0.0) as i32 {
                    0 => self.tela_cheia(id, false),
                    1 => self.maximizar(id),
                    _ => self.tela_cheia(id, true),
                }
            },
            "window.float" => if let Some(id) = alvo {
                match a.campo("action").and_then(Value::as_str) { Some("set") => self.restaurar(id), Some("unset") => self.maximizar(id), _ => self.alternar(id) }
            },
            "window.pin" => if let Some(id) = alvo {
                let j = self.jans.get_mut(&id).unwrap();
                j.fixa = !j.fixa;
                self.subir(id);
            },
            "window.tag" => if let (Some(id), Some(t)) = (alvo, a.campo("tag").and_then(Value::as_str)) {
                mudar_etiqueta(&mut self.jans.get_mut(&id).unwrap().etiquetas, t);
            },
            "group.toggle" | "group.next" | "group.prev" | "group.active" => if let Some(id) = alvo { self.acao_de_grupo(&nome[6..], id, a.campo("index")) },
            "window.move" => if let Some(id) = alvo {
                if let Some(l) = a.campo("into_group").and_then(Value::as_str) { self.juntar(id, l) }
                else if a.campo("out_of_group").is_some() { self.sair_do_grupo(id); self.focar(Some(id)) }
                else if let Some(w) = texto(a.campo("workspace")) {
                    let seguir = a.campo("follow").and_then(Value::as_bool).unwrap_or(true);
                    if let Some(w) = self.resolver_area(&w) { self.mandar_para(id, &w, seguir) }
                } else { self.mexer(id, num(a.campo("x")), num(a.campo("y")), None, a.campo("relative").is_some()) }
            },
            "window.swap" => if let Some((id, v)) = alvo.and_then(|i| Some((i, self.vizinha(i, a.campo("direction")?.as_str()?)?))) { self.trocar_lugar(id, v) },
            "window.set_prop" => if let (Some(id), Some("opaque")) = (alvo, a.campo("prop").and_then(Value::as_str)) {
                let j = self.jans.get_mut(&id).unwrap();
                let quer = match a.campo("value").and_then(Value::as_str) { Some("toggle") | None => j.opaca.is_none(), Some(v) => v == "1" || v == "true" };
                match (quer, j.opaca) {
                    (true, None) => { j.opaca = Some(j.opacidade); j.opacidade = (1.0, 1.0) }
                    (false, Some(o)) => { j.opacidade = o; j.opaca = None }
                    _ => {}
                }
                self.sujo = true;
            },
            "window.pseudo" | "window.drag" => {} // sem sentido aqui: não há mosaico, e Super+arrastar já é nativo
            "workspace.move" => if let Some(d) = a.campo("monitor").and_then(Value::as_str) { self.area_para_monitor(d) },
            "cursor.move" => if let (Some(x), Some(y)) = (num(a.campo("x")), num(a.campo("y"))) { let t = self.agora_ms(); self.mover_ponteiro((x, y).into(), t) },
            "window.resize" => if let (Some(id), Some(x), Some(y)) = (alvo, num(a.campo("x")), num(a.campo("y"))) {
                self.mexer(id, None, None, Some((x, y)), a.campo("relative").and_then(Value::as_bool).unwrap_or(false))
            },
            "window.center" => if let Some(id) = alvo {
                if let Some(u) = self.mon_da_janela(&self.jans[&id]).map(|m| m.util()) {
                    let e = self.jans[&id].externa();
                    let c = centralizar(u, e.size.w, e.size.h);
                    self.mexer(id, Some(c.loc.x as f64), Some((c.loc.y + self.jans[&id].alt_barra()) as f64), None, false);
                }
            },
            outra => tracing::debug!("ação ainda sem suporte: {outra}"),
        }
    }

    /// Move/redimensiona por comando; quem estava maximizada vira solta.
    fn mexer(&mut self, id: u64, x: Option<f64>, y: Option<f64>, tam: Option<(f64, f64)>, relativo: bool) {
        let j = self.jans.get_mut(&id).unwrap();
        let de = j.geo;
        let base = |atual: i32, v: f64| if relativo { atual + v as i32 } else { v as i32 };
        if let Some(x) = x { j.geo.loc.x = base(j.geo.loc.x, x) }
        if let Some(y) = y { j.geo.loc.y = base(j.geo.loc.y, y) }
        if let Some((w, h)) = tam { j.geo.size = (base(j.geo.size.w, w).max(80), base(j.geo.size.h, h).max(40)).into() }
        if j.geo == de { return }
        (j.modo, j.cheia) = (Modo::Solta, false);
        self.aplicar(id, Some(de));
    }

    /// Duas janelas trocam de lugar (e de estado: maximizada, encaixada ou solta).
    fn trocar_lugar(&mut self, a: u64, b: u64) {
        let l = [a, b].map(|i| { let j = &self.jans[&i]; (j.modo, j.externa(), j.solta, j.area.clone()) });
        for (i, (modo, fora, solta, area)) in [(b, l[0].clone()), (a, l[1].clone())] {
            let j = self.jans.get_mut(&i).unwrap();
            let de = j.geo;
            (j.modo, j.solta, j.area, j.cheia) = (modo, solta, area, false);
            j.geo = conteudo(fora, j.alt_barra());
            self.aplicar(i, Some(de));
            self.lista_mudou(i);
        }
        self.focar(Some(a));
    }
    /// A área que está neste monitor e a do monitor ao lado trocam de lugar.
    fn area_para_monitor(&mut self, d: &str) {
        let Some(m) = self.mon_ativo() else { return };
        let (id, t) = (m.id, m.tela());
        let c = |r: Ret| (r.loc.x + r.size.w / 2, r.loc.y + r.size.h / 2);
        let o = c(t);
        let v = self.mons.iter().filter(|x| x.id != id).filter_map(|x| {
            let p = c(x.tela());
            let frente = match d.chars().next()? { 'l' => o.0 - p.0, 'r' => p.0 - o.0, 'u' => o.1 - p.1, 'd' => p.1 - o.1, _ => return (x.output.name() == d).then_some((0, x.id)) };
            (frente > 0).then_some((frente, x.id))
        }).min().map(|x| x.1);
        let (Some(i), Some(k)) = (self.mons.iter().position(|m| m.id == id), v.and_then(|v| self.mons.iter().position(|m| m.id == v))) else { return };
        let a = std::mem::take(&mut self.mons[i].area);
        self.mons[i].area = std::mem::replace(&mut self.mons[k].area, a);
        for j in self.jans.values().filter(|j| j.mapeada).map(|j| j.id).collect::<Vec<_>>() { self.aplicar(j, None) }
        let p = c(self.mons[k].tela());
        let t = self.agora_ms();
        self.mover_ponteiro((p.0 as f64, p.1 as f64).into(), t);
        self.refocar();
    }

    fn focar_direcao(&mut self, d: &str) {
        if let Some(id) = self.ativa.and_then(|a| self.vizinha(a, d)) { self.focar(Some(id)) }
    }
    pub fn vizinha(&self, id: u64, d: &str) -> Option<u64> {
        let a = self.jans.get(&id)?;
        let c = |r: Ret| (r.loc.x + r.size.w / 2, r.loc.y + r.size.h / 2);
        let o = c(a.geo);
        self.jans.values().filter(|j| j.id != a.id && self.visivel(j)).filter_map(|j| {
            let p = c(j.geo);
            let (frente, lado) = match d.chars().next()? {
                'l' => (o.0 - p.0, o.1 - p.1), 'r' => (p.0 - o.0, o.1 - p.1),
                'u' => (o.1 - p.1, o.0 - p.0), _ => (p.1 - o.1, o.0 - p.0),
            };
            (frente > 0).then_some((frente + 2 * lado.abs(), std::cmp::Reverse(j.foco_em), j.id))
        }).min().map(|t| t.2)
    }
}

/// Um menu de app está com o teclado? O programa de acentos (fcitx5) também o segura enquanto há um campo de
/// texto ativo, mas só repassa as teclas: não pode impedir a troca de foco.
pub fn menu_com_teclado(t: &KeyboardHandle<Simba>) -> bool {
    t.with_grab(|_, g| g.downcast_ref::<InputMethodKeyboardGrab>().is_none()).unwrap_or(false)
}
