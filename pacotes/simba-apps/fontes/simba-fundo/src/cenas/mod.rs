// Cenas noturnas em pixel art, na linguagem dos fundos do Simba (paleta cinza, gato de costas).

use crate::pixel::pal::*;
use crate::pixel::*;

pub trait Cena {
    /// Desenha o quadro do instante `t` em `out` (resolução lógica).
    fn quadro(&mut self, t: f32, dt: f32, out: &mut Tela);
    fn fps(&self) -> f32 {
        15.0
    }
}

pub const NOMES: &[(&str, &str)] = &[
    ("janela-chuva", "Simba na janela vendo a chuva; luzes da rua desfocadas"),
    ("cidade-lua", "Simba no telhado: cidade com janelas acendendo, lua e avião"),
    ("floresta-neblina", "Simba no tronco: pinheiros, neblina passando e vaga-lumes"),
    ("montanhas-lua", "Simba no morro: picos nevados, neblina, cabana com fumaça"),
    ("lago-pier", "Simba no píer: reflexo da lua tremendo, lampião e peixes"),
    ("claro-floresta", "Claro: floresta com névoa, sol pálido e pássaros"),
    ("claro-neve", "Claro: neve caindo, cerca, casinha com chaminé"),
    ("claro-mar", "Claro: manhã no mar, ondas na areia, veleiro e gaivotas"),
    ("claro-janela", "Claro: janela de dia, cortina ao vento, poeira no raio de sol"),
];
mod claro;

pub fn criar(nome: &str, w: i32, h: i32) -> Option<Box<dyn Cena>> {
    Some(match nome {
        "janela-chuva" => Box::new(Janela::new(w, h)),
        "cidade-lua" => Box::new(Cidade::new(w, h)),
        "floresta-neblina" => Box::new(Floresta::new(w, h)),
        "montanhas-lua" => Box::new(Montanhas::new(w, h)),
        "lago-pier" => Box::new(Lago::new(w, h)),
        "claro-floresta" => Box::new(claro::Floresta::new(w, h)),
        "claro-neve" => Box::new(claro::Neve::new(w, h)),
        "claro-mar" => Box::new(claro::Mar::new(w, h)),
        "claro-janela" => Box::new(claro::Janela::new(w, h)),
        _ => return None,
    })
}

#[inline]
fn ss(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Estrela cadente ocasional, compartilhada por algumas cenas.
struct Cadente {
    prox: f32,
    ativo: Option<(f32, f32, f32, f32, f32)>, // x, y, vx, vy, vida
    r: Rng,
}
impl Cadente {
    fn new(seed: u64) -> Self {
        Cadente { prox: 6.0, ativo: None, r: Rng::new(seed) }
    }
    fn passo(&mut self, out: &mut Tela, dt: f32, ymax: f32) {
        self.prox -= dt;
        if self.prox <= 0.0 && self.ativo.is_none() {
            self.prox = self.r.entre(12.0, 28.0);
            let x = self.r.entre(out.w as f32 * 0.1, out.w as f32 * 0.9);
            let dir = if self.r.f() < 0.5 { -1.0 } else { 1.0 };
            self.ativo = Some((x, self.r.entre(5.0, ymax * 0.5), dir * self.r.entre(90.0, 140.0), self.r.entre(30.0, 55.0), 0.0));
        }
        if let Some(mut a) = self.ativo.take() {
            a.0 += a.2 * dt;
            a.1 += a.3 * dt;
            a.4 += dt;
            if a.4 < 0.7 && a.1 < ymax {
                let len = 14.0;
                let n = (a.2.hypot(a.3)).max(1.0);
                for k in 0..len as i32 {
                    let f = k as f32 / len;
                    let c = if f < 0.2 { P14 } else if f < 0.5 { P11 } else { P9 };
                    out.px((a.0 - a.2 / n * k as f32) as i32, (a.1 - a.3 / n * k as f32) as i32, c);
                }
                self.ativo = Some(a);
            }
        }
    }
}

// =====================================================================
// 1. janela com chuva
// =====================================================================
struct Janela {
    base: Tela,
    frente: Tela,
    vidro: (i32, i32, i32, i32),
    meio: i32,
    bokeh: Vec<(f32, f32, f32, Cor, f32)>,
    chuva: Vec<[f32; 4]>,
    gotas: Vec<[f32; 4]>,
    raio: f32,
    prox_raio: f32,
    r: Rng,
    gato: Gato,
}
impl Janela {
    fn new(w: i32, h: i32) -> Self {
        let (x0, x1) = ((w as f32 * 0.21) as i32, (w as f32 * 0.79) as i32);
        let (y0, y1) = ((h as f32 * 0.06) as i32, (h as f32 * 0.79) as i32);
        let meio = (x0 + x1) / 2;
        let mut base = Tela::new(w, h, P1);
        // parede com a luz fraca que entra pela janela
        base.halo(w as f32 * 0.5, h as f32 * 0.45, w as f32 * 0.55, P2, 0.9);
        // vidro: céu noturno
        let mut ceu = Tela::new(w, h, P3);
        ceu.degrade_v(y0, y1, &[P3, P4, P4, P3]);
        for y in y0..y1 {
            for x in x0..x1 {
                base.p[(y * w + x) as usize] = ceu.p[(y * w + x) as usize];
            }
        }
        let mut frente = Tela::new(w, h, TRANSP);
        // moldura
        let esp = 5;
        frente.ret(x0 - esp, y0 - esp, x1 - x0 + 2 * esp, esp, P6);
        frente.ret(x0 - esp, y1, x1 - x0 + 2 * esp, esp, P6);
        frente.ret(x0 - esp, y0, esp, y1 - y0, P6);
        frente.ret(x1, y0, esp, y1 - y0, P6);
        frente.ret(meio - 2, y0, 4, y1 - y0, P6);
        frente.ret(x0, y0, x1 - x0, 1, P7);
        frente.ret(meio - 2, y0, 1, y1 - y0, P7);
                // parapeito
        let py = y1 + esp - 1;
        frente.ret(x0 - 18, py, x1 - x0 + 36, 6, P6);
        frente.ret(x0 - 18, py, x1 - x0 + 36, 1, P8);
        frente.ret(x0 - 16, py + 6, x1 - x0 + 32, 2, P2);
        // caneca
        let (cx, cy) = ((w as f32 * 0.66) as i32, py);
        frente.ret(cx, cy - 13, 10, 13, P7);
        frente.ret(cx, cy - 13, 10, 1, P9);
        frente.ret(cx + 1, cy - 12, 1, 11, P8);
        frente.ret(cx + 10, cy - 10, 3, 1, P7);
        frente.ret(cx + 12, cy - 10, 1, 6, P7);
        frente.ret(cx + 10, cy - 5, 3, 1, P7);
        let mut r = Rng::new(42);
        let cores = [P7, P8, P8, P9, P10, QUENTE1, QUENTE2, P9];
        let bokeh = (0..26)
            .map(|_| (r.entre(x0 as f32, x1 as f32), r.entre(y0 as f32 + 10.0, y1 as f32), r.entre(3.0, 8.0), cores[(r.f() * cores.len() as f32) as usize], r.entre(0.0, 6.28)))
            .collect();
        let chuva = (0..150).map(|_| [r.entre(x0 as f32, x1 as f32 + 30.0), r.entre(y0 as f32, y1 as f32), r.entre(140.0, 220.0), r.entre(4.0, 9.0)]).collect();
        let gotas = (0..14).map(|_| [r.entre(x0 as f32, x1 as f32), r.entre(y0 as f32, y1 as f32), r.entre(2.0, 8.0), 0.0]).collect();
        Janela {
            base,
            frente,
            vidro: (x0, y0, x1, y1),
            meio,
            bokeh,
            chuva,
            gotas,
            raio: 0.0,
            prox_raio: 14.0,
            r,
            gato: Gato { x: (w as f32 * 0.37) as i32, base: py, esc: 2.1, cauda_lado: 1.0, cores: GATO_ESCURO },
        }
    }
}
impl Cena for Janela {
    fn fps(&self) -> f32 {
        20.0
    }
    fn quadro(&mut self, t: f32, dt: f32, out: &mut Tela) {
        out.copiar(&self.base);
        let (x0, y0, x1, y1) = self.vidro;
        let dentro = |x: i32, y: i32| x >= x0 && x < x1 && y >= y0 && y < y1;
        // relâmpago distante
        self.prox_raio -= dt;
        if self.prox_raio <= 0.0 {
            self.prox_raio = self.r.entre(15.0, 35.0);
            self.raio = 0.45;
        }
        if self.raio > 0.0 {
            self.raio -= dt;
            let f = if self.raio > 0.3 || (self.raio > 0.1 && self.raio < 0.18) { 0.55 } else { 0.0 };
            if f > 0.0 {
                for y in y0..y1 {
                    for x in x0..x1 {
                        if pont(x, y, f * (1.0 - (y - y0) as f32 / (y1 - y0) as f32 * 0.6)) {
                            out.px(x, y, P6);
                        }
                    }
                }
            }
        }
        // luzes desfocadas lá fora, pulsando devagar
        for &(bx, by, br, c, f) in &self.bokeh {
            let forca = 0.6 + 0.3 * (t * 0.5 + f).sin();
            let ri = br.ceil() as i32;
            for y in (by as i32 - ri)..=(by as i32 + ri) {
                for x in (bx as i32 - ri)..=(bx as i32 + ri) {
                    let d = ((x as f32 - bx).powi(2) + (y as f32 - by).powi(2)).sqrt() / br;
                    if d <= 1.0 && dentro(x, y) && pont(x, y, forca * (1.0 - d * d * 0.6)) {
                        out.px(x, y, c);
                    }
                }
            }
        }
        // chuva
        for c in &mut self.chuva {
            c[1] += c[2] * dt;
            c[0] -= c[2] * dt * 0.22;
            if c[1] > y1 as f32 {
                c[1] = y0 as f32 - self.r.entre(0.0, 30.0);
                c[0] = self.r.entre(x0 as f32, x1 as f32 + 40.0);
            }
            let cor = if c[3] > 7.0 { P9 } else { P8 };
            for k in 0..c[3] as i32 {
                let (x, y) = ((c[0] + k as f32 * 0.22) as i32, (c[1] - k as f32) as i32);
                if dentro(x, y) {
                    out.px(x, y, cor);
                }
            }
        }
        // gotas escorrendo no vidro
        for g in &mut self.gotas {
            g[3] -= dt;
            if g[3] <= 0.0 {
                // anda aos trancos
                g[1] += g[2] * dt * 6.0;
                if self.r.f() < dt * 0.8 {
                    g[3] = self.r.entre(0.5, 3.0);
                }
            }
            if g[1] > y1 as f32 - 2.0 {
                g[1] = self.r.entre(y0 as f32, (y0 + y1) as f32 * 0.5);
                g[0] = self.r.entre(x0 as f32, x1 as f32);
            }
            let (x, y) = (g[0] as i32, g[1] as i32);
            if (x - self.meio).abs() > 3 {
                for k in 1..10 {
                    if k % 2 == 0 {
                        out.px(x, y - k - 1, P6);
                    }
                }
                out.ret(x, y, 2, 2, P10);
                out.px(x, y, P12);
            }
        }
        out.sobrepor(&self.frente);
        self.gato.desenhar(out, t, true);
    }
}

// =====================================================================
// 2. cidade com lua
// =====================================================================
struct Cidade {
    base: Tela,
    frente: Tela,
    est: Vec<(i32, i32, f32, u8)>,
    janelas: Vec<(i32, i32, Cor, f32, f32)>,
    antena: (i32, i32),
    gato: Gato,
    cad: Cadente,
    hz: i32,
}
impl Cidade {
    fn new(w: i32, h: i32) -> Self {
        let hz = (h as f32 * 0.80) as i32;
        let mut base = Tela::new(w, h, P0);
        base.degrade_v(0, hz, &[P0, P1, P2, P3, P4]);
        lua(&mut base, w as f32 * 0.82, h as f32 * 0.17, h as f32 * 0.045);
        let mut r = Rng::new(7);
        let mut janelas = Vec::new();
        let mut antena = (0, h);
        // duas camadas de prédios
        for (cam, cor, hmin, hmax) in [(0, P4, 0.20, 0.42), (1, P2, 0.10, 0.30)] {
            let mut x = -5;
            while x < w {
                let bw = r.entre(14.0, 34.0) as i32;
                let bh = (h as f32 * r.entre(hmin, hmax)) as i32;
                let top = hz - bh;
                base.ret(x, top, bw - 1, bh, cor);
                if cam == 0 && top < antena.1 {
                    antena = (x + bw / 2, top);
                }
                if r.f() < 0.25 {
                    base.ret(x + bw / 3, top - 4, 3, 4, cor);
                }
                for wy in ((top + 3)..(hz - 3)).step_by(4) {
                    for wx in ((x + 2)..(x + bw - 3)).step_by(3) {
                        if r.f() < 0.06 {
                            let c = if r.f() < 0.55 { QUENTE1 } else if cam == 1 { P9 } else { P7 };
                            let c = if cam == 1 && r.f() < 0.3 { QUENTE2 } else { c };
                            janelas.push((wx, wy, c, r.entre(0.0, 1000.0), r.entre(0.6, 1.0)));
                        }
                    }
                }
                x += bw + if cam == 0 { 0 } else { r.entre(0.0, 6.0) as i32 };
            }
        }
        // névoa de luz da cidade no horizonte
        for y in (hz - 40)..hz {
            for x in 0..w {
                let f = (y - (hz - 40)) as f32 / 40.0 * 0.25;
                if pont(x, y, f) && base.get(x, y) == P2 {
                    base.px(x, y, P3);
                }
            }
        }
        let mut frente = Tela::new(w, h, TRANSP);
        // laje com mureta
        frente.ret(0, hz, w, h - hz, P1);
        frente.ret(0, hz, w, 2, P6);
        frente.ret(0, hz + 2, w, 1, P3);
        for x in (8..w).step_by(26) {
            frente.ret(x, hz + 3, 1, h - hz, P2);
        }
        // caixa d'água
        let cx = (w as f32 * 0.12) as i32;
        frente.ret(cx, hz - 34, 26, 20, P1);
        frente.ret(cx, hz - 34, 26, 1, P5);
        frente.ret(cx - 2, hz - 36, 30, 2, P1);
        for k in [2, 12, 22] {
            frente.ret(cx + k, hz - 14, 2, 14, P1);
        }
        frente.linha(cx + 3, hz - 13, cx + 23, hz - 2, P1);
        frente.linha(cx + 23, hz - 13, cx + 3, hz - 2, P1);
        Cidade {
            base,
            frente,
            est: estrelas(w, hz - 60, 90, 3),
            janelas,
            antena,
            gato: Gato { x: (w as f32 * 0.84) as i32, base: hz, esc: 1.2, cauda_lado: 1.0, cores: GATO_ESCURO },
            cad: Cadente::new(9),
            hz,
        }
    }
}
impl Cena for Cidade {
    fn quadro(&mut self, t: f32, dt: f32, out: &mut Tela) {
        out.copiar(&self.base);
        desenhar_estrelas(out, &self.est, t);
        self.cad.passo(out, dt, self.hz as f32 * 0.6);
        // avião cruzando devagar
        let ax = ((t * 6.0) % (out.w as f32 + 200.0)) - 100.0;
        let ay = out.h as f32 * 0.28 + (t * 0.05).sin() * 4.0;
        if (t * 2.0).fract() < 0.15 {
            out.px(ax as i32, ay as i32, P14);
        } else if ((t * 2.0) + 0.5).fract() < 0.15 {
            out.px(ax as i32 + 2, ay as i32, VERMELHO);
        } else {
            out.px(ax as i32, ay as i32, P9);
        }
        // janelas acendendo e apagando
        for &(x, y, c, s, dens) in &self.janelas {
            // 75% das janelas nunca mudam; as outras trocam a cada 1–3 min, cada uma no seu tempo
            let fixa = hash(x, y, 77) < 0.75;
            let periodo = 60.0 + 120.0 * hash(x, y, 78);
            let ciclo = if fixa { 0 } else { (t / periodo + s).floor() as i32 };
            if hash(x, y, ciclo as u32) < dens * 0.78 {
                out.ret(x, y, 2, 2, c);
            }
        }
        // antena piscando
        let (axx, ayy) = self.antena;
        out.ret(axx, ayy - 10, 1, 10, P4);
        if (t * 0.8).fract() < 0.4 {
            out.px(axx, ayy - 11, VERMELHO);
        }
        out.sobrepor(&self.frente);
        self.gato.desenhar(out, t, true);
    }
}

// =====================================================================
// 3. floresta com neblina (noite)
// =====================================================================
struct Floresta {
    ceu: Tela,
    camadas: Vec<Tela>,
    nevoa_y: Vec<(i32, i32, Cor, f32)>,
    est: Vec<(i32, i32, f32, u8)>,
    vl: Vec<[f32; 4]>,
    frente: Tela,
    gato: Gato,
}
impl Floresta {
    fn new(w: i32, h: i32) -> Self {
        let mut ceu = Tela::new(w, h, P1);
        ceu.degrade_v(0, h, &[P0, P1, P2, P3, P4]);
        lua(&mut ceu, w as f32 * 0.70, h as f32 * 0.24, h as f32 * 0.05);
        let mut r = Rng::new(17);
        let mut camadas = Vec::new();
        for (base_y, hmin, hmax, cor, passo) in [(0.56, 22.0, 40.0, P6, 5.0), (0.66, 34.0, 58.0, P4, 7.0), (0.79, 50.0, 85.0, P2, 10.0), (0.97, 90.0, 150.0, P0, 26.0)] {
            let mut c = Tela::new(w, h, TRANSP);
            let by = (h as f32 * base_y) as i32;
            c.ret(0, by - 2, w, h - by + 2, cor);
            let mut x = -10.0;
            while x < w as f32 + 10.0 {
                let alt = r.entre(hmin, hmax) as i32;
                if base_y < 0.9 || x < w as f32 * 0.22 || x > w as f32 * 0.78 {
                    pinheiro(&mut c, x as i32, by, alt, cor);
                }
                x += r.entre(passo * 0.6, passo * 1.4);
            }
            camadas.push(c);
        }
        let nevoa_y = vec![
            ((h as f32 * 0.48) as i32, (h as f32 * 0.62) as i32, P8, 2.0),
            ((h as f32 * 0.58) as i32, (h as f32 * 0.75) as i32, P7, 3.0),
            ((h as f32 * 0.70) as i32, (h as f32 * 0.90) as i32, P6, 4.5),
        ];
        let mut frente = Tela::new(w, h, TRANSP);
        // chão e tronco caído
        let chao = (h as f32 * 0.90) as i32;
        frente.ret(0, chao, w, h - chao, P0);
        for x in 0..w {
            if hash(x, 1, 5) < 0.3 {
                frente.px(x, chao - 1, P1);
            }
        }
        let (tx, ty) = ((w as f32 * 0.10) as i32, chao - 7);
        frente.ret(tx, ty, 70, 7, P3);
        frente.ret(tx, ty, 70, 1, P6);
        frente.ret(tx - 3, ty, 4, 7, P5);
        frente.px(tx - 2, ty + 3, P3);
        frente.px(tx - 1, ty + 2, P3);
        let vl = (0..16).map(|_| [r.entre(0.0, w as f32), r.entre(h as f32 * 0.55, h as f32 * 0.9), r.entre(0.0, 6.28), r.entre(0.5, 1.2)]).collect();
        Floresta {
            ceu,
            camadas,
            nevoa_y,
            est: estrelas(w, (h as f32 * 0.4) as i32, 60, 12),
            vl,
            frente,
            gato: Gato { x: tx + 40, base: ty, esc: 1.25, cauda_lado: -1.0, cores: GATO_ESCURO },
        }
    }
    fn nevoa(out: &mut Tela, y0: i32, y1: i32, c: Cor, vel: f32, t: f32, s: u32) {
        for y in y0..y1 {
            let k = (y - y0) as f32 / (y1 - y0) as f32;
            let perfil = ss(0.0, 0.45, k) * ss(1.0, 0.55, k);
            for x in 0..out.w {
                let n = ruido2(x as f32 * 0.018 - t * vel * 0.02, y as f32 * 0.09 + s as f32, s);
                let f = perfil * ss(0.25, 0.75, n) * 0.9;
                if f > 0.02 && pont(x, y, f) {
                    out.px(x, y, c);
                }
            }
        }
    }
}
impl Cena for Floresta {
    fn quadro(&mut self, t: f32, _dt: f32, out: &mut Tela) {
        out.copiar(&self.ceu);
        desenhar_estrelas(out, &self.est, t);
        for i in 0..self.camadas.len() {
            out.sobrepor(&self.camadas[i]);
            if i < self.nevoa_y.len() {
                let (y0, y1, c, v) = self.nevoa_y[i];
                Self::nevoa(out, y0, y1, c, v, t, i as u32 + 1);
            }
        }
        // vaga-lumes
        for v in &mut self.vl {
            let a = ruido2(v[0] * 0.02, t * 0.15 + v[2], 3) * 12.0;
            v[0] = (v[0] + a.cos() * 0.25).rem_euclid(out.w as f32);
            v[1] = (v[1] + a.sin() * 0.12).clamp(out.h as f32 * 0.5, out.h as f32 * 0.95);
            let b = (t * v[3] * 1.5 + v[2]).sin();
            if b > 0.2 {
                let (x, y) = (v[0] as i32, v[1] as i32);
                if b > 0.6 {
                    out.px(x - 1, y, QUENTE1);
                    out.px(x + 1, y, QUENTE1);
                    out.px(x, y - 1, QUENTE1);
                    out.px(x, y + 1, QUENTE1);
                }
                out.px(x, y, if b > 0.6 { 0xc9c39a } else { QUENTE2 });
            }
        }
        out.sobrepor(&self.frente);
        self.gato.desenhar(out, t, true);
    }
}

// =====================================================================
// 4. montanhas com lua (picos nevados, neblina, cabana com fumaça)
// =====================================================================
struct Montanhas {
    base: Tela,
    ceu: Vec<bool>,
    meio: Tela,
    perto: Tela,
    frente: Tela,
    est: Vec<(i32, i32, f32, u8)>,
    nuvens: Vec<[f32; 4]>,
    fumaca: Vec<[f32; 3]>,
    chamine: (i32, i32),
    janela: (i32, i32),
    capim: Vec<(i32, i32, i32)>,
    neblina: [(i32, i32); 2],
    lua: (f32, f32, f32),
    gato: Gato,
    cad: Cadente,
    r: Rng,
}
fn crista(x: i32, w: i32, s: u32) -> f32 {
    let xf = x as f32 / w as f32;
    let (mut a, mut f, mut t) = (1.0, 2.2, 0.0);
    for i in 0..5 {
        let n = 1.0 - (2.0 * ruido1(xf * f + s as f32 * 3.7, s + i) - 1.0).abs();
        t += a * n * n;
        a *= 0.5;
        f *= 2.1;
    }
    t / 1.9
}
/// Serra com facetas: cada pico tem o lado direito (virado para a lua) claro e o esquerdo escuro,
/// com divisas inclinadas; neve opcional (cor clara, cor de sombra, linha da neve).
fn serra_facetada(t: &mut Tela, topo: &dyn Fn(i32) -> f32, cores: [Cor; 4], neve: Option<(Cor, Cor, f32)>, mut ceu: Option<&mut Vec<bool>>) {
    let (w, h) = (t.w, t.h);
    // picos e vales (topo suavizado)
    let alt: Vec<f32> = (0..w).map(|x| (-12..=12).map(|d| topo(x + d)).sum::<f32>() / 25.0).collect();
    let mut marcos: Vec<(i32, bool)> = Vec::new(); // (x, é pico)
    for x in 1..w - 1 {
        let (a, b, c) = (alt[(x - 1) as usize], alt[x as usize], alt[(x + 1) as usize]);
        if b < a && b <= c {
            marcos.push((x, true));
        } else if b > a && b >= c {
            marcos.push((x, false));
        }
    }
    let lado = |xl: f32| -> bool {
        // true = face iluminada: entre um pico e o vale seguinte
        let mut ilum = marcos.first().map(|m| !m.1).unwrap_or(true);
        for &(mx, pico) in &marcos {
            if (mx as f32) > xl {
                break;
            }
            ilum = pico;
        }
        ilum
    };
    for x in 0..w {
        let t0 = topo(x);
        for y in t0 as i32..h {
            let d = y as f32 - t0;
            let ilum = lado(x as f32 - d * 0.45);
            // a faceta só existe perto da crista; mais abaixo as duas faces viram o mesmo tom
            let fundo = ss(6.0, 45.0, d);
            let face = if ilum { 0.4 } else { 2.8 };
            let nivel = face + (2.2 - face) * fundo;
            let i = nivel.floor() as usize;
            let mut c = if i >= 3 { cores[3] } else if pont(x, y, 1.0 - (nivel - i as f32)) { cores[i] } else { cores[i + 1] };
            if let Some((cn, cs, linha)) = neve {
                let lim = 8.0 + 10.0 * ruido1(x as f32 * 0.15, 9);
                if t0 < linha && d < lim && pont(x, y, 1.0 - d / lim) {
                    c = if ilum { cn } else { cs };
                }
            }
            t.px(x, y, c);
            if let Some(m) = ceu.as_deref_mut() {
                m[(y * w + x) as usize] = false;
            }
        }
    }
}

impl Montanhas {
    fn new(w: i32, h: i32) -> Self {
        let mut base = Tela::new(w, h, P0);
        base.degrade_v(0, (h as f32 * 0.7) as i32, &[P0, P1, P2, P3, P4]);
        let ceu: Vec<bool> = vec![true; (w * h) as usize];
        let luaxy = (w as f32 * 0.74, h as f32 * 0.19, h as f32 * 0.05);
        lua(&mut base, luaxy.0, luaxy.1, luaxy.2);
        let mut ceu = ceu;
        // serra distante (picos com neve) e serra do meio, com facetas iluminadas pela lua
        let topo = |x: i32| h as f32 * 0.58 - h as f32 * 0.30 * crista(x, w, 1);
        serra_facetada(&mut base, &topo, [P8, P7, P6, P5], Some((P11, P9, h as f32 * 0.42)), Some(&mut ceu));
        let mut meio = Tela::new(w, h, TRANSP);
        let topo2 = |x: i32| h as f32 * 0.70 - h as f32 * 0.20 * crista(x + 400, w, 2);
        serra_facetada(&mut meio, &topo2, [P4, P3, P3, P2], None, None);
        // morros próximos com pinheiros e a cabana
        let mut perto = Tela::new(w, h, TRANSP);
        let mut r = Rng::new(44);
        let morro = |x: i32| h as f32 * 0.80 - h as f32 * 0.07 * (fbm1(x as f32 / w as f32 * 3.0, 6, 3) * 2.0) + (x as f32 / w as f32 - 0.3).powi(2) * 30.0;
        serra(&mut perto, P2, |x| morro(x) as i32);
        let mut x = 0.0;
        while x < w as f32 {
            if !(x > w as f32 * 0.24 && x < w as f32 * 0.38) {
                pinheiro(&mut perto, x as i32, morro(x as i32) as i32 + 2, r.entre(10.0, 26.0) as i32, P2);
            }
            x += r.entre(4.0, 11.0);
        }
        let (cx, cy) = ((w as f32 * 0.30) as i32, morro((w as f32 * 0.30) as i32) as i32 + 1);
        perto.ret(cx - 13, cy - 12, 26, 12, P1);
        for k in 0..9 {
            perto.ret(cx - 15 + k, cy - 13 - k, 30 - 2 * k, 1, P1);
        }
        perto.linha(cx - 15, cy - 13, cx - 6, cy - 22, P4);
        perto.linha(cx + 14, cy - 13, cx + 6, cy - 22, P4);
        perto.ret(cx + 6, cy - 26, 4, 8, P1);
        // morro da frente com o gato
        let mut frente = Tela::new(w, h, TRANSP);
        let (mx, my) = (w as f32 * 0.86, h as f32 * 0.95);
        for y in (h as f32 * 0.80) as i32..h {
            for x in 0..w {
                let dx = (x as f32 - mx) / (w as f32 * 0.24);
                let dy = (y as f32 - my) / (h as f32 * 0.13);
                if dx * dx + dy * dy <= 1.0 || y > (h as f32 * 0.97) as i32 {
                    frente.px(x, y, P0);
                }
            }
        }
        let topo_morro = (my - h as f32 * 0.13) as i32;
        let mut capim = Vec::new();
        for _ in 0..70 {
            let x = r.entre(mx - w as f32 * 0.22, mx + w as f32 * 0.22) as i32;
            let mut y = topo_morro;
            while y < h && frente.get(x, y) != P0 {
                y += 1;
            }
            capim.push((x, y, r.entre(2.0, 6.0) as i32));
        }
        let nuvens = (0..6).map(|_| [r.entre(0.0, w as f32), r.entre(h as f32 * 0.08, h as f32 * 0.34), r.entre(35.0, 80.0), r.entre(1.5, 4.0)]).collect();
        Montanhas {
            base,
            ceu,
            meio,
            perto,
            frente,
            est: estrelas(w, (h as f32 * 0.45) as i32, 130, 4),
            nuvens,
            fumaca: Vec::new(),
            chamine: (cx + 8, cy - 27),
            janela: (cx - 6, cy - 8),
            capim,
            neblina: [((h as f32 * 0.56) as i32, (h as f32 * 0.70) as i32), ((h as f32 * 0.68) as i32, (h as f32 * 0.80) as i32)],
            lua: luaxy,
            gato: Gato { x: mx as i32 - 4, base: topo_morro + 1, esc: 1.25, cauda_lado: 1.0, cores: GATO_ESCURO },
            cad: Cadente::new(21),
            r,
        }
    }
}
impl Cena for Montanhas {
    fn quadro(&mut self, t: f32, dt: f32, out: &mut Tela) {
        out.copiar(&self.base);
        let w = out.w;
        for &e in &self.est {
            if self.ceu[(e.1 * w + e.0) as usize] {
                let (lx, ly, lr) = self.lua;
                if (e.0 as f32 - lx).hypot(e.1 as f32 - ly) > lr * 2.5 {
                    desenhar_estrelas(out, &[e], t);
                }
            }
        }
        self.cad.passo(out, dt, out.h as f32 * 0.4);
        // nuvens finas passando (inclusive na frente da lua)
        let (lx, ly, lr) = self.lua;
        for n in &mut self.nuvens {
            n[0] += n[3] * dt;
            if n[0] - n[2] > w as f32 {
                n[0] = -n[2];
            }
            let (cx, cy, rx, ry) = (n[0], n[1], n[2], 5.0);
            for y in (cy - ry) as i32..=(cy + ry) as i32 {
                for x in (cx - rx) as i32..=(cx + rx) as i32 {
                    if x < 0 || x >= w || y < 0 || y >= out.h || !self.ceu[(y * w + x) as usize] {
                        continue;
                    }
                    let d = ((x as f32 - cx) / rx).powi(2) + ((y as f32 - cy) / ry).powi(2);
                    let f = (1.0 - d).max(0.0).sqrt() * (0.35 + 0.65 * ruido2(x as f32 * 0.07 + n[2], y as f32 * 0.35, 8));
                    if pont(x, y, f * 0.85) {
                        let perto_lua = (x as f32 - lx).hypot(y as f32 - ly) < lr * 3.0;
                        out.px(x, y, if perto_lua { P10 } else if f > 0.6 { P7 } else { P5 });
                    }
                }
            }
        }
        out.sobrepor(&self.meio);
        Floresta::nevoa(out, self.neblina[0].0, self.neblina[0].1, P6, 2.0, t, 11);
        out.sobrepor(&self.perto);
        Floresta::nevoa(out, self.neblina[1].0, self.neblina[1].1, P4, 3.0, t, 12);
        // janela acesa e fumaça da chaminé
        let (jx, jy) = self.janela;
        let osc = (t * 3.0).sin() * (t * 1.3).sin() > -0.6;
        out.ret(jx, jy, 4, 3, if osc { QUENTE2 } else { QUENTE1 });
        out.ret(jx + 7, jy, 4, 3, QUENTE1);
        if self.r.f() < dt * 2.5 {
            self.fumaca.push([self.chamine.0 as f32 + 1.0, self.chamine.1 as f32, 0.0]);
        }
        self.fumaca.retain_mut(|f| {
            f[2] += dt;
            f[1] -= dt * 6.0;
            f[0] += dt * (2.5 + f[2] * 1.5) + (t * 2.0 + f[2]).sin() * 0.05;
            f[2] < 6.0
        });
        for f in &self.fumaca {
            let raio = 1.0 + f[2] * 0.9;
            let forca = (1.0 - f[2] / 6.0) * 0.6;
            let ri = raio.ceil() as i32;
            for y in (f[1] as i32 - ri)..=(f[1] as i32 + ri) {
                for x in (f[0] as i32 - ri)..=(f[0] as i32 + ri) {
                    if (x as f32 - f[0]).hypot(y as f32 - f[1]) <= raio && pont(x, y, forca) {
                        out.px(x, y, P6);
                    }
                }
            }
        }
        out.sobrepor(&self.frente);
        for &(x, y, alt) in &self.capim {
            let vento = ((t * 1.3 + x as f32 * 0.15).sin() + 0.4 * (t * 0.5).sin()) * 0.6;
            for k in 1..=alt {
                let dx = (vento * k as f32 / alt as f32).round() as i32;
                out.px(x + dx, y - k, P2);
            }
        }
        self.gato.desenhar(out, t, true);
    }
}

// =====================================================================
// 5. lago com píer
// =====================================================================
struct Lago {
    base: Tela,
    frente: Tela,
    est: Vec<(i32, i32, f32, u8)>,
    hz: i32,
    lua: (f32, f32),
    lampiao: (i32, i32),
    ondas: Vec<[f32; 3]>,
    prox_peixe: f32,
    r: Rng,
    gato: Gato,
}
impl Lago {
    fn new(w: i32, h: i32) -> Self {
        let hz = (h as f32 * 0.55) as i32;
        let mut base = Tela::new(w, h, P0);
        base.degrade_v(0, hz, &[P0, P1, P2, P3, P4]);
        let luaxy = (w as f32 * 0.62, h as f32 * 0.20);
        lua(&mut base, luaxy.0, luaxy.1, h as f32 * 0.04);
        // margem distante com pinheiros
        let mut r = Rng::new(31);
        base.ret(0, hz - 3, w, 4, P2);
        let mut x = -4.0;
        while x < w as f32 {
            pinheiro(&mut base, x as i32, hz, r.entre(8.0, 22.0) as i32, P2);
            x += r.entre(3.0, 9.0);
        }
        // água
        base.degrade_v(hz + 1, h, &[P2, P1, P1, P0]);
        let mut frente = Tela::new(w, h, TRANSP);
        // píer: deck lateral + estacas
        let (dy, dx1) = ((h as f32 * 0.76) as i32, (w as f32 * 0.42) as i32);
        frente.ret(0, dy, dx1, 6, P5);
        frente.ret(0, dy, dx1, 1, P8);
        for k in (0..dx1).step_by(9) {
            frente.ret(k, dy + 1, 1, 5, P3);
        }
        for k in (6..dx1).step_by(34) {
            frente.ret(k, dy + 6, 4, h - dy - 6, P2);
            frente.ret(k, dy + 6, 1, h - dy - 6, P4);
        }
        // poste do lampião
        let (lx, ly) = ((w as f32 * 0.30) as i32, dy - 34);
        frente.ret(lx, ly, 2, 34, P3);
        frente.ret(lx - 2, ly - 6, 6, 6, P4);
        frente.ret(lx - 3, ly - 7, 8, 1, P6);
        Lago {
            base,
            frente,
            est: estrelas(w, hz - 30, 80, 6),
            hz,
            lua: luaxy,
            lampiao: (lx + 1, ly - 3),
            ondas: Vec::new(),
            prox_peixe: 4.0,
            r,
            gato: Gato { x: dx1 - 14, base: dy, esc: 1.25, cauda_lado: 1.0, cores: GATO_ESCURO },
        }
    }
}
impl Cena for Lago {
    fn quadro(&mut self, t: f32, dt: f32, out: &mut Tela) {
        out.copiar(&self.base);
        desenhar_estrelas(out, &self.est, t);
        let (w, h, hz) = (out.w, out.h, self.hz);
        // reflexo da lua: traços horizontais que tremem
        for y in (hz + 2)..h {
            let d = (y - hz) as f32;
            let meia = 3.0 + d * 0.32;
            let desl = (y as f32 * 0.8 + t * 2.2).sin() * (1.0 + d * 0.04);
            for x in (self.lua.0 - meia - 4.0) as i32..=(self.lua.0 + meia + 4.0) as i32 {
                let k = 1.0 - ((x as f32 - self.lua.0 - desl).abs() / meia);
                if k <= 0.0 {
                    continue;
                }
                let n = ruido2(x as f32 * 0.22 + (y % 2) as f32 * 7.0, y as f32 * 1.7 - t * 1.4, 2);
                let v = k * n;
                if v > 0.45 {
                    out.px(x, y, if v > 0.72 { P13 } else if v > 0.58 { P11 } else { P9 });
                } else if v > 0.32 && (y & 1) == 0 {
                    out.px(x, y, P6);
                }
            }
        }
        // estrelas refletidas piscando
        for &(sx, sy, f, _) in self.est.iter().take(30) {
            let ry = hz + (hz - sy) / 3 + 2;
            if ry < h && (t * 1.7 + f * 3.0).sin() > 0.6 {
                out.px(sx, ry, P6);
            }
        }
        // peixes: anéis que se abrem na água
        self.prox_peixe -= dt;
        if self.prox_peixe <= 0.0 {
            self.prox_peixe = self.r.entre(4.0, 10.0);
            self.ondas.push([self.r.entre(w as f32 * 0.45, w as f32 * 0.95), self.r.entre(hz as f32 + 12.0, h as f32 - 10.0), 0.0]);
        }
        self.ondas.retain_mut(|o| {
            o[2] += dt;
            o[2] < 3.0
        });
        for o in &self.ondas {
            let rx = 2.0 + o[2] * 7.0;
            let ry = rx * 0.28;
            let n = (rx * 6.0) as i32;
            for i in 0..n {
                let a = i as f32 / n as f32 * 6.283;
                if o[2] < 2.0 || i % 2 == 0 {
                    out.px((o[0] + a.cos() * rx) as i32, (o[1] + a.sin() * ry) as i32, if o[2] < 1.2 { P8 } else { P5 });
                }
            }
        }
        // lampião: brilho quente oscilando + reflexo
        let (lx, ly) = self.lampiao;
        let osc = 0.75 + 0.15 * (t * 7.0).sin() * (t * 2.3).sin();
        out.halo(lx as f32, ly as f32, 22.0, QUENTE1, 0.45 * osc);
        out.sobrepor(&self.frente);
        out.ret(lx - 1, ly - 2, 3, 4, if osc > 0.8 { 0xc9c39a } else { QUENTE2 });
        for y in (self.gato.base + 8)..h {
            let k = (y - self.gato.base) as f32;
            if (y & 1) == 0 && ruido2(y as f32 * 0.9, t * 1.5, 4) > 0.45 {
                let ox = ((y as f32 * 0.7 + t * 2.0).sin() * 2.0) as i32;
                out.ret(lx - 1 + ox, y, 3, 1, if k < 40.0 { QUENTE1 } else { P6 });
            }
        }
        self.gato.desenhar(out, t, true);
    }
}
