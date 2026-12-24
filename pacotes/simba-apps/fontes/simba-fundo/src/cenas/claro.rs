// Cenas claras (tema branco): mesma linguagem pixel, paleta de cinzas quentes claros.

use super::{ss, Cena};
use crate::pixel::claro::*;
use crate::pixel::*;

/// Névoa clara pontilhada numa faixa de linhas.
fn nevoa(out: &mut Tela, y0: i32, y1: i32, c: Cor, vel: f32, t: f32, s: u32, forca: f32) {
    for y in y0.max(0)..y1.min(out.h) {
        let k = (y - y0) as f32 / (y1 - y0) as f32;
        let perfil = ss(0.0, 0.45, k) * ss(1.0, 0.55, k);
        for x in 0..out.w {
            let n = ruido2(x as f32 * 0.016 - t * vel * 0.02, y as f32 * 0.08 + s as f32, s);
            let f = perfil * ss(0.25, 0.75, n) * forca;
            if f > 0.02 && pont(x, y, f) {
                out.px(x, y, c);
            }
        }
    }
}

/// Pássaros em "v" batendo asas.
struct Aves(Vec<[f32; 4]>);
impl Aves {
    fn new(n: usize, w: f32, ymin: f32, ymax: f32, seed: u64) -> Self {
        let mut r = Rng::new(seed);
        Aves((0..n).map(|_| [r.entre(0.0, w), r.entre(ymin, ymax), r.entre(5.0, 10.0), r.entre(0.0, 6.28)]).collect())
    }
    fn passo(&mut self, out: &mut Tela, t: f32, dt: f32, c: Cor) {
        let w = out.w as f32;
        for a in &mut self.0 {
            a[0] += a[2] * dt;
            if a[0] > w + 10.0 {
                a[0] = -10.0 - (a[3] * 30.0);
            }
            let (x, y) = (a[0] as i32, (a[1] + (t * 0.5 + a[3]).sin() * 2.0) as i32);
            let cima = (t * 4.0 + a[3] * 3.0).sin() > 0.0;
            out.px(x, y, c);
            if cima {
                out.px(x - 1, y - 1, c);
                out.px(x + 1, y - 1, c);
                out.px(x - 2, y - 2, c);
                out.px(x + 2, y - 2, c);
            } else {
                out.px(x - 1, y, c);
                out.px(x + 1, y, c);
                out.px(x - 2, y + 1, c);
                out.px(x + 2, y + 1, c);
            }
        }
    }
}

// =====================================================================
// floresta clara com névoa
// =====================================================================
pub struct Floresta {
    ceu: Tela,
    camadas: Vec<Tela>,
    faixas: Vec<(i32, i32, Cor)>,
    frente: Tela,
    aves: Aves,
    gato: Gato,
}
impl Floresta {
    pub fn new(w: i32, h: i32) -> Self {
        let mut ceu = Tela::new(w, h, L3);
        ceu.degrade_v(0, (h as f32 * 0.6) as i32, &[L2, L1, L1, L2, L3]);
        let (sx, sy) = (w as f32 * 0.72, h as f32 * 0.20);
        ceu.halo(sx, sy, h as f32 * 0.30, L0, 0.9);
        ceu.disco(sx, sy, h as f32 * 0.04, L0);
        let mut r = Rng::new(61);
        let mut camadas = Vec::new();
        for (by, hmin, hmax, c, passo) in [(0.54, 18.0, 34.0, L5, 5.0), (0.64, 30.0, 52.0, L7, 7.0), (0.78, 45.0, 80.0, L9, 9.0), (0.97, 90.0, 150.0, L10, 24.0)] {
            let mut cam = Tela::new(w, h, TRANSP);
            let y = (h as f32 * by) as i32;
            cam.ret(0, y - 2, w, h - y + 2, c);
            let mut x = -8.0;
            while x < w as f32 + 8.0 {
                if by < 0.9 || x < w as f32 * 0.2 || x > w as f32 * 0.8 {
                    pinheiro(&mut cam, x as i32, y, r.entre(hmin, hmax) as i32, c);
                }
                x += r.entre(passo * 0.6, passo * 1.4);
            }
            camadas.push(cam);
        }
        let faixas = vec![
            ((h as f32 * 0.44) as i32, (h as f32 * 0.60) as i32, L2),
            ((h as f32 * 0.56) as i32, (h as f32 * 0.72) as i32, L3),
            ((h as f32 * 0.68) as i32, (h as f32 * 0.88) as i32, L5),
        ];
        let mut frente = Tela::new(w, h, TRANSP);
        let chao = (h as f32 * 0.90) as i32;
        frente.ret(0, chao, w, h - chao, L12);
        frente.ret(0, chao, w, 1, L10);
        let (tx, ty) = ((w as f32 * 0.10) as i32, chao - 7);
        frente.ret(tx, ty, 72, 7, L13);
        frente.ret(tx, ty, 72, 1, L11);
        frente.ret(tx - 3, ty, 4, 7, L11);
        Floresta {
            ceu,
            camadas,
            faixas,
            frente,
            aves: Aves::new(5, w as f32, h as f32 * 0.12, h as f32 * 0.35, 3),
            gato: Gato { x: tx + 40, base: ty, esc: 1.25, cauda_lado: 1.0, cores: GATO_CLARO },
        }
    }
}
impl Cena for Floresta {
    fn quadro(&mut self, t: f32, dt: f32, out: &mut Tela) {
        out.copiar(&self.ceu);
        self.aves.passo(out, t, dt, L9);
        for i in 0..self.camadas.len() {
            out.sobrepor(&self.camadas[i]);
            if let Some(&(y0, y1, c)) = self.faixas.get(i) {
                nevoa(out, y0, y1, c, 2.0 + i as f32, t, i as u32 + 3, 0.85);
            }
        }
        out.sobrepor(&self.frente);
        self.gato.desenhar(out, t, true);
    }
}

// =====================================================================
// neve
// =====================================================================
pub struct Neve {
    base: Tela,
    frente: Tela,
    flocos: Vec<[f32; 4]>,
    fumaca: Vec<[f32; 3]>,
    chamine: (i32, i32),
    janela: (i32, i32),
    r: Rng,
    gato: Gato,
}
fn pinheiro_neve(t: &mut Tela, x: i32, y: i32, alt: i32) {
    pinheiro(t, x, y, alt, L10);
    // neve no alto de cada camada
    let camadas = 4.max(alt / 7);
    for r in 0..alt {
        let k = r as f32 / alt as f32;
        let fase = (k * camadas as f32).fract();
        if fase < 0.3 {
            let larg = (k * alt as f32 * 0.32 * (0.62 + 0.38 * fase)).round() as i32;
            for dx in -larg..=larg {
                if pont(x + dx, y - alt + r, 0.8 - fase * 2.0) {
                    t.px(x + dx, y - alt + r, L1);
                }
            }
        }
    }
}
impl Neve {
    pub fn new(w: i32, h: i32) -> Self {
        let mut base = Tela::new(w, h, L6);
        base.degrade_v(0, (h as f32 * 0.6) as i32, &[L7, L6, L6, L5]);
        let mut r = Rng::new(71);
        // morros distantes
        serra(&mut base, L4, |x| (h as f32 * 0.55 - 30.0 * fbm1(x as f32 / w as f32 * 2.5, 3, 3)) as i32);
        let mut x = 0.0;
        while x < w as f32 {
            pinheiro(&mut base, x as i32, (h as f32 * 0.58 - 30.0 * fbm1(x / w as f32 * 2.5, 3, 3)) as i32 + 8, r.entre(8.0, 16.0) as i32, L6);
            x += r.entre(3.0, 9.0);
        }
        serra(&mut base, L2, |x| (h as f32 * 0.70 - 18.0 * fbm1(x as f32 / w as f32 * 2.0 + 5.0, 4, 3)) as i32);
        // casinha
        let (cx, cy) = ((w as f32 * 0.66) as i32, (h as f32 * 0.70 - 18.0 * fbm1(0.66 * 2.0 + 5.0, 4, 3)) as i32 + 2);
        base.ret(cx - 14, cy - 14, 28, 14, L9);
        for k in 0..10 {
            base.ret(cx - 17 + k, cy - 15 - k, 34 - 2 * k, 1, L1);
        }
        base.ret(cx - 17, cy - 15, 34, 1, L6);
        base.ret(cx + 7, cy - 28, 4, 9, L10);
        base.ret(cx + 6, cy - 29, 6, 1, L1);
        base.ret(cx - 3, cy - 8, 5, 8, L11);
        // pinheiros nevados à esquerda e à direita
        for &(px, alt) in &[(0.06, 70), (0.13, 54), (0.20, 40), (0.84, 48), (0.91, 66), (0.97, 58)] {
            let gx = (w as f32 * px) as i32;
            pinheiro_neve(&mut base, gx, (h as f32 * 0.72) as i32, alt);
        }
        // chão de neve com sombras suaves
        let mut frente = Tela::new(w, h, TRANSP);
        let chao = (h as f32 * 0.78) as i32;
        for y in chao..h {
            for x in 0..w {
                let n = ruido2(x as f32 * 0.03, y as f32 * 0.08, 5);
                let c = if pont(x, y, ss(0.55, 0.8, n) * 0.6) { L4 } else { L1 };
                frente.px(x, y, c);
            }
        }
        // cerca
        let cerca_y = chao + 4;
        for k in (0..w).step_by(18) {
            frente.ret(k, cerca_y - 22, 3, 24, L11);
            frente.ret(k, cerca_y - 23, 3, 1, L0);
        }
        frente.ret(0, cerca_y - 17, w, 2, L10);
        frente.ret(0, cerca_y - 9, w, 2, L10);
        frente.ret(0, cerca_y - 18, w, 1, L1);
        frente.ret(0, cerca_y - 10, w, 1, L1);
        let flocos = (0..260).map(|_| [r.entre(0.0, w as f32), r.entre(0.0, h as f32), r.f(), r.entre(0.0, 6.28)]).collect();
        Neve {
            base,
            frente,
            flocos,
            fumaca: Vec::new(),
            chamine: (cx + 8, cy - 30),
            janela: (cx + 2, cy - 10),
            r,
            gato: Gato { x: (w as f32 * 0.40) as i32, base: chao + 14, esc: 1.35, cauda_lado: 1.0, cores: GATO_CLARO },
        }
    }
}
impl Cena for Neve {
    fn quadro(&mut self, t: f32, dt: f32, out: &mut Tela) {
        out.copiar(&self.base);
        let (w, h) = (out.w as f32, out.h as f32);
        // janela acesa
        let (jx, jy) = self.janela;
        out.ret(jx, jy, 5, 4, 0xd8c9a4);
        out.ret(jx - 10, jy, 5, 4, 0xcfc4a8);
        // fumaça
        if self.r.f() < dt * 2.5 {
            self.fumaca.push([self.chamine.0 as f32, self.chamine.1 as f32, 0.0]);
        }
        self.fumaca.retain_mut(|f| {
            f[2] += dt;
            f[1] -= dt * 6.0;
            f[0] -= dt * (2.0 + f[2]);
            f[2] < 6.0
        });
        for f in &self.fumaca {
            let raio = 1.0 + f[2] * 0.9;
            let forca = (1.0 - f[2] / 6.0) * 0.6;
            let ri = raio.ceil() as i32;
            for y in (f[1] as i32 - ri)..=(f[1] as i32 + ri) {
                for x in (f[0] as i32 - ri)..=(f[0] as i32 + ri) {
                    if (x as f32 - f[0]).hypot(y as f32 - f[1]) <= raio && pont(x, y, forca) {
                        out.px(x, y, L3);
                    }
                }
            }
        }
        out.sobrepor(&self.frente);
        self.gato.desenhar(out, t, false);
        // flocos: longe (1 px, lentos) e perto (2 px)
        let vento = (t * 0.2).sin() * 6.0;
        for f in &mut self.flocos {
            let z = f[2];
            f[1] += (6.0 + z * 16.0) * dt;
            f[0] += (vento * (0.4 + z) + (t * 1.2 + f[3]).sin() * 3.0 * z) * dt;
            if f[1] > h {
                f[1] = -2.0;
            }
            f[0] = f[0].rem_euclid(w);
            let (x, y) = (f[0] as i32, f[1] as i32);
            if z > 0.75 {
                out.ret(x, y, 2, 2, L0);
            } else {
                out.px(x, y, if z > 0.4 { L0 } else { L2 });
            }
        }
    }
}

// =====================================================================
// manhã no mar
// =====================================================================
pub struct Mar {
    base: Tela,
    hz: i32,
    sol: (f32, f32),
    nuvens: Vec<[f32; 4]>,
    aves: Aves,
    gato: Gato,
}
impl Mar {
    pub fn new(w: i32, h: i32) -> Self {
        let hz = (h as f32 * 0.56) as i32;
        let mut base = Tela::new(w, h, L2);
        base.degrade_v(0, hz, &[L3, L2, L1, L1]);
        let sol = (w as f32 * 0.30, h as f32 * 0.32);
        base.halo(sol.0, sol.1, h as f32 * 0.32, L0, 0.9);
        base.disco(sol.0, sol.1, h as f32 * 0.045, L0);
        base.degrade_v(hz, h, &[L6, L6, L7, L7]);
        base.ret(0, hz, w, 1, L5);
        let mut r = Rng::new(81);
        let nuvens = (0..5).map(|_| [r.entre(0.0, w as f32), r.entre(h as f32 * 0.08, h as f32 * 0.4), r.entre(30.0, 70.0), r.entre(1.5, 3.5)]).collect();
        Mar {
            base,
            hz,
            sol,
            nuvens,
            aves: Aves::new(4, w as f32, h as f32 * 0.15, h as f32 * 0.4, 9),
            gato: Gato { x: (w as f32 * 0.58) as i32, base: (h as f32 * 0.93) as i32, esc: 1.35, cauda_lado: -1.0, cores: GATO_CLARO },
        }
    }
}
impl Cena for Mar {
    fn quadro(&mut self, t: f32, dt: f32, out: &mut Tela) {
        out.copiar(&self.base);
        let (w, h, hz) = (out.w, out.h, self.hz);
        for n in &mut self.nuvens {
            n[0] += n[3] * dt;
            if n[0] - n[2] > w as f32 {
                n[0] = -n[2];
            }
            for y in (n[1] - 6.0) as i32..=(n[1] + 6.0) as i32 {
                for x in (n[0] - n[2]) as i32..=(n[0] + n[2]) as i32 {
                    let d = ((x as f32 - n[0]) / n[2]).powi(2) + ((y as f32 - n[1]) / 6.0).powi(2);
                    let f = (1.0 - d).max(0.0).sqrt() * (0.4 + 0.6 * ruido2(x as f32 * 0.07, y as f32 * 0.3, 2));
                    if y < hz && pont(x, y, f * 0.8) {
                        out.px(x, y, if f > 0.55 { L0 } else { L4 });
                    }
                }
            }
        }
        // veleiro no horizonte
        let bx = ((t * 1.2) % (w as f32 + 60.0)) as i32 - 30;
        for k in 0..12 {
            out.ret(bx + 2, hz - 13 + k, k / 2 + 1, 1, L10);
        }
        out.ret(bx - 2, hz - 1, 12, 2, L12);
        // ondas: traços horizontais correndo, maiores perto
        for y in (hz + 1)..(h as f32 * 0.86) as i32 {
            let d = (y - hz) as f32 / (h - hz) as f32;
            let periodo = 10.0 + d * 40.0;
            let vel = 3.0 + d * 10.0;
            let fase = hash(y, 0, 3) * 100.0;
            for x in 0..w {
                let u = (x as f32 + t * vel * if y % 2 == 0 { 1.0 } else { -0.6 } + fase) / periodo;
                let tr = u.fract();
                let brilho_sol = (-((x as f32 - self.sol.0) / (8.0 + d * 60.0)).powi(2)).exp();
                if tr < 0.25 + 0.25 * d && ruido2(u.floor(), y as f32, 4) > 0.45 {
                    out.px(x, y, if brilho_sol > 0.4 { L0 } else if d > 0.5 { L5 } else { L4 });
                } else if brilho_sol > 0.5 && pont(x, y, brilho_sol * 0.5 * ruido2(x as f32 * 0.3, y as f32 - t * 2.0, 6)) {
                    out.px(x, y, L1);
                }
            }
        }
        // areia e espuma que vem e volta
        let praia = h as f32 * 0.86;
        for x in 0..w {
            let onda = (t * 0.55 + x as f32 * 0.012).sin() * 4.0 + (t * 0.31 + x as f32 * 0.03).sin() * 1.5;
            let borda = (praia + onda) as i32;
            for y in (praia - 6.0) as i32..h {
                if y < borda - 2 {
                    continue;
                }
                let c = if y < borda {
                    L0
                } else if y < borda + 3 {
                    L5
                } else if pont(x, y, 0.15 + 0.2 * ruido2(x as f32 * 0.2, y as f32 * 0.4, 7)) {
                    L5
                } else {
                    L3
                };
                out.px(x, y, c);
            }
        }
        self.aves.passo(out, t, dt, L10);
        self.gato.desenhar(out, t, false);
    }
}

// =====================================================================
// janela de dia
// =====================================================================
pub struct Janela {
    base: Tela,
    frente: Tela,
    vidro: (i32, i32, i32, i32),
    nuvens: Vec<[f32; 4]>,
    poeira: Vec<[f32; 3]>,
    aves: Aves,
    cortina: (i32, i32, i32),
    gato: Gato,
}
impl Janela {
    pub fn new(w: i32, h: i32) -> Self {
        let (x0, x1) = ((w as f32 * 0.30) as i32, (w as f32 * 0.72) as i32);
        let (y0, y1) = ((h as f32 * 0.10) as i32, (h as f32 * 0.70) as i32);
        let mut base = Tela::new(w, h, L3);
        // feixe de sol na parede (diagonal, pontilhado mais claro)
        for y in y1..h {
            for x in 0..w {
                let k = (y - y1) as f32;
                let (a, b) = (x0 as f32 + k * 0.9, x1 as f32 + k * 0.9);
                if x as f32 > a && (x as f32) < b && pont(x, y, 0.55 - k / h as f32) {
                    base.px(x, y, L1);
                }
            }
        }
        // céu lá fora
        let mut ceu = Tela::new(w, h, L1);
        ceu.degrade_v(y0, y1, &[L2, L1, L0]);
        for y in y0..y1 {
            for x in x0..x1 {
                base.p[(y * w + x) as usize] = ceu.p[(y * w + x) as usize];
            }
        }
        // telhados e árvores distantes
        let mut r = Rng::new(91);
        let mut x = x0;
        while x < x1 {
            let bw = r.entre(10.0, 24.0) as i32;
            let bh = r.entre(8.0, 30.0) as i32;
            base.ret(x, y1 - bh, bw - 1, bh, L5);
            x += bw;
        }
        let mut x = x0 as f32;
        while x < x1 as f32 {
            base.disco(x, y1 as f32 - 4.0, r.entre(4.0, 9.0), L6);
            x += r.entre(8.0, 20.0);
        }
        let mut frente = Tela::new(w, h, TRANSP);
        let esp = 5;
        frente.ret(x0 - esp, y0 - esp, x1 - x0 + 2 * esp, esp, L6);
        frente.ret(x0 - esp, y1, x1 - x0 + 2 * esp, esp, L6);
        frente.ret(x0 - esp, y0, esp, y1 - y0, L6);
        frente.ret(x1, y0, esp, y1 - y0, L6);
        frente.ret((x0 + x1) / 2 - 2, y0, 4, y1 - y0, L6);
        frente.ret(x0 - esp, y0 - esp, x1 - x0 + 2 * esp, 1, L7);
        // parapeito
        let py = y1 + esp - 1;
        frente.ret(x0 - 20, py, x1 - x0 + 40, 6, L5);
        frente.ret(x0 - 20, py, x1 - x0 + 40, 1, L0);
        frente.ret(x0 - 18, py + 6, x1 - x0 + 36, 2, L7);
        // vaso com planta
        let (vx, vy) = (x1 - 22, py);
        frente.ret(vx, vy - 12, 14, 12, L9);
        frente.ret(vx - 1, vy - 13, 16, 2, L10);
        // varão da cortina
        frente.ret(x0 - 34, y0 - 11, x1 - x0 + 68, 2, L10);
        let mut nv = Rng::new(5);
        let nuvens = (0..4).map(|_| [nv.entre(x0 as f32, x1 as f32), nv.entre(y0 as f32 + 8.0, y0 as f32 + 70.0), nv.entre(18.0, 40.0), nv.entre(1.0, 2.5)]).collect();
        let poeira = (0..40).map(|_| [r.entre(x0 as f32, x1 as f32 + 60.0), r.entre(y1 as f32, h as f32), r.entre(0.0, 6.28)]).collect();
        Janela {
            base,
            frente,
            vidro: (x0, y0, x1, y1),
            nuvens,
            poeira,
            aves: Aves::new(3, w as f32, y0 as f32 + 10.0, y0 as f32 + 80.0, 2),
            cortina: (x0 - 32, y0 - 9, y1 + 14),
            gato: Gato { x: (w as f32 * 0.44) as i32, base: py, esc: 2.1, cauda_lado: 1.0, cores: GATO_CLARO },
        }
    }
}
impl Cena for Janela {
    fn quadro(&mut self, t: f32, dt: f32, out: &mut Tela) {
        out.copiar(&self.base);
        let (x0, y0, x1, y1) = self.vidro;
        let dentro = |x: i32, y: i32| x >= x0 && x < x1 && y >= y0 && y < y1;
        for n in &mut self.nuvens {
            n[0] += n[3] * dt;
            if n[0] - n[2] > x1 as f32 {
                n[0] = x0 as f32 - n[2];
            }
            for y in (n[1] - 5.0) as i32..=(n[1] + 5.0) as i32 {
                for x in (n[0] - n[2]) as i32..=(n[0] + n[2]) as i32 {
                    let d = ((x as f32 - n[0]) / n[2]).powi(2) + ((y as f32 - n[1]) / 5.0).powi(2);
                    let f = (1.0 - d).max(0.0).sqrt() * (0.5 + 0.5 * ruido2(x as f32 * 0.1, y as f32 * 0.3, 2));
                    if dentro(x, y) && pont(x, y, f) && out.get(x, y) != L5 && out.get(x, y) != L6 {
                        out.px(x, y, if f > 0.5 { L4 } else { L3 });
                    }
                }
            }
        }
        // pássaros só dentro do vidro
        let mut tmp = Tela::new(out.w, out.h, TRANSP);
        self.aves.passo(&mut tmp, t, dt, L9);
        for y in y0..y1 {
            for x in x0..x1 {
                let c = tmp.get(x, y);
                if c != TRANSP {
                    out.px(x, y, c);
                }
            }
        }
        // poeira flutuando no raio de sol
        for p in &mut self.poeira {
            p[0] += (t * 0.3 + p[2]).sin() * 0.05;
            p[1] -= dt * 1.2;
            if p[1] < y1 as f32 {
                p[1] = out.h as f32;
            }
            let k = p[1] - y1 as f32;
            let (a, b) = (x0 as f32 + k * 0.9, x1 as f32 + k * 0.9);
            if p[0] > a && p[0] < b && (t * 1.5 + p[2] * 5.0).sin() > 0.0 {
                out.px(p[0] as i32, p[1] as i32, L7);
            }
        }
        out.sobrepor(&self.frente);
        // cortina balançando (dobras verticais, a barra mexe mais)
        let (cx, cy0, cy1) = self.cortina;
        let largura = 30;
        for y in cy0..cy1 {
            let k = (y - cy0) as f32 / (cy1 - cy0) as f32;
            let desl = ((t * 0.9).sin() * 2.5 + (t * 2.1 + y as f32 * 0.05).sin() * 1.2) * k * k;
            let larg_y = largura as f32 + k * 6.0;
            for i in 0..larg_y as i32 {
                let x = cx + i + desl.round() as i32;
                let dobra = ((i as f32 + desl * 0.5) * 0.55).sin();
                let c = if i == 0 || i == larg_y as i32 - 1 { L8 } else if dobra > 0.55 { L1 } else if dobra < -0.6 { L6 } else { L2 };
                out.px(x, y, c);
            }
        }
        // folhas da planta balançando de leve
        let (vx, vy) = (x1 - 15, y1 + 4 - 12);
        for f in 0..7 {
            let ang = -1.3 + f as f32 * 0.42 + (t * 1.1 + f as f32).sin() * 0.06;
            let len = 10.0 + (f % 3) as f32 * 4.0;
            for k in 0..len as i32 {
                let curva = k as f32 / len;
                let x = vx as f32 + ang.sin() * k as f32 + curva * curva * 3.0 * ang.signum();
                let y = vy as f32 - ang.cos() * k as f32;
                out.px(x as i32, y as i32, if k as f32 > len * 0.6 { L10 } else { L11 });
                if k > 3 && k % 3 == 0 {
                    out.px(x as i32 + 1, y as i32, L10);
                }
            }
        }
        self.gato.desenhar(out, t, false);
    }
}
