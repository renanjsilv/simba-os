//! Peças das páginas de Configurações, em interface imediata:
#![allow(dead_code)]
//! cada quadro a página se desenha de cima para baixo e as peças já dizem o que foi tocado.
//!
//! Uso numa página:
//! ```ignore
//! k.secao("Saída");
//! k.cartao("saida", |k| {
//!     if let Resposta::Ligou(v) = k.linha(VOLUME_HIGH, "Mudo", "Silencia o som", Controle::Interruptor(self.mudo)) { ... }
//!     k.divisoria();
//!     if let Resposta::Moveu(v) = k.linha(VOLUME_HIGH, "Volume", "", Controle::Deslizante { valor: 40.0, de: 0.0, ate: 100.0, passo: 1.0, sufixo: "%" }) { ... }
//! });
//! ```

use crate::{dados, tela::*};
use smithay_client_toolkit::seat::keyboard::Keysym;
use std::{collections::HashMap, sync::mpsc, time::{Duration, Instant}};

// ── tema ────────────────────────────────────────────────────────────────────
/// As cores, tiradas do tema do Simba.
#[derive(Clone, Copy, Debug)]
pub struct Tema {
    pub fundo: Cor, pub texto: Cor, pub acento: Cor, pub escuro: bool, pub realce: Cor, pub sobre_realce: Cor,
    pub lateral: Cor, pub superficie: Cor, pub superficie_alta: Cor, pub superficie_max: Cor, pub linha: Cor, pub linha_forte: Cor,
    pub texto2: Cor, pub texto3: Cor, pub hover: Cor, pub pressionado: Cor, pub selecao: Cor, pub perigo: Cor, pub sucesso: Cor, pub aviso: Cor,
    pub raio: f32, pub raio_pequeno: f32, pub raio_grande: f32, pub animacoes: bool,
}
fn lum(c: Cor) -> f32 {
    let ch = |v: u8| { let v = v as f32 / 255.0; if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } };
    0.2126 * ch(c.0) + 0.7152 * ch(c.1) + 0.0722 * ch(c.2)
}
fn contraste(a: Cor, b: Cor) -> f32 { let (x, y) = (lum(a), lum(b)); (x.max(y) + 0.05) / (x.min(y) + 0.05) }
impl Tema {
    pub fn ler() -> Tema {
        let p = dados::toml_tema("colors.toml");
        let c = |ks: &[&str], padrao: Cor| ks.iter().find_map(|k| p.get(*k).and_then(|v| Cor::hex(v))).unwrap_or(padrao);
        let fundo = c(&["background", "color0"], Cor(0, 0, 0, 255));
        let texto = c(&["foreground", "color7"], Cor(255, 255, 255, 255));
        let acento = c(&["accent", "color4", "blue"], texto);
        let urgente = c(&["red", "color1"], Cor(204, 85, 85, 255));
        let rounding = crate::compositor::pedir("j/getoption decoration:rounding");
        let raio = serde_json::from_str::<serde_json::Value>(&rounding).ok().and_then(|v| v["int"].as_f64()).unwrap_or(0.0) as f32;
        let anim = crate::compositor::pedir("j/getoption animations:enabled");
        Tema::de(fundo, texto, acento, urgente, c(&["green"], Cor(0, 0, 0, 0)), c(&["yellow"], Cor(0, 0, 0, 0)), raio, !anim.contains("\"int\": 0") && !anim.contains("\"int\":0"))
    }
    pub fn de(fundo: Cor, texto: Cor, acento: Cor, urgente: Cor, verde: Cor, amarelo: Cor, arred: f32, animacoes: bool) -> Tema {
        let escuro = lum(fundo) < 0.45;
        let mix = |a: Cor, b: Cor, k: f32| Cor(a.0, a.1, a.2, 255).mistura(Cor(b.0, b.1, b.2, 255), k);
        let cromatico = acento.saturacao() > 0.18 && contraste(acento, fundo) > 2.2;
        let realce = if cromatico { acento } else { texto };
        let sobre = if contraste(fundo, realce) >= contraste(texto, realce) { fundo } else { texto };
        let raio = arred.min(18.0);
        Tema {
            fundo, texto, acento, escuro, realce, sobre_realce: sobre,
            lateral: mix(fundo, texto, if escuro { 0.025 } else { 0.035 }), superficie: mix(fundo, texto, if escuro { 0.045 } else { 0.04 }),
            superficie_alta: mix(fundo, texto, if escuro { 0.075 } else { 0.065 }), superficie_max: mix(fundo, texto, if escuro { 0.12 } else { 0.10 }),
            linha: texto.alfa(if escuro { 0.09 } else { 0.12 }), linha_forte: texto.alfa(if escuro { 0.18 } else { 0.22 }),
            texto2: mix(texto, fundo, 0.32), texto3: mix(texto, fundo, if escuro { 0.52 } else { 0.44 }),
            hover: texto.alfa(0.06), pressionado: texto.alfa(if escuro { 0.11 } else { 0.10 }), selecao: realce.alfa(0.16),
            perigo: urgente, sucesso: if verde.3 > 0 { verde } else { realce }, aviso: if amarelo.3 > 0 { amarelo } else { realce },
            raio, raio_pequeno: (raio * 0.6).round(), raio_grande: (raio * 1.4).round().min(24.0), animacoes,
        }
    }
}

// ── tamanhos de letra ────────────────────────────────────────────
pub const T_LEGENDA: f32 = 11.0;
pub const T_CORPO: f32 = 13.0;
pub const T_SUBTITULO: f32 = 14.0;
pub const T_TITULO: f32 = 16.0;
pub const T_TITULAO: f32 = 26.0;

// ── entrada do quadro ───────────────────────────────────────────────────────
#[derive(Clone, Debug)]
pub struct Tecla { pub sym: Keysym, pub texto: Option<String>, pub ctrl: bool, pub shift: bool }
/// O que aconteceu desde o último quadro.
#[derive(Default)]
pub struct Entrada {
    pub mouse: Option<(f32, f32)>,
    /// botão esquerdo apertado agora (vale para arrastar)
    pub apertado: bool,
    /// onde o botão esquerdo desceu neste quadro
    pub desceu: Option<(f32, f32)>,
    /// onde foi solto neste quadro (clique = desceu e soltou na mesma peça)
    pub soltou: Option<(f32, f32)>,
    pub direito: Option<(f32, f32)>,
    pub teclas: Vec<Tecla>,
}

/// Estado que atravessa os quadros (guardado pela janela).
#[derive(Default)]
pub struct Memoria {
    pub foco: Option<String>,
    pub arrasto: Option<String>,
    /// onde o botão desceu (clique só vale se soltar na mesma peça)
    pub inicio_aperto: Option<(f32, f32)>,
    pub alturas: HashMap<String, f32>,
    pub cursores: HashMap<String, usize>,
    pub aberta: Option<Lista>,
    pub aviso: Option<(String, char, Instant)>,
    pub tecla_livre: Vec<Tecla>,
    pub anims: HashMap<Peca, Anim>,
    /// linha que a busca (ou `configuracoes página chave`) mandou mostrar
    pub destaque: Option<Destaque>,
    /// a janela deve rolar com calma até aqui
    pub rolar: Option<f32>,
    /// lista com rolagem própria dentro da página: (área, rolagem, máximo)
    pub interna: Option<(Ret, f32, f32)>,
    /// a página pediu para fechar a janela
    pub fechar: bool,
    /// a página trocou de assunto: volta ao alto
    pub topo: bool,
}
/// Peça animada: (o que é, x, y na página). O bit 0x8000 marca as da página, esquecidas ao trocar dela.
pub type Peca = (u16, i32, i32);
pub struct Anim { de: f32, para: f32, inicio: Instant }
#[derive(Clone, Copy)]
pub enum Curva { Suave, Lenta, Quart, Mola(f32) }
impl Curva {
    fn em(self, t: f32) -> f32 {
        let u = 1.0 - t;
        match self { Curva::Suave => 1.0 - u.powi(3), Curva::Quart => 1.0 - u.powi(4), Curva::Lenta => (1.0 - (t * std::f32::consts::PI).cos()) / 2.0, Curva::Mola(s) => 1.0 - u * u * ((s + 1.0) * u - s) }
    }
}
pub const RAPIDO: f32 = 120.0;
pub const MEDIO: f32 = 220.0;
pub const LENTO: f32 = 380.0;
pub struct Destaque {
    pub chave: String,
    /// título da linha procurada (com '#' na frente: título da seção)
    pub alvo: String, pub desde: Instant,
    /// (y na página, é faixa em vez de linha, quando apareceu)
    pub achado: Option<(f32, bool, Instant)>,
    /// rolagem que o destaque pediu: se a pessoa rolar depois, ele não insiste
    pub rolado: Option<f32>,
}

/// Pedaço que se mexe sozinho (medidor, ponto piscando, botão ocupado). Entre um quadro e outro
/// só ele é redesenhado, por cima do fundo guardado, sem refazer a página.
pub struct Vivo { pub r: Ret, corte: Option<Ret>, fundo: tiny_skia::Pixmap, px: (i32, i32), tipo: Mexe }
#[derive(Clone)]
pub enum Mexe { Pontos(Cor), Pulso(Cor), Nivel(std::sync::Arc<Nivel>, Cor, Cor),
    /// faixa correndo dentro do 1º retângulo, com o ícone por cima (bateria carregando)
    Brilho(Ret, Cor, char, Cor) }
/// Nível de som de 0 a 1 (bits de f32): o que chegou e o que está na tela.
#[derive(Default)]
pub struct Nivel { pub pico: std::sync::atomic::AtomicU32, visto: std::sync::atomic::AtomicU32 }
fn relogio() -> f32 { static I: std::sync::OnceLock<Instant> = std::sync::OnceLock::new(); I.get_or_init(Instant::now).elapsed().as_secs_f32() * 1000.0 }
impl Vivo {
    /// Devolve o fundo e desenha de novo; `true` = ainda está mudando.
    pub fn pintar(&self, t: &mut Tela, animar: bool) -> bool {
        use std::sync::atomic::Ordering::Relaxed;
        let (lw, w) = (t.pm.width() as usize * 4, self.fundo.width() as usize * 4);
        for (l, o) in self.fundo.data().chunks_exact(w).enumerate() { let i = (self.px.1 as usize + l) * lw + self.px.0 as usize * 4; t.pm.data_mut()[i..i + w].copy_from_slice(o) }
        let antes = std::mem::replace(&mut t.corte, self.corte);
        let agora = relogio();
        let muda = match &self.tipo {
            Mexe::Pontos(c) => {
                for i in 0..3 {
                    // 600 ms de sobe e desce, cada ponto 120 ms depois do outro
                    let f = (agora % 840.0) - i as f32 * 120.0;
                    let a = if !animar { 0.7 } else if (0.0..600.0).contains(&f) { 0.2 + 0.8 * (1.0 - (f / 300.0 - 1.0).abs()) } else { 0.2 };
                    t.caixa(ret(self.r.x + i as f32 * 9.0, self.r.y, 5.0, 5.0), 2.5, c.alfa(a));
                }
                animar
            }
            Mexe::Pulso(c) => { t.caixa(self.r, self.r.w / 2.0, c.alfa(if animar { 0.625 + 0.375 * (agora / 800.0 * std::f32::consts::PI).cos() } else { 1.0 })); animar }
            Mexe::Brilho(cheio, faixa, g, cor) => {
                if animar {
                    let x = self.r.x - 18.0 + (agora % 1600.0) / 1600.0 * (self.r.w + 18.0);
                    let (a, b) = (x.max(cheio.x), (x + 18.0).min(cheio.dir()));
                    if b > a { t.caixa(ret(a, cheio.y, b - a, cheio.h), 0.0, *faixa) }
                }
                t.simbolo(*g, 26.0, *cor, self.r);
                animar
            }
            Mexe::Nivel(n, trilho, cheio) => {
                let (alvo, v) = (f32::from_bits(n.pico.load(Relaxed)).clamp(0.0, 1.0), f32::from_bits(n.visto.load(Relaxed)));
                let novo = if !animar || (alvo - v).abs() < 0.01 { alvo } else { v + (alvo - v) * 0.5 };
                n.visto.store(novo.to_bits(), Relaxed);
                t.caixa(self.r, 2.0, *trilho);
                t.caixa(ret(self.r.x, self.r.y, (self.r.w * novo * t.esc).round() / t.esc, self.r.h), 2.0, *cheio);
                novo != alvo
            }
        };
        t.corte = antes;
        muda
    }
}
/// Cor no meio do caminho entre duas, com a transparência junto.
pub fn entre(a: Cor, b: Cor, k: f32) -> Cor {
    let k = k.clamp(0.0, 1.0);
    let (x, y) = (if a.3 == 0 { b } else { a }, if b.3 == 0 { a } else { b });
    x.mistura(y, k).alfa((a.3 as f32 + (b.3 as f32 - a.3 as f32) * k) / 255.0)
}
fn apagar(c: Cor, k: f32) -> Cor { if k >= 1.0 { c } else { c.alfa(c.3 as f32 / 255.0 * k) } }
/// Lista suspensa aberta: desenhada por cima de tudo, no fim do quadro.
#[derive(Clone)]
pub struct Lista { pub id: String, pub r: Ret, pub opcoes: Vec<String>, pub atual: usize, pub escolhida: Option<usize>, pub rolo: f32 }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tipo { Normal, Primario, Perigo, Fantasma }

/// O controle à direita de uma linha.
pub enum Controle<'a> {
    Nada,
    /// linha que leva a outro lugar (seta ›)
    Seta,
    Interruptor(bool),
    /// (ligado, habilitado): desabilitado fica apagado e não responde
    InterruptorSe(bool, bool),
    Botao(&'a str, Tipo),
    /// texto à direita (valor atual, por exemplo)
    Valor(&'a str),
    Segmentado(&'a [&'a str], usize),
    Selecao(&'a [String], usize),
    Deslizante { valor: f32, de: f32, ate: f32, passo: f32, sufixo: &'a str },
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Resposta { Nada, Clicou, Ligou(bool), Escolheu(usize), Moveu(f32), Soltou(f32) }

pub struct Kit<'a, 'b> {
    pub t: &'a mut Tela<'b>,
    pub c: Tema,
    pub e: &'a Entrada,
    pub m: &'a mut Memoria,
    /// coluna da página: esquerda, largura e o y onde a próxima peça entra
    pub x: f32, pub w: f32, pub y: f32,
    /// parte visível (para não desenhar o que está fora)
    pub vista: Ret,
    /// pedir outro quadro já (algo mudou) ou daqui a pouco
    pub de_novo: bool, pub em: Option<Duration>,
    /// algo está em movimento: a janela pede o próximo quadro quando este aparecer
    pub anima: bool, pub vivos: &'a mut Vec<Vivo>,
    /// quanto a página está rolada (`None` fora dela), para reconhecer a mesma peça noutro quadro
    pub rolo: Option<f32>,
    pub(crate) cartao: Option<(String, f32)>,
}

pub fn ret_meio(r: Ret, w: f32, h: f32) -> Ret { ret((r.x + (r.w - w) / 2.0).round(), (r.y + (r.h - h) / 2.0).round(), w, h) }

impl Kit<'_, '_> {
    // ── entrada ─────────────────────────────────────────────────────────────
    pub fn sobre(&self, r: Ret) -> bool { self.e.mouse.is_some_and(|p| r.cruza(&self.vista).tem(p)) && self.m.aberta.is_none() }
    pub fn apertando(&self, r: Ret) -> bool { self.e.apertado && self.sobre(r) && self.m.inicio_aperto.is_some_and(|p| r.tem(p)) }
    /// Clique completo (desceu e soltou dentro de `r`).
    pub fn clicou(&mut self, r: Ret) -> bool {
        let ok = self.m.aberta.is_none() && self.e.soltou.is_some_and(|p| r.cruza(&self.vista).tem(p)) && self.m.inicio_aperto.is_some_and(|p| r.tem(p));
        if ok { self.de_novo = true }
        ok
    }
    pub fn clique_direito(&mut self, r: Ret) -> bool { let ok = self.m.aberta.is_none() && self.e.direito.is_some_and(|p| r.cruza(&self.vista).tem(p)); if ok { self.de_novo = true } ok }
    /// Pede um quadro novo daqui a `ms` (relógios, medidores, coisas que mudam sozinhas).
    pub fn atualizar_em(&mut self, ms: u64) { let d = Duration::from_millis(ms); self.em = Some(self.em.map_or(d, |x| x.min(d))) }
    /// Teclas para a página quando nenhum campo tem o foco.
    pub fn teclas_livres(&self) -> &[Tecla] { if self.m.foco.is_none() { &self.e.teclas } else { &[] } }
    /// Mensagem curta no rodapé (Navegacao.confirmar).
    pub fn confirmar(&mut self, texto: &str, glifo: char) { self.m.aviso = Some((texto.into(), glifo, Instant::now())); self.de_novo = true }

    // ── movimento ───────────────────────────────────────────────────────────
    /// Valor que caminha até `alvo` em `ms`. `r` diz de qual peça é; na primeira vez já nasce no lugar.
    pub fn animar(&mut self, tipo: u16, r: Ret, alvo: f32, ms: f32, curva: Curva) -> f32 {
        if !self.c.animacoes { return alvo }
        let peca = (if self.rolo.is_some() { tipo | 0x8000 } else { tipo }, r.x.round() as i32, (r.y + self.rolo.unwrap_or(0.0)).round() as i32);
        let agora = Instant::now();
        if self.m.anims.len() > 1500 { self.m.anims.clear() }
        let Some(a) = self.m.anims.get_mut(&peca) else { self.m.anims.insert(peca, Anim { de: alvo, para: alvo, inicio: agora }); return alvo };
        let valor = |a: &Anim| { let t = agora.duration_since(a.inicio).as_secs_f32() * 1000.0 / ms.max(1.0); if t >= 1.0 { a.para } else { a.de + (a.para - a.de) * curva.em(t) } };
        if a.para != alvo { *a = Anim { de: valor(a), para: alvo, inicio: agora } }
        let v = valor(a);
        if a.de != a.para && agora.duration_since(a.inicio).as_secs_f32() * 1000.0 < ms { self.anima = true }
        v
    }
    /// 0 → 1 enquanto o mouse está em cima (e de volta).
    pub fn acender(&mut self, r: Ret) -> f32 { let v = self.sobre(r) as u8 as f32; self.animar(1, r, v, RAPIDO, Curva::Suave) }
    /// Desenha um pedaço que se mexe sozinho.
    pub fn vivo(&mut self, r: Ret, tipo: Mexe) {
        if !self.visivel(r) { return }
        let e = self.t.esc;
        let (w, h) = (self.t.pm.width() as i32, self.t.pm.height() as i32);
        let (x0, y0) = (((r.x * e).floor() as i32 - 1).clamp(0, w), ((r.y * e).floor() as i32 - 1).clamp(0, h));
        let (x1, y1) = (((r.dir() * e).ceil() as i32 + 1).clamp(0, w), ((r.baixo() * e).ceil() as i32 + 1).clamp(0, h));
        let Some(mut fundo) = tiny_skia::Pixmap::new((x1 - x0) as u32, (y1 - y0) as u32) else { return };
        let (lw, fw) = (w as usize * 4, (x1 - x0) as usize * 4);
        for (l, d) in fundo.data_mut().chunks_exact_mut(fw).enumerate() { let i = (y0 as usize + l) * lw + x0 as usize * 4; d.copy_from_slice(&self.t.pm.data()[i..i + fw]) }
        let v = Vivo { r, corte: self.t.corte, fundo, px: (x0, y0), tipo };
        v.pintar(self.t, self.c.animacoes);
        self.vivos.push(v);
    }

    // ── destaque da busca ──────────────────────────
    /// Ponto que a busca procura e que não é uma linha: rola até aqui e passa uma faixa.
    pub fn ancora(&mut self, chave: &str) { if self.m.destaque.as_ref().is_some_and(|d| d.chave == chave) { let r = ret(self.x, self.y, self.w, 2.0); self.destacar(r, true) } }
    /// A próxima linha é a desta chave (para títulos repetidos na página).
    pub fn proxima(&mut self, chave: &str) { if let Some(d) = self.m.destaque.as_mut().filter(|d| d.chave == chave) { d.alvo = "*".into() } }
    fn destacar(&mut self, r: Ret, faixa: bool) {
        let y = r.y + self.rolo.unwrap_or(0.0);
        let Some(d) = &mut self.m.destaque else { return };
        let q = d.achado.map_or(Instant::now(), |a| a.2);
        d.achado = Some((y, faixa, q));
        let t = q.elapsed().as_millis() as f32 - 260.0;
        self.anima = true;
        if t < 0.0 || !self.visivel(r) { return }
        let c = self.c;
        if faixa {
            let (w, a) = (r.w * Curva::Suave.em((t / 650.0).min(1.0)), 1.0 - ((t - 1550.0) / 600.0).clamp(0.0, 1.0));
            self.t.caixa(ret(r.x, r.y, w, 2.0), 1.0, c.realce.alfa(a));
        } else {
            let mut t = t;
            let mut de = 0.0;
            for (ate, ms) in [(0.16, 200.0), (0.03, 450.0), (0.14, 300.0), (0.0, 900.0)] {
                if t < ms { self.t.caixa(r.dentro(1.0), c.raio_grande, c.realce.alfa(de + (ate - de) * t / ms)); return }
                t -= ms;
                de = ate;
            }
        }
    }

    // ── espaço ──────────────────────────────────────────────────────────────
    /// Reserva `h` de altura na coluna e devolve a área.
    pub fn reservar(&mut self, h: f32) -> Ret { let r = ret(self.x, self.y, self.w, h); self.y += h; r }
    pub fn espaco(&mut self, h: f32) { self.y += h }
    pub fn visivel(&self, r: Ret) -> bool { r.baixo() >= self.vista.y && r.y <= self.vista.baixo() }

    // ── texto ───────────────────────────────────────────────────────────────
    pub fn texto(&mut self, s: &str, px: f32, forte: bool, cor: Cor, r: Ret, al: Al) -> f32 { if !self.visivel(r) { return 0.0 } self.t.texto(s, px, forte, cor, r, al) }
    pub fn glifo(&mut self, g: char, px: f32, cor: Cor, r: Ret) { if self.visivel(r) { self.t.simbolo(g, px, cor, r) } }
    pub fn largura(&self, s: &str, px: f32, forte: bool) -> f32 { self.t.letras.largura(s, px, forte) }
    /// Parágrafo que quebra linhas; ocupa a altura que precisar.
    pub fn paragrafo(&mut self, s: &str, px: f32, cor: Cor) {
        let w = self.w;
        let l = self.quebrar(s, px, w);
        let lh = (px * 1.45).round();
        for x in l { let r = self.reservar(lh); self.texto(&x, px, false, cor, r, Al::Esq); }
    }
    pub fn quebrar(&self, s: &str, px: f32, w: f32) -> Vec<String> { s.lines().flat_map(|p| if p.trim().is_empty() { vec![String::new()] } else { self.t.letras.quebrar(p, px, w, 200) }).collect() }

    // ── blocos (Secao, Cartao) ──────────────────────────────────────────────
    pub fn secao(&mut self, titulo: &str) { self.secao_desc(titulo, "") }
    pub fn secao_desc(&mut self, titulo: &str, desc: &str) {
        self.espaco(10.0);
        let r = self.reservar(24.0);
        let c = self.c;
        if self.m.destaque.as_ref().is_some_and(|d| d.alvo.strip_prefix('#') == Some(titulo)) { self.destacar(ret(r.x, r.y - 2.0, r.w, 2.0), true) }
        self.texto(titulo, T_SUBTITULO, true, c.texto, ret(r.x + 2.0, r.y, r.w, r.h), Al::Esq);
        if !desc.is_empty() { let r = self.reservar(18.0); self.texto(desc, T_LEGENDA + 1.0, false, c.texto3, ret(r.x + 2.0, r.y, r.w, r.h), Al::Esq); }
        self.espaco(4.0);
    }
    /// Cartão com fundo e borda: o que se desenhar dentro fica nele (altura lembrada do quadro anterior).
    pub fn cartao(&mut self, id: &str, f: impl FnOnce(&mut Self)) {
        let c = self.c;
        let y0 = self.y;
        let h = self.m.alturas.get(id).copied().unwrap_or(0.0);
        let r = ret(self.x, y0, self.w, h);
        if h > 0.0 && self.visivel(r) { self.t.caixa(r, c.raio_grande, c.superficie); self.t.borda(r, c.raio_grande, c.linha) }
        let (x, w) = (self.x, self.w);
        (self.x, self.w) = (x + 4.0, w - 8.0);
        let antes = self.cartao.replace((id.into(), y0));
        self.y += 4.0;
        f(self);
        self.y += 4.0;
        self.cartao = antes;
        (self.x, self.w) = (x, w);
        let n = self.y - y0;
        if (n - h).abs() > 0.5 { self.m.alturas.insert(id.into(), n); self.de_novo = true }
        self.y += 8.0;
    }
    /// Linha fina entre linhas de um cartão.
    pub fn divisoria(&mut self) { let r = self.reservar(1.0); let c = self.c.linha; if self.visivel(r) { self.t.caixa(ret(r.x + 12.0, r.y, r.w - 24.0, 1.0), 0.0, c) } }
    /// Aviso em destaque: ícone e texto numa faixa colorida.
    pub fn aviso(&mut self, g: char, texto: &str, cor: Cor) {
        let l = self.quebrar(texto, T_CORPO, self.w - 60.0);
        let h = (l.len() as f32 * 19.0 + 22.0).max(46.0);
        let r = self.reservar(h);
        let c = self.c;
        if self.visivel(r) { self.t.caixa(r, c.raio_grande, cor.alfa(0.12)); self.t.borda(r, c.raio_grande, cor.alfa(0.35)) }
        self.glifo(g, 18.0, cor, ret(r.x + 12.0, r.y + 12.0, 22.0, 22.0));
        for (i, s) in l.iter().enumerate() { self.texto(s, T_CORPO, false, c.texto, ret(r.x + 46.0, r.y + 11.0 + i as f32 * 19.0, r.w - 56.0, 19.0), Al::Esq); }
        self.espaco(8.0);
    }

    // ── a linha de configuração ─────────────────────────────────
    /// Ícone, título, descrição e um controle à direita. A linha inteira é clicável com `Controle::Seta`/`Nada`.
    /// Linha com controles livres: devolve a área da direita (`largura` de largura) para a página pôr botões etc.
    pub fn linha_area(&mut self, g: char, titulo: &str, desc: &str, largura: f32) -> Ret { self.linha_base(g, titulo, desc, largura, false).1 }
    fn linha_base(&mut self, g: char, titulo: &str, desc: &str, largura_ctl: f32, inteira: bool) -> (Ret, Ret) {
        let c = self.c;
        let tw = self.w - 72.0 - largura_ctl - 16.0;
        let linhas_desc = if desc.is_empty() { vec![] } else { self.quebrar(desc, T_LEGENDA + 1.0, tw.max(80.0)) };
        let h = (if desc.is_empty() { 52.0 } else { 40.0 + linhas_desc.len() as f32 * 16.0 }).max(56.0);
        let r = self.reservar(h);
        if self.m.destaque.as_ref().is_some_and(|d| d.alvo == titulo || d.alvo == "*") { if let Some(d) = &mut self.m.destaque { d.alvo = titulo.into() } self.destacar(r, false) }
        if inteira && self.visivel(r) { let a = self.acender(r); if a > 0.0 { self.t.caixa(r.dentro(2.0), c.raio, entre(Cor(0, 0, 0, 0), if self.apertando(r) { c.pressionado } else { c.hover }, a)) } }
        // ícone num quadrado
        let q = ret(r.x + 14.0, r.y + (h - 36.0) / 2.0, 36.0, 36.0);
        if g != '\0' && self.visivel(q) { self.t.caixa(q, c.raio, c.superficie_alta); self.glifo(g, 18.0, c.texto2, q) }
        let tx = r.x + if g != '\0' { 64.0 } else { 16.0 };
        let ty = r.y + (h - 20.0 - linhas_desc.len() as f32 * 16.0) / 2.0;
        self.texto(titulo, T_CORPO + 1.0, false, c.texto, ret(tx, ty, tw, 20.0), Al::Esq);
        for (i, s) in linhas_desc.iter().enumerate() { self.texto(s, T_LEGENDA + 1.0, false, c.texto3, ret(tx, ty + 20.0 + i as f32 * 16.0, tw, 16.0), Al::Esq); }
        (r, ret(r.dir() - 14.0 - largura_ctl, r.y, largura_ctl, h))
    }
    pub fn linha(&mut self, g: char, titulo: &str, desc: &str, ctl: Controle) -> Resposta {
        let c = self.c;
        let largura_ctl = match &ctl {
            Controle::Nada => 0.0, Controle::Seta => 24.0, Controle::Interruptor(_) | Controle::InterruptorSe(..) => 48.0,
            Controle::Botao(s, _) => self.largura(s, T_CORPO, true) + 30.0, Controle::Valor(s) => self.largura(s, T_CORPO, false).min(self.w * 0.4) + 6.0,
            Controle::Segmentado(o, _) => self.largura_segmentado(o),
            Controle::Selecao(o, _) => (o.iter().map(|s| self.largura(s, T_CORPO, false)).fold(0.0, f32::max) + 48.0).clamp(140.0, 300.0),
            Controle::Deslizante { .. } => 260.0,
        };
        let (r, k) = self.linha_base(g, titulo, desc, largura_ctl, matches!(ctl, Controle::Seta | Controle::Nada));
        let id = format!("{}/{titulo}", self.cartao.as_ref().map_or("", |c| c.0.as_str()));
        match ctl {
            Controle::Nada => if self.clicou(r) { Resposta::Clicou } else { Resposta::Nada },
            Controle::Seta => { self.glifo('\u{f0142}', 18.0, c.texto3, k); if self.clicou(r) { Resposta::Clicou } else { Resposta::Nada } }
            Controle::Interruptor(v) => match self.interruptor(ret_meio(k, 44.0, 22.0), v) { Some(n) => Resposta::Ligou(n), None => Resposta::Nada },
            Controle::InterruptorSe(v, hab) => match self.interruptor_se(ret_meio(k, 44.0, 22.0), v, hab) { Some(n) => Resposta::Ligou(n), None => Resposta::Nada },
            Controle::Botao(s, tp) => if self.botao_em(ret_meio(k, k.w, 32.0), s, '\0', tp) { Resposta::Clicou } else { Resposta::Nada },
            Controle::Valor(s) => { self.texto(s, T_CORPO, false, c.texto2, k, Al::Dir); Resposta::Nada }
            Controle::Segmentado(o, i) => self.segmentado_em(ret_meio(k, k.w, 32.0), o, i).map_or(Resposta::Nada, Resposta::Escolheu),
            Controle::Selecao(o, i) => self.selecao_em(&id, ret_meio(k, k.w, 32.0), o, i).map_or(Resposta::Nada, Resposta::Escolheu),
            Controle::Deslizante { valor, de, ate, passo, sufixo } => self.deslizante_em(&id, ret_meio(k, k.w, 28.0), valor, de, ate, passo, sufixo),
        }
    }

    // ── controles soltos (para usar em qualquer lugar) ──────────────────────
    /// Interruptor 44×22; devolve o novo valor se foi tocado.
    pub fn interruptor(&mut self, r: Ret, v: bool) -> Option<bool> { self.interruptor_se(r, v, true) }
    pub fn interruptor_se(&mut self, r: Ret, v: bool, hab: bool) -> Option<bool> {
        let c = self.c;
        if self.visivel(r) {
            let raio = if c.raio > 0.0 { r.h / 2.0 } else { 3.0 };
            let k = if hab { 1.0 } else { 0.4 };
            let em = if hab { self.acender(r) } else { 0.0 };
            let cor = self.animar(2, r, v as u8 as f32, MEDIO, Curva::Suave);
            let pos = self.animar(3, r, v as u8 as f32, MEDIO, Curva::Mola(1.6));
            let aperto = (hab && self.apertando(r)) as u8 as f32 * 6.0;
            let aperto = self.animar(4, r, aperto, RAPIDO, Curva::Suave);
            self.t.caixa(r, raio, apagar(entre(if em > 0.0 { apagar(c.hover, em) } else { Cor(0, 0, 0, 0) }, c.realce, cor), k));
            if cor < 1.0 { self.t.borda(r, raio, apagar(entre(c.linha_forte, c.texto3, em), k * (1.0 - cor))) }
            let b = r.h - 10.0;
            let w = b + aperto;
            // a mola passa um pouco do lugar, sem sair do trilho
            let x = (r.x + 5.0 + (r.w - w - 10.0) * pos).clamp(r.x + 2.0, r.dir() - w - 2.0);
            self.t.caixa(ret(x, r.y + 5.0, w, b), if c.raio > 0.0 { b / 2.0 } else { 2.0 }, apagar(entre(c.texto2, c.sobre_realce, cor), k));
        }
        if hab && self.clicou(r) { Some(!v) } else { None }
    }
    /// Botão com texto (e ícone opcional, '\0' = sem); largura pelo texto. Devolve se foi clicado.
    pub fn botao(&mut self, texto: &str, g: char, tipo: Tipo) -> bool {
        let w = self.largura(texto, T_CORPO, true) + 32.0 + if g != '\0' { 24.0 } else { 0.0 };
        let r = self.reservar(36.0);
        self.botao_em(ret(r.x, r.y + 2.0, w, 32.0), texto, g, tipo)
    }
    pub fn botao_em(&mut self, r: Ret, texto: &str, g: char, tipo: Tipo) -> bool { self.botao_se(r, texto, g, tipo, true, false) }
    /// Botão que pode estar desabilitado (apagado) ou ocupado (três pontos no lugar do texto).
    pub fn botao_se(&mut self, r: Ret, texto: &str, g: char, tipo: Tipo, hab: bool, ocupado: bool) -> bool { self.botao_px(r, texto, g, T_CORPO, tipo, hab, ocupado) }
    /// O mesmo com outro tamanho de letra.
    #[allow(clippy::too_many_arguments)]
    pub fn botao_px(&mut self, r: Ret, texto: &str, g: char, tam: f32, tipo: Tipo, hab: bool, ocupado: bool) -> bool {
        let c = self.c;
        let responde = hab && !ocupado;
        if self.visivel(r) {
            let ap = responde && self.apertando(r);
            let em = if responde { self.acender(r) } else { self.animar(1, r, 0.0, RAPIDO, Curva::Suave) };
            let encolhe = self.animar(5, r, ap as u8 as f32, RAPIDO, Curva::Suave);
            // passos de meio pixel na letra: poucos tamanhos para guardar
            let (s, px) = if encolhe > 0.0 { (1.0 - 0.035 * encolhe, tam - (encolhe * 2.0).round() * 0.25) } else { (1.0, tam) };
            let r = if s < 1.0 { ret(r.x + r.w * (1.0 - s) / 2.0, r.y + r.h * (1.0 - s) / 2.0, r.w * s, r.h * s) } else { r };
            let rr = c.raio_pequeno + 1.0;
            let fundo = match tipo {
                Tipo::Primario => if ap { c.realce.mistura(Cor(0, 0, 0, 255), 0.12) } else { entre(c.realce, c.realce.mistura(Cor(255, 255, 255, 255), 0.08), em) },
                Tipo::Perigo => c.perigo.alfa(if ap { 0.36 } else { 0.18 + 0.10 * em }),
                Tipo::Fantasma => if ap { c.pressionado } else { entre(Cor(0, 0, 0, 0), c.hover, em) },
                Tipo::Normal => if ap { c.superficie_max.mistura(c.texto, 0.06) } else { entre(c.superficie_alta, c.superficie_max, em) },
            };
            let cor = match tipo { Tipo::Primario => c.sobre_realce, Tipo::Perigo => c.perigo, _ => c.texto };
            let k = if hab { 1.0 } else { 0.4 };
            self.t.caixa(r, rr, apagar(fundo, k));
            if tipo == Tipo::Normal { self.t.borda(r, rr, apagar(c.linha, k)) }
            let dentro = apagar(cor, if ocupado { 0.35 * k } else { k });
            if texto.is_empty() { self.glifo(g, 16.0 * s, dentro, r) } else {
                let gw = if g != '\0' { 24.0 } else { 0.0 };
                let tw = self.largura(texto, px, true) + gw;
                let x = r.x + (r.w - tw) / 2.0;
                if g != '\0' { self.glifo(g, 16.0 * s, dentro, ret(x, r.y, 18.0, r.h)) }
                self.texto(texto, px, tipo == Tipo::Primario, dentro, ret(x + gw, r.y, tw, r.h), Al::Esq);
            }
            if ocupado { self.vivo(ret((r.x + r.w / 2.0 - 11.5).round(), (r.y + r.h / 2.0 - 2.5).round(), 23.0, 5.0), Mexe::Pontos(cor)) }
        }
        responde && self.clicou(r)
    }
    /// Opção com ícone: "ícone texto" (ver `com_icone`).
    fn separar_icone(s: &str) -> (Option<char>, &str) {
        match s.chars().next() { Some(g) if g >= '\u{E000}' => (Some(g), s[g.len_utf8()..].trim_start()), _ => (None, s) }
    }
    pub fn largura_opcao(&self, s: &str) -> f32 { let (g, s) = Self::separar_icone(s); self.largura(s, T_CORPO - 1.0, true) + 24.0 + if g.is_some() { 20.0 } else { 0.0 } }
    pub fn largura_segmentado(&self, o: &[&str]) -> f32 { o.iter().map(|s| self.largura_opcao(s)).sum::<f32>() + 6.0 }
    /// Escolha entre poucas opções lado a lado, com a pílula deslizando. Ver `com_icone`.
    pub fn segmentado_em(&mut self, r: Ret, opcoes: &[&str], atual: usize) -> Option<usize> { self.segmentado_se(r, opcoes, atual, true) }
    pub fn segmentado_se(&mut self, r: Ret, opcoes: &[&str], atual: usize, hab: bool) -> Option<usize> {
        let c = self.c;
        let apaga = if hab { 1.0 } else { 0.45 };
        self.t.caixa(r, c.raio_pequeno + 2.0, apagar(c.superficie_alta, apaga));
        self.t.borda(r, c.raio_pequeno + 2.0, apagar(c.linha, apaga));
        let ws: Vec<f32> = opcoes.iter().map(|s| self.largura_opcao(s)).collect();
        let k = (r.w - 6.0) / ws.iter().sum::<f32>().max(1.0);
        let mut x = r.x + 3.0;
        let areas: Vec<Ret> = ws.iter().map(|w| { let b = ret(x, r.y + 3.0, w * k, r.h - 6.0); x += b.w; b }).collect();
        if let Some(b) = areas.get(atual) {
            let px = r.x + self.animar(6, r, b.x - r.x, MEDIO, Curva::Mola(0.9));
            let pw = self.animar(7, r, b.w, MEDIO, Curva::Suave);
            let px = px.clamp(r.x + 1.0, (r.dir() - pw - 1.0).max(r.x + 1.0));
            self.t.caixa(ret(px, b.y, pw, b.h), c.raio_pequeno, apagar(c.realce, apaga));
        }
        let mut res = None;
        for (i, (s, b)) in opcoes.iter().zip(&areas).enumerate() {
            let (b, sel) = (*b, i == atual);
            let em = if hab && !sel { self.acender(b) } else { 0.0 };
            let cor = apagar(if sel { c.sobre_realce } else { entre(c.texto2, c.texto, em) }, apaga);
            let (g, s) = Self::separar_icone(s);
            let gw = if g.is_some() { 20.0 } else { 0.0 };
            let tw = self.largura(s, T_CORPO - 1.0, sel).min(b.w - gw - 8.0);
            let x = b.x + (b.w - tw - gw) / 2.0;
            if let Some(g) = g { self.glifo(g, 14.0, cor, ret(x, b.y, 14.0, b.h)) }
            self.texto(s, T_CORPO - 1.0, sel, cor, ret(x + gw, b.y, tw + 2.0, b.h), Al::Esq);
            if hab && self.clicou(b) && !sel { res = Some(i) }
        }
        res
    }
    /// Lista suspensa: a escolha volta num quadro seguinte.
    pub fn selecao_em(&mut self, id: &str, r: Ret, opcoes: &[String], atual: usize) -> Option<usize> {
        let c = self.c;
        if let Some(l) = self.m.aberta.as_ref().filter(|l| l.id == id && l.escolhida.is_some()) { let e = l.escolhida; self.m.aberta = None; self.de_novo = true; return e.filter(|&e| e != atual) }
        let aberta = self.m.aberta.as_ref().is_some_and(|l| l.id == id);
        let em = self.acender(r);
        let rr = c.raio_pequeno + 1.0;
        self.t.caixa(r, rr, if aberta { c.superficie_max } else { entre(c.superficie_alta, c.superficie_max, em) });
        self.t.borda(r, rr, if aberta { c.realce } else { c.linha });
        let s = opcoes.get(atual).map_or("—", |s| s.as_str());
        self.texto(s, T_CORPO, false, c.texto, ret(r.x + 12.0, r.y, r.w - 40.0, r.h), Al::Esq);
        self.glifo('\u{f0140}', 16.0, c.texto3, ret(r.dir() - 30.0, r.y, 24.0, r.h));
        if self.clicou(r) { self.m.aberta = Some(Lista { id: id.into(), r, opcoes: opcoes.to_vec(), atual, escolhida: None, rolo: atual as f32 * 34.0 - 136.0 }) }
        None
    }
    /// Deslizante: `Moveu` enquanto arrasta, `Soltou` no fim.
    #[allow(clippy::too_many_arguments)]
    pub fn deslizante_em(&mut self, id: &str, r: Ret, valor: f32, de: f32, ate: f32, passo: f32, sufixo: &str) -> Resposta {
        let c = self.c;
        let rotulo = format!("{}{sufixo}", if passo >= 1.0 { format!("{}", valor.round()) } else { format!("{valor:.1}") });
        let lw = if sufixo.is_empty() && rotulo.len() <= 2 { 30.0 } else { 52.0 };
        let trilho = ret(r.x + 8.0, r.y, r.w - lw - 16.0, r.h);
        let f = ((valor - de) / (ate - de).max(1e-6)).clamp(0.0, 1.0);
        let cy = trilho.y + trilho.h / 2.0;
        let ativo = self.m.arrasto.as_deref() == Some(id);
        // mudou por fora (tecla de volume, outro app): o botão caminha até lá; arrastando, acompanha o dedo
        let f = self.animar(8, r, f, if ativo { 0.0 } else { MEDIO }, Curva::Suave);
        let em = (ativo || self.sobre(trilho)) as u8 as f32;
        let em = self.animar(1, r, em, RAPIDO, Curva::Suave);
        let raio = if ativo { 10.0 } else { 8.0 };
        let raio = self.animar(9, r, raio, RAPIDO, Curva::Mola(1.7)).max(8.0);
        let alto = 2.0 + em;
        self.t.caixa(ret(trilho.x, cy - alto, trilho.w, alto * 2.0), alto, c.superficie_max);
        self.t.caixa(ret(trilho.x, cy - alto, trilho.w * f, alto * 2.0), alto, c.realce);
        let bx = trilho.x + trilho.w * f;
        self.t.caixa(ret(bx - raio, cy - raio, raio * 2.0, raio * 2.0), if c.raio > 0.0 { raio } else { 3.0 }, c.realce);
        self.t.caixa(ret(bx - 3.0, cy - 3.0, 6.0, 6.0), 3.0, c.sobre_realce);
        self.texto(&rotulo, T_CORPO - 1.0, false, c.texto2, ret(r.dir() - lw, r.y, lw, r.h), Al::Dir);
        let pega = ret(trilho.x - 8.0, r.y, trilho.w + 16.0, r.h);
        if !ativo && self.e.desceu.is_some_and(|p| pega.cruza(&self.vista).tem(p)) && self.m.aberta.is_none() { self.m.arrasto = Some(id.into()) }
        if self.m.arrasto.as_deref() != Some(id) { return Resposta::Nada }
        let Some((mx, _)) = self.e.mouse else { return Resposta::Nada };
        let mut v = de + ((mx - trilho.x) / trilho.w.max(1.0)).clamp(0.0, 1.0) * (ate - de);
        if passo > 0.0 { v = (v / passo).round() * passo }
        v = v.clamp(de.min(ate), ate.max(de));
        self.de_novo = true;
        if !self.e.apertado { self.m.arrasto = None; return Resposta::Soltou(v) }
        if (v - valor).abs() > 1e-4 { Resposta::Moveu(v) } else { Resposta::Nada }
    }
    /// Campo de texto de uma linha. `senha` mostra bolinhas. Devolve true quando aperta Enter.
    pub fn campo(&mut self, id: &str, r: Ret, texto: &mut String, dica: &str, senha: bool) -> bool { self.campo_com(id, r, texto, dica, senha, '\0') }
    /// Campo com ícone à esquerda (lupa) e o × que limpa.
    pub fn campo_com(&mut self, id: &str, r: Ret, texto: &mut String, dica: &str, senha: bool, g: char) -> bool {
        let limpar = ret(r.dir() - 30.0, r.y, 28.0, r.h);
        let com_x = g != '\0' && !texto.is_empty();
        if com_x && self.clicou(limpar) { texto.clear(); self.m.foco = Some(id.into()); self.m.cursores.insert(id.into(), 0) ; }
        let enter = self.campo_base(id, r, texto, dica, senha, if g != '\0' { 34.0 } else { 12.0 }, if com_x { 30.0 } else { 12.0 });
        let c = self.c;
        if g != '\0' {
            let cor = if self.m.foco.as_deref() == Some(id) { c.texto } else { c.texto3 };
            self.glifo(g, 15.0, cor, ret(r.x + 9.0, r.y, 16.0, r.h));
            if !texto.is_empty() { let em = self.acender(limpar); self.glifo('\u{f0156}', 13.0, entre(c.texto3, c.texto, em), limpar) }
        }
        enter
    }
    #[allow(clippy::too_many_arguments)]
    fn campo_base(&mut self, id: &str, r: Ret, texto: &mut String, dica: &str, senha: bool, esq: f32, dir: f32) -> bool {
        let c = self.c;
        let foco = self.m.foco.as_deref() == Some(id);
        let rr = c.raio_pequeno + 1.0;
        self.t.caixa(r, rr, if foco { c.superficie } else { c.superficie_alta });
        let em = self.acender(r);
        self.t.borda(r, rr, if foco { c.realce } else { entre(c.linha, c.linha_forte, em) });
        if self.clicou(r) { self.m.foco = Some(id.into()); self.m.cursores.insert(id.into(), texto.chars().count()); }
        else if self.e.soltou.is_some() && foco && !self.e.soltou.is_some_and(|p| r.tem(p)) { self.m.foco = None }
        let mut enter = false;
        if foco {
            let mut cur = self.m.cursores.get(id).copied().unwrap_or(texto.chars().count()).min(texto.chars().count());
            for k in &self.e.teclas {
                let pos = |s: &String, n: usize| s.char_indices().nth(n).map_or(s.len(), |x| x.0);
                match k.sym {
                    Keysym::Return | Keysym::KP_Enter => enter = true,
                    Keysym::Escape => self.m.foco = None,
                    Keysym::BackSpace if cur > 0 => { if k.ctrl { let p = pos(texto, cur); texto.replace_range(..p, ""); cur = 0 } else { let p = pos(texto, cur - 1); texto.remove(p); cur -= 1 } }
                    Keysym::Delete if cur < texto.chars().count() => { let p = pos(texto, cur); texto.remove(p); }
                    Keysym::Left => cur = cur.saturating_sub(1),
                    Keysym::Right => cur = (cur + 1).min(texto.chars().count()),
                    Keysym::Home => cur = 0,
                    Keysym::End => cur = texto.chars().count(),
                    _ => if let Some(s) = k.texto.as_ref().filter(|s| !s.chars().any(char::is_control) && !k.ctrl) { let p = pos(texto, cur); texto.insert_str(p, s); cur += s.chars().count() },
                }
            }
            self.m.cursores.insert(id.into(), cur);
            if !self.e.teclas.is_empty() { self.de_novo = true }
        }
        let mostrar: String = if senha { "•".repeat(texto.chars().count()) } else { texto.clone() };
        let k = ret(r.x + esq, r.y, r.w - esq - dir, r.h);
        if mostrar.is_empty() && !foco { self.texto(dica, T_CORPO, false, c.texto3, k, Al::Esq); } else { self.texto(&mostrar, T_CORPO, false, c.texto, k, Al::Esq); }
        if foco {
            let cur = self.m.cursores.get(id).copied().unwrap_or(0);
            let antes: String = mostrar.chars().take(cur).collect();
            let x = (k.x + self.largura(&antes, T_CORPO, false)).min(k.dir());
            self.t.caixa(ret(x, r.y + (r.h - 18.0) / 2.0, 1.5, 18.0), 0.0, c.texto);
        }
        enter
    }

    /// A lista suspensa aberta, por cima de tudo (a janela chama no fim do quadro).
    pub fn desenhar_lista(&mut self, tela: Ret) {
        let Some(l) = self.m.aberta.clone() else { return };
        let c = self.c;
        let alto = 34.0;
        let total = l.opcoes.len() as f32 * alto + 8.0;
        // abre no lado com mais espaço, sem nunca cobrir o botão (senão o próprio clique escolheria um item)
        let (baixo, cima) = (tela.baixo() - 8.0 - l.r.baixo() - 4.0, l.r.y - 4.0 - tela.y - 8.0);
        let h = total.min(alto * 12.0 + 8.0);
        let desce = h <= baixo || baixo >= cima;
        let h = h.min(if desce { baixo } else { cima });
        let rolo = l.rolo.clamp(0.0, total - h);
        if let Some(a) = &mut self.m.aberta { a.rolo = rolo }
        let y = if desce { l.r.baixo() + 4.0 } else { l.r.y - 4.0 - h };
        let w = l.r.w.max(l.opcoes.iter().map(|s| self.largura(s, T_CORPO, false) + 40.0).fold(0.0, f32::max)).min(tela.w - 20.0);
        let caixa = ret(l.r.x.min(tela.dir() - w - 10.0), y, w, h);
        for (i, a) in [(3.0, 0.08), (2.0, 0.14), (1.0, 0.22)] { self.t.borda(ret(caixa.x - i, caixa.y - i, caixa.w + 2.0 * i, caixa.h + 2.0 * i), c.raio + i, Cor(0, 0, 0, 255).alfa(a)) }
        self.t.caixa(caixa, c.raio, c.superficie_alta);
        self.t.borda(caixa, c.raio, c.linha_forte);
        let dentro = caixa.dentro(4.0);
        let mouse = self.e.mouse.filter(|p| dentro.tem(*p));
        let corte = self.t.corte;
        self.t.corte = Some(dentro);
        for (i, s) in l.opcoes.iter().enumerate() {
            let r = ret(caixa.x + 4.0, caixa.y + 4.0 + i as f32 * alto - rolo, caixa.w - 8.0, alto);
            if r.baixo() < dentro.y { continue }
            if r.y > dentro.baixo() { break }
            let em = mouse.is_some_and(|p| r.tem(p));
            if i == l.atual { self.t.caixa(r, c.raio_pequeno, c.selecao) } else if em { self.t.caixa(r, c.raio_pequeno, c.hover) }
            self.t.texto(s, T_CORPO, i == l.atual, c.texto, ret(r.x + 10.0, r.y, r.w - 20.0, r.h), Al::Esq);
            if self.e.soltou.is_some_and(|p| r.tem(p) && dentro.tem(p)) { if let Some(a) = &mut self.m.aberta { a.escolhida = Some(i) } self.de_novo = true; self.t.corte = corte; return }
        }
        self.t.corte = corte;
        if total > h { let v = h - 8.0; let a = (v * h / total).max(24.0); self.t.caixa(ret(caixa.dir() - 6.0, dentro.y + (v - a) * rolo / (total - h), 3.0, a), 1.5, c.texto3.alfa(0.6)) }
        if self.e.soltou.is_some_and(|p| !caixa.tem(p) && !l.r.tem(p)) || self.e.teclas.iter().any(|k| k.sym == Keysym::Escape) { self.m.aberta = None; self.de_novo = true }
    }
}

/// Opção de segmentado com ícone na frente.
pub fn com_icone(g: char, s: &str) -> String { format!("{g} {s}") }

// ── trabalho em segundo plano ───────────────────────────────────────────────
static ACORDAR: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();
pub(crate) fn ao_acordar(f: impl Fn() + Send + Sync + 'static) { let _ = ACORDAR.set(Box::new(f)); }
/// Pede um quadro novo de qualquer linha de execução.
pub fn acordar() { if let Some(f) = ACORDAR.get() { f() } }

static MEXER: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();
pub(crate) fn ao_mexer(f: impl Fn() + Send + Sync + 'static) { let _ = MEXER.set(Box::new(f)); }
/// Redesenha só os pedaços vivos (nível de som novo).
pub fn mexer() { if let Some(f) = MEXER.get() { f() } }
static TEMA: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();
pub(crate) fn ao_mudar_tema(f: impl Fn() + Send + Sync + 'static) { let _ = TEMA.set(Box::new(f)); }
/// Cantos, animações ou fonte mudaram: a própria janela se ajusta na hora (Tema.recarregar).
pub fn recarregar_tema() { if let Some(f) = TEMA.get() { f() } }

/// Resultado que chega de outra linha de execução; quando chega, a janela se redesenha sozinha.
pub struct Tarefa<T> { rx: Option<mpsc::Receiver<T>>, pub valor: Option<T> }
impl<T: Send + 'static> Tarefa<T> {
    pub fn nova(f: impl FnOnce() -> T + Send + 'static) -> Tarefa<T> {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || { let _ = tx.send(f()); acordar(); });
        Tarefa { rx: Some(rx), valor: None }
    }
    pub fn vazia() -> Tarefa<T> { Tarefa { rx: None, valor: None } }
    /// O valor, se já chegou.
    pub fn pronta(&mut self) -> Option<&mut T> {
        if let Some(v) = self.rx.as_ref().and_then(|r| r.try_recv().ok()) { self.valor = Some(v); self.rx = None }
        self.valor.as_mut()
    }
    pub fn rodando(&self) -> bool { self.rx.is_some() }
}
/// Roda um comando e devolve (código de saída, saída padrão), sem travar a janela.
pub fn rodar(cmd: &[&str]) -> Tarefa<(i32, String)> {
    let v: Vec<String> = cmd.iter().map(|s| s.to_string()).collect();
    Tarefa::nova(move || {
        let o = std::process::Command::new(&v[0]).args(&v[1..]).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output();
        o.map(|o| (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned())).unwrap_or((-1, String::new()))
    })
}
/// Roda e esquece (o comando segue vivo mesmo se a janela fechar).
pub fn soltar(cmd: &[&str]) { dados::soltar(cmd) }

// ── preferências ───────────────────────────────────
pub fn arquivo_prefs() -> std::path::PathBuf { dados::config().join("configuracoes/preferencias.json") }
/// Valor em `chave.com.pontos` de preferencias.json (Null se não existe).
pub fn pref(chave: &str) -> serde_json::Value {
    let v = dados::json(arquivo_prefs());
    chave.split('.').fold(v, |v, k| v.get(k).cloned().unwrap_or(serde_json::Value::Null))
}
/// Grava `chave.com.pontos` preservando o resto do arquivo (Null apaga a chave).
pub fn gravar_pref(chave: &str, valor: serde_json::Value) {
    let p = arquivo_prefs();
    let mut raiz = dados::json(&p);
    if !raiz.is_object() { raiz = serde_json::json!({}) }
    let partes: Vec<&str> = chave.split('.').collect();
    let mut alvo = &mut raiz;
    for k in &partes[..partes.len() - 1] {
        if !alvo[*k].is_object() { alvo[*k] = serde_json::json!({}) }
        alvo = &mut alvo[*k];
    }
    let fim = partes[partes.len() - 1];
    if valor.is_null() { if let Some(o) = alvo.as_object_mut() { o.remove(fim); } } else { alvo[fim] = valor }
    let _ = std::fs::create_dir_all(p.parent().unwrap());
    let tmp = p.with_extension("json.novo");
    if serde_json::to_vec_pretty(&raiz).ok().and_then(|mut b| { b.push(b'\n'); std::fs::write(&tmp, b).ok() }).is_some() { let _ = std::fs::rename(tmp, p); }
}
