// Sabe, pelo IPC do compositor, se o fundo de cada monitor está coberto por janelas.
// Quando está, a animação/vídeo pausa e o programa fica parado (0% de CPU).

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
pub struct Cobertura {
    mapa: Mutex<HashMap<String, bool>>,
    pub versao: AtomicU64,
}

impl Cobertura {
    pub fn coberto(&self, monitor: &str) -> bool {
        self.mapa.lock().unwrap().get(monitor).copied().unwrap_or(false)
    }
}

fn dir_socket() -> Option<String> {
    let sig = std::env::var("SIMBA_INSTANCIA").ok()?;
    let rt = std::env::var("XDG_RUNTIME_DIR").ok()?;
    Some(format!("{rt}/compositor/{sig}"))
}

fn consultar(cmd: &str) -> Option<serde_json::Value> {
    let mut s = UnixStream::connect(format!("{}/.socket.sock", dir_socket()?)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    s.write_all(cmd.as_bytes()).ok()?;
    let mut txt = String::new();
    s.read_to_string(&mut txt).ok()?;
    serde_json::from_str(&txt).ok()
}

fn recalcular(c: &Cobertura) {
    let (Some(mons), Some(clis)) = (consultar("j/monitors"), consultar("j/clients")) else { return };
    let mut novo = HashMap::new();
    for m in mons.as_array().into_iter().flatten() {
        let nome = m["name"].as_str().unwrap_or("").to_string();
        let esc = m["scale"].as_f64().unwrap_or(1.0).max(0.1);
        let (mx, my) = (m["x"].as_f64().unwrap_or(0.0), m["y"].as_f64().unwrap_or(0.0));
        let (mw, mh) = (m["width"].as_f64().unwrap_or(1.0) / esc, m["height"].as_f64().unwrap_or(1.0) / esc);
        let ws = [m["activeWorkspace"]["id"].as_i64().unwrap_or(i64::MIN), m["specialWorkspace"]["id"].as_i64().unwrap_or(0)];
        // tela apagada: ninguém vê, para tudo; bloqueada: o fundo aparece atrás do bloqueio, com janelas ou sem
        if m["dpmsStatus"].as_bool() == Some(false) {
            novo.insert(nome, true);
            continue;
        }
        if m["solitaryBlockedBy"].as_array().is_some_and(|v| v.iter().any(|x| x == "LOCK")) {
            novo.insert(nome, false);
            continue;
        }
        // grade grossa 32×18 do monitor: quanto dela as janelas cobrem
        let mut grade = [false; 32 * 18];
        let mut tela_cheia = false;
        for cl in clis.as_array().into_iter().flatten() {
            let wid = cl["workspace"]["id"].as_i64().unwrap_or(i64::MIN + 1);
            if !(wid == ws[0] || (ws[1] != 0 && wid == ws[1])) || cl["hidden"].as_bool() == Some(true) || cl["mapped"].as_bool() == Some(false) {
                continue;
            }
            if cl["fullscreen"].as_i64().unwrap_or(0) > 0 || cl["fullscreen"].as_bool() == Some(true) {
                tela_cheia = true;
            }
            let at = &cl["at"];
            let sz = &cl["size"];
            let (x0, y0) = (at[0].as_f64().unwrap_or(0.0) - mx, at[1].as_f64().unwrap_or(0.0) - my);
            let (x1, y1) = (x0 + sz[0].as_f64().unwrap_or(0.0), y0 + sz[1].as_f64().unwrap_or(0.0));
            for gy in 0..18 {
                for gx in 0..32 {
                    let (cx, cy) = ((gx as f64 + 0.5) * mw / 32.0, (gy as f64 + 0.5) * mh / 18.0);
                    if cx >= x0 && cx < x1 && cy >= y0 && cy < y1 {
                        grade[gy * 32 + gx] = true;
                    }
                }
            }
        }
        let frac = grade.iter().filter(|&&b| b).count() as f64 / grade.len() as f64;
        novo.insert(nome, tela_cheia || frac >= 0.85);
    }
    let mut mapa = c.mapa.lock().unwrap();
    if *mapa != novo {
        *mapa = novo;
        c.versao.fetch_add(1, Ordering::Relaxed);
    }
}

/// Inicia a vigia em segundo plano. Fora do compositor nada fica "coberto".
pub fn vigiar() -> Arc<Cobertura> {
    let c = Arc::new(Cobertura::default());
    let Some(dir) = dir_socket() else { return c };
    let c2 = c.clone();
    std::thread::spawn(move || loop {
        recalcular(&c2);
        let Ok(s) = UnixStream::connect(format!("{dir}/.socket2.sock")) else {
            std::thread::sleep(Duration::from_secs(3));
            continue;
        };
        // sem evento para redimensionar janela: recalcula também a cada 3 s
        s.set_read_timeout(Some(Duration::from_secs(3))).ok();
        let mut r = BufReader::new(s);
        let mut linha = String::new();
        loop {
            linha.clear();
            match r.read_line(&mut linha) {
                Ok(0) => break,
                Ok(_) => {
                    let ev = linha.split(">>").next().unwrap_or("");
                    if matches!(
                        ev,
                        "workspace" | "workspacev2" | "focusedmon" | "openwindow" | "closewindow" | "movewindow" | "movewindowv2" | "fullscreen"
                            | "changefloatingmode" | "activespecial" | "activespecialv2" | "monitoradded" | "monitorremoved" | "bloqueio"
                    ) {
                        std::thread::sleep(Duration::from_millis(120));
                        recalcular(&c2);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => recalcular(&c2),
                Err(_) => break,
            }
        }
    });
    c
}
