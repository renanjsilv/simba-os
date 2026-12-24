//! Fala a língua do simbactl: os 69 comandos do Simba e a barra continuam funcionando.

use crate::{estado::Simba, geometria::Modo, janelas::{Jan, Mon, MINIMIZADAS}};
use serde_json::{json, Value};
use smithay::reexports::calloop::{generic::Generic, Interest, Mode, PostAction};
use std::{
    io::{Read, Write},
    os::unix::{net::{UnixListener, UnixStream}, process::CommandExt},
    time::Duration,
};

pub fn id_area(a: &str) -> i32 {
    match a.parse() {
        Ok(n) => n,
        Err(_) if a == MINIMIZADAS => -97,
        Err(_) if a.starts_with("special") => -98,
        // nomeadas: número negativo estável
        Err(_) => -1337 - (a.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) % 100_000) as i32,
    }
}
fn area_json(a: &str) -> Value {
    json!({ "address": a, "id": id_area(a), "type": if a.starts_with("special") { "special" } else { "normal" }, "name": a })
}

impl Simba {
    pub fn abrir_ipc(&mut self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.pasta_ipc)?;
        let abrir = |n: &str| -> std::io::Result<UnixListener> {
            let l = UnixListener::bind(self.pasta_ipc.join(n))?;
            l.set_nonblocking(true)?;
            Ok(l)
        };
        let (pedidos, eventos, luz) = (abrir(".socket.sock")?, abrir(".socket2.sock")?, abrir(".luz.sock")?);
        // luz noturna nativa ("simbactl luz temperature 4000")
        let _ = self.laco.insert_source(Generic::new(luz, Interest::READ, Mode::Level), |_, l, e| {
            while let Ok((mut c, _)) = l.accept() {
                let _ = c.set_read_timeout(Some(Duration::from_millis(100)));
                let mut b = [0u8; 256];
                let n = c.read(&mut b).unwrap_or(0);
                let r = e.pedido_luz(String::from_utf8_lossy(&b[..n]).trim_matches(['\0', ' ', '\n']));
                let _ = c.write_all(r.as_bytes());
            }
            Ok(PostAction::Continue)
        });
        let _ = self.laco.insert_source(Generic::new(pedidos, Interest::READ, Mode::Level), |_, l, e| {
            while let Ok((c, _)) = l.accept() { e.atender(c) }
            Ok(PostAction::Continue)
        });
        let _ = self.laco.insert_source(Generic::new(eventos, Interest::READ, Mode::Level), |_, l, e| {
            while let Ok((c, _)) = l.accept() { if c.set_nonblocking(true).is_ok() { e.ouvintes.push(c) } }
            Ok(PostAction::Continue)
        });
        Ok(())
    }

    fn pedido_luz(&mut self, p: &str) -> String {
        let (op, v) = p.split_once(' ').unwrap_or((p, ""));
        let v = v.trim();
        match (op, v) {
            ("temperature", "") => return self.temperatura.to_string(),
            ("temperature", v) => {
                let base = if v.starts_with(['+', '-']) { self.temperatura as i32 } else { 0 };
                let Ok(n) = v.parse::<i32>() else { return "Invalid temperature (should be in range 1000-20000)".into() };
                self.temperatura = (base + n).clamp(1000, 20000) as u32;
            }
            ("identity", _) | ("reset", _) => self.temperatura = crate::saida::NEUTRA,
            _ => return "invalid command".into(),
        }
        self.aplicar_luz();
        "ok".into()
    }

    pub fn avisar(&mut self, evento: &str, dados: &str) {
        let l = format!("{evento}>>{}\n", dados.replace('\n', " "));
        // quem fechou ou travou sai da lista: aviso nunca segura o compositor
        self.ouvintes.retain_mut(|o| o.write_all(l.as_bytes()).is_ok());
    }

    fn atender(&mut self, mut c: UnixStream) {
        let _ = c.set_nonblocking(false);
        let _ = c.set_read_timeout(Some(Duration::from_millis(100)));
        let _ = c.set_write_timeout(Some(Duration::from_millis(500)));
        let mut b = vec![0u8; 16384];
        let mut pedido = vec![];
        while let Ok(n) = c.read(&mut b) {
            pedido.extend_from_slice(&b[..n]);
            if n < b.len() || pedido.len() > 1 << 20 { break }
        }
        let r = self.responder(&String::from_utf8_lossy(&pedido));
        let _ = c.write_all(r.as_bytes());
    }

    pub fn responder(&mut self, pedido: &str) -> String {
        if let Some(l) = pedido.strip_prefix("[[BATCH]]") {
            return l.split(';').filter(|p| !p.trim().is_empty()).map(|p| self.responder(p.trim())).collect::<Vec<_>>().join("\n\n\n");
        }
        // "j/clients", "/clients", "clients"
        let (op, resto) = match pedido.split_once('/') {
            Some((o, r)) if o.len() <= 4 && o.chars().all(|c| c.is_ascii_alphabetic()) => (o, r),
            _ => ("", pedido),
        };
        let js = op.contains('j');
        let (cmd, arg) = resto.trim().split_once(' ').unwrap_or((resto.trim(), ""));
        let arg = arg.trim();
        let ok = |r: Result<(), String>| match r { Ok(()) => "ok".to_string(), Err(e) => format!("error: {e}") };
        let saida = |v: Value| if js { serde_json::to_string_pretty(&v).unwrap() } else { legivel(&v) };
        match cmd {
            "dispatch" => {
                self.retratar();
                let r = match arg.strip_prefix("exec ") {
                    Some(c) => { self.iniciar_programa(c); Ok(()) }
                    None => self.config.despachar(arg),
                };
                self.executar_pendentes();
                ok(r)
            }
            "eval" => {
                self.retratar();
                let r = self.config.avaliar(arg);
                self.executar_pendentes();
                self.config_mudou();
                ok(r)
            }
            "clients" => saida(Value::Array(self.lista(|e, j| e.jan_json(j)))),
            "activewindow" => match self.ativa.and_then(|i| self.jans.get(&i)) {
                Some(j) => saida(self.jan_json(j)),
                None => if js { "{}".into() } else { "Invalid".into() },
            },
            "monitors" => {
                let mut l: Vec<Value> = self.mons.iter().map(|m| self.mon_json(m)).collect();
                // "all" mostra também os espelhados e os desligados
                if arg == "all" {
                    for x in &self.extras {
                        let fonte = self.fonte_do_espelho(x).map(|i| self.mons[i].id.to_string());
                        let m = Mon { id: -1, output: x.output.clone(), area: String::new(), especial: None, anterior: String::new() };
                        let mut v = self.mon_json(&m);
                        v["disabled"] = json!(fonte.is_none());
                        v["mirrorOf"] = json!(fonte.unwrap_or("none".into()));
                        l.push(v);
                    }
                }
                saida(Value::Array(l))
            }
            "workspaces" => saida(Value::Array(self.areas().iter().map(|a| self.area_completa(a)).collect())),
            "activeworkspace" => saida(self.mon_ativo().map(|m| self.area_completa(&m.area)).unwrap_or(json!({}))),
            "cursorpos" => {
                let p = self.ponteiro.current_location();
                // "fisico_ms": há quanto tempo alguém mexeu no mouse de verdade (o Simba Remoto pausa por isto)
                let f = self.mouse_fisico.map_or(u32::MAX as u64, |t| t.elapsed().as_millis() as u64);
                if js { json!({ "x": p.x as i32, "y": p.y as i32, "fisico_ms": f }).to_string() } else { format!("{}, {}", p.x as i32, p.y as i32) }
            }
            "layers" => saida(self.camadas_json()),
            "binds" => saida(Value::Array(self.config.atalhos.iter().map(|a| json!({
                "locked": a.bloqueado, "mouse": matches!(a.gatilho, crate::config::Gatilho::Botao(_)), "release": a.soltar,
                "repeat": a.repete, "non_consuming": a.deixa_passar, "has_description": !a.descricao.is_empty(), "modmask": a.mods,
                "submap": "", "key": if a.tecla.starts_with("code:") { "" } else { &a.tecla },
                "keycode": a.tecla.strip_prefix("code:").and_then(|c| c.parse::<u32>().ok()).unwrap_or(0),
                "description": a.descricao, "dispatcher": "", "arg": "",
            })).collect())),
            "devices" => {
                let mapa = self.seat.get_keyboard().map(|t| t.with_xkb_state(self, |c| {
                    let x = c.xkb().lock().unwrap();
                    x.layout_name(x.active_layout()).to_string()
                })).unwrap_or_default();
                saida(self.aparelhos_json(&mapa))
            }
            "getoption" => {
                let v = self.config.opcao(arg).cloned();
                let mut r = json!({ "option": arg, "set": v.is_some() });
                match v {
                    Some(Value::Bool(b)) => r["bool"] = json!(b),
                    Some(Value::Number(n)) if n.is_f64() => r["float"] = json!(n),
                    Some(Value::Number(n)) if arg.contains("gaps") => r["css"] = json!(format!("{n} {n} {n} {n}")),
                    Some(Value::Number(n)) => r["int"] = json!(n),
                    Some(Value::String(s)) => r["str"] = json!(s),
                    Some(o) => r["custom"] = json!(o.to_string()),
                    None => r["int"] = json!(0),
                }
                if js { r.to_string() } else { legivel(&r) }
            }
            "configerrors" => if js { json!(self.config.erros).to_string() } else { self.config.erros.join("\n") },
            "reload" => {
                self.config.recarregar();
                let e = self.config.erros.clone();
                for e in &e { tracing::warn!("configuração: {e}") }
                self.config_mudou();
                self.avisar("configreloaded", "");
                "ok".into()
            }
            "switchxkblayout" => {
                if let Some(t) = self.seat.get_keyboard() {
                    t.with_xkb_state(self, |mut c| if arg.ends_with("prev") { c.cycle_prev_layout() } else { c.cycle_next_layout() });
                }
                "ok".into()
            }
            "version" => saida(json!({ "branch": "simba", "commit": "", "version": env!("CARGO_PKG_VERSION"), "tag": concat!("v", env!("CARGO_PKG_VERSION")), "nome": "simba-compositor" })),
            "instances" => json!([{ "instance": self.assinatura, "pid": std::process::id(), "wl_socket": self.soquete }]).to_string(),
            "captura" => match self.capturar_png(std::path::Path::new(arg)) { Ok(()) => "ok".into(), Err(e) => format!("error: {e}") },
            // "miniatura <endereço> <largura máx.> <altura máx.> <arquivo>": prévia da barra de tarefas
            "miniatura" => match self.miniatura(arg) { Ok(()) => "ok".into(), Err(e) => format!("error: {e}") },
            // "atalhos-globais <pid do portal> [["1","CTRL+SHIFT+a"], …]": troca a lista inteira
            "atalhos-globais" => match arg.split_once(' ').and_then(|(p, l)| Some((p.parse().ok()?, serde_json::from_str::<Vec<(String, String)>>(l).ok()?))) {
                Some((pid, l)) => { self.trocar_globais(pid, l); "ok".into() }
                None => "error: atalhos-globais <pid> <lista>".into(),
            },
            "teste" if self.saida.de_teste() => self.comando_teste(arg),
            _ => "unknown request".into(),
        }
    }

    /// Mouse e teclado de mentira, só na saída invisível dos testes.
    fn comando_teste(&mut self, arg: &str) -> String {
        use smithay::backend::input::{ButtonState, KeyState};
        let p: Vec<&str> = arg.split_whitespace().collect();
        let n = |i: usize| p.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
        let t = self.agora_ms();
        self.atividade();
        if p.first() == Some(&"mover") || n(2) > 0.0 { self.acender(None) }
        match p.first().copied() {
            Some("mover") => { self.mouse_fisico = Some(std::time::Instant::now()); self.mover_ponteiro((n(1), n(2)).into(), t) }
            Some("botao") => self.botao(n(1) as u32, if n(2) > 0.0 { ButtonState::Pressed } else { ButtonState::Released }, t),
            Some("gesto") => if self.gesto_comecou(n(1) as u32) { if let Some(g) = &mut self.gesto { (g.1, g.2) = (n(2), n(3)) } self.gesto_acabou(false) },
            Some("tela") => {
                let (w, h) = p.get(2).and_then(|t| t.split_once('x')).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))).unwrap_or((800, 600));
                let modo = smithay::output::Mode { size: (w, h).into(), refresh: 60_000 };
                self.adicionar_tela(crate::saida::nova_output(p.get(1).unwrap_or(&"TESTE-2"), "Simba", "invisível", (0, 0), modo, smithay::utils::Transform::Normal));
            }
            Some("sem-tela") => self.remover_tela(p.get(1).unwrap_or(&"")),
            Some("vidro") => return match &mut self.saida {
                crate::saida::Saida::Invisivel(i) => i.vidro(p.get(1).unwrap_or(&""), p.get(2).unwrap_or(&"")).map_or_else(|e| format!("error: {e}"), |_| "ok".into()),
                _ => "error: só na saída invisível".into(),
            },
            Some("tecla") => {
                if let Some(n) = p.get(3) { self.teclado_em_uso(n) }
                self.tecla((n(1) as u32).into(), if n(2) > 0.0 { KeyState::Pressed } else { KeyState::Released }, t)
            }
            Some("desfoques") => return self.desfoque.feitos.to_string(),
            Some("quadros") => return self.saida.quadros().to_string(),
            _ => return "error: teste mover|botao|tecla|quadros|tela|sem-tela|vidro".into(),
        }
        "ok".into()
    }

    /// Opções que valem na hora, sem reiniciar.
    pub fn config_mudou(&mut self) {
        self.animacoes = self.config.ligado("animations:enabled", true);
        self.tema = crate::desenho::Tema::ler();
        if let Some(t) = self.seat.get_keyboard() {
            t.change_repeat_info(self.config.numero("input:repeat_rate", 40.0) as i32, self.config.numero("input:repeat_delay", 250.0) as i32);
        }
        self.rever_aparelhos();
        self.rever_monitores();
        self.reajustar();
        self.sujo = true;
    }

    fn lista(&self, f: impl Fn(&Self, &Jan) -> Value) -> Vec<Value> {
        let mut l: Vec<&Jan> = self.jans.values().filter(|j| j.mapeada).collect();
        l.sort_by_key(|j| j.id);
        l.into_iter().map(|j| f(self, j)).collect()
    }
    /// 0 = em foco, 1 = a anterior...
    fn historico(&self, j: &Jan) -> usize {
        if self.ativa.is_none() { return 1 + self.jans.values().filter(|o| o.mapeada && o.foco_em > j.foco_em).count() }
        self.jans.values().filter(|o| o.mapeada && o.foco_em > j.foco_em).count()
    }
    fn jan_json(&self, j: &Jan) -> Value {
        let area = if j.minimizada { MINIMIZADAS } else { &j.area };
        let fs = if j.cheia { 2 } else { 0 };
        json!({
            "address": j.endereco(), "mapped": j.mapeada, "hidden": false, "visible": self.visivel(j), "acceptsInput": true,
            "at": [j.geo.loc.x, j.geo.loc.y], "size": [j.geo.size.w, j.geo.size.h], "workspace": area_json(area),
            // no Simba toda janela é "flutuante": é o que a barra e os painéis esperam
            "floating": true, "monitor": self.mon_da_janela(j).map(|m| m.id).unwrap_or(0),
            "class": j.classe, "title": j.titulo, "initialClass": j.inicial.0, "initialTitle": j.inicial.1,
            "pid": j.pid(&self.dh), "xwayland": j.window.is_x11(), "pinned": j.fixa, "pinFullscreened": false,
            "fullscreen": fs, "fullscreenClient": fs, "grouped": self.membros(j.id).iter().filter_map(|i| self.jans.get(i)).map(|j| j.endereco()).collect::<Vec<_>>(), "tags": j.etiquetas, "swallowing": "0x0",
            "focusHistoryID": self.historico(j), "inhibitingIdle": false, "xdgTag": "", "xdgDescription": "", "contentType": "none",
            "stableId": format!("{:x}", j.id), "identificador": self.capturas.alcas.iter().find(|a| a.0 == j.id).map(|a| a.1.identifier()).unwrap_or_default(), "maximizada": j.modo == Modo::Max, "encaixada": matches!(j.modo, Modo::Zona(_)),
        })
    }
    fn mon_json(&self, m: &Mon) -> Value {
        let (t, u) = (m.tela(), m.util());
        let modo = m.output.current_mode();
        let tam = modo.map(|m| m.size).unwrap_or_default();
        let hz = modo.map(|m| m.refresh as f64 / 1000.0).unwrap_or(60.0);
        let f = m.output.physical_properties();
        json!({
            "id": m.id, "name": m.output.name(), "description": format!("{} {}", f.make, f.model), "make": f.make, "model": f.model, "serial": "",
            "width": tam.w, "height": tam.h, "physicalWidth": f.size.w, "physicalHeight": f.size.h, "refreshRate": hz, "x": t.loc.x, "y": t.loc.y,
            "activeWorkspace": area_json(&m.area),
            "specialWorkspace": m.especial.as_deref().map(area_json).unwrap_or(json!({ "address": "", "id": 0, "type": "", "name": "" })),
            "reserved": [u.loc.x - t.loc.x, u.loc.y - t.loc.y, t.loc.x + t.size.w - u.loc.x - u.size.w, t.loc.y + t.size.h - u.loc.y - u.size.h],
            "scale": m.output.current_scale().fractional_scale(), "transform": if matches!(self.saida, crate::saida::Saida::Janela(_)) { 0 } else { crate::monitores::numero_do_giro(m.output.current_transform()) },
            "directScanoutTo": self.direto_em(m).unwrap_or("0".into()), "focused": self.mon_ativo().is_some_and(|a| a.id == m.id),
            "dpmsStatus": !self.apagadas.contains(&m.output.name()), "solitaryBlockedBy": if self.trava.ativa { json!(["LOCK"]) } else { json!([]) }, "vrr": false, "disabled": false, "currentFormat": "XRGB8888", "mirrorOf": "none",
            "availableModes": m.output.modes().iter().map(|o| format!("{}x{}@{:.2}Hz", o.size.w, o.size.h, o.refresh as f64 / 1000.0)).collect::<Vec<_>>(),
        })
    }
    fn area_completa(&self, a: &str) -> Value {
        let l: Vec<&Jan> = self.jans.values().filter(|j| j.mapeada && if j.minimizada { a == MINIMIZADAS } else { j.area == a }).collect();
        let u = l.iter().max_by_key(|j| j.foco_em);
        let m = self.mon_da_area(a).or(self.mons.first());
        let mut v = area_json(a);
        v["monitor"] = json!(m.map(|m| m.output.name()));
        v["monitorID"] = json!(m.map(|m| m.id));
        v["windows"] = json!(l.len());
        v["hasfullscreen"] = json!(l.iter().any(|j| j.cheia));
        v["lastwindow"] = json!(u.map(|j| j.endereco()).unwrap_or("0x0".into()));
        v["lastwindowtitle"] = json!(u.map(|j| j.titulo.as_str()).unwrap_or(""));
        v["ispersistent"] = json!(false);
        v["tiledLayout"] = json!("lua:janelas");
        v
    }
    fn camadas_json(&self) -> Value {
        let mut r = json!({});
        for m in &self.mons {
            let mapa = smithay::desktop::layer_map_for_output(&m.output);
            let mut n = json!({ "0": [], "1": [], "2": [], "3": [] });
            use smithay::reexports::wayland_server::Resource;
            for l in mapa.layers() {
                let g = mapa.layer_geometry(l).unwrap_or_default();
                let i = (l.layer() as u32).to_string();
                n[i].as_array_mut().unwrap().push(json!({ "x": g.loc.x, "y": g.loc.y, "w": g.size.w, "h": g.size.h, "alpha": 1, "namespace": l.namespace(),
                    "address": format!("0x{:x}", l.wl_surface().id().protocol_id()),
                    "pid": l.wl_surface().client().and_then(|c| c.get_credentials(&self.dh).ok()).map_or(-1, |c| c.pid) }));
            }
            r[m.output.name()] = json!({ "levels": n });
        }
        r
    }

    /// Foto do estado para os scripts Lua (nomes em snake_case, como no compositor).
    pub fn retratar(&self) {
        let mon = |m: &Mon| {
            let v = self.mon_json(m);
            json!({ "id": m.id, "name": v["name"], "x": v["x"], "y": v["y"], "width": v["width"], "height": v["height"], "scale": v["scale"],
                "refresh_rate": v["refreshRate"], "focused": v["focused"], "is_mirror": false,
                "reserved": { "left": v["reserved"][0], "top": v["reserved"][1], "right": v["reserved"][2], "bottom": v["reserved"][3] },
                "active_workspace": { "id": id_area(&m.area), "name": m.area } })
        };
        let janelas = self.lista(|e, j| {
            let v = e.jan_json(j);
            let area = if j.minimizada { MINIMIZADAS } else { &j.area };
            json!({ "address": v["address"], "class": j.classe, "title": j.titulo, "mapped": true, "floating": true, "fullscreen": v["fullscreen"],
                "pinned": j.fixa, "tags": j.etiquetas, "focus_history_id": v["focusHistoryID"], "xwayland": v["xwayland"], "pid": v["pid"],
                "at": { "x": j.geo.loc.x, "y": j.geo.loc.y }, "size": { "x": j.geo.size.w, "y": j.geo.size.h },
                "workspace": { "id": id_area(area), "name": area, "special": area.starts_with("special"), "tiled_layout": "lua:janelas" },
                "monitor": e.mon_da_janela(j).map(mon) })
        });
        let p = self.ponteiro.current_location();
        self.config.retratar(json!({ "janelas": janelas, "monitores": self.mons.iter().map(mon).collect::<Vec<_>>(), "cursor": { "x": p.x, "y": p.y } }));
    }

    pub fn iniciar_programa(&mut self, cmd: &str) {
        let trocado = self.barra.as_ref().and_then(|b| pedido_da_barra(cmd).map(|p| format!("exec '{b}' {p}")));
        let cmd = trocado.as_deref().unwrap_or(cmd);
        let mut c = std::process::Command::new("/bin/sh");
        c.arg("-c").arg(cmd).stdin(std::process::Stdio::null());
        c.envs(self.config.ambiente.iter().map(|(k, v)| (k, v)));
        c.env("WAYLAND_DISPLAY", &self.soquete).env("SIMBA_INSTANCIA", &self.assinatura);
        match self.tela_x { Some(d) => { c.env("DISPLAY", format!(":{d}")); } None => { c.env_remove("DISPLAY"); } }
        // Seguro: entre fork e exec só há chamadas simples do sistema. O filho sai na hora e o
        // neto vira órfão adotado pelo init: nenhum zumbi e nada para vigiar.
        unsafe {
            c.pre_exec(|| {
                match libc::fork() { -1 => return Err(std::io::Error::last_os_error()), 0 => {} _ => libc::_exit(0) }
                libc::setsid();
                Ok(())
            });
        }
        // copiar o processo para abrir outro leva alguns milissegundos: fora daqui os quadros não esperam; a fila mantém a ordem
        static FILA: std::sync::OnceLock<std::sync::mpsc::Sender<(std::process::Command, String)>> = std::sync::OnceLock::new();
        let fila = FILA.get_or_init(|| {
            let (tx, rx) = std::sync::mpsc::channel::<(std::process::Command, String)>();
            std::thread::spawn(move || for (mut c, cmd) in rx {
                match c.spawn() { Ok(mut f) => { let _ = f.wait(); } Err(e) => tracing::warn!("não iniciou {cmd}: {e}") }
            });
            tx
        });
        let _ = fila.send((c, cmd.to_string()));
    }
}

/// Com a barra nativa no ar (--barra), os atalhos que chamavam os painéis antigos vão para ela.
fn pedido_da_barra(cmd: &str) -> Option<&str> {
    const T: [(&str, &str); 18] = [
        ("simba-shell shell toggle simba.clipboard", "colar"), ("simba-shell shell toggle simba.emojis", "emojis"),
        ("configuracoes menu-iniciar", "menu-iniciar"), ("simba-shell -q central alternar", "central"),
        ("simba-shell notifications dismissOne", "aviso-fechar"), ("simba-shell notifications dismissAll", "avisos-fechar"),
        ("simba-shell notifications invokeLast", "aviso-abrir"), ("simba-shell notifications showHistory", "calendario"),
        ("simba-toggle-notification-silencing", "silencio"), ("simba-shell shell toggle simba.audio", "central"),
        ("simba-shell shell toggle simba.power", "central"), ("simba-shell shell toggle simba.bluetooth", "bluetooth"),
        ("simba-shell shell toggle simba.network", "wifi"), ("simba-shell shell toggle simba.clock", "calendario"),
        ("configuracoes projetar", "projetar"), 
        ("simba-shell media playPause", "midia playPause"), ("simba-shell media next", "midia next"), ("simba-shell media previous", "midia previous"),
    ];
    let c = cmd.trim();
    let c = c.strip_prefix("/usr/bin/").unwrap_or(c);
    if let Some(p) = c.strip_prefix("simba-barra ").filter(|p| p.bytes().all(|b| b.is_ascii_alphanumeric() || b" -_.".contains(&b))) { return Some(p) }
    T.iter().find(|(a, _)| *a == c).map(|(_, b)| *b)
}

/// Saída de texto simples (sem -j): "chave: valor", um item por bloco.
fn legivel(v: &Value) -> String {
    match v {
        Value::Array(a) => a.iter().map(legivel).collect::<Vec<_>>().join("\n\n"),
        Value::Object(o) => o.iter().map(|(k, x)| format!("\t{k}: {}", x.as_str().map(str::to_string).unwrap_or_else(|| x.to_string()))).collect::<Vec<_>>().join("\n"),
        o => o.to_string(),
    }
}
