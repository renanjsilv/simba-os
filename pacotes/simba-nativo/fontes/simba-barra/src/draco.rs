//! O Draco (assistente de voz) na tela: o orbe cresce no meio enquanto ouve e pensa; na hora de responder ele voa até um cartão
//! no pé da tela, onde as palavras acendem conforme são ditas. Obedece ao arquivo `$XDG_RUNTIME_DIR/draco/orb.cmd`; os efeitos
//! são desenhados na GPU (`dados/draco/*.frag`). O processo só existe enquanto aparece.

use crate::{gpu::{Efeito, Gpu}, dados::{soltar, t}, sobreposta::{self, *}, tela::*, ui::*};
use std::{f32::consts::TAU, io::{BufRead, Read, Seek}, path::PathBuf, process::{Child, Command, Stdio}, sync::{atomic::{AtomicU32, Ordering::Relaxed}, Arc, Mutex}, time::{Duration, Instant}};
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};

fn pasta() -> PathBuf { PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or("/tmp".into())).join("draco") }
const NIVEL: &str = "/usr/share/draco/level.py";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Fase { Fora, Ouvindo, Entendendo, Pensando, Agindo, Falando, Pronto, Erro }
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
struct Placa { gpu: Gpu, orbe: Efeito, borda: Efeito, veu: Efeito }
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
    let v = g.efeito(include_str!("../dados/draco/veu.frag"), &["r", "g", "b", "a0", "a1", "a2", "meio"])?;
    Some(Placa { gpu: g, orbe: o, borda: b, veu: v })
}

struct Draco {
    fase: Fase, ouvido: String, acao: String, palavras: Vec<String>, pag: Vec<(usize, usize)>, recado: String,
    visto: u128, tam_cmd: u64, marco: Arc<Mutex<(u128, u64)>>, some: Option<Instant>, saiu: Option<Instant>, ultimo: Option<Instant>, tempo: f32, giro: f32, nivel: f32, alvo: Arc<AtomicU32>, mic: Option<Child>,
    voz: Option<(std::fs::File, String)>, agindo: bool, fala_ini: Option<Instant>, fala_ms: f32, marcas: Vec<f32>, ditas: usize,
    /// Respondendo no cartão (ou no meio da tela); `voo` leva o orbe de um ao outro.
    no_cartao: bool, voo: Anda, grande: Anda, linha: Anda, borda: Anda, lado: Mola, op_ouvido: Anda, op_rotulo: Anda, rotulo: String,
    vis: Anda, pensa: Anda, alt: Anda, texto: Anda, corpo: String, titulo: String, pagina: usize, buf: Vec<u8>, cartao: Option<Ret>,
    /// pergunta com resposta de um toque ("Trocar de IA" / "Agora não"): (texto, comando do `draco`), e o fim da resposta já mostrado
    botoes: Vec<(String, String)>,
    p: &'static Pecas, fim: Option<i32>,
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
            "botoes" => self.botoes = a.chunks_exact(2).take(BOTOES.len()).map(|p| (p[0].clone(), p[1].clone())).collect(),
            "listening" => { self.botoes.clear(); for s in [&mut self.ouvido, &mut self.acao, &mut self.recado] { s.clear() } self.palavras.clear(); self.ditas = 0; self.ir(Fase::Ouvindo) }
            "transcribe" => self.ir(Fase::Entendendo),
            "think" => { self.botoes.clear(); self.ouvido = g; self.ir(Fase::Pensando) }
            "action" => (self.acao, self.agindo) = (g, true),
            "acted" => self.ir(Fase::Agindo),
            "speak" => {
                self.palavras = g.split_whitespace().map(String::from).collect();
                self.pag = paginas(&self.palavras);
                (self.ditas, self.fala_ini, self.agindo) = (0, None, false);
                self.marcas.clear();
                self.ir(Fase::Falando);
                self.voz = a.get(1).filter(|p| !p.is_empty()).and_then(|p| std::fs::File::open(p).ok()).map(|f| (f, String::new()));
            }
            // a IA ainda está escrevendo: mais um pedaço da mesma fala
            "mais" if !self.palavras.is_empty() => {
                self.palavras.extend(g.split_whitespace().map(String::from));
                self.pag = paginas(&self.palavras);
                self.agindo = false;
            }
            "done" => { (self.fala_ini, self.ditas) = (None, self.palavras.len()); self.ir(Fase::Pronto); self.sumir(if self.botoes.is_empty() { 2500 + self.palavras.len() as u64 * 90 } else { 15000 }) }
            "fail" => { self.recado = g; self.ir(Fase::Erro); self.sumir(3200) }
            "hide" => if self.fase != Fase::Fora { self.ir(Fase::Fora) },
            _ => {}
        }
    }
    /// Altura do pé do cartão, onde ficam os botões.
    fn pe(&self) -> f32 { if self.botoes.is_empty() || !self.no_cartao { 0.0 } else { 50.0 } }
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
    fn alvo_lado(&self, h: f32) -> f32 { match self.fase { Fase::Ouvindo => (h * 0.62).min(460.0), Fase::Erro => (h * 0.4).min(300.0), Fase::Fora => (h * 0.3).min(220.0), _ => (h * 0.5).min(380.0) } }
    fn andar(&mut self, h: f32) {
        if self.lado.v == 0.0 { self.lado.v = (h * 0.3).min(220.0) }
        let dt = self.ultimo.map_or(0.0, |u| u.elapsed().as_secs_f32()).min(0.1);
        self.ultimo = Some(Instant::now());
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
        for a in [&mut self.vis, &mut self.pensa, &mut self.alt, &mut self.texto, &mut self.voo, &mut self.grande, &mut self.linha, &mut self.borda, &mut self.op_ouvido, &mut self.op_rotulo] { a.passo(dt) }
        let (f, sim) = (self.fase, |b: bool| b as u8 as f32);
        self.vis.ir(sim(f != Fase::Fora), if f == Fase::Fora { 0.24 } else { 0.30 }, if f == Fase::Fora { Curva::Entra } else { Curva::Sai });
        self.pensa.ir(sim(matches!(f, Fase::Entendendo | Fase::Pensando) || f == Fase::Agindo || self.trabalhando()), 0.5, Curva::Seno);
        // já começou a responder: daí em diante tudo acontece no cartão
        if f != Fase::Fora { self.no_cartao = matches!(f, Fase::Falando | Fase::Pronto) || matches!(f, Fase::Agindo | Fase::Erro) && !self.palavras.is_empty() }
        let (fora, cartao) = (f == Fase::Fora, self.no_cartao);
        if self.grande.v <= 0.01 && self.linha.v <= 0.01 { self.voo = Anda::em(sim(cartao)) }
        self.voo.ir(sim(cartao), 0.55, Curva::Cubica);
        let (g, l) = (!fora && !cartao, !fora && cartao);
        self.grande.ir(sim(g), if g { 0.22 } else { 0.48 }, Curva::Sai);
        self.linha.ir(sim(l), if l { 0.38 } else { 0.24 }, if l { Curva::Sai } else { Curva::Entra });
        self.borda.ir(sim(f == Fase::Ouvindo), 0.45, Curva::Sai);
        self.op_ouvido.ir(sim(g && matches!(f, Fase::Pensando | Fase::Agindo) && !self.ouvido.is_empty()), 0.38, Curva::Sai);
        self.lado.passo(self.alvo_lado(h), dt);
        let r = match f { _ if !g => String::new(), Fase::Ouvindo => t("Ouvindo"), Fase::Entendendo => t("Entendendo"), Fase::Erro => self.recado.clone(), _ if !self.acao.is_empty() => self.acao.clone(), _ => t("Pensando") };
        self.op_rotulo.ir(sim(!r.is_empty()), 0.26, Curva::Reta);
        if !r.is_empty() { self.rotulo = r }
        if fora && self.vis.v <= 0.01 && self.grande.v <= 0.01 && self.linha.v <= 0.01 { self.fim = Some(0) }
    }
    /// Já disse tudo o que tinha e voltou a trabalhar.
    fn trabalhando(&self) -> bool { self.agindo && self.fase == Fase::Falando && self.ditas >= self.palavras.len() }
    /// A linha de cima: o que ele está fazendo, em duas ou três palavras.
    fn etapa(&self) -> String {
        match self.fase {
            _ if !self.no_cartao => self.titulo.clone(),
            Fase::Agindo => if self.acao.is_empty() { t("Pensando") } else { self.acao.clone() },
            Fase::Falando if self.trabalhando() => self.acao.clone(),
            Fase::Falando => t("Respondendo"),
            Fase::Pronto => t("Pronto"),
            Fase::Erro => t("Não deu certo"),
            _ => self.titulo.clone(),
        }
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
    /// O cartão inteiro, menos o orbe (que vai por cima do fundo, na placa de vídeo): devolve o lugar do orbe.
    fn fundo(&mut self, ui: &mut Ui, w: f32, h: f32) -> (Ret, Ret, Vec<String>, Option<usize>, bool) {
        let (p, l) = (self.p, &self.p.letras);
        let lw = (w - 32.0).min(LARGURA);
        let n = self.pag.iter().position(|p| self.ditas < p.1).unwrap_or(self.pag.len().saturating_sub(1));
        // até que ponto da resposta já foi dito
        let (s, dito) = if self.fase == Fase::Fora || !self.no_cartao { (self.corpo.clone(), None) }
            else if self.fase == Fase::Erro { (self.recado.clone(), None) }
            else {
                let (a, b) = self.pag[n];
                (self.palavras[a..b].join(" "), Some(self.palavras[a..self.ditas.clamp(a, b)].iter().map(|p| p.len() + 1).sum::<usize>()))
            };
        let titulo = self.etapa();
        // trocou de assunto (não só cresceu): o texto novo surge de leve
        if !s.starts_with(&self.corpo) || self.corpo.is_empty() || n != self.pagina { self.texto = Anda::em(0.0); self.texto.ir(1.0, 0.22, Curva::Sai) }
        (self.corpo, self.titulo, self.pagina) = (s, titulo, n);
        let v = if self.corpo.is_empty() { vec![] } else { p.media.quebrar(l, &self.corpo, CORPO, lw - ESQ - 52.0, 5) };
        let varias = self.pag.len() > 1 && dito.is_some();
        let alvo = (34.0 + p.forte.altura(ETAPA).0 + if v.is_empty() { 0.0 } else { 4.0 + p.media.altura(CORPO).0 * v.len() as f32 } + if varias { 12.0 } else { 0.0 }).max(84.0) + self.pe();
        if self.alt.v == 0.0 { self.alt = Anda::em(alvo) }
        self.alt.ir(alvo, 0.24, Curva::Sai);
        let (c, o) = (ui.c, self.linha.v);
        let r = ret(((w - lw) / 2.0).round(), h - 52.0 - self.alt.v + (1.0 - o) * 18.0, lw, self.alt.v);
        let esc = c.escuro();
        for i in 1..=5 { let k = i as f32 * 2.5; ui.t.caixa(ret(r.x - k, r.y - k + 4.0, r.w + 2.0 * k, r.h + 2.0 * k), 22.0 + k, Cor(0, 0, 0, 255).alfa(if esc { 0.07 } else { 0.022 } * o)) }
        ui.t.caixa(r, 22.0, cartao(c).alfa(0.97 * o));
        ui.t.borda(r, 22.0, c.texto.alfa(if esc { 0.12 } else { 0.08 } * o));
        p.levar(ui, &[ret(r.x - 16.0, r.y - 14.0, r.w + 32.0, r.h + 34.0)]);
        (r, ret(r.x + 4.0, r.y + ((r.h - self.pe()).clamp(0.0, 96.0) - 88.0) / 2.0, 88.0, 88.0), v, dito, varias)
    }
    fn escrever(&mut self, ui: &mut Ui, r: Ret, v: &[String], dito: Option<usize>, varias: bool) {
        let (c, p, o) = (ui.c, self.p, self.linha.v);
        let (l, erro, x) = (&p.letras, self.fase == Fase::Erro, r.x + ESQ);
        let (fundo, a) = (cartao(c), p.media.altura(CORPO).0);
        let vermelho = if c.escuro() { Cor(255, 150, 165, 255) } else { Cor(179, 38, 30, 255) };
        let espera = self.no_cartao && (self.fase == Fase::Agindo || self.trabalhando());
        let max = r.w - ESQ - 52.0;
        let s = p.forte.quebrar(l, &self.titulo, ETAPA, max - 14.0, 1).pop().unwrap_or_default();
        let altura = p.forte.altura(ETAPA).0 + if v.is_empty() { 0.0 } else { 4.0 + a * v.len() as f32 } + if varias { 12.0 } else { 0.0 };
        let pe = self.pe();
        let mut y = r.y + ((r.h - pe - altura) / 2.0).max(12.0);
        let cor = if erro { vermelho } else { c.texto.mistura(fundo, 0.38) };
        ui.t.moldada(&p.forte, &s, ETAPA, 0.1, x, y, |_| cor.alfa(o));
        if espera {   // três pontos que respiram, um depois do outro
            let px = x + p.forte.largura(l, &s, ETAPA, 0.1) + 6.0;
            for i in 0..3 { let k = 0.25 + 0.75 * (0.5 + 0.5 * (self.tempo * 5.0 - i as f32 * 0.9).sin()); ui.t.caixa(ret(px + i as f32 * 6.0, y + p.forte.altura(ETAPA).0 * 0.56, 3.5, 3.5), 1.75, cor.alfa(k * o)) }
        }
        y += p.forte.altura(ETAPA).0 + 4.0;
        let (dita, falta) = (c.texto.alfa(0.96 * o * self.texto.v), c.texto.mistura(fundo, 0.58).alfa(o * self.texto.v));
        let leve = c.texto.mistura(fundo, 0.25).alfa(o * self.texto.v);
        let mut ini = 0;
        for s in v {
            // cabe na altura de agora (o cartão ainda pode estar crescendo)
            if y + a <= r.baixo() - 6.0 - pe { ui.t.moldada(&p.media, s, CORPO, 0.0, x, y, |k| match dito { None => leve, Some(d) if ini + k < d => dita, _ => falta }) }
            (y, ini) = (y + a, ini + s.len() + 1);
        }
        if varias && self.alt.v >= self.alt.para - 1.0 {
            for i in 0..self.pag.len() { ui.t.caixa(ret(x + i as f32 * 10.0, y + 6.0, 5.0, 5.0), 2.5, c.texto.alfa(if i == self.pagina { 0.8 } else { 0.22 } * o)) }
        }
        if pe > 0.0 && self.alt.v >= self.alt.para - 1.0 {
            let mut bx = x;
            for (i, (s, _)) in self.botoes.iter().enumerate() {
                let lb = p.forte.largura(l, s, 13.5, 0.0) + 32.0;
                let b = ret(bx, r.baixo() - pe - 2.0, lb, 36.0);
                let em = ui.zona(b, Acao::Id(BOTOES[i]));
                let (fundo_b, letra) = if i == 0 { (c.texto.alfa(if em { 1.0 } else { 0.9 } * o), fundo.alfa(o)) } else { (c.texto.alfa(if em { 0.16 } else { 0.08 } * o), c.texto.alfa(0.9 * o)) };
                ui.t.caixa(b, 18.0, fundo_b);
                ui.t.moldada(&p.forte, s, 13.5, 0.0, b.x + 16.0, b.y + (36.0 - p.forte.altura(13.5).0) / 2.0, |_| letra);
                bx += lb + 8.0;
            }
        }
        let k = ret(r.dir() - 42.0, r.y + 10.0, 32.0, 32.0);
        let em = ui.zona(k, Acao::Id("parar"));
        if em { ui.t.caixa(k, 16.0, c.texto.alfa(0.10 * o)) }
        ui.t.simbolo('\u{F0156}', 15.0, c.texto.alfa(if em { 0.9 } else { 0.5 } * o), k);
        p.levar(ui, &[r]);
        self.cartao = (self.fase != Fase::Fora && self.no_cartao).then_some(r);
    }
}
/// Medidas do cartão: largura, começo do texto depois do orbe, e as duas letras.
const LARGURA: f32 = 540.0;
const ESQ: f32 = 96.0;
const BOTOES: [&str; 2] = ["botao0", "botao1"];
const ETAPA: f32 = 13.5;
const CORPO: f32 = 16.0;
fn cartao(c: &crate::dados::Tema) -> Cor { if c.escuro() { Cor(26, 26, 30, 255) } else { Cor(255, 255, 255, 255) } }
/// O escurecido atrás de tudo, puxado para o fundo do tema.
fn veu(c: &crate::dados::Tema, a: f32) -> Cor { if c.escuro() { Cor(5, 5, 13, 255).alfa(a) } else { Cor(247, 247, 250, 255).alfa(a * 0.92) } }
/// O véu na tela toda: opacidade a0 no alto, a1 em `meio` do caminho, a2 no pé.
fn sombra(ui: &mut Ui, p: &Pecas, [a0, a1, a2]: [f32; 3], meio: f32) {
    let c = veu(ui.c, 1.0);
    let forca = c.3 as f32 / 255.0;
    let (pw, ph) = (ui.t.pm.width() as i32, ui.t.pm.height() as i32);
    if let Some(d) = p.direto() {
        let n = |v: u8| v as f32 / 255.0;
        return d.gpu.pintar(&d.veu, &[n(c.0), n(c.1), n(c.2), a0 * forca, a1 * forca, a2 * forca, meio], [1.0, 1.0, 0.0, 0.0], [0, 0, pw, ph]);
    }
    let f = |y: f32| { let k = y / ph as f32; if k < meio { a0 + (a1 - a0) * k / meio } else { a1 + (a2 - a1) * (k - meio) / (1.0 - meio) } };
    let lw = ui.t.pm.width() as usize * 4;
    for (y, l) in ui.t.pm.data_mut().chunks_exact_mut(lw).enumerate() {
        let a = f(y as f32 + 0.5) * forca;
        if a <= 0.002 { continue }
        let (q, r) = ([c.0 as f32 * a, c.1 as f32 * a, c.2 as f32 * a, 255.0 * a].map(|v| (v + 0.5) as u32), 255 - (255.0 * a + 0.5) as u32);
        for p in l.chunks_exact_mut(4) { for k in 0..4 { p[k] = (q[k] + (p[k] as u32 * r + 127) / 255).min(255) as u8 } }
    }
}
impl Cena for Draco {
    fn fim(&self) -> Option<i32> { self.fim }
    fn tocavel(&self) -> Option<Ret> { self.cartao }
    fn mao(&self) -> bool { true }
    fn gpu(&self) -> Option<&'static Gpu> { self.p.gpu.as_ref().map(|p| &p.gpu) }
    fn clique(&mut self, a: Option<Acao>) { if a == Some(Acao::Id("parar")) { soltar(&["draco", "cancel"]); self.ir(Fase::Fora) }
        else if let Some(Acao::Id(b)) = a { if let Some((_, cmd)) = BOTOES.iter().position(|x| *x == b).and_then(|i| self.botoes.get(i)) { soltar(&["draco", cmd]); self.ir(Fase::Fora) } }
    }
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
        let (g, m) = (self.grande.v, self.linha.v);
        if g > 0.01 {
            sombra(ui, p, [0.34 * g, 0.46 * g, 0.64 * g], 0.55);
            let b = self.borda.v * g;
            if b > 0.01 {
                let (pw, ph) = (ui.t.pm.width(), ui.t.pm.height());
                match &p.gpu {
                    Some(d) => {
                        let (v, tudo) = ([b, self.tempo, self.nivel, w / h], [1.0, 1.0, 0.0, 0.0]);
                        if d.gpu.direto() { d.gpu.pintar(&d.borda, &v, tudo, [0, 0, pw as i32, ph as i32]) }
                        else if d.gpu.desenhar(&d.borda, &v, tudo, pw, ph, &mut self.buf) { ui.t.sobrepor(&self.buf, pw as i32, 0, 0) }
                    }
                    None => beirada(&mut ui.t.pm, e, self.tempo, self.nivel, b),
                }
            }
            self.palco(ui, w, h);
        }
        self.cartao = None;
        let cartao = (m > 0.01).then(|| self.fundo(ui, w, h));
        // o orbe: no meio da tela, no cartão, ou no caminho entre os dois
        let (k, lado) = (self.voo.v, self.lado.v.max(1.0));
        let meio = (w / 2.0, h * 0.45, lado);
        let (cx, cy, lo) = match &cartao { Some((_, q, ..)) => { let i = |a: f32, b: f32| a + (b - a) * k; (i(meio.0, q.x + q.w / 2.0), i(meio.1, q.y + q.h / 2.0), i(meio.2, q.w)) } None => meio };
        let lugar = ret(cx - lo / 2.0, cy - lo / 2.0, lo, lo);
        // área em pontos quebrados: a caixa em pixels cobre a área e as coordenadas compensam a sobra
        let vals = [self.vis.v, self.tempo, self.nivel, self.pensa.v, self.giro];
        let (x, y, l) = (lugar.x * e, lugar.y * e, lugar.w * e);
        let (ix, iy) = (x.floor(), y.floor());
        let (bw, bh) = ((x + l).ceil() - ix, (y + l).ceil() - iy);
        if let Some(d) = &p.gpu {
            let onde = [bw / l, bh / l, (ix - x) / l, (iy - y) / l];
            if d.gpu.direto() { d.gpu.pintar(&d.orbe, &vals, onde, [ix as i32, iy as i32, bw as i32, bh as i32]) }
            else if d.gpu.desenhar(&d.orbe, &vals, onde, bw as u32, bh as u32, &mut self.buf) { ui.t.sobrepor(&self.buf, bw as i32, ix as i32, iy as i32) }
        } else if let Some(d) = orbe(((l / if l > 176.0 { 2.5 } else { 1.0 }) as u32).clamp(20, 176), self.tempo, self.nivel, self.pensa.v, self.giro) {
            let k = l / d.width() as f32;
            ui.t.pm.draw_pixmap(0, 0, d.as_ref(), &PixmapPaint { opacity: self.vis.v.clamp(0.0, 1.0), quality: FilterQuality::Bilinear, ..Default::default() }, Transform::from_scale(k, k).post_translate(x, y), None)
        }
        if let Some((r, _, v, dito, varias)) = cartao { self.escrever(ui, r, &v, dito, varias) }
    }
}

// ── sem placa de vídeo: os mesmos cálculos de orb.frag e edge.frag, mais grossos ─────────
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
        let mut d = Draco { fase: Fase::Fora, ouvido: String::new(), acao: String::new(), palavras: vec![], pag: vec![], recado: String::new(), botoes: vec![], visto, tam_cmd: tam, marco: marco.clone(), some: None, saiu: None, ultimo: None, tempo: 0.0, giro: 0.0, nivel: 0.0,
            alvo: Default::default(), mic: None, voz: None, agindo: false, fala_ini: None, fala_ms: 300.0, marcas: vec![], ditas: 0, no_cartao: false, voo: z(), grande: z(), linha: z(), borda: z(), lado: Mola { v: 0.0, vel: 0.0, sobra: 0.0 }, op_ouvido: z(), op_rotulo: z(), rotulo: String::new(), vis: z(), pensa: z(), alt: z(), texto: Anda::em(1.0), corpo: String::new(), titulo: String::new(), pagina: 0, buf: vec![], cartao: None, p: pecas, fim: None };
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
