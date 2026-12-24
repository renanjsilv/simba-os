//! Medidores de pico do som: um `pw-cat` de gravação por medidor, reamostrado para picos (1000 por segundo, 4 kB/s),
//! lido em segundo plano. Nada vai para o disco. O processo morre junto com o medidor, e com a janela se ela cair.

use super::kit::{mexer, Nivel};
use std::{io::Read, os::unix::process::CommandExt, process::{Child, Command, Stdio}, sync::{atomic::{AtomicBool, Ordering::Relaxed}, Arc}};

pub struct Pico { filho: Child, pub nivel: Arc<Nivel>, acabou: Arc<AtomicBool> }
impl Pico {
    /// `alvo` é o `object.serial` do nó; `saida` = ouvir o que o dispositivo toca, sem acordá-lo.
    pub fn novo(alvo: u64, saida: bool) -> Option<Pico> {
        let props = format!("{{ node.name=simba-medidor stream.monitor=true resample.peaks=true node.dont-reconnect=true{} }}", if saida { " stream.capture.sink=true node.passive=true" } else { "" });
        let mut c = Command::new("pw-cat");
        c.args(["-r", "-a", "--rate", "1000", "--channels", "1", "--format", "f32", "--latency", "40ms", "--target", &alvo.to_string(), "-P", &props, "-"])
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        // Seguro: só uma chamada simples do sistema entre fork e exec
        unsafe { c.pre_exec(|| { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL); Ok(()) }); }
        let mut filho = c.spawn().ok()?;
        let mut o = filho.stdout.take()?;
        let (nivel, acabou) = (Arc::new(Nivel::default()), Arc::new(AtomicBool::new(false)));
        let (n, a) = (nivel.clone(), acabou.clone());
        std::thread::spawn(move || {
            let mut b = [0u8; 4096];
            let mut antes = 0.0f32;
            while let Ok(l @ 1..) = o.read(&mut b) {
                let v = b[..l].chunks_exact(4).map(|x| f32::from_le_bytes([x[0], x[1], x[2], x[3]]).abs()).filter(|v| v.is_finite()).fold(0.0, f32::max).min(1.0);
                // em silêncio nada muda e a janela segue parada
                if (v - antes).abs() > 0.005 || (v == 0.0 && antes != 0.0) { antes = v; n.pico.store(v.to_bits(), Relaxed); mexer() }
            }
            n.pico.store(0, Relaxed);
            a.store(true, Relaxed);
            mexer();
        });
        Some(Pico { filho, nivel, acabou })
    }
    pub fn acabou(&self) -> bool { self.acabou.load(Relaxed) }
}
impl Drop for Pico { fn drop(&mut self) { let _ = self.filho.kill(); let _ = self.filho.wait(); } }
