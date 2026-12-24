//! O orbe do Draco (assistente de voz): cresce no meio da tela enquanto ouve e pensa, vira uma linha de voz
//! com legenda embaixo quando age ou responde. Obedece ao mesmo arquivo de comandos (`$XDG_RUNTIME_DIR/draco/orb.cmd`)
//! e usa na GPU os mesmos efeitos (`dados/draco/*.frag`), curvas e medidas do desenho original, a 60 quadros. O processo só existe enquanto aparece.

use crate::{gpu::{Efeito, Gpu}, dados::{soltar, t}, sobreposta::{self, *}, tela::*, ui::*};
use std::{f32::consts::TAU, io::{BufRead, Read, Seek}, path::PathBuf, process::{Child, Command, Stdio}, sync::{atomic::{AtomicU32, Ordering::Relaxed}, Arc, Mutex}, time::{Duration, Instant}};
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};

fn pasta() -> PathBuf { PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or("/tmp".into())).join("draco") }
const NIVEL: &str = "/usr/share/draco/level.py";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Fase { Fora, Ouvindo, Entendendo, Pensando, Agindo, Falando, Pronto, Erro }
impl Fase {
    fn linha(self) -> bool { matches!(self, Fase::Agindo | Fase::Falando | Fase::Pronto) }
    fn grande(self) -> bool { self != Fase::Fora && !self.linha() }
}

/// Comandos do arquivo mais novos que `visto` (a sequência é o relógio em nanossegundos, comparada como número).
pub fn novos(texto: &str, visto: &mut u128) -> Vec<(String, Vec<String>)> {
    let mut r = vec![];
    for l in texto.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(l) else { continue };
        let s = v["s"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0u128);
        if s <= *visto { continue }
        *visto = s;
        r.push((v["c"].as_str().unwrap_or("").into(), v["a"].as_array().into_iter().flatten().map(|x| x.as_str().unwrap_or("").into()).collect()));
    }
    r
}
/// Respostas longas viram páginas de até umas 3 linhas, quebrando no fim de uma frase quando dá.
fn paginas(l: &[String]) -> Vec<(usize, usize)> {
    let (mut r, mut ini, mut n) = (vec![], 0, 0);
    for (i, p) in l.iter().enumerate() {
        n += p.chars().count() + 1;
        let frase = p.trim_end_matches(['"', '”', '»', ')']).ends_with(['.', '!', '?', '…', ':', ';']);
        let prox = l.get(i + 1).map_or(0, |p| p.chars().count() + 1);
        if i + 1 == l.len() || (frase && n >= 85) || n + prox > 190 { r.push((ini, i + 1)); (ini, n) = (i + 1, 0) }
    }
    r
}
#[derive(Clone, Copy)]
enum Curva { Reta, Sai, Entra, Seno, Cubica }
/// Um número que anda até o alvo no tempo e na curva pedidos; mudar o alvo recomeça de onde está.
struct Anda { v: f32, de: f32, para: f32, t: f32, dur: f32, c: Curva }
impl Anda {
    fn em(v: f32) -> Anda { Anda { v, de: v, para: v, t: 0.0, dur: 1.0, c: Curva::Reta } }
    fn ir(&mut self, para: f32, dur: f32, c: Curva) { if para != self.para { *self = Anda { v: self.v, de: self.v, para, t: 0.0, dur, c } } }
    fn passo(&mut self, dt: f32) {
        if self.v == self.para { return }
        self.t += dt;
        let k = (self.t / self.dur).min(1.0);
        let c = match self.c { Curva::Reta => k, Curva::Sai => 1.0 - (1.0 - k).powi(3), Curva::Entra => k * k * k, Curva::Seno => 0.5 - 0.5 * (k * TAU / 2.0).cos(), Curva::Cubica => if k < 0.5 { 4.0 * k * k * k } else { 1.0 - (2.0 - 2.0 * k).powi(3) / 2.0 } };
        self.v = if k >= 1.0 { self.para } else { self.de + (self.para - self.de) * c };
    }
}
/// A mola do tamanho do orbe, em passos de 16 ms.
struct Mola { v: f32, vel: f32, sobra: f32 }
impl Mola {
    fn passo(&mut self, alvo: f32, dt: f32) {
        self.sobra += dt;
        while self.sobra >= 0.016 {
            self.sobra -= 0.016;
            self.vel += 2.6 * (alvo - self.v) - 0.24 * self.vel;
            self.v += self.vel * 0.016;
            if self.vel.abs() < 0.5 && (alvo - self.v).abs() < 0.5 { (self.v, self.vel) = (alvo, 0.0) }
        }
    }
}
/// O que se abre uma vez só: letras nos três pesos usados e os efeitos na placa de vídeo (sem ela, as contas em CPU do fim do arquivo).
struct Placa { gpu: Gpu, orbe: Efeito, borda: Efeito, fios: Efeito, veu: Efeito }
struct Pecas { letras: Letras, media: Moldada, forte: Moldada, comum: Moldada, gpu: Option<Placa> }
impl Pecas {
    /// A placa, quando o quadro está sendo montado direto nela.
    fn direto(&self) -> Option<&Placa> { self.gpu.as_ref().filter(|p| p.gpu.direto()) }
    /// Leva para a placa o que acabou de ser escrito nestas áreas e as deixa limpas para a próxima camada.
    fn levar(&self, ui: &mut Ui, areas: &[Ret]) {
        let Some(p) = self.direto() else { return };
        let (e, w, h) = (ui.t.esc, ui.t.pm.width() as i32, ui.t.pm.height() as i32);
        let px = areas.iter().map(|r| { let (x, y) = ((r.x * e).floor() as i32 - 2, (r.y * e).floor() as i32 - 2); [x, y, (r.dir() * e).ceil() as i32 + 2 - x, (r.baixo() * e).ceil() as i32 + 2 - y] });
        for a in px {
            p.gpu.colar(ui.t.pm.data(), a);
            let (x, f) = (a[0].clamp(0, w), (a[0] + a[2]).clamp(0, w));
            for y in a[1].clamp(0, h)..(a[1] + a[3]).clamp(0, h) { ui.t.pm.data_mut()[((y * w + x) * 4) as usize..((y * w + f) * 4) as usize].fill(0) }
        }
    }
}
fn efeitos() -> Option<Placa> {
    if std::env::var_os("SIMBA_SEM_GPU").is_some_and(|v| !v.is_empty()) { return None }
    let g = Gpu::abrir()?;
    let o = g.efeito(include_str!("../dados/draco/orb.frag"), &["qt_Opacity", "time", "level", "think", "spin"])?;
    let b = g.efeito(include_str!("../dados/draco/edge.frag"), &["qt_Opacity", "time", "level", "aspect"])?;
    let f = g.efeito(include_str!("../dados/draco/wave.frag"), &["qt_Opacity", "time", "level", "spread"])?;
    let v = g.efeito(include_str!("../dados/draco/veu.frag"), &["r", "g", "b", "a0", "a1", "a2", "meio"])?;
    Some(Placa { gpu: g, orbe: o, borda: b, fios: f, veu: v })
}

struct Draco {
    fase: Fase, ouvido: String, acao: String, palavras: Vec<String>, pag: Vec<(usize, usize)>, recado: String,
    visto: u128, tam_cmd: u64, marco: Arc<Mutex<(u128, u64)>>, some: Option<Instant>, saiu: Option<Instant>, ultimo: Option<Instant>, tempo: f32, giro: f32, nivel: f32, alvo: Arc<AtomicU32>, mic: Option<Child>,
    voz: Option<(std::fs::File, String)>, fala_ini: Option<Instant>, fala_ms: f32, marcas: Vec<f32>, ditas: usize,
    grande: Anda, orbe: Anda, linha: Anda, borda: Anda, pensa: Anda, abre: Anda, y: Anda, lado: Mola,
    op_ouvido: Anda, op_rotulo: Anda, rotulo: String, op_legenda: Anda, larg: Anda, alt: Anda, pagina: usize, vira: Anda, buf: Vec<u8>,
    legenda: Option<Ret>, p: &'static Pecas, fim: Option<i32>,
}
impl Drop for Draco { fn drop(&mut self) { self.calar() } }
impl Draco {
    fn calar(&mut self) { if let Some(mut m) = self.mic.take() { let _ = m.kill(); let _ = m.wait(); } }
    fn ir(&mut self, f: Fase) {
        (self.some, self.fase) = (None, f);
        self.saiu = (f == Fase::Fora).then(Instant::now);
        self.calar();
        self.alvo.store(0, Relaxed);
        if f == Fase::Ouvindo { self.ouvir() }
        if !matches!(f, Fase::Falando | Fase::Pronto) { self.voz = None }
    }
    /// O volume do microfone, umas 30 vezes por segundo.
    fn ouvir(&mut self) {
        let Ok(mut f) = Command::new("python3").args(["-u", NIVEL]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { return };
        let alvo = self.alvo.clone();
        if let Some(s) = f.stdout.take() { std::thread::spawn(move || for l in std::io::BufReader::new(s).lines().map_while(Result::ok) { alvo.store(l.trim().parse::<f32>().unwrap_or(0.0).to_bits(), Relaxed) }); }
        self.mic = Some(f);
    }
    fn fazer(&mut self, c: &str, a: &[String]) {
        let g = a.first().cloned().unwrap_or_default();
        match c {
            "listening" => { for s in [&mut self.ouvido, &mut self.acao, &mut self.recado] { s.clear() } self.palavras.clear(); self.ditas = 0; self.ir(Fase::Ouvindo) }
            "transcribe" => self.ir(Fase::Entendendo),
            "think" => { self.ouvido = g; self.ir(Fase::Pensando) }
            "action" => self.acao = g,
            "acted" => self.ir(Fase::Agindo),
            "speak" => {
                self.palavras = g.split_whitespace().map(String::from).collect();
                self.pag = paginas(&self.palavras);
                (self.ditas, self.fala_ini) = (0, None);
                self.marcas.clear();
                self.ir(Fase::Falando);
                self.voz = a.get(1).filter(|p| !p.is_empty()).and_then(|p| std::fs::File::open(p).ok()).map(|f| (f, String::new()));
            }
            "done" => { (self.fala_ini, self.ditas) = (None, self.palavras.len()); self.ir(Fase::Pronto); self.sumir(2500 + self.palavras.len() as u64 * 90) }
            "fail" => { self.recado = g; self.ir(Fase::Erro); self.sumir(3200) }
            "hide" => if self.fase != Fase::Fora { self.ir(Fase::Fora) },
            _ => {}
        }
    }
    fn sumir(&mut self, ms: u64) { self.some = Some(Instant::now() + Duration::from_millis(ms)) }
    fn ler(&mut self) {
        let p = pasta().join("orb.cmd");
        let n = std::fs::metadata(&p).map_or(0, |m| m.len());
        if n == self.tam_cmd { return }
        self.tam_cmd = n;
        for (c, a) in novos(&std::fs::read_to_string(p).unwrap_or_default(), &mut self.visto) { self.fazer(&c, &a) }
        *self.marco.lock().unwrap() = (self.visto, self.tam_cmd);
    }
    /// O servidor de voz grava "d <ms>" (duração), "w <ms>" (começo de cada palavra) e o volume.
    fn ler_voz(&mut self) {
        let Some((f, resto)) = &mut self.voz else { return };
        let _ = f.read_to_string(resto);
        let Some(i) = resto.rfind('\n') else { return };
        let l: String = resto.drain(..=i).collect();
        for l in l.lines() {
            if let Some(x) = l.strip_prefix("w ") { self.marcas.push(x.trim().parse().unwrap_or(0.0)) }
            else if let Some(x) = l.strip_prefix("d ") { self.fala_ms = x.trim().parse::<f32>().unwrap_or(0.0).max(300.0); self.fala_ini.get_or_insert_with(Instant::now); }
            else { self.alvo.store(l.trim().parse::<f32>().unwrap_or(0.0).to_bits(), Relaxed) }
        }
    }
    fn alvo_lado(&self, h: f32) -> f32 { match self.fase { Fase::Ouvindo => (h * 0.62).min(460.0), Fase::Entendendo | Fase::Pensando => (h * 0.5).min(380.0), Fase::Erro => (h * 0.4).min(300.0), Fase::Fora => (h * 0.3).min(220.0), _ => 70.0 } }
    fn andar(&mut self, h: f32) {
        let dt = self.ultimo.map_or(0.0, |u| u.elapsed().as_secs_f32()).min(0.1);
        self.ultimo = Some(Instant::now());
        if self.lado.v == 0.0 { self.lado.v = (h * 0.3).min(220.0); self.y = Anda::em(h * 0.45 - self.lado.v / 2.0) }
        self.tempo += dt;
        self.giro += dt * (1.0 + 0.5 * self.pensa.v + 0.5 * self.nivel);
        let s = |v: f32| (self.tempo * v).sin();
        let alvo = match self.fase { Fase::Entendendo | Fase::Pensando => 0.12 + 0.08 * s(3.0), Fase::Agindo => 0.05 + 0.04 * s(2.2), Fase::Ouvindo | Fase::Falando => f32::from_bits(self.alvo.load(Relaxed)), _ => 0.0 };
        // por quadro, a 60 por segundo
        let k: f32 = if alvo > self.nivel { 0.35 } else { 0.10 };
        self.nivel += (alvo - self.nivel) * (1.0 - (1.0 - k).powf(dt * 60.0));
        if let Some(i) = self.fala_ini {
            let ms = i.elapsed().as_secs_f32() * 1000.0 - 80.0;
            let n = self.palavras.len();
            self.ditas = if self.marcas.is_empty() { (n as f32 * ms.max(0.0) / self.fala_ms).ceil() as usize } else { self.marcas.iter().take_while(|m| **m <= ms).count() }.min(n);
        }
        for a in [&mut self.grande, &mut self.orbe, &mut self.linha, &mut self.borda, &mut self.pensa, &mut self.abre, &mut self.y, &mut self.op_ouvido, &mut self.op_rotulo, &mut self.op_legenda, &mut self.larg, &mut self.alt, &mut self.vira] { a.passo(dt) }
        let (f, sim) = (self.fase, |b: bool| b as u8 as f32);
        let (g, l) = (f.grande(), f.linha());
        self.grande.ir(sim(g), if g { 0.22 } else { 0.48 }, Curva::Sai);
        self.orbe.ir(sim(g), if g { 0.22 } else { 0.52 }, Curva::Entra);
        self.linha.ir(sim(l), if l { 0.38 } else { 0.7 }, Curva::Sai);
        self.borda.ir(sim(f == Fase::Ouvindo), 0.45, Curva::Sai);
        self.pensa.ir(sim(matches!(f, Fase::Entendendo | Fase::Pensando)), 0.6, Curva::Seno);
        self.abre.ir(if f == Fase::Pronto { 0.35 } else { sim(l) }, 0.7, Curva::Sai);
        self.op_ouvido.ir(sim(f == Fase::Pensando && !self.ouvido.is_empty()), 0.38, Curva::Sai);
        // o tamanho vai de mola; a altura só desliza depois que ele assenta
        self.lado.passo(self.alvo_lado(h), dt);
        self.y.ir(if l { h - 46.0 } else { h * 0.45 } - self.lado.v / 2.0, 0.52, Curva::Cubica);
        let r = match f { Fase::Ouvindo => t("Ouvindo"), Fase::Entendendo => t("Entendendo"), Fase::Pensando if !self.acao.is_empty() => self.acao.clone(), Fase::Pensando => t("Pensando"), Fase::Erro => self.recado.clone(), _ => String::new() };
        self.op_rotulo.ir(sim(!r.is_empty()), 0.26, Curva::Reta);
        if !r.is_empty() { self.rotulo = r }
        self.op_legenda.ir(sim(!self.palavras.is_empty() || !self.acao.is_empty()), 0.3, Curva::Reta);
        if f == Fase::Fora && self.grande.v <= 0.01 && self.orbe.v <= 0.01 && self.linha.v <= 0.01 { self.fim = Some(0) }
    }
    /// O que fica atrás do orbe: a frase ouvida, a etapa e a dica do Esc.
    fn palco(&mut self, ui: &mut Ui, w: f32, h: f32) {
        let (c, p, g) = (ui.c, self.p, self.grande.v);
        let (tinta, esc, lado) = (|a: f32| c.texto.alfa(a), c.escuro(), self.alvo_lado(h));
        let l = &p.letras;
        let mut areas = vec![];
        let o = self.op_ouvido.v * g;
        if o > 0.01 {
            let v = p.media.quebrar(l, &format!("“{}”", self.ouvido), 24.0, (w - 80.0).min(720.0), 3);
            let a = p.media.altura(24.0).0;
            let mut y = h * 0.45 - lado * 0.30 - a * v.len() as f32 - 18.0;
            areas.push(ret((w - 760.0).max(0.0) / 2.0, y - 4.0, w.min(760.0), a * v.len() as f32 + 8.0));
            for s in &v { ui.t.moldada(&p.media, s, 24.0, 0.0, (w - p.media.largura(l, s, 24.0, 0.0)) / 2.0, y, |_| tinta(0.97 * o)); y += a }
        }
        let o = self.op_rotulo.v * g;
        if o > 0.01 {
            let erro = self.fase == Fase::Erro;
            let s = p.media.quebrar(l, &self.rotulo, 17.0, w - 160.0, 1).pop().unwrap_or_default() + if erro { "" } else { ["", ".", "..", "..."][(self.tempo / 0.38) as usize % 4] };
            let tw = p.media.largura(l, &s, 17.0, 0.4);
            let bw = tw + if erro { 64.0 } else { 48.0 };
            let r = ret((w - bw) / 2.0, h * 0.45 + lado * 0.33 + 14.0, bw, 40.0);
            areas.push(r);
            let (fundo, risco) = match (erro, esc) {
                (true, true) => (Cor(89, 15, 26, 255).alfa(0.55 * o), Cor(255, 140, 158, 255).alfa(0.35 * o)),
                (true, false) => (Cor(255, 235, 235, 255).alfa(0.85 * o), Cor(179, 38, 31, 255).alfa(0.3 * o)),
                _ => (veu(c, if esc { 0.45 } else { 0.6 } * o), tinta(0.10 * o)),
            };
            ui.t.caixa(r, 20.0, fundo);
            ui.t.borda(r, 20.0, risco);
            let cor = match (erro, esc) { (true, true) => Cor(255, 180, 192, 255).alfa(o), (true, false) => Cor(179, 38, 30, 255).alfa(o), _ => tinta(0.92 * o * (0.775 + 0.225 * (self.tempo * TAU / 1.8).cos())) };
            if erro { ui.t.simbolo('\u{F0028}', 16.0, cor, ret(r.x + 18.0, r.y, 13.0, 40.0)) }
            let a = p.media.altura(17.0).0;
            ui.t.moldada(&p.media, &s, 17.0, 0.4, r.x + (bw - tw) / 2.0 + if erro { 12.0 } else { 0.0 }, r.y + (40.0 - a) / 2.0, |_| cor);
        }
        let (a, b) = (t("Esc"), t("para cancelar"));
        let (wa, wb) = (p.forte.largura(l, &a, 11.0, 0.0) + 14.0, p.comum.largura(l, &b, 12.0, 0.4));
        let k = ret((w - wa - wb - 8.0) / 2.0, h - 48.0, wa, 22.0);
        ui.t.caixa(k, 6.0, tinta(0.06 * g));
        ui.t.borda(k, 6.0, tinta(0.22 * g));
        ui.t.moldada(&p.forte, &a, 11.0, 0.0, k.x + 7.0, k.y + (22.0 - p.forte.altura(11.0).0) / 2.0, |_| tinta(0.7 * g));
        ui.t.moldada(&p.comum, &b, 12.0, 0.4, k.dir() + 8.0, k.y + (22.0 - p.comum.altura(12.0).0) / 2.0, |_| tinta(0.5 * g));
        areas.push(ret(k.x, k.y, wa + wb + 12.0, 22.0));
        p.levar(ui, &areas);
    }
    /// A legenda: o que está fazendo; depois a resposta, com as palavras acendendo conforme são ditas.
    fn legenda(&mut self, ui: &mut Ui, w: f32, h: f32) {
        let (c, p, m) = (ui.c, self.p, self.linha.v);
        let esc = c.escuro();
        let fundo = if esc { Cor(18, 18, 28, 255) } else { Cor(255, 255, 255, 255) };
        let n = self.pag.iter().position(|p| self.ditas < p.1).unwrap_or(self.pag.len().saturating_sub(1));
        // até que ponto do texto já foi dito
        let (s, dito) = if self.palavras.is_empty() { (format!("{}…", self.acao), None) } else {
            let (a, b) = self.pag[n];
            (self.palavras[a..b].join(" "), Some(self.palavras[a..self.ditas.clamp(a, b)].iter().map(|p| p.len() + 1).sum::<usize>()))
        };
        if n != self.pagina { self.pagina = n; self.vira = Anda::em(0.25); self.vira.ir(1.0, 0.22, Curva::Sai) }
        let (l, max) = (&p.letras, (w - 48.0).min(620.0));
        let v = p.media.quebrar(l, &s, 15.0, max - 40.0, 3);
        let (a, varias) = (p.media.altura(15.0).0, self.pag.len() > 1 && !self.palavras.is_empty());
        let (lw, lh) = ((p.media.largura(l, &s, 15.0, 0.0) + 40.0).min(max), a * v.len() as f32 + 24.0 + if varias { 10.0 } else { 0.0 });
        if self.larg.v == 0.0 { (self.larg, self.alt) = (Anda::em(lw), Anda::em(lh)) }
        self.larg.ir(lw, 0.26, Curva::Sai);
        self.alt.ir(lh, 0.26, Curva::Sai);
        let r = ret((w - self.larg.v) / 2.0, h - 46.0 - 28.0 - self.alt.v - 2.0, self.larg.v, self.alt.v);
        let o = m * self.op_legenda.v;
        if o > 0.01 {
            ui.t.caixa(r, 20.0, fundo.alfa(if esc { 0.82 } else { 0.9 } * o));
            ui.t.borda(r, 20.0, c.texto.alfa(if esc { 0.10 } else { 0.08 } * o));
            let (mut y, mut ini, o) = (r.y + 12.0, 0, o * self.vira.v);
            let (dita, falta, acao) = (c.texto.alfa(0.95 * o), c.texto.mistura(fundo, 0.62).alfa(o), c.texto.mistura(fundo, 0.35).alfa(o));
            for s in &v {
                let x = (w - p.media.largura(l, s, 15.0, 0.0)) / 2.0;
                ui.t.moldada(&p.media, s, 15.0, 0.0, x, y, |k| match dito { None => acao, Some(d) if ini + k < d => dita, _ => falta });
                (y, ini) = (y + a, ini + s.len() + 1);
            }
            if varias {
                let k = self.pag.len() as f32;
                for i in 0..self.pag.len() { ui.t.caixa(ret((w - k * 10.0 + 5.0) / 2.0 + i as f32 * 10.0, r.baixo() - 12.0, 5.0, 5.0), 2.5, c.texto.alfa(if i == n { 0.8 } else { 0.22 } * o)) }
            }
        }
        // o texto pode passar da caixa enquanto ela ainda está crescendo
        p.levar(ui, &[ret((w - max.max(r.w)) / 2.0, r.y, max.max(r.w), lh.max(r.h))]);
        ui.zona(r, Acao::Id("parar"));
        self.legenda = self.fase.linha().then_some(r);
    }
}
/// O escurecido atrás de tudo, puxado para o fundo do tema.
fn veu(c: &crate::dados::Tema, a: f32) -> Cor { if c.escuro() { Cor(5, 5, 13, 255).alfa(a) } else { Cor(247, 247, 250, 255).alfa(a * 0.92) } }
/// O véu da linha `y0` ao pé da tela: opacidade a0 no alto, a1 em `meio` do caminho, a2 no pé.
fn sombra(ui: &mut Ui, p: &Pecas, y0: usize, [a0, a1, a2]: [f32; 3], meio: f32) {
    let c = veu(ui.c, 1.0);
    let forca = c.3 as f32 / 255.0;
    let (pw, ph) = (ui.t.pm.width() as i32, ui.t.pm.height() as i32);
    if let Some(d) = p.direto() {
        let n = |v: u8| v as f32 / 255.0;
        return d.gpu.pintar(&d.veu, &[n(c.0), n(c.1), n(c.2), a0 * forca, a1 * forca, a2 * forca, meio], [1.0, 1.0, 0.0, 0.0], [0, y0 as i32, pw, ph - y0 as i32]);
    }
    let f = |y: f32| { let k = (y - y0 as f32) / (ph as f32 - y0 as f32); if k < meio { a0 + (a1 - a0) * k / meio } else { a1 + (a2 - a1) * (k - meio) / (1.0 - meio) } };
    let lw = ui.t.pm.width() as usize * 4;
    for (y, l) in ui.t.pm.data_mut().chunks_exact_mut(lw).enumerate().skip(y0) {
        let a = f(y as f32 + 0.5) * forca;
        if a <= 0.002 { continue }
        let (q, r) = ([c.0 as f32 * a, c.1 as f32 * a, c.2 as f32 * a, 255.0 * a].map(|v| (v + 0.5) as u32), 255 - (255.0 * a + 0.5) as u32);
        for p in l.chunks_exact_mut(4) { for k in 0..4 { p[k] = (q[k] + (p[k] as u32 * r + 127) / 255).min(255) as u8 } }
    }
}
impl Cena for Draco {
    fn fim(&self) -> Option<i32> { self.fim }
    fn tocavel(&self) -> Option<Ret> { self.legenda }
    fn mao(&self) -> bool { true }
    fn gpu(&self) -> Option<&'static Gpu> { self.p.gpu.as_ref().map(|p| &p.gpu) }
    fn clique(&mut self, a: Option<Acao>) { if a == Some(Acao::Id("parar")) { soltar(&["draco", "cancel"]); self.ir(Fase::Fora) } }
    fn passo(&mut self) -> Option<Duration> {
        self.ler();
        self.ler_voz();
        if self.some.is_some_and(|s| Instant::now() >= s) { self.ir(Fase::Fora) }
        // com a tela apagada não chegam quadros para terminar o sumiço
        if self.saiu.is_some_and(|s| s.elapsed() > Duration::from_secs(2)) { self.fim = Some(0) }
        Some(Duration::ZERO)
    }
    fn desenhar(&mut self, ui: &mut Ui, o: &Onde) {
        let p = self.p;
        ui.t.letras = &p.letras;
        let (w, h, e) = (o.w, o.h, ui.t.esc);
        self.andar(h);
        let (g, m, mut buf) = (self.grande.v, self.linha.v, std::mem::take(&mut self.buf));
        let (pw, ph) = (ui.t.pm.width(), ui.t.pm.height());
        if g > 0.01 {
            sombra(ui, p, 0, [0.34 * g, 0.46 * g, 0.64 * g], 0.55);
            let b = self.borda.v * g;
            if b > 0.01 {
                match &p.gpu {
                    Some(d) => {
                        let (v, tudo) = ([b, self.tempo, self.nivel, w / h], [1.0, 1.0, 0.0, 0.0]);
                        if d.gpu.direto() { d.gpu.pintar(&d.borda, &v, tudo, [0, 0, pw as i32, ph as i32]) }
                        else if d.gpu.desenhar(&d.borda, &v, tudo, pw, ph, &mut buf) { ui.t.sobrepor(&buf, pw as i32, 0, 0) }
                    }
                    None => beirada(&mut ui.t.pm, e, self.tempo, self.nivel, b),
                }
            }
            self.palco(ui, w, h);
        }
        // efeito numa área em pontos quebrados: a caixa em pixels cobre a área e as coordenadas compensam a sobra
        let mut efeito = |ui: &mut Ui, qual: usize, v: &[f32], r: Ret, cpu: &dyn Fn() -> Option<Pixmap>| {
            let (x, y, lw, lh) = (r.x * e, r.y * e, r.w * e, r.h * e);
            let (ix, iy) = (x.floor(), y.floor());
            let (bw, bh) = ((x + lw).ceil() - ix, (y + lh).ceil() - iy);
            if let Some(d) = &p.gpu {
                let (qual, onde) = ([&d.orbe, &d.fios][qual], [bw / lw, bh / lh, (ix - x) / lw, (iy - y) / lh]);
                if d.gpu.direto() { d.gpu.pintar(qual, v, onde, [ix as i32, iy as i32, bw as i32, bh as i32]) }
                else if d.gpu.desenhar(qual, v, onde, bw as u32, bh as u32, &mut buf) { ui.t.sobrepor(&buf, bw as i32, ix as i32, iy as i32) }
            } else if let Some(d) = cpu() {
                let k = lw / d.width() as f32;
                ui.t.pm.draw_pixmap(0, 0, d.as_ref(), &PixmapPaint { opacity: v[0].clamp(0.0, 1.0), quality: FilterQuality::Bilinear, ..Default::default() }, Transform::from_scale(k, k).post_translate(x, y), None)
            }
        };
        let (tp, lv) = (self.tempo, self.nivel);
        if self.orbe.v > 0.01 {
            let (l, pensa, giro) = (self.lado.v.max(1.0), self.pensa.v, self.giro);
            efeito(ui, 0, &[self.orbe.v, tp, lv, pensa, giro], ret((w - l) / 2.0, self.y.v, l, l), &|| orbe(((l / 2.5) as u32).clamp(20, 176), tp, lv, pensa, giro));
        }
        self.legenda = None;
        if m > 0.01 {
            sombra(ui, p, (ph as f32 - 150.0 * e).max(0.0) as usize, [0.0, 0.2 * m, 0.4 * m], 0.5);
            let (lw, abre) = ((w * 0.42).min(460.0), self.abre.v);
            efeito(ui, 1, &[m, tp, lv, abre], ret((w - lw) / 2.0, h - 46.0 - 28.0, lw, 56.0), &|| onda(lw as u32, 56, tp, lv, abre));
            self.legenda(ui, w, h);
        }
        self.buf = buf;
    }
}

// ── sem placa de vídeo: os mesmos cálculos de orb.frag, edge.frag e wave.frag, mais grossos ─────────
fn ruido(x: f32, y: f32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (x - ix, y - iy);
    let (u, v) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let h = |a: f32, b: f32| { let mut n = (a as i32 as u32).wrapping_mul(0x9E37_79B1) ^ (b as i32 as u32).wrapping_mul(0x85EB_CA77); n ^= n >> 15; n = n.wrapping_mul(0x2C1B_3C6D); n ^= n >> 13; (n & 0xffff) as f32 / 65535.0 };
    let m = |a: f32, b: f32, t: f32| a + (b - a) * t;
    m(m(h(ix, iy), h(ix + 1.0, iy), u), m(h(ix, iy + 1.0), h(ix + 1.0, iy + 1.0), u), v)
}
/// Exponencial aproximada (erro abaixo de 1%), várias vezes mais rápida que a exata.
#[inline(always)]
fn exp(x: f32) -> f32 { let mut v = (1.0 + x.max(-250.0) / 256.0).max(0.0); for _ in 0..8 { v *= v } v }
fn liso(a: f32, b: f32, x: f32) -> f32 { let t = ((x - a) / (b - a)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) }
/// Só a parte que muda pouco (contorno) sai de uma tabela por ângulo; a cor é por ponto.
fn orbe(n: u32, t: f32, lv: f32, pensa: f32, giro: f32) -> Option<Pixmap> {
    let mut p = Pixmap::new(n, n)?;
    const A: usize = 256;
    let raio: Vec<f32> = (0..=A).map(|i| {
        let ang = i as f32 / A as f32 * TAU - TAU / 2.0;
        let (cx, cy, d) = (ang.cos() * 1.3, ang.sin() * 1.3, t * 0.3);
        let wob = ruido(cx + d, cy - d * 0.7) * 0.65 + ruido(cx * 2.1 - d * 1.3, cy * 2.1 - d) * 0.35 - 0.5;
        let rip = (ang * 3.0 + t * 1.4).sin() * 0.5 + (ang * 5.0 - t * 1.9).sin() * 0.5;
        let r = 0.5 + 0.025 * (t * 1.3).sin() + lv * 0.12 + wob * (0.035 + lv * 0.14) + rip * lv * 0.03 * (1.0 - pensa);
        r * (1.0 + (0.86 + 0.035 * (t * 2.0).sin() - 1.0) * pensa)
    }).collect();
    let cresce = 1.0 + lv * 0.35;
    let luzes: [([f32; 3], f32, f32, f32, f32, f32); 5] = [([0.15, 0.8, 1.0], 0.53, 0.0, 0.48, 0.62, 1.0), ([0.3, 0.38, 1.0], 0.41, 2.1, 0.55, 0.70, 1.0), ([0.7, 0.3, 1.0], 0.37, 4.2, 0.5, 0.6, 1.0), ([1.0, 0.3, 0.62], 0.61, 1.0, 0.58, 0.52, 1.0), ([1.0, 0.6, 0.25], 0.47, 3.3, 0.62, 0.4, 0.6 + lv)];
    let luzes = luzes.map(|(c, v, f, o, s, k)| { let a = giro * v + f; (c.map(|x| x * k), a.cos() * o, (a * 1.31 + f).sin() * o, 1.0 / (s * cresce).powi(2)) });
    let aa = 2.0 / n as f32;
    for (i, q) in p.data_mut().chunks_exact_mut(4).enumerate() {
        let (x, y) = ((i as u32 % n) as f32 / n as f32 * 2.0 - 1.0 + aa / 2.0, (i as u32 / n) as f32 / n as f32 * 2.0 - 1.0 + aa / 2.0);
        let d = (x * x + y * y).sqrt();
        if d >= 1.0 { continue }
        let ang = y.atan2(x);
        let k = (ang + TAU / 2.0) / TAU * A as f32;
        let j = (k as usize).min(A - 1);
        let r = (raio[j] + (raio[j + 1] - raio[j]) * (k - j as f32)).max(0.001);
        let corpo = 1.0 - liso(r - aa, r + aa, d);
        let volta = (ang / TAU - t * 0.3).rem_euclid(1.0);
        let arco = if pensa > 0.0 { volta.powi(6) * liso(1.0, 0.93, volta) * pensa } else { 0.0 };
        let mut c = [0.0f32; 3];
        if corpo > 0.0 {
            let (qx, qy) = (x / r, y / r);
            let z = (1.0 - qx * qx - qy * qy).max(0.0).sqrt();
            c = [0.03, 0.03, 0.10];
            for (cor, lx, ly, s) in &luzes { let v = exp(-((qx - lx).powi(2) + (qy - ly).powi(2)) * s); for k in 0..3 { c[k] += cor[k] * v } }
            let turvo = 0.8 + 0.4 * ruido(qx * 2.2 + t * 0.35, qy * 2.2 - t * 0.28);
            let fres = (1.0 - z).powf(2.5);
            let brilho = exp(-((qx + 0.32).powi(2) + (qy + 0.4).powi(2)) * 14.0) * 0.28;
            for (k, base) in [0.75, 0.88, 1.0].into_iter().enumerate() {
                let v = c[k] * turvo;
                let beira = base * 0.45 + v * 1.6 * 0.55;
                let v = v * (0.65 + 0.35 * z) * (1.0 + lv * 0.6) + beira * fres * (0.8 + lv * 0.8) + arco * fres * 1.8;
                c[k] = (1.0 - exp(-v * 1.25) + brilho) * corpo;
            }
        }
        let fora = (d - r).max(0.0);
        let halo = (0.45 + lv * 1.3 + pensa * 0.35) * exp(-fora * (10.0 - lv * 4.5));
        if corpo < 1.0 { for (k, base) in [0.35, 0.55, 1.0].into_iter().enumerate() { c[k] += ((base + 0.35 * (ang + t * 0.6 + k as f32 * 2.1).cos()).max(0.0) * halo + arco * exp(-fora * 22.0)) * (1.0 - corpo) } }
        let some = 1.0 - liso(0.88, 1.0, d);
        let a = corpo.max((halo * 0.8).clamp(0.0, 1.0)) * some;
        for k in 0..3 { q[k] = ((c[k] * some).min(a) * 255.0) as u8 }
        q[3] = (a * 255.0) as u8;
    }
    Some(p)
}
fn onda(w: u32, h: u32, t: f32, lv: f32, abre: f32) -> Option<Pixmap> {
    let mut p = Pixmap::new(w.max(1), h)?;
    let (alcance, amp) = (abre.max(0.001) * 0.5, 0.05 + lv * 0.36);
    let fios = [(1.0, 14.0, 3.1, 0.0, [0.2, 0.8, 1.0]), (0.8, 19.0, -2.4, 1.7, [0.65, 0.35, 1.0]), (0.6, 11.0, 4.2, 3.9, [1.0, 0.35, 0.65])];
    let d = p.data_mut();
    for x in 0..w {
        let ux = (x as f32 + 0.5) / w as f32;
        let z = ux - 0.5;
        if z.abs() > alcance { continue }
        let env = (z / alcance * TAU / 4.0).cos().max(0.0).powf(1.6);
        let ys = fios.map(|(k, f, v, a, _)| 0.5 + amp * k * env * (ux * f + t * v + a).sin());
        for y in 0..h {
            let uy = (y as f32 + 0.5) / h as f32;
            let mut c = [0.0f32; 3];
            for (yy, f) in ys.iter().zip(&fios) { let d = (uy - yy).abs(); let v = (exp(-d * d / 0.00045) + exp(-d * 9.0) * 0.35) * env; for k in 0..3 { c[k] += f.4[k] * v } }
            // some antes da borda da faixa
            let some = (uy.min(1.0 - uy) * 6.0).min(1.0);
            let q = &mut d[((y * w + x) * 4) as usize..][..4];
            for k in 0..3 { q[k] = (c[k].min(1.0) * some * 255.0) as u8 }
            q[3] = (c[0].max(c[1]).max(c[2]).min(1.0) * some * 255.0) as u8;
        }
    }
    Some(p)
}
/// Luz correndo pelas beiradas da tela: a cor muda ao longo da volta, o brilho cai para dentro.
fn beirada(pm: &mut Pixmap, esc: f32, t: f32, lv: f32, forca: f32) {
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    let (hf, aspecto) = (h as f32, w as f32 / h as f32);
    let faixa = ((80.0 * esc) as usize).min(h / 3).min(w / 3);
    let cor = |per: f32| {
        let per = per / (2.0 * (aspecto + 1.0));
        let k = per * 2.0 - t * 0.18;
        let c = [(0.55, 0.45, 0.55), (0.5, 0.4, 0.33), (0.75, 0.3, 0.0)].map(|(a, b, d): (f32, f32, f32)| a + b * (TAU * (k + d)).cos());
        (c, 0.010 + 0.022 * lv + 0.008 * (0.5 + 0.5 * (per * TAU * 3.0 - t * 2.0).sin()))
    };
    let d = pm.data_mut();
    // luz difusa: blocos de 2×2 bastam
    let mut ponto = |x: usize, y: usize, dist: f32, (c, larg): ([f32; 3], f32)| {
        let v = dist / hf;
        let a = ((exp(-v / larg) * (0.55 + lv * 0.6) + exp(-v / 0.0025) * 0.6) * (1.0 - dist / faixa as f32)).clamp(0.0, 1.0) * forca;
        if a < 0.004 { return }
        let cor = c.map(|c| c.clamp(0.0, 1.0) * a * 255.0);
        for y in y..(y + 2).min(h) { for x in x..(x + 2).min(w) {
            let q = &mut d[(y * w + x) * 4..][..4];
            for k in 0..3 { q[k] = (cor[k] + q[k] as f32 * (1.0 - a)) as u8 }
            q[3] = (a * 255.0 + q[3] as f32 * (1.0 - a)) as u8;
        } }
    };
    for x in (0..w).step_by(2) {
        let px = x as f32 / hf;
        let (cima, baixo) = (cor(px), cor(aspecto + 1.0 + aspecto - px));
        let n = faixa.min(x + 2).min(w - x);
        for i in (0..n).step_by(2) { ponto(x, i, i as f32, cima); ponto(x, h.saturating_sub(2 + i), i as f32, baixo) }
    }
    for y in (0..h).step_by(2) {
        let py = y as f32 / hf;
        let (dir, esq) = (cor(aspecto + py), cor(2.0 * aspecto + 1.0 + 1.0 - py));
        let n = faixa.min(y).min(h.saturating_sub(2 + y));
        for i in (0..n).step_by(2) { ponto(i, y, i as f32, esq); ponto(w.saturating_sub(2 + i), y, i as f32, dir) }
    }
}

/// `simba-barra draco`: espera o primeiro comando, aparece, e sai quando some.
pub fn rodar() -> i32 {
    let p = pasta();
    let _ = std::fs::create_dir_all(&p);
    let Some(l) = sobreposta::unica("draco", "") else { return 0 };
    let mut visto = 0;
    // o que já estava no arquivo é antigo
    let mut tam = std::fs::metadata(p.join("orb.cmd")).map_or(0, |m| m.len());
    if let Ok(mut f) = std::fs::File::open(p.join("orb.cmd")) { let mut s = String::new(); let _ = f.seek(std::io::SeekFrom::Start(0)); let _ = f.read_to_string(&mut s); novos(&s, &mut visto); }
    let _ = std::fs::write(p.join("orb.pid"), format!("{}\n", std::process::id()));
    // com o pid já escrito os comandos podem chegar; o que demora abre enquanto isso
    let m = |peso| Moldada::abrir("Adwaita Sans", peso).or_else(|| Moldada::abrir("sans-serif", peso)).expect("nenhuma fonte instalada");
    let pecas: &'static Pecas = Box::leak(Box::new(Pecas { letras: Letras::abrir("Adwaita Sans"), media: m(500.0), forte: m(600.0), comum: m(400.0), gpu: efeitos() }));
    let mut l = Some(l);
    let marco = Arc::new(Mutex::new((0, 0)));
    loop {
        let fim = Instant::now() + Duration::from_secs(15);
        while std::fs::metadata(p.join("orb.cmd")).map_or(0, |m| m.len()) == tam { if Instant::now() > fim { let _ = std::fs::remove_file(p.join("orb.pid")); return 0 } std::thread::sleep(Duration::from_millis(8)) }
        let z = || Anda::em(0.0);
        let mut d = Draco { fase: Fase::Fora, ouvido: String::new(), acao: String::new(), palavras: vec![], pag: vec![], recado: String::new(), visto, tam_cmd: tam, marco: marco.clone(), some: None, saiu: None, ultimo: None, tempo: 0.0, giro: 0.0, nivel: 0.0,
            alvo: Default::default(), mic: None, voz: None, fala_ini: None, fala_ms: 300.0, marcas: vec![], ditas: 0, grande: z(), orbe: z(), linha: z(), borda: z(), pensa: z(), abre: z(), y: z(), lado: Mola { v: 0.0, vel: 0.0, sobra: 0.0 },
            op_ouvido: z(), op_rotulo: z(), rotulo: String::new(), op_legenda: z(), larg: z(), alt: z(), pagina: 0, vira: Anda::em(1.0), buf: vec![], legenda: None, p: pecas, fim: None };
        let antes = (visto, 0);
        d.ler();
        (visto, tam) = (d.visto, d.tam_cmd);
        if d.fase == Fase::Fora { continue }   // só um "esconder": segue esperando
        let r = sobreposta::rodar(Box::new(d), Opcoes { teclado: false, mouse: false, surgir: false, ..Opcoes::cheia("draco") }, l.take());
        // compositor recusou o quadro da placa e fechou a conexão: refaz o que já foi pedido, pela memória comum
        if r == 2 && !sobreposta::SEM_PONTE.swap(true, Relaxed) { (visto, tam) = antes; continue }
        (visto, tam) = *marco.lock().unwrap();
        // um comando chegado bem na saída ainda vale
        if r == 0 && std::fs::metadata(p.join("orb.cmd")).map_or(0, |m| m.len()) != tam { continue }
        let _ = std::fs::remove_file(p.join("orb.pid"));
        return r;
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn comandos_novos() {
        let mut v = 0;
        let s = "{\"s\":\"10\",\"c\":\"listening\",\"a\":[]}\nlixo\n{\"s\":\"9\",\"c\":\"hide\",\"a\":[]}\n{\"s\":\"11\",\"c\":\"speak\",\"a\":[\"oi\",\"/x\"]}\n";
        assert_eq!(novos(s, &mut v), [("listening".to_string(), vec![]), ("speak".into(), vec!["oi".to_string(), "/x".into()])]);
        assert!(novos(s, &mut v).is_empty());
    }
    #[test]
    fn resposta_longa_em_paginas() {
        let l: Vec<String> = "Uma frase com um bom tamanho para o teste das páginas da legenda, que precisa passar de oitenta letras. Depois vem outra.".split(' ').map(String::from).collect();
        let p = paginas(&l);
        assert_eq!((p.len(), p[0].1, p.last().unwrap().1), (2, p[1].0, l.len()));
        assert!(l[p[0].1 - 1].ends_with("letras."));
    }
}
