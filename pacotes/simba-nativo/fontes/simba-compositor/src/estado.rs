//! Estado do compositor e respostas aos protocolos Wayland.

use crate::{
    config::Config,
    entrada::Arrasto,
    foco::Foco,
    geometria::Ret,
    janelas::{Jan, Mon},
    saida::Saida,
};
use smithay::{
    backend::renderer::utils::{on_commit_buffer_handler, with_renderer_surface_state},
    delegate_compositor, delegate_cursor_shape, delegate_data_control, delegate_data_device, delegate_dmabuf,
    delegate_fractional_scale, delegate_idle_inhibit, delegate_idle_notify, delegate_input_method_manager,
    delegate_keyboard_shortcuts_inhibit, delegate_layer_shell, delegate_output, delegate_pointer_constraints,
    delegate_pointer_gestures, delegate_presentation, delegate_primary_selection, delegate_relative_pointer,
    delegate_seat, delegate_security_context, delegate_session_lock, delegate_shm, delegate_single_pixel_buffer,
    delegate_tablet_manager, delegate_text_input_manager, delegate_viewporter, delegate_virtual_keyboard_manager,
    delegate_xdg_activation, delegate_xdg_decoration, delegate_xdg_foreign, delegate_xdg_shell,
    delegate_xwayland_shell,
    desktop::{
        find_popup_root_surface, get_popup_toplevel_coords, layer_map_for_output, LayerSurface, PopupKeyboardGrab,
        PopupKind, PopupManager, PopupPointerGrab, PopupUngrabStrategy, Space, Window, WindowSurfaceType,
    },
    input::{
        keyboard::{LedState, XkbConfig},
        pointer::{CursorImageStatus, Focus, PointerHandle},
        Seat, SeatHandler, SeatState,
    },
    output::Output,
    reexports::{
        calloop::{generic::Generic, timer::{TimeoutAction, Timer}, Interest, LoopHandle, LoopSignal, Mode, PostAction},
        wayland_protocols::xdg::{
            decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as ModoDeco,
            shell::server::xdg_toplevel::ResizeEdge,
        },
        wayland_server::{
            backend::{ClientData, ClientId, DisconnectReason},
            protocol::{
                wl_buffer::WlBuffer, wl_data_source::WlDataSource, wl_output::WlOutput, wl_seat::WlSeat,
                wl_surface::WlSurface,
            },
            Client, Display, DisplayHandle, Resource,
        },
    },
    utils::{Clock, IsAlive, Logical, Monotonic, Point, Rectangle, Serial},
    wayland::{
        buffer::BufferHandler,
        compositor::{
            add_blocker, add_pre_commit_hook, get_parent, is_sync_subsurface, with_states, BufferAssignment,
            CompositorClientState, CompositorHandler, CompositorState, SurfaceAttributes,
        },
        cursor_shape::CursorShapeManagerState,
        dmabuf::{get_dmabuf, DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier},
        fractional_scale::{with_fractional_scale, FractionalScaleHandler, FractionalScaleManagerState},
        idle_inhibit::{IdleInhibitHandler, IdleInhibitManagerState},
        idle_notify::{IdleNotifierHandler, IdleNotifierState},
        input_method::{InputMethodHandler, InputMethodManagerState, PopupSurface as PopupMetodo},
        keyboard_shortcuts_inhibit::{
            KeyboardShortcutsInhibitHandler, KeyboardShortcutsInhibitState, KeyboardShortcutsInhibitor,
        },
        output::{OutputHandler, OutputManagerState},
        pointer_constraints::{with_pointer_constraint, PointerConstraintsHandler, PointerConstraintsState},
        pointer_gestures::PointerGesturesState,
        presentation::PresentationState,
        relative_pointer::RelativePointerManagerState,
        seat::WaylandFocus,
        security_context::{
            SecurityContext, SecurityContextHandler, SecurityContextListenerSource, SecurityContextState,
        },
        selection::{
            data_device::{
                set_data_device_focus, ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler,
            },
            primary_selection::{set_primary_focus, PrimarySelectionHandler, PrimarySelectionState},
            wlr_data_control::{DataControlHandler, DataControlState},
            SelectionHandler, SelectionSource, SelectionTarget,
        },
        session_lock::{LockSurface, SessionLockHandler, SessionLockManagerState, SessionLocker},
        shell::{
            wlr_layer::{Layer, LayerSurface as CamadaWlr, LayerSurfaceData, WlrLayerShellHandler, WlrLayerShellState},
            xdg::{
                decoration::{XdgDecorationHandler, XdgDecorationState},
                PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState,
                XdgToplevelSurfaceData,
            },
        },
        shm::{ShmHandler, ShmState},
        single_pixel_buffer::SinglePixelBufferState,
        socket::ListeningSocketSource,
        tablet_manager::{TabletManagerState, TabletSeatHandler},
        text_input::TextInputManagerState,
        viewporter::ViewporterState,
        virtual_keyboard::VirtualKeyboardManagerState,
        xdg_activation::{XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData},
        xdg_foreign::{XdgForeignHandler, XdgForeignState},
        xwayland_shell::XWaylandShellState,
    },
    xwayland::{X11Wm, XWaylandClientData},
};
use std::{collections::HashMap, os::fd::OwnedFd, sync::Arc, time::{Duration, Instant}};
use tracing::warn;

#[derive(Default)]
pub struct Cliente {
    pub compositor: CompositorClientState,
    pub restrito: bool,
}
impl ClientData for Cliente {
    fn initialized(&self, _: ClientId) {}
    fn disconnected(&self, _: ClientId, _: DisconnectReason) {}
}

pub struct Trava {
    pub ativa: bool,
    pub telas: Vec<(Output, LockSurface)>,
    pub cuidando: bool,
}

pub struct Simba {
    pub dh: DisplayHandle,
    pub laco: LoopHandle<'static, Simba>,
    pub sinal: LoopSignal,
    pub relogio: Clock<Monotonic>,
    pub inicio: Instant,
    pub soquete: String,
    pub assinatura: String,
    pub pasta_ipc: std::path::PathBuf,
    pub ouvintes: Vec<std::os::unix::net::UnixStream>,
    pub config: Config,
    pub saida: Saida,
    pub cursores: crate::desenho::Cursores,
    pub tema: crate::desenho::Tema,

    /// Só para avisar aos apps em que tela estão; a ordem e o desenho são nossos.
    pub espaco: Space<Window>,
    pub popups: PopupManager,
    pub jans: HashMap<u64, Jan>,
    /// De baixo para cima.
    pub ordem: Vec<u64>,
    pub mons: Vec<Mon>,
    /// Monitores espelhados ou desligados na configuração.
    pub extras: Vec<crate::monitores::Extra>,
    pub globais_tela: Vec<(String, smithay::reexports::wayland_server::backend::GlobalId)>,
    /// Último teclado usado e o layout que está valendo.
    pub teclado: (String, crate::aparelhos::Mapa),
    pub ativa: Option<u64>,
    pub prox_id: u64,
    pub conta_foco: u64,
    pub animacoes: bool,

    /// programa da barra nativa (--barra)
    pub barra: Option<String>,
    /// fecharam, mas ainda estão sumindo da tela
    pub mortas: Vec<crate::animacao::Morta>,
    /// Os programas de início abrem quando o primeiro quadro chegar ao monitor.
    pub falta_inicio: bool,
    /// Grupo → janelas, na ordem das abas.
    pub grupos: std::collections::HashMap<u64, Vec<u64>>,
    pub desfoque: crate::desfoque::Desfoque,
    pub lupa: crate::desfoque::Lupa,
    /// Só enquanto uma captura tapa janelas secretas.
    pub sem_vidro: bool,
    pub camadas_vistas: Vec<(WlSurface, Option<crate::animacao::Anim>)>,
    /// monitores apagados por inatividade (DPMS)
    pub apagadas: Vec<String>,
    /// luz noturna, em kelvin
    pub temperatura: u32,
    pub sujo: bool,
    /// Último movimento de um mouse ou touchpad de verdade (o cursor movido por programa não conta).
    pub mouse_fisico: Option<std::time::Instant>,
    pub quadro_marcado: bool,
    pub ultimo_quadro: Instant,

    pub compositor_state: CompositorState,
    pub data_device_state: DataDeviceState,
    pub layer_shell_state: WlrLayerShellState,
    pub primary_selection_state: PrimarySelectionState,
    pub data_control_state: DataControlState,
    pub seat_state: SeatState<Simba>,
    pub inibidor_atalhos: KeyboardShortcutsInhibitState,
    pub shm_state: ShmState,
    pub dmabuf_state: DmabufState,
    pub ativacao_state: XdgActivationState,
    pub xdg_shell_state: XdgShellState,
    pub foreign_state: XdgForeignState,
    pub xwayland_shell_state: XWaylandShellState,
    pub ocioso_state: IdleNotifierState<Simba>,
    pub trava_state: SessionLockManagerState,
    pub inibidores: Vec<WlSurface>,
    pub trava: Trava,
    pub lista_janelas: crate::protocolos::ListaJanelas,
    pub capturas: crate::captura::Capturas,
    /// Placa e modificadores em que uma captura pode ser desenhada direto, sem passar pela memória comum.
    pub gpu_captura: Option<(u64, Vec<u64>)>,

    pub seat: Seat<Simba>,
    pub ponteiro: PointerHandle<Simba>,
    pub cursor: CursorImageStatus,
    pub icone_dnd: Option<(WlSurface, Point<i32, Logical>)>,
    pub arrasto: Option<Arrasto>,
    pub teclas_presas: Vec<u32>,
    pub globais: crate::entrada::Globais,
    pub botoes_no_app: Vec<u32>,
    /// Dedos e quanto já andou o gesto que é do compositor.
    pub gesto: Option<(u32, f64, f64)>,
    /// Janelas guardadas por “mostrar área de trabalho” e quem tinha o foco.
    pub guardadas: (Vec<u64>, Option<u64>),
    pub super_armado: Option<Instant>,
    pub foco_mouse: Option<(WlSurface, smithay::utils::Point<f64, smithay::utils::Logical>)>,
    pub sobre_botao: Option<(u64, crate::desenho::Botao)>,
    pub espera_layouts: Option<smithay::reexports::calloop::RegistrationToken>,
    pub botao_apertado: Option<(u64, crate::desenho::Botao)>,
    pub ultimo_clique_barra: Option<(u64, Instant)>,
    pub repeticao: Option<smithay::reexports::calloop::RegistrationToken>,

    pub xwm: Option<X11Wm>,
    pub tela_x: Option<u32>,
}

impl Simba {
    pub fn novo(display: Display<Simba>, laco: LoopHandle<'static, Simba>, sinal: LoopSignal, config: Config, saida: Saida) -> Self {
        let dh = display.handle();
        let relogio = Clock::<Monotonic>::new();
        let fonte = ListeningSocketSource::new_auto().expect("sem soquete Wayland livre");
        let soquete = fonte.socket_name().to_string_lossy().into_owned();
        laco.insert_source(fonte, |fluxo, _, e: &mut Simba| {
            if let Err(err) = e.dh.insert_client(fluxo, Arc::new(Cliente::default())) {
                warn!("cliente recusado: {err}");
            }
        })
        .expect("soquete");
        laco.insert_source(Generic::new(display, Interest::READ, Mode::Level), |_, d, e| {
            // Seguro: o display vive enquanto o laço existir
            unsafe { d.get_mut().dispatch_clients(e) }?;
            Ok(PostAction::Continue)
        })
        .expect("display");

        let primary_selection_state = PrimarySelectionState::new::<Self>(&dh);
        let mut seat_state = SeatState::new();
        let mut seat = seat_state.new_wl_seat(&dh, "seat0");
        let ponteiro = seat.add_pointer();
        let (rep_atraso, rep_taxa) = (config.numero("input:repeat_delay", 250.0) as i32, config.numero("input:repeat_rate", 40.0) as i32);
        let mapa = ["layout", "variant", "model", "rules", "options"].map(|c| config.texto(&format!("input:kb_{c}")).to_string());
        let xkb = XkbConfig {
            layout: config.texto("input:kb_layout"),
            variant: config.texto("input:kb_variant"),
            model: config.texto("input:kb_model"),
            rules: config.texto("input:kb_rules"),
            options: Some(config.texto("input:kb_options").to_string()),
        };
        if let Err(e) = seat.add_keyboard(xkb, rep_atraso, rep_taxa) {
            warn!("layout de teclado inválido ({e:?}); usando o padrão");
            seat.add_keyboard(XkbConfig::default(), rep_atraso, rep_taxa).expect("teclado");
        }
        TextInputManagerState::new::<Self>(&dh);
        InputMethodManagerState::new::<Self, _>(&dh, |_| true);
        VirtualKeyboardManagerState::new::<Self, _>(&dh, |_| true);
        RelativePointerManagerState::new::<Self>(&dh);
        PointerConstraintsState::new::<Self>(&dh);
        PointerGesturesState::new::<Self>(&dh);
        TabletManagerState::new::<Self>(&dh);
        CursorShapeManagerState::new::<Self>(&dh);
        IdleInhibitManagerState::new::<Self>(&dh);
        ViewporterState::new::<Self>(&dh);
        SinglePixelBufferState::new::<Self>(&dh);
        FractionalScaleManagerState::new::<Self>(&dh);
        PresentationState::new::<Self>(&dh, relogio.id() as u32);
        OutputManagerState::new_with_xdg_output::<Self>(&dh);
        XdgDecorationState::new::<Self>(&dh);
        SecurityContextState::new::<Self, _>(&dh, |c| c.get_data::<Cliente>().is_none_or(|c| !c.restrito));

        let pasta = std::env::var("XDG_RUNTIME_DIR").unwrap_or("/tmp".into());
        let assinatura = format!("simba_{}", std::process::id());
        Simba {
            pasta_ipc: std::path::Path::new(&pasta).join("compositor").join(&assinatura),
            assinatura,
            soquete,
            relogio,
            inicio: Instant::now(),
            ouvintes: vec![],
            animacoes: config.ligado("animations:enabled", true),
            cursores: Default::default(),
            tema: crate::desenho::Tema::ler(),
            config,
            saida,
            espaco: Space::default(),
            popups: PopupManager::default(),
            jans: HashMap::new(),
            ordem: vec![],
            mons: vec![],
            extras: vec![],
            globais_tela: vec![],
            teclado: (String::new(), mapa),
            ativa: None,
            prox_id: 1,
            conta_foco: 0,
            barra: None,
            mortas: vec![],
            falta_inicio: false,
            grupos: Default::default(),
            desfoque: Default::default(),
            lupa: Default::default(),
            sem_vidro: false,
            camadas_vistas: vec![],
            apagadas: vec![],
            temperatura: crate::saida::NEUTRA,
            sujo: true,
            mouse_fisico: None,
            quadro_marcado: false,
            ultimo_quadro: Instant::now(),
            compositor_state: CompositorState::new::<Self>(&dh),
            data_device_state: DataDeviceState::new::<Self>(&dh),
            layer_shell_state: WlrLayerShellState::new::<Self>(&dh),
            data_control_state: DataControlState::new::<Self, _>(&dh, Some(&primary_selection_state), |_| true),
            primary_selection_state,
            inibidor_atalhos: KeyboardShortcutsInhibitState::new::<Self>(&dh),
            shm_state: ShmState::new::<Self>(&dh, vec![]),
            dmabuf_state: DmabufState::new(),
            ativacao_state: XdgActivationState::new::<Self>(&dh),
            xdg_shell_state: XdgShellState::new::<Self>(&dh),
            foreign_state: XdgForeignState::new::<Self>(&dh),
            xwayland_shell_state: XWaylandShellState::new::<Self>(&dh),
            ocioso_state: IdleNotifierState::new(&dh, laco.clone()),
            trava_state: SessionLockManagerState::new::<Self, _>(&dh, |c| c.get_data::<Cliente>().is_none_or(|c| !c.restrito)),
            inibidores: vec![],
            trava: Trava { ativa: false, telas: vec![], cuidando: false },
            lista_janelas: crate::protocolos::ListaJanelas::nova(&dh),
            capturas: crate::captura::Capturas::nova(&dh),
            gpu_captura: None,
            seat_state,
            seat,
            ponteiro,
            cursor: CursorImageStatus::default_named(),
            icone_dnd: None,
            arrasto: None,
            teclas_presas: vec![],
            globais: Default::default(),
            botoes_no_app: vec![],
            gesto: None,
            guardadas: (vec![], None),
            super_armado: None,
            foco_mouse: None,
            sobre_botao: None, espera_layouts: None,
            botao_apertado: None,
            ultimo_clique_barra: None,
            repeticao: None,
            xwm: None,
            tela_x: None,
            dh,
            laco,
            sinal,
        }
    }

    pub fn raiz(s: &WlSurface) -> WlSurface {
        let mut r = s.clone();
        while let Some(p) = get_parent(&r) { r = p }
        r
    }

    pub fn id_da_superficie(&self, s: &WlSurface) -> Option<u64> {
        self.jans.values().find(|j| j.window.wl_surface().as_deref() == Some(s)).map(|j| j.id)
    }

    pub fn camada_da_superficie(&self, s: &WlSurface) -> Option<(Output, LayerSurface)> {
        self.mons.iter().find_map(|m| {
            let l = layer_map_for_output(&m.output).layer_for_surface(s, WindowSurfaceType::ALL).cloned()?;
            Some((m.output.clone(), l))
        })
    }

    fn posicionar_popup(&self, popup: &PopupSurface) {
        let Ok(raiz) = find_popup_root_surface(&PopupKind::Xdg(popup.clone())) else { return };
        // origem da janela (ou painel) que abriu o menu, em coordenadas da tela
        let (origem, tela): (Point<i32, Logical>, Ret) = if let Some(j) = self.id_da_superficie(&raiz).and_then(|i| self.jans.get(&i)) {
            let Some(m) = self.mon_da_janela(j) else { return };
            (j.geo.loc, m.tela())
        } else if let Some((o, l)) = self.camada_da_superficie(&raiz) {
            let Some(m) = self.mons.iter().find(|m| m.output == o) else { return };
            let g = layer_map_for_output(&o).layer_geometry(&l).unwrap_or_default();
            (m.tela().loc + g.loc, m.tela())
        } else { return };
        let mut alvo = tela;
        alvo.loc -= origem + get_popup_toplevel_coords(&PopupKind::Xdg(popup.clone()));
        popup.with_pending_state(|s| s.geometry = s.positioner.get_unconstrained_geometry(alvo));
    }
}

impl BufferHandler for Simba {
    fn buffer_destroyed(&mut self, _: &WlBuffer) {}
}

impl CompositorHandler for Simba {
    fn compositor_state(&mut self) -> &mut CompositorState { &mut self.compositor_state }
    fn client_compositor_state<'a>(&self, c: &'a Client) -> &'a CompositorClientState {
        if let Some(d) = c.get_data::<XWaylandClientData>() { return &d.compositor_state }
        &c.get_data::<Cliente>().expect("cliente sem dados").compositor
    }

    fn new_surface(&mut self, s: &WlSurface) {
        // espera a GPU do app terminar o quadro antes de usá-lo
        add_pre_commit_hook::<Self, _>(s, |e, _, s| {
            if with_states(s, |st| matches!(st.cached_state.get::<SurfaceAttributes>().pending().buffer, Some(BufferAssignment::Removed))) {
                if let Some(id) = e.id_da_superficie(s) { e.janela_morrendo(id) } else { e.camada_mudou(s, false) }
                return;
            }
            let dma = with_states(s, |st| {
                match st.cached_state.get::<SurfaceAttributes>().pending().buffer.as_ref() {
                    Some(BufferAssignment::NewBuffer(b)) => get_dmabuf(b).cloned().ok(),
                    _ => None,
                }
            });
            let (Some(dma), Some(cliente)) = (dma, s.client()) else { return };
            if let Ok((trava, fonte)) = dma.generate_blocker(Interest::READ) {
                let ok = e.laco.insert_source(fonte, move |_, _, e| {
                    let dh = e.dh.clone();
                    e.client_compositor_state(&cliente).blocker_cleared(e, &dh);
                    Ok(())
                });
                if ok.is_ok() { add_blocker(s, trava) }
            }
        });
    }

    fn commit(&mut self, s: &WlSurface) {
        on_commit_buffer_handler::<Self>(s);
        self.popups.commit(s);
        self.sujo = true;
        if let Some((i, d)) = &mut self.icone_dnd { if i == s { *d += deslocou(s) } }
        if is_sync_subsurface(s) { return }
        let raiz = Self::raiz(s);

        if let Some(id) = self.id_da_superficie(&raiz) {
            self.jans[&id].window.on_commit();
            if &raiz == s { self.commit_janela(id) }
            return;
        }
        if let Some(PopupKind::Xdg(p)) = self.popups.find_popup(s) {
            if !p.is_initial_configure_sent() { let _ = p.send_configure(); }
            return;
        }
        if let Some((saida, camada)) = self.camada_da_superficie(&raiz) {
            let mudou = {
                let mut mapa = layer_map_for_output(&saida);
                let antes = mapa.non_exclusive_zone();
                mapa.arrange();
                antes != mapa.non_exclusive_zone()
            };
            let enviado = with_states(&raiz, |st| {
                st.data_map.get::<LayerSurfaceData>().map(|d| d.lock().unwrap().initial_configure_sent).unwrap_or(false)
            });
            if !enviado { camada.layer_surface().send_configure(); }
            if &raiz == s { self.camada_mudou(s, tem_buffer(s)) }
            if mudou { self.reajustar() }
            self.foco_das_camadas();
        }
    }
}

pub fn tem_buffer(s: &WlSurface) -> bool {
    with_renderer_surface_state(s, |r| r.buffer().is_some()).unwrap_or(false)
}

impl WlrLayerShellHandler for Simba {
    fn shell_state(&mut self) -> &mut WlrLayerShellState { &mut self.layer_shell_state }
    fn new_layer_surface(&mut self, s: CamadaWlr, o: Option<WlOutput>, _: Layer, nome: String) {
        let saida = o.as_ref().and_then(Output::from_resource).or_else(|| self.mon_ativo().map(|m| m.output.clone()));
        let Some(saida) = saida else { s.send_close(); return };
        if let Err(e) = layer_map_for_output(&saida).map_layer(&LayerSurface::new(s, nome.clone())) { warn!("camada: {e}") }
        self.avisar("openlayer", &nome);
    }
    fn layer_destroyed(&mut self, s: CamadaWlr) {
        self.camada_morrendo(s.wl_surface());
        for m in &self.mons {
            let mut mapa = layer_map_for_output(&m.output);
            let l = mapa.layers().find(|l| l.layer_surface() == &s).cloned();
            if let Some(l) = l {
                mapa.unmap_layer(&l);
                let nome = l.namespace().to_string();
                drop(mapa);
                self.avisar("closelayer", &nome);
                break;
            }
        }
        self.reajustar();
        self.foco_das_camadas();
        self.sujo = true;
    }
    fn new_popup(&mut self, _: CamadaWlr, p: PopupSurface) { self.posicionar_popup(&p) }
}

impl XdgShellHandler for Simba {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState { &mut self.xdg_shell_state }
    fn new_toplevel(&mut self, s: ToplevelSurface) { self.nova_janela(Window::new_wayland_window(s)); }
    fn new_popup(&mut self, s: PopupSurface, p: PositionerState) {
        s.with_pending_state(|e| { e.geometry = p.get_geometry(); e.positioner = p; });
        self.posicionar_popup(&s);
        if let Err(e) = self.popups.track_popup(PopupKind::Xdg(s)) { warn!("popup: {e}") }
    }
    fn reposition_request(&mut self, s: PopupSurface, p: PositionerState, token: u32) {
        s.with_pending_state(|e| { e.geometry = p.get_geometry(); e.positioner = p; });
        self.posicionar_popup(&s);
        s.send_repositioned(token);
    }
    fn grab(&mut self, s: PopupSurface, seat: WlSeat, serial: Serial) {
        let Some(seat) = Seat::<Self>::from_resource(&seat) else { return };
        let kind = PopupKind::Xdg(s);
        let Ok(raiz) = find_popup_root_surface(&kind) else { return };
        let foco = match self.id_da_superficie(&raiz) {
            Some(id) => Foco::Janela(self.jans[&id].window.clone()),
            None => Foco::Superficie(raiz),
        };
        let Ok(mut g) = self.popups.grab_popup(foco, kind, &seat, serial) else { return };
        let (Some(teclado), Some(ponteiro)) = (seat.get_keyboard(), seat.get_pointer()) else { return };
        let outro = |t: bool, tem: bool| t && !tem;
        if outro(crate::janelas::menu_com_teclado(&teclado), teclado.has_grab(serial) || teclado.has_grab(g.previous_serial().unwrap_or(serial))) {
            g.ungrab(PopupUngrabStrategy::All);
            return;
        }
        teclado.set_focus(self, g.current_grab(), serial);
        teclado.set_grab(self, PopupKeyboardGrab::new(&g), serial);
        if outro(ponteiro.is_grabbed(), ponteiro.has_grab(serial) || ponteiro.has_grab(g.previous_serial().unwrap_or_else(|| g.serial()))) {
            g.ungrab(PopupUngrabStrategy::All);
            return;
        }
        ponteiro.set_grab(self, PopupPointerGrab::new(&g), serial, Focus::Keep);
    }
    fn move_request(&mut self, s: ToplevelSurface, _: WlSeat, serial: Serial) {
        if !self.ponteiro.has_grab(serial) { return }
        if let Some(id) = self.id_da_superficie(s.wl_surface()) { self.arrastar_mover(id) }
    }
    fn resize_request(&mut self, s: ToplevelSurface, _: WlSeat, serial: Serial, b: ResizeEdge) {
        if !self.ponteiro.has_grab(serial) { return }
        let n = b as u32;
        if let Some(id) = self.id_da_superficie(s.wl_surface()) {
            // bits do protocolo: 1 topo, 2 base, 4 esquerda, 8 direita
            self.arrastar_redimensionar(id, (n & 4 != 0, n & 8 != 0, n & 1 != 0, n & 2 != 0));
        }
    }
    fn maximize_request(&mut self, s: ToplevelSurface) {
        let Some(id) = self.id_da_superficie(s.wl_surface()) else { return };
        if self.e_android(id) {} else if self.jans[&id].mapeada { self.maximizar(id) } else { self.jans.get_mut(&id).unwrap().pediu_max = true }
        // antes da primeira resposta não: ela sairia vazia, sem o tamanho decidido, e o pedido se perderia
        if s.is_initial_configure_sent() { s.send_pending_configure(); }
    }
    fn unmaximize_request(&mut self, s: ToplevelSurface) {
        if let Some(id) = self.id_da_superficie(s.wl_surface()) {
            if self.jans[&id].mapeada { self.restaurar(id) } else { self.jans.get_mut(&id).unwrap().pediu_max = false }
        }
    }
    fn fullscreen_request(&mut self, s: ToplevelSurface, _: Option<WlOutput>) {
        if let Some(id) = self.id_da_superficie(s.wl_surface()) { self.tela_cheia(id, true) }
    }
    fn unfullscreen_request(&mut self, s: ToplevelSurface) {
        if let Some(id) = self.id_da_superficie(s.wl_surface()) { self.tela_cheia(id, false) }
    }
    fn minimize_request(&mut self, s: ToplevelSurface) {
        if let Some(id) = self.id_da_superficie(s.wl_surface()) { self.minimizar(id) }
    }
    fn toplevel_destroyed(&mut self, s: ToplevelSurface) {
        if let Some(id) = self.id_da_superficie(s.wl_surface()) { self.remover_janela(id) }
    }
    fn popup_destroyed(&mut self, s: PopupSurface) {
        self.sujo = true;
        // com o fcitx5 no meio, o menu perde a posse do teclado e ninguém o devolveria: volta para quem abriu o menu
        let Some(t) = self.seat.get_keyboard() else { return };
        if self.trava.ativa || crate::janelas::menu_com_teclado(&t) || t.current_focus() != Some(Foco::Superficie(s.wl_surface().clone())) { return }
        let Some(pai) = s.get_parent_surface().filter(|p| p.is_alive()) else { return self.refocar() };
        let foco = match self.id_da_superficie(&pai) { Some(id) => Foco::Janela(self.jans[&id].window.clone()), None => Foco::Superficie(pai) };
        t.set_focus(self, Some(foco), smithay::utils::SERIAL_COUNTER.next_serial());
    }
    fn title_changed(&mut self, s: ToplevelSurface) {
        if let Some(id) = self.id_da_superficie(s.wl_surface()) { self.titulo_mudou(id) }
    }
    fn app_id_changed(&mut self, s: ToplevelSurface) {
        if let Some(id) = self.id_da_superficie(s.wl_surface()) { self.titulo_mudou(id) }
    }
}

pub fn classe_titulo(s: &ToplevelSurface) -> (String, String) {
    with_states(s.wl_surface(), |st| {
        let d = st.data_map.get::<XdgToplevelSurfaceData>().unwrap().lock().unwrap();
        (d.app_id.clone().unwrap_or_default(), d.title.clone().unwrap_or_default())
    })
}

impl XdgDecorationHandler for Simba {
    fn new_decoration(&mut self, s: ToplevelSurface) { self.decoracao(s, ModoDeco::ServerSide) }
    fn request_mode(&mut self, s: ToplevelSurface, m: ModoDeco) { self.decoracao(s, m) }
    fn unset_mode(&mut self, s: ToplevelSurface) { self.decoracao(s, ModoDeco::ServerSide) }
}
impl Simba {
    fn decoracao(&mut self, s: ToplevelSurface, m: ModoDeco) {
        s.with_pending_state(|e| e.decoration_mode = Some(m));
        if let Some(id) = self.id_da_superficie(s.wl_surface()) { self.mudar_barra(id, m == ModoDeco::ServerSide) }
        if s.is_initial_configure_sent() { s.send_pending_configure(); }
    }
}

impl SeatHandler for Simba {
    type KeyboardFocus = Foco;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;
    fn seat_state(&mut self) -> &mut SeatState<Self> { &mut self.seat_state }
    fn focus_changed(&mut self, seat: &Seat<Self>, f: Option<&Foco>) {
        let c = f.and_then(|f| f.wl_surface()).and_then(|s| self.dh.get_client(s.id()).ok());
        set_data_device_focus(&self.dh, seat, c.clone());
        set_primary_focus(&self.dh, seat, c);
    }
    fn cursor_image(&mut self, _: &Seat<Self>, i: CursorImageStatus) { self.cursor = i; self.sujo = true }
    fn led_state_changed(&mut self, _: &Seat<Self>, l: LedState) { self.saida.leds(l) }
}
impl TabletSeatHandler for Simba {}

impl SelectionHandler for Simba {
    type SelectionUserData = ();
    fn new_selection(&mut self, t: SelectionTarget, f: Option<SelectionSource>, _: Seat<Self>) {
        if let Some(x) = self.xwm.as_mut() {
            if let Err(e) = x.new_selection(t, f.map(|f| f.mime_types())) { warn!("seleção X11: {e}") }
        }
    }
    fn send_selection(&mut self, t: SelectionTarget, mime: String, fd: OwnedFd, _: Seat<Self>, _: &()) {
        if let Some(x) = self.xwm.as_mut() {
            if let Err(e) = x.send_selection(t, mime, fd, self.laco.clone()) { warn!("seleção X11: {e}") }
        }
    }
}
impl DataDeviceHandler for Simba { fn data_device_state(&self) -> &DataDeviceState { &self.data_device_state } }
impl PrimarySelectionHandler for Simba { fn primary_selection_state(&self) -> &PrimarySelectionState { &self.primary_selection_state } }
impl DataControlHandler for Simba { fn data_control_state(&self) -> &DataControlState { &self.data_control_state } }
impl ServerDndGrabHandler for Simba {}
/// Quanto a superfície pediu para andar desde a última vez.
fn deslocou(s: &WlSurface) -> Point<i32, Logical> {
    with_states(s, |st| st.cached_state.get::<smithay::wayland::compositor::SurfaceAttributes>().current().buffer_delta.take()).unwrap_or_default()
}
impl ClientDndGrabHandler for Simba {
    fn started(&mut self, _: Option<WlDataSource>, icone: Option<WlSurface>, _: Seat<Self>) {
        // nasce com o canto na ponta do cursor; o app desloca com o `offset` da superfície
        self.icone_dnd = icone.map(|s| { let d = deslocou(&s); (s, d) });
    }
    fn dropped(&mut self, _: Option<WlSurface>, _: bool, _: Seat<Self>) { self.icone_dnd = None; self.sujo = true }
}

impl ShmHandler for Simba { fn shm_state(&self) -> &ShmState { &self.shm_state } }
impl DmabufHandler for Simba {
    fn dmabuf_state(&mut self) -> &mut DmabufState { &mut self.dmabuf_state }
    fn dmabuf_imported(&mut self, _: &DmabufGlobal, d: smithay::backend::allocator::dmabuf::Dmabuf, n: ImportNotifier) {
        if self.saida.importar(&d) { let _ = n.successful::<Self>(); } else { n.failed() }
    }
}
impl OutputHandler for Simba {}
impl FractionalScaleHandler for Simba {
    fn new_fractional_scale(&mut self, s: WlSurface) {
        let raiz = Self::raiz(&s);
        let o = self.id_da_superficie(&raiz).and_then(|i| self.mon_da_janela(&self.jans[&i])).map(|m| m.output.clone())
            .or_else(|| self.camada_da_superficie(&raiz).map(|c| c.0))
            .or_else(|| self.trava.telas.iter().find(|(_, l)| *l.wl_surface() == raiz).map(|t| t.0.clone()))
            .or_else(|| self.mon_ativo().map(|m| m.output.clone()));
        let Some(o) = o else { return };
        with_states(&s, |st| with_fractional_scale(st, |f| f.set_preferred_scale(o.current_scale().fractional_scale())));
    }
}
impl InputMethodHandler for Simba {
    fn new_popup(&mut self, s: PopupMetodo) { let _ = self.popups.track_popup(PopupKind::from(s)); }
    fn popup_repositioned(&mut self, _: PopupMetodo) {}
    fn dismiss_popup(&mut self, s: PopupMetodo) {
        if let Some(p) = s.get_parent().map(|p| p.surface.clone()) { let _ = PopupManager::dismiss_popup(&p, &PopupKind::from(s)); }
    }
    fn parent_geometry(&self, p: &WlSurface) -> Rectangle<i32, Logical> {
        self.id_da_superficie(p).map(|i| self.jans[&i].window.geometry()).unwrap_or_default()
    }
}
impl KeyboardShortcutsInhibitHandler for Simba {
    fn keyboard_shortcuts_inhibit_state(&mut self) -> &mut KeyboardShortcutsInhibitState { &mut self.inibidor_atalhos }
    fn new_inhibitor(&mut self, i: KeyboardShortcutsInhibitor) { i.activate() }
}
impl PointerConstraintsHandler for Simba {
    fn new_constraint(&mut self, s: &WlSurface, p: &PointerHandle<Self>) {
        if p.current_focus().as_ref() == Some(s) {
            with_pointer_constraint(s, p, |c| if let Some(c) = c { c.activate() });
        }
    }
    fn cursor_position_hint(&mut self, s: &WlSurface, p: &PointerHandle<Self>, l: Point<f64, Logical>) {
        if with_pointer_constraint(s, p, |c| c.is_some_and(|c| c.is_active())) {
            if let Some(id) = self.id_da_superficie(s) { p.set_location(self.jans[&id].geo.loc.to_f64() + l) }
        }
    }
}
impl XdgActivationHandler for Simba {
    fn activation_state(&mut self) -> &mut XdgActivationState { &mut self.ativacao_state }
    fn token_created(&mut self, _: XdgActivationToken, _: XdgActivationTokenData) -> bool { true }
    fn request_activation(&mut self, _: XdgActivationToken, d: XdgActivationTokenData, s: WlSurface) {
        if d.timestamp.elapsed().as_secs() < 10 {
            if let Some(id) = self.id_da_superficie(&s).filter(|i| self.jans[i].mapeada) { self.trazer(id) }
        }
    }
}
impl SecurityContextHandler for Simba {
    fn context_created(&mut self, f: SecurityContextListenerSource, _: SecurityContext) {
        let _ = self.laco.insert_source(f, |fluxo, _, e| {
            let _ = e.dh.insert_client(fluxo, Arc::new(Cliente { restrito: true, ..Default::default() }));
        });
    }
}
impl XdgForeignHandler for Simba { fn xdg_foreign_state(&mut self) -> &mut XdgForeignState { &mut self.foreign_state } }
impl IdleNotifierHandler for Simba { fn idle_notifier_state(&mut self) -> &mut IdleNotifierState<Self> { &mut self.ocioso_state } }
impl IdleInhibitHandler for Simba {
    fn inhibit(&mut self, s: WlSurface) { self.inibidores.push(s); self.rever_inibidores() }
    fn uninhibit(&mut self, s: WlSurface) { self.inibidores.retain(|i| i != &s); self.rever_inibidores() }
}
impl Simba {
    pub fn rever_inibidores(&mut self) {
        self.inibidores.retain(|s| s.alive());
        // só vale enquanto a janela que pediu estiver à vista
        let vale = self.inibidores.iter().any(|s| match self.id_da_superficie(&Self::raiz(s)) {
            Some(id) => self.visivel(&self.jans[&id]),
            None => true,
        });
        self.ocioso_state.set_is_inhibited(vale);
    }
}

impl Simba {
    /// Bloqueio encerrado à força deixa a tela preta e fechada, sem onde digitar a senha: abre outro.
    fn cuidar_da_trava(&mut self) {
        if self.barra.is_none() || std::mem::replace(&mut self.trava.cuidando, true) { return }
        let mut falta = 0;
        let r = self.laco.insert_source(Timer::from_duration(Duration::from_secs(1)), move |_, _, e| {
            if !e.trava.ativa { e.trava.cuidando = false; return TimeoutAction::Drop }
            falta = if e.trava.telas.iter().any(|(_, s)| s.alive()) || e.mons.is_empty() { 0 } else { falta + 1 };
            // espera um pouco: quem vigia o bloqueio costuma reabrir antes
            if falta >= 3 {
                falta = 0;
                tracing::warn!("a tela de bloqueio sumiu: abrindo outra");
                e.iniciar_programa("simba-barra bloquear");
            }
            TimeoutAction::ToDuration(Duration::from_secs(if falta == 0 { 3 } else { 1 }))
        });
        if r.is_err() { self.trava.cuidando = false }
    }
}

impl SessionLockHandler for Simba {
    fn lock_state(&mut self) -> &mut SessionLockManagerState { &mut self.trava_state }
    fn lock(&mut self, c: SessionLocker) {
        // já há um bloqueio vivo: o segundo é recusado (soltar "c" avisa quem pediu); bloqueio morto pode ser assumido
        if self.trava.ativa && self.trava.telas.iter().any(|(_, s)| s.alive()) { return }
        self.trava.ativa = true;
        self.mortas.clear();
        self.arrasto = None;
        let s = smithay::utils::SERIAL_COUNTER.next_serial();
        if let Some(t) = self.seat.get_keyboard() { t.unset_grab(self); t.set_focus(self, None, s) }
        self.sujo = true;
        c.lock();
        self.avisar("bloqueio", "1");
        self.cuidar_da_trava();
    }
    fn unlock(&mut self) {
        self.trava_saindo();
        self.trava.ativa = false;
        self.trava.telas.clear();
        self.sujo = true;
        self.avisar("bloqueio", "0");
        self.refocar();
    }
    fn new_surface(&mut self, s: LockSurface, o: WlOutput) {
        let Some(o) = Output::from_resource(&o) else { return };
        let Some(m) = self.mons.iter().find(|m| m.output == o) else { return };
        let t = m.tela().size;
        s.with_pending_state(|e| e.size = Some((t.w as u32, t.h as u32).into()));
        s.send_configure();
        let foco = Foco::Superficie(s.wl_surface().clone());
        self.trava.telas.retain(|(x, _)| x != &o);
        self.trava.telas.push((o, s));
        let serial = smithay::utils::SERIAL_COUNTER.next_serial();
        if let Some(t) = self.seat.get_keyboard() { t.set_focus(self, Some(foco), serial) }
    }
}

delegate_compositor!(Simba);
delegate_shm!(Simba);
delegate_dmabuf!(Simba);
delegate_output!(Simba);
delegate_seat!(Simba);
delegate_data_device!(Simba);
delegate_primary_selection!(Simba);
delegate_data_control!(Simba);
delegate_xdg_shell!(Simba);
delegate_xdg_decoration!(Simba);
delegate_xdg_activation!(Simba);
delegate_xdg_foreign!(Simba);
delegate_layer_shell!(Simba);
delegate_session_lock!(Simba);
delegate_idle_notify!(Simba);
delegate_idle_inhibit!(Simba);
delegate_cursor_shape!(Simba);
delegate_tablet_manager!(Simba);
delegate_text_input_manager!(Simba);
delegate_input_method_manager!(Simba);
delegate_virtual_keyboard_manager!(Simba);
delegate_keyboard_shortcuts_inhibit!(Simba);
delegate_pointer_constraints!(Simba);
delegate_pointer_gestures!(Simba);
delegate_relative_pointer!(Simba);
delegate_viewporter!(Simba);
delegate_fractional_scale!(Simba);
delegate_presentation!(Simba);
delegate_single_pixel_buffer!(Simba);
delegate_security_context!(Simba);
delegate_xwayland_shell!(Simba);
