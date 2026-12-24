mod cenas;
mod compositor;
mod pixel;
mod saida;
mod video;
mod wl;

use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(|s| s.as_str()) {
        Some("listar") => {
            for (n, d) in cenas::NOMES {
                println!("{n}\t{d}");
            }
        }
        Some("cena") if a.len() >= 3 => {
            if cenas::criar(&a[2], 64, 36).is_none() {
                eprintln!("cena desconhecida: {}", a[2]);
                std::process::exit(2);
            }
            // --junto: morre com quem abriu (a tela de entrada)
            if a.iter().any(|x| x == "--junto") {
                unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) };
            }
            wl::rodar(wl::Fonte::Cena(a[2].clone()), opt_fps(&a, 30.0));
        }
        Some("video") if a.len() >= 3 => {
            if !std::path::Path::new(&a[2]).is_file() {
                eprintln!("arquivo não encontrado: {}", a[2]);
                std::process::exit(2);
            }
            wl::rodar(wl::Fonte::Video(a[2].clone()), opt_fps(&a, 30.0));
        }
        Some("auto") if a.len() >= 3 => auto(&a[2], opt_fps(&a, 30.0)),
        Some("qual") if a.len() >= 3 => match resolver(&a[2]) {
            Some(wl::Fonte::Cena(c)) => println!("cena\t{c}"),
            Some(wl::Fonte::Video(v)) => println!("video\t{v}"),
            None => std::process::exit(1),
        },
        Some("previa") if a.len() >= 4 => previa(&a[2], &a[3], a.get(4).and_then(|s| s.parse().ok()).unwrap_or(10.0), 1366, 768),
        Some("capa") if a.len() >= 4 => {
            let w = a.get(4).and_then(|s| s.parse().ok()).unwrap_or(1920);
            let h = a.get(5).and_then(|s| s.parse().ok()).unwrap_or(1080);
            previa(&a[2], &a[3], 6.0, w, h)
        }
        _ => eprintln!(
            "uso: simba-fundo cena <nome> [--fps N] | video <arquivo> [--fps N] | auto <capa> | qual <capa> | listar\n       \
             simba-fundo previa <cena> <saida.mp4> [segundos] | capa <cena> <saida.png> [L A]"
        ),
    }
}

/// Capa de um fundo animado → o que tocar. As capas são imagens comuns (o fundo do shell,
/// a tela de bloqueio e as miniaturas usam a imagem); o nome diz o que anima:
///   …/animado-<cena>.png  → cena embutida
///   …/<nome>.video.png    → vídeo apontado pelo link <nome>.video ao lado
fn resolver(capa: &str) -> Option<wl::Fonte> {
    let p = std::fs::canonicalize(capa).unwrap_or_else(|_| capa.into());
    let nome = p.file_name()?.to_str()?;
    if let Some(c) = nome.strip_prefix("animado-").and_then(|n| n.strip_suffix(".png")) {
        return cenas::criar(c, 64, 36).map(|_| wl::Fonte::Cena(c.to_string()));
    }
    let base = nome.strip_suffix(".video.png")?;
    let v = std::fs::canonicalize(p.with_file_name(format!("{base}.video"))).ok()?;
    v.is_file().then(|| wl::Fonte::Video(v.to_string_lossy().into_owned()))
}

fn auto(capa: &str, fps: f32) {
    // morre junto com quem o abriu (o fundo do simba-shell)
    unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) };
    match resolver(capa) {
        Some(f) => wl::rodar(f, fps),
        None => {
            eprintln!("não é um fundo animado: {capa}");
            std::process::exit(1)
        }
    }
}

fn previa(nome: &str, saida: &str, seg: f32, sw: i32, sh: i32) {
    let capa = saida.ends_with(".png");
    let esc = saida::escala_para(sw, sh);
    let (lw, lh) = ((sw + esc - 1) / esc, (sh + esc - 1) / esc);
    let mut cena = cenas::criar(nome, lw, lh).expect("cena desconhecida");
    let fps = cena.fps();
    let mut tela = pixel::Tela::new(lw, lh, 0);
    let mut amp = saida::Ampliador::new(esc);
    let mut buf = vec![0u8; (sw * sh * 4) as usize];
    let tam = format!("{sw}x{sh}");
    let fpss = fps.to_string();
    let mut args = vec!["-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "bgr0", "-s", &tam, "-r", &fpss, "-i", "-"];
    if capa {
        args.extend(["-frames:v", "1", "-update", "1", saida]);
    } else {
        args.extend(["-c:v", "libx264", "-preset", "veryfast", "-crf", "18", "-pix_fmt", "yuv420p", saida]);
    }
    let mut ff = Command::new("ffmpeg")
        .args(&args)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut ent = ff.stdin.take().unwrap();
    let dt = 1.0 / fps;
    let n = (seg * fps) as usize;
    let (mut tc, mut ta, mut linhas) = (0f64, 0f64, 0i64);
    for i in 0..n {
        if capa && i + 1 < n {
            cena.quadro(i as f32 * dt, dt, &mut tela);
            continue;
        }
        let a = Instant::now();
        cena.quadro(i as f32 * dt, dt, &mut tela);
        let b = Instant::now();
        let f = amp.ampliar(&tela, &mut buf, (sw * 4) as usize, sw, sh);
        tc += (b - a).as_secs_f64();
        ta += b.elapsed().as_secs_f64();
        linhas += f.iter().map(|(a, b)| (b - a) as i64).sum::<i64>();
        ent.write_all(&buf).unwrap();
    }
    drop(ent);
    ff.wait().unwrap();
    println!(
        "{nome}: lógica {lw}x{lh} (×{esc}), {fps} fps | cena {:.2} ms, ampliar {:.2} ms por quadro | {:.0}% das linhas atualizadas",
        tc * 1000.0 / n as f64, ta * 1000.0 / n as f64, linhas as f64 * 100.0 / (n as f64 * sh as f64)
    );
}

fn opt_fps(a: &[String], padrao: f32) -> f32 {
    a.iter().position(|s| s == "--fps").and_then(|i| a.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(padrao)
}
