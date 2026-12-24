//! Cortina da troca de tema: a foto da tela fica por cima de tudo enquanto as cores mudam por baixo e some
//! devagar. O `simba-theme-set` tira as fotos (uma por tela) e pede com `simba-shell background congelarTema <pasta>`.

use crate::{dados, sobreposta::{self, *}, ui::*};
use smithay_client_toolkit::shell::wlr_layer::Layer;
use std::{collections::HashMap, io::{Read, Write}, path::PathBuf, process::{Command, Stdio}, time::{Duration, Instant}};

/// Os programas GTK levam cerca de 1 s para se redesenhar depois do aviso de claro/escuro.
const APPS: Duration = Duration::from_millis(1200);
/// Do tema novo no lugar até a barra e a área de trabalho estarem com as cores dele.
const CORES: Duration = Duration::from_millis(500);
const LIMITE: Duration = Duration::from_secs(4);
const SUMIR: Duration = Duration::from_millis(350);

struct Cortina { pasta: PathBuf, fotos: HashMap<String, Option<tiny_skia::Pixmap>>, inicio: Instant, cores: Option<Instant>, sumindo: Option<Instant>, desenhos: u32, pronta: bool }
/// Quando começar a sumir, dado quando as cores novas chegaram.
fn some_em(inicio: Instant, cores: Option<Instant>) -> Instant { cores.map_or(inicio + LIMITE, |c| (c + CORES).max(inicio + APPS)).min(inicio + LIMITE) }
impl Cena for Cortina {
    fn fim(&self) -> Option<i32> { self.sumindo.is_some_and(|s| s.elapsed() >= SUMIR).then_some(0) }
    fn pedido(&mut self, p: &str) {
        match p.split_once(' ').unwrap_or((p, "")) {
            ("cores", _) => { self.cores.get_or_insert_with(Instant::now); }
            ("revelar", _) => { self.sumindo.get_or_insert_with(Instant::now); }
            // outra troca antes de esta acabar: fotos novas, contagem do zero
            ("congelar", d) => { self.pasta = d.into(); self.fotos.clear(); (self.inicio, self.cores, self.sumindo) = (Instant::now(), None, None) }
            _ => {}
        }
    }
    fn passo(&mut self) -> Option<Duration> {
        // o segundo quadro só é pedido depois que o primeiro apareceu: já dá para trocar o tema
        if self.desenhos >= 2 && !self.pronta { self.pronta = true; println!("ok"); let _ = std::io::stdout().flush(); }
        if !self.pronta || self.sumindo.is_some() { return Some(Duration::ZERO) }
        let f = some_em(self.inicio, self.cores).saturating_duration_since(Instant::now());
        if f.is_zero() { self.sumindo = Some(Instant::now()); return Some(f) }
        Some(f)
    }
    fn desenhar(&mut self, ui: &mut Ui, o: &Onde) {
        self.desenhos += 1;
        let pasta = &self.pasta;
        let Some(f) = self.fotos.entry(o.nome.into()).or_insert_with(|| tiny_skia::Pixmap::load_png(pasta.join(format!("{}.png", o.nome))).ok()) else { return };
        let k = self.sumindo.map_or(1.0, |s| { let x = (s.elapsed().as_secs_f32() / SUMIR.as_secs_f32()).min(1.0); 1.0 - x * x * (3.0 - 2.0 * x) });
        let d = &mut ui.t.pm;
        if (f.width(), f.height()) != (d.width(), d.height()) {
            let e = tiny_skia::Transform::from_scale(d.width() as f32 / f.width() as f32, d.height() as f32 / f.height() as f32);
            return d.draw_pixmap(0, 0, f.as_ref(), &tiny_skia::PixmapPaint { opacity: k, quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() }, e, None);
        }
        if k >= 1.0 { return d.data_mut().copy_from_slice(f.data()) }
        let k = (k * 256.0) as u16;
        for (d, s) in d.data_mut().iter_mut().zip(f.data()) { *d = (*s as u16 * k >> 8) as u8 }
    }
}
/// O processo da cortina.
pub fn rodar(pasta: &str) -> i32 {
    let Some(l) = sobreposta::unica("cortina", &format!("congelar {pasta}")) else { println!("ok"); return 0 };
    // o `theme.name` é gravado quando o tema novo já está no lugar: é quando a barra e o resto mudam
    dados::vigiar(vec![dados::estado().join("simba/current")], |_, n| if n == "theme.name" { sobreposta::mandar("cortina", "cores"); });
    let c = Cortina { pasta: pasta.into(), fotos: HashMap::new(), inicio: Instant::now(), cores: None, sumindo: None, desenhos: 0, pronta: false };
    let op = Opcoes { todas: true, teclado: false, mouse: false, surgir: false, camada: Layer::Overlay, ..Opcoes::cheia("simba-transicao-tema") };
    sobreposta::rodar(Box::new(c), op, Some(l))
}
/// Abre a cortina e só volta quando ela já cobre a tela.
pub fn congelar(pasta: &str) -> bool {
    use std::os::unix::process::CommandExt;
    let Ok(eu) = std::env::current_exe() else { return false };
    let mut c = Command::new(eu);
    c.args(["cortina", pasta]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).process_group(0);
    let Ok(mut f) = c.spawn() else { return false };
    let mut b = [0u8; 2];
    f.stdout.take().is_some_and(|mut s| s.read_exact(&mut b).is_ok()) && &b == b"ok"
}
#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn tempo_da_cortina() {
        let i = Instant::now();
        let ms = |n| Duration::from_millis(n);
        assert_eq!(some_em(i, None) - i, LIMITE);
        assert_eq!(some_em(i, Some(i + ms(100))) - i, APPS);
        assert_eq!(some_em(i, Some(i + ms(2000))) - i, ms(2500));
        assert_eq!(some_em(i, Some(i + ms(3900))) - i, LIMITE);
    }
}
