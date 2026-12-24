// Vídeo como plano de fundo: o ffmpeg decodifica (com aceleração de hardware quando houver)
// e entrega quadros já no tamanho da tela; o ritmo é controlado aqui.
// Pausado = a leitura para, o ffmpeg trava no pipe e não gasta CPU.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct Video {
    pub quadro: Arc<Mutex<(Vec<u8>, u64)>>,
    pub pausado: Arc<AtomicBool>,
    pub fps: f32,
    filho: Child,
    visto: u64,
}

fn fps_do_arquivo(arq: &str) -> f32 {
    let saida = Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=avg_frame_rate", "-of", "csv=p=0", arq])
        .output();
    if let Ok(o) = saida {
        let s = String::from_utf8_lossy(&o.stdout);
        let mut p = s.trim().split('/');
        if let (Some(a), Some(b)) = (p.next().and_then(|x| x.parse::<f32>().ok()), p.next().and_then(|x| x.parse::<f32>().ok())) {
            if b > 0.0 && a > 0.0 {
                return a / b;
            }
        }
    }
    30.0
}

impl Video {
    pub fn abrir(arq: &str, w: i32, h: i32, fps_max: f32) -> std::io::Result<Video> {
        let fps = fps_do_arquivo(arq).min(fps_max).max(1.0);
        let filtro = format!("fps={fps},scale={w}:{h}:force_original_aspect_ratio=increase:flags=bilinear,crop={w}:{h}");
        use std::os::unix::process::CommandExt;
        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
        // decodificação pela GPU (VA-API) quando existir; o ffmpeg cai para CPU sozinho se o codec não for suportado
        if std::path::Path::new("/dev/dri/renderD128").exists() {
            cmd.args(["-hwaccel", "vaapi", "-hwaccel_device", "/dev/dri/renderD128"]);
        }
        cmd.args(["-stream_loop", "-1", "-i", arq, "-an", "-sn", "-vf", &filtro, "-pix_fmt", "bgr0", "-f", "rawvideo", "pipe:1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        // se o simba-fundo morrer, o ffmpeg morre junto
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let mut filho = cmd.spawn()?;
        let mut saida = filho.stdout.take().unwrap();
        let tam = (w * h * 4) as usize;
        let quadro = Arc::new(Mutex::new((vec![0u8; tam], 0u64)));
        let pausado = Arc::new(AtomicBool::new(false));
        let (q2, p2) = (quadro.clone(), pausado.clone());
        std::thread::spawn(move || {
            let mut local = vec![0u8; tam];
            let periodo = Duration::from_secs_f32(1.0 / fps);
            let mut prox = Instant::now();
            let mut seq = 0u64;
            loop {
                while p2.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(150));
                    prox = Instant::now();
                }
                if saida.read_exact(&mut local).is_err() {
                    return;
                }
                let agora = Instant::now();
                if prox > agora {
                    std::thread::sleep(prox - agora);
                }
                prox += periodo;
                if prox + periodo * 4 < Instant::now() {
                    prox = Instant::now();
                }
                seq += 1;
                let mut g = q2.lock().unwrap();
                std::mem::swap(&mut g.0, &mut local);
                g.1 = seq;
            }
        });
        Ok(Video { quadro, pausado, fps, filho, visto: 0 })
    }

    /// Copia o quadro novo (se houver) para o buffer; devolve true se copiou.
    pub fn copiar(&mut self, buf: &mut [u8], stride: usize, w: i32, h: i32) -> bool {
        let g = self.quadro.lock().unwrap();
        if g.1 == self.visto {
            return false;
        }
        self.visto = g.1;
        let lin = w as usize * 4;
        for y in 0..h as usize {
            buf[y * stride..y * stride + lin].copy_from_slice(&g.0[y * lin..y * lin + lin]);
        }
        true
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        let _ = self.filho.kill();
        let _ = self.filho.wait();
    }
}
