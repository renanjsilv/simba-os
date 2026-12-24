// Tela de pixel art em baixa resolução: paleta do Simba, pontilhado ordenado, formas e o gato.

pub type Cor = u32; // 0xRRGGBB; TRANSP = sem pixel
pub const TRANSP: Cor = 0xFF00_0000;

// Paleta tirada dos fundos pixel do Simba (32 cores, cinza-azulado).
pub mod pal {
    use super::Cor;
    pub const P0: Cor = 0x060709;
    pub const P1: Cor = 0x07080b;
    pub const P2: Cor = 0x0a0c10;
    pub const P3: Cor = 0x0e1116;
    pub const P4: Cor = 0x13171d;
    pub const P5: Cor = 0x1a1e25;
    pub const P6: Cor = 0x1d2129;
    pub const P7: Cor = 0x23262d;
    pub const P8: Cor = 0x2a2f38;
    pub const P9: Cor = 0x3a3c40;
    pub const P10: Cor = 0x5a5f68;
    pub const P11: Cor = 0x8a8f98;
    pub const P12: Cor = 0xbdbdb7;
    pub const P13: Cor = 0xd6d6d1;
    pub const P14: Cor = 0xecece8;
    pub const QUENTE1: Cor = 0x4d4a44;
    pub const QUENTE2: Cor = 0x8a8576;
    pub const VERMELHO: Cor = 0x7a3b3b;
    pub const GATO: Cor = 0x34363b;
    pub const GATO_ESC: Cor = 0x24262a;
    pub const GATO_BORDA: Cor = 0x6e737c;
    pub const GATO_LUZ: Cor = 0x9aa0a8;
}

// Paleta clara (fundo pixel-floresta / tema branco): cinzas quentes.
pub mod claro {
    use super::Cor;
    pub const L0: Cor = 0xfbfbf9;
    pub const L1: Cor = 0xf8f8f5;
    pub const L2: Cor = 0xf1f1ee;
    pub const L3: Cor = 0xe9e9e6;
    pub const L4: Cor = 0xe6e6e2;
    pub const L5: Cor = 0xe0e0dc;
    pub const L6: Cor = 0xc9c9c4;
    pub const L7: Cor = 0xb1b1ac;
    pub const L8: Cor = 0xa6a6a1;
    pub const L9: Cor = 0x93938e;
    pub const L10: Cor = 0x5d5d59;
    pub const L11: Cor = 0x4a4a46;
    pub const L12: Cor = 0x3d3d3a;
    pub const L13: Cor = 0x2a2a28;
    pub const GATO: Cor = 0x6a6a65;
    pub const GATO_ESC: Cor = 0x61615c;
}

/// Cores do gato: corpo, detalhes, contorno, contorno iluminado.
pub const GATO_ESCURO: [Cor; 4] = [pal::GATO, 0x2d2f34, pal::GATO_BORDA, pal::GATO_LUZ];
pub const GATO_CLARO: [Cor; 4] = [claro::GATO, claro::GATO_ESC, claro::L13, claro::L7];

const BAYER: [[f32; 4]; 4] = [
    [0.5 / 16.0, 8.5 / 16.0, 2.5 / 16.0, 10.5 / 16.0],
    [12.5 / 16.0, 4.5 / 16.0, 14.5 / 16.0, 6.5 / 16.0],
    [3.5 / 16.0, 11.5 / 16.0, 1.5 / 16.0, 9.5 / 16.0],
    [15.5 / 16.0, 7.5 / 16.0, 13.5 / 16.0, 5.5 / 16.0],
];

/// Pontilhado ordenado: true se o pixel (x,y) deve receber a cor "de cima" com fração f.
#[inline]
pub fn pont(x: i32, y: i32, f: f32) -> bool {
    f > BAYER[(y & 3) as usize][(x & 3) as usize]
}

#[derive(Clone)]
pub struct Tela {
    pub w: i32,
    pub h: i32,
    pub p: Vec<Cor>,
}

impl Tela {
    pub fn new(w: i32, h: i32, c: Cor) -> Self {
        Tela { w, h, p: vec![c; (w * h) as usize] }
    }
    #[inline]
    pub fn px(&mut self, x: i32, y: i32, c: Cor) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h && c != TRANSP {
            self.p[(y * self.w + x) as usize] = c;
        }
    }
    #[inline]
    pub fn get(&self, x: i32, y: i32) -> Cor {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            self.p[(y * self.w + x) as usize]
        } else {
            TRANSP
        }
    }
    pub fn ret(&mut self, x0: i32, y0: i32, w: i32, h: i32, c: Cor) {
        for y in y0.max(0)..(y0 + h).min(self.h) {
            for x in x0.max(0)..(x0 + w).min(self.w) {
                self.p[(y * self.w + x) as usize] = c;
            }
        }
    }
    /// Degradê vertical pontilhado entre várias cores (sem misturar: só cores da paleta).
    pub fn degrade_v(&mut self, y0: i32, y1: i32, cores: &[Cor]) {
        let n = cores.len() - 1;
        for y in y0.max(0)..y1.min(self.h) {
            let k = (y - y0) as f32 / (y1 - y0).max(1) as f32 * n as f32;
            let i = (k as usize).min(n - 1);
            let f = k - i as f32;
            for x in 0..self.w {
                let c = if pont(x, y, f) { cores[i + 1] } else { cores[i] };
                self.p[(y * self.w + x) as usize] = c;
            }
        }
    }
    /// Brilho circular pontilhado (halo da lua, luzes) misturando `c` por cima.
    pub fn halo(&mut self, cx: f32, cy: f32, r: f32, c: Cor, forca: f32) {
        let ri = r.ceil() as i32;
        for y in (cy as i32 - ri)..=(cy as i32 + ri) {
            for x in (cx as i32 - ri)..=(cx as i32 + ri) {
                let d = (((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt() / r).min(1.0);
                let f = (1.0 - d).powi(2) * forca;
                if f > 0.0 && pont(x, y, f) {
                    self.px(x, y, c);
                }
            }
        }
    }
    pub fn disco(&mut self, cx: f32, cy: f32, r: f32, c: Cor) {
        let ri = r.ceil() as i32 + 1;
        for y in (cy as i32 - ri)..=(cy as i32 + ri) {
            for x in (cx as i32 - ri)..=(cx as i32 + ri) {
                if (x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2) <= r * r {
                    self.px(x, y, c);
                }
            }
        }
    }
    pub fn linha(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: Cor) {
        let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
        let (sx, sy) = (if x0 < x1 { 1 } else { -1 }, if y0 < y1 { 1 } else { -1 });
        let (mut x, mut y, mut e) = (x0, y0, dx + dy);
        loop {
            self.px(x, y, c);
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * e;
            if e2 >= dy {
                e += dy;
                x += sx;
            }
            if e2 <= dx {
                e += dx;
                y += sy;
            }
        }
    }
    /// Copia outra tela por cima (pixels TRANSP são pulados).
    pub fn sobrepor(&mut self, o: &Tela) {
        for (d, &s) in self.p.iter_mut().zip(o.p.iter()) {
            if s != TRANSP {
                *d = s;
            }
        }
    }
    pub fn copiar(&mut self, o: &Tela) {
        self.p.copy_from_slice(&o.p);
    }
}

// ---------- ruído e aleatório ----------
#[inline]
pub fn hash(x: i32, y: i32, s: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x27d4eb2d) ^ (y as u32).wrapping_mul(0x165667b1) ^ s.wrapping_mul(0x9e3779b9);
    h = (h ^ (h >> 15)).wrapping_mul(0x85ebca6b);
    h = (h ^ (h >> 13)).wrapping_mul(0xc2b2ae35);
    h ^= h >> 16;
    (h & 0xffffff) as f32 / 16777215.0
}
pub fn ruido1(x: f32, s: u32) -> f32 {
    let i = x.floor();
    let f = x - i;
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash(i as i32, 0, s);
    let b = hash(i as i32 + 1, 0, s);
    a + (b - a) * u
}
pub fn ruido2(x: f32, y: f32, s: u32) -> f32 {
    let (xi, yi) = (x.floor(), y.floor());
    let (xf, yf) = (x - xi, y - yi);
    let (xi, yi) = (xi as i32, yi as i32);
    let u = xf * xf * (3.0 - 2.0 * xf);
    let v = yf * yf * (3.0 - 2.0 * yf);
    let a = hash(xi, yi, s);
    let b = hash(xi + 1, yi, s);
    let c = hash(xi, yi + 1, s);
    let d = hash(xi + 1, yi + 1, s);
    a + (b - a) * u + (c - a) * v + (a - b - c + d) * u * v
}
pub fn fbm1(x: f32, s: u32, oit: u32) -> f32 {
    let (mut a, mut f, mut t, mut n) = (0.5, 1.0, 0.0, 0.0);
    for i in 0..oit {
        t += a * ruido1(x * f, s + i);
        n += a;
        a *= 0.5;
        f *= 2.0;
    }
    t / n
}

pub struct Rng(u64);
impl Rng {
    pub fn new(s: u64) -> Self {
        Rng(s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) | 1)
    }
    pub fn u(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    pub fn f(&mut self) -> f32 {
        (self.u() >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn entre(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
}

// ---------- o gato (Simba de costas) ----------
pub struct Gato {
    pub x: i32,     // centro
    pub base: i32,  // linha onde está sentado
    pub esc: f32,   // escala (1,0 ≈ 26 px de altura)
    pub cauda_lado: f32, // 1 = cauda para a direita
    pub cores: [Cor; 4],
}

impl Gato {
    /// `t`: tempo; a cauda balança devagar e as orelhas mexem de vez em quando.
    pub fn desenhar(&self, tela: &mut Tela, t: f32, luz_dir: bool) {
        let e = self.esc;
        let balanco = (t * 1.1).sin() * 0.5 + (t * 0.37).sin() * 0.35;
        let orelha = if (t * 0.23).sin() > 0.985 || ((t + 3.0) * 0.31).sin() > 0.99 { 1.0 } else { 0.0 };
        let mask = |lx: f32, ly: f32| -> bool {
            // coordenadas locais em "unidades de gato" (y para cima negativo)
            let (lx, ly) = (lx / e, ly / e);
            let corpo = (lx / 8.2).powi(2) + ((ly + 8.0) / 9.0).powi(2) <= 1.0 && ly <= 0.0;
            let cab = (lx / 6.3).powi(2) + ((ly + 19.0) / 5.4).powi(2) <= 1.0;
            let tri = |ax: f32, ay: f32, bx: f32, by: f32, cx: f32, cy: f32| {
                let s = |px: f32, py: f32, qx: f32, qy: f32, rx: f32, ry: f32| (px - rx) * (qy - ry) - (qx - rx) * (py - ry);
                let d1 = s(lx, ly, ax, ay, bx, by);
                let d2 = s(lx, ly, bx, by, cx, cy);
                let d3 = s(lx, ly, cx, cy, ax, ay);
                !((d1 < 0.0 || d2 < 0.0 || d3 < 0.0) && (d1 > 0.0 || d2 > 0.0 || d3 > 0.0))
            };
            let o1 = tri(-6.2, -20.0, -1.5, -23.0, -6.0, -27.5);
            let o2 = tri(6.2, -20.0, 1.5, -23.0, 6.0 + orelha * 0.8, -27.5 + orelha);
            // cauda: curva saindo da base, balançando
            let mut cauda = false;
            for k in 0..14 {
                let s = k as f32 / 13.0;
                let ang = s * 2.2 + balanco * s;
                let cx = self.cauda_lado * (6.5 + 7.0 * ang.sin() * s.sqrt() + 2.0 * s);
                let cy = -1.0 - 9.0 * s * s + 1.5 * (1.0 - ang.cos());
                if (lx - cx).powi(2) + (ly - cy).powi(2) <= 1.7f32.powi(2) {
                    cauda = true;
                    break;
                }
            }
            corpo || cab || o1 || o2 || cauda
        };
        let (rw, rh) = ((20.0 * e) as i32, (30.0 * e) as i32);
        for ly in -rh..=1 {
            for lx in -rw..=rw {
                let (fx, fy) = (lx as f32 + 0.5, ly as f32 + 0.5);
                if !mask(fx, fy) {
                    continue;
                }
                let viz_fora = |dx: f32, dy: f32| !mask(fx + dx, fy + dy);
                let borda = viz_fora(1.0, 0.0) || viz_fora(-1.0, 0.0) || viz_fora(0.0, -1.0);
                let [c_corpo, c_det, c_borda, c_luz] = self.cores;
                let mut c = c_corpo;
                if borda {
                    let lado_luz = if luz_dir { viz_fora(1.0, 0.0) } else { viz_fora(-1.0, 0.0) };
                    c = if lado_luz || viz_fora(0.0, -1.0) && (if luz_dir { lx > 0 } else { lx < 0 }) { c_luz } else { c_borda };
                }
                // listras da cabeça e coleira
                let (ux, uy) = (fx / e, fy / e);
                if !borda && ((ux.abs() - 1.6).abs() < 0.35 / e.max(0.6) && uy > -22.5 && uy < -20.0) {
                    c = c_det;
                }
                if !borda && ((uy + 14.0 + 0.04 * ux * ux).abs() < 0.55 && ux.abs() < 5.5) {
                    c = c_det;
                }
                tela.px(self.x + lx, self.base + ly, c);
            }
        }
    }
}

// ---------- formas de cenário ----------
/// Pinheiro em camadas (pixel art), base em (x, y).
pub fn pinheiro(t: &mut Tela, x: i32, y: i32, alt: i32, c: Cor) {
    let camadas = 4.max(alt / 7);
    for r in 0..alt {
        let k = r as f32 / alt as f32; // 0 no topo
        let fase = (k * camadas as f32).fract();
        let larg = (k * alt as f32 * 0.32 * (0.62 + 0.38 * fase)).round() as i32;
        for dx in -larg..=larg {
            t.px(x + dx, y - alt + r, c);
        }
    }
    t.ret(x, y - 1, 1, 3, c);
}

/// Silhueta de serra a partir de uma função de altura; preenche até o fim da tela.
pub fn serra(t: &mut Tela, c: Cor, alt: impl Fn(i32) -> i32) {
    for x in 0..t.w {
        let y0 = alt(x).max(0);
        for y in y0..t.h {
            t.p[(y * t.w + x) as usize] = c;
        }
    }
}

/// Estrelas fixas: devolve lista (x, y, fase, brilho base).
pub fn estrelas(w: i32, ymax: i32, n: usize, seed: u64) -> Vec<(i32, i32, f32, u8)> {
    let mut r = Rng::new(seed);
    (0..n)
        .map(|_| (r.entre(0.0, w as f32) as i32, r.entre(0.0, ymax as f32) as i32, r.entre(0.0, 6.28), (r.f() * 3.0) as u8))
        .collect()
}
pub fn desenhar_estrelas(t: &mut Tela, est: &[(i32, i32, f32, u8)], tempo: f32) {
    for &(x, y, f, b) in est {
        let pisca = (tempo * (0.6 + f * 0.3) + f * 7.0).sin();
        let c = match (b, pisca > 0.7, pisca < -0.85) {
            (_, _, true) => continue,
            (2, true, _) => pal::P13,
            (2, _, _) | (1, true, _) => pal::P11,
            (1, _, _) | (0, true, _) => pal::P10,
            _ => pal::P9,
        };
        t.px(x, y, c);
    }
}

/// Lua com crateras e halo pontilhado.
pub fn lua(t: &mut Tela, cx: f32, cy: f32, r: f32) {
    t.halo(cx, cy, r * 4.5, pal::P5, 0.9);
    t.halo(cx, cy, r * 2.6, pal::P7, 0.8);
    t.disco(cx, cy, r, pal::P13);
    // crateras discretas
    t.disco(cx - r * 0.35, cy - r * 0.25, r * 0.22, pal::P12);
    t.disco(cx + r * 0.3, cy + r * 0.3, r * 0.17, pal::P12);
    t.disco(cx + r * 0.1, cy - r * 0.5, r * 0.12, pal::P12);
}
