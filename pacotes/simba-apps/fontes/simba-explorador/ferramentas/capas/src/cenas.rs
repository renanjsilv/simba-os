use crate::pixel::*;
use crate::{H, Tom, W};

pub type Desenho = fn(&mut Tela, &Tom);
pub const CENAS: &[(&str, Desenho)] = &[
    ("inicio-a", inicio_a), ("inicio-b", inicio_b),
    ("galeria-a", galeria_a), ("galeria-b", galeria_b),
    ("computador-a", computador_a), ("computador-b", computador_b),
    ("remoto-a", remoto_a), ("remoto-b", remoto_b),
    ("nuvem-a", nuvem_a), ("nuvem-b", nuvem_b),
    ("rede-a", rede_a), ("rede-b", rede_b),
    ("lixeira-a", lixeira_a), ("lixeira-b", lixeira_b),
];

// ---------- peças ----------
fn ceu(t: &mut Tela, m: &Tom, semente: u64) {
    if m.escuro {
        t.degrade_v(0, H, &[m.c[0], m.c[0], m.c[1], m.c[2]]);
        desenhar_estrelas(t, &estrelas(W, 62, 90, semente), 1.0);
    } else {
        t.degrade_v(0, H, &[m.c[2], m.c[1], m.c[0], m.c[0]]);
    }
}
/// Lua no escuro, sol pálido no claro.
fn astro(t: &mut Tela, m: &Tom, x: i32, y: i32, r: f32) {
    if m.escuro {
        lua(t, x as f32, y as f32, r);
    } else {
        t.halo(x as f32, y as f32, r * 4.0, claro::L0, 0.9);
        t.disco(x as f32, y as f32, r + 1.0, m.c[3]);
        t.disco(x as f32, y as f32, r, claro::L0);
    }
}
fn morro(t: &mut Tela, c: Cor, base: f32, amp: f32, freq: f32, s: u32) {
    serra(t, c, |x| (base - amp * fbm1(x as f32 / W as f32 * freq, s, 3)) as i32);
}
fn gato(t: &mut Tela, m: &Tom, x: i32, base: i32, esc: f32, lado: f32) {
    Gato { x, base, esc, cauda_lado: lado, cores: m.gato }.desenhar(t, 1.0, lado > 0.0);
}
fn nuvem(t: &mut Tela, x: i32, y: i32, w: i32, alt: i32, topo: Cor, corpo: Cor, sombra: Cor, s: u32) {
    let den = |px: i32, py: i32| -> bool {
        if py > y { return false; }
        (0..7).any(|k| {
            let f = k as f32 / 6.0;
            let cx = x as f32 - w as f32 / 2.0 + f * w as f32;
            let r = alt as f32 * (0.35 + 0.65 * (f * 3.14).sin()) * (0.72 + 0.28 * hash(k, 1, s));
            (px as f32 - cx).powi(2) / 1.7 + (py as f32 - y as f32 + r * 0.25).powi(2) <= r * r
        })
    };
    for py in y - alt * 2..=y {
        for px in x - w..=x + w {
            if den(px, py) {
                let k = (y - py) as f32 / alt as f32;
                let c = if !den(px, py - 1) || !den(px, py - 2) { topo } else if pont(px, py, 0.75 - k * 1.3) { sombra } else { corpo };
                t.px(px, py, c);
            }
        }
    }
}
fn casa(t: &mut Tela, m: &Tom, x: i32, base: i32, w: i32, h: i32, parede: Cor, telha: Cor) {
    t.ret(x, base - h, w, h, parede);
    let alt = w / 3;
    for k in 0..alt {
        let r = k * (w / 2 + 3) / alt;
        t.ret(x + w / 2 - r, base - h - alt + k, 2 * r + 1, 1, telha);
    }
    let _ = m;
}
fn janela(t: &mut Tela, m: &Tom, x: i32, y: i32, w: i32, h: i32) {
    t.ret(x - 1, y - 1, w + 2, h + 2, m.c[8]);
    t.ret(x, y, w, h, m.luz);
    t.ret(x + w / 2, y, 1, h, m.c[8]);
    t.ret(x, y + h / 2, w, 1, m.c[8]);
}
fn copa(t: &mut Tela, x: i32, y: i32, r: i32, c: Cor, luz: Cor) {
    t.ret(x - 1, y, 3, r + 9, c);
    for (dx, dy, k) in [(0, 0, 1.0), (-r * 2 / 3, r / 4, 0.7), (r * 2 / 3, r / 5, 0.72), (r / 5, -r / 2, 0.7)] {
        let rr = r as f32 * k;
        t.halo((x + dx) as f32, (y + dy) as f32, 0.0, c, 0.0);
        t.disco((x + dx) as f32, (y + dy) as f32, rr, c);
        for a in 0..14 {
            if hash(a, dx, 9) > 0.35 {
                let (ax, ay) = (hash(a, dx, 3) * 2.0 - 1.0, -hash(a, dy, 4));
                t.px(x + dx + (ax * rr * 0.7) as i32, y + dy + (ay * rr * 0.7) as i32, luz);
            }
        }
    }
}
/// Fio com barriga entre dois pontos.
fn fio(t: &mut Tela, a: (i32, i32), b: (i32, i32), barriga: f32, c: Cor) {
    let n = (b.0 - a.0).abs().max(1);
    let mut ant = a;
    for k in 1..=n {
        let f = k as f32 / n as f32;
        let p = (a.0 + (b.0 - a.0) * k / n, (a.1 as f32 + (b.1 - a.1) as f32 * f + barriga * 4.0 * f * (1.0 - f)) as i32);
        t.linha(ant.0, ant.1, p.0, p.1, c);
        ant = p;
    }
}
fn moldura(t: &mut Tela, x: i32, y: i32, w: i32, h: i32, borda: Cor, dentro: Cor) {
    t.ret(x - 2, y - 2, w + 4, h + 4, borda);
    t.ret(x, y, w, h, dentro);
}
/// Mini paisagem dentro de um retângulo; `qual` escolhe o motivo.
fn quadro(t: &mut Tela, m: &Tom, x: i32, y: i32, w: i32, h: i32, qual: u32) {
    let mut q = Tela::new(w, h, m.c[2]);
    q.degrade_v(0, h, &[m.c[2], m.c[1]]);
    let (fw, fh) = (w as f32, h as f32);
    match qual {
        0 => { // montanhas e lua
            q.disco(fw * 0.72, fh * 0.28, fh * 0.13, m.papel);
            serra(&mut q, m.c[5], |i| (fh * 0.38 + ((i as f32 - fw * 0.36).abs() * 0.8)) as i32);
            serra(&mut q, m.c[7], |i| (fh * 0.58 + ((i as f32 - fw * 0.75).abs() * 0.6)) as i32);
        }
        1 => { // mar
            q.disco(fw * 0.4, fh * 0.5, fh * 0.17, m.papel);
            q.ret(0, h * 6 / 10, w, h, m.c[5]);
            for k in 0..h / 3 { q.ret((hash(k, 2, 5) * fw) as i32, h * 6 / 10 + 2 + k * 2, 6, 1, m.c[8]); }
        }
        2 => { // floresta
            for k in 0..w / 6 + 1 { pinheiro(&mut q, k * 6 + 2, h, (fh * (0.4 + 0.4 * hash(k, 7, 2))) as i32, if k % 2 == 0 { m.c[7] } else { m.c[5] }); }
        }
        _ => { // retrato do Simba
            gato(&mut q, m, w / 2, h + 3, fh / 27.0, 1.0);
        }
    }
    for j in 0..h { for i in 0..w { t.px(x + i, y + j, q.get(i, j)); } }
}
fn arcos(t: &mut Tela, x: i32, y: i32, dir: f32, raios: &[f32], c: Cor) {
    for &r in raios {
        for a in -60..=60 {
            let a = a as f32 / 60.0 * 0.75;
            t.px(x + (dir * r * a.cos()) as i32, y + (r * a.sin()) as i32, c);
        }
    }
}
fn cerca(t: &mut Tela, x0: i32, x1: i32, y: i32, c: Cor) {
    t.ret(x0, y - 8, x1 - x0, 1, c);
    t.ret(x0, y - 4, x1 - x0, 1, c);
    for x in (x0..x1).step_by(8) { t.ret(x, y - 11, 2, 12, c); }
}
fn agua(t: &mut Tela, m: &Tom, y0: i32) {
    t.degrade_v(y0, H, &[m.c[3], m.c[4]]);
    t.ret(0, y0, W, 1, m.c[5]);
    for y in y0 + 2..H {
        for k in 0..26 {
            if hash(k, y, 31) > 0.5 { t.ret((hash(k, y, 32) * W as f32) as i32, y, 3 + (y - y0) / 4, 1, if hash(k, y, 33) > 0.5 { m.c[6] } else { m.c[2] }); }
        }
    }
}

// ---------- Início ----------
fn inicio_a(t: &mut Tela, m: &Tom) {
    ceu(t, m, 5);
    astro(t, m, 905, 22, 9.0);
    morro(t, m.c[2], 78.0, 34.0, 5.0, 3);
    morro(t, m.c[3], 88.0, 26.0, 7.0, 8);
    for k in 0..60 { pinheiro(t, k * 16 + (hash(k, 1, 2) * 9.0) as i32, 88, 10 + (hash(k, 2, 2) * 14.0) as i32, m.c[4]); }
    t.ret(0, 87, W, H, m.c[5]);
    t.ret(0, 87, W, 1, m.c[6]);
    cerca(t, 640, 960, 91, m.c[7]);
    copa(t, 712, 62, 15, m.c[7], m.c[9]);
    copa(t, 930, 68, 12, m.c[7], m.c[9]);
    // a casa, com chaminé e fumaça
    t.ret(826, 24, 8, 16, m.c[8]);
    t.ret(824, 23, 12, 2, m.c[9]);
    for k in 0..6 { t.halo(833.0 + k as f32 * 6.0, 19.0 - k as f32 * 3.0, 3.0 + k as f32, m.c[6], 1.4 - k as f32 * 0.15); }
    t.ret(760, 56, 100, 32, m.c[4]);
    for k in 0..20 { t.ret(781 - k * 6 / 5, 37 + k, 59 + k * 12 / 5, 1, if k % 5 == 4 { m.c[7] } else { m.c[8] }); }
    t.ret(780, 36, 61, 1, m.c[9]);
    t.ret(757, 56, 107, 2, m.c[9]);
    janela(t, m, 772, 65, 14, 12);
    janela(t, m, 832, 65, 14, 12);
    t.ret(803, 64, 14, 24, m.c[9]);
    t.ret(805, 66, 10, 22, m.c[7]);
    t.px(812, 77, m.luz);
    t.halo(810.0, 90.0, 16.0, m.luz2, 0.5);
    gato(t, m, 797, 36, 1.1, -1.0);
}
fn inicio_b(t: &mut Tela, m: &Tom) {
    // sala: janela larga, almofada, planta e caneca
    t.ret(0, 0, W, H, m.c[1]);
    let (x0, x1, y1) = (650, 910, 80);
    let mut fora = Tela::new(W, H, m.c[0]);
    ceu(&mut fora, m, 8);
    astro(&mut fora, m, 855, 24, 9.0);
    morro(&mut fora, m.c[3], 78.0, 26.0, 6.0, 4);
    morro(&mut fora, m.c[4], 92.0, 28.0, 8.0, 12);
    for k in 0..40 { pinheiro(&mut fora, 640 + k * 8, 84, 8 + (hash(k, 4, 4) * 16.0) as i32, m.c[5]); }
    for y in 6..y1 { for x in x0..x1 { t.px(x, y, fora.get(x, y)); } }
    for x in [x0 - 4, 736, 824, x1] { t.ret(x, 2, 4, y1 - 2, m.c[6]); t.ret(x, 2, 1, y1 - 2, m.c[8]); }
    t.ret(x0 - 4, 2, x1 - x0 + 8, 4, m.c[6]);
    t.ret(x0 - 18, y1, x1 - x0 + 36, 6, m.c[7]);
    t.ret(x0 - 18, y1, x1 - x0 + 36, 1, m.c[9]);
    // cortinas
    for (a, b) in [(626, 660), (902, 936)] {
        for x in a..b { t.ret(x, 0, 1, 94, if (x - a) % 8 < 3 { m.c[4] } else if (x - a) % 8 == 3 { m.c[6] } else { m.c[3] }); }
    }
    // almofada e gato
    t.ret(762, 75, 46, 5, m.c[8]);
    t.ret(765, 74, 40, 1, m.c[9]);
    gato(t, m, 785, 75, 1.55, 1.0);
    // vaso
    t.ret(686, 69, 13, 11, m.c[8]);
    t.ret(684, 68, 17, 3, m.c[9]);
    for (dx, dy) in [(-13, -12), (-9, -19), (-3, -24), (3, -23), (9, -18), (13, -11)] { for k in 0..3 { t.linha(691 + k, 68, 692 + dx, 68 + dy, if k == 1 { m.c[8] } else { m.c[9] }); } }
    // caneca com vapor
    t.ret(846, 70, 10, 10, m.c[9]);
    t.ret(856, 72, 3, 1, m.c[9]); t.ret(858, 72, 1, 5, m.c[9]); t.ret(856, 76, 3, 1, m.c[9]);
    for k in 0..9 { t.px(850 + ((k as f32 * 0.9).sin() * 1.8) as i32, 67 - k, m.c[7]); }
}

// ---------- Galeria ----------
fn galeria_a(t: &mut Tela, m: &Tom) {
    t.ret(0, 0, W, H, m.c[1]);
    // focos de luz sobre cada quadro
    let q = [(612, 22, 40, 30, 2), (672, 14, 64, 44, 0), (756, 20, 34, 38, 3), (810, 14, 66, 44, 1), (896, 22, 40, 30, 2)];
    for &(x, y, w, h, _) in &q {
        for j in 0..70 {
            let l = w / 4 + j / 2;
            for i in -l..=l { if pont(x + w / 2 + i, j, 0.42 * (1.0 - j as f32 / 80.0)) { t.px(x + w / 2 + i, j, if m.escuro { m.c[4] } else { claro::L0 }); } }
        }
        t.ret(x + w / 2 - 4, 0, 8, 3, m.c[9]);
        moldura(t, x, y, w, h, m.c[8], m.c[2]);
    }
    for &(x, y, w, h, k) in &q { quadro(t, m, x, y, w, h, k); }
    // rodapé e piso com reflexo
    t.ret(0, 82, W, H, m.c[3]);
    t.ret(0, 80, W, 2, m.c[6]);
    for &(x, _, w, _, _) in &q { t.halo((x + w / 2) as f32, 92.0, 24.0, if m.escuro { m.c[5] } else { claro::L1 }, 0.7); }
    // banco e gato apreciando
    t.ret(752, 90, 84, 4, m.c[9]);
    t.ret(758, 94, 3, 9, m.c[8]); t.ret(827, 94, 3, 9, m.c[8]);
    gato(t, m, 800, 90, 1.15, 1.0);
    // corda de museu
    for x in [640, 700, 880, 940] { t.ret(x, 78, 2, 20, m.c[8]); t.ret(x - 1, 77, 4, 2, m.c[9]); t.ret(x - 3, 97, 8, 2, m.c[8]); }
    fio(t, (641, 80), (701, 80), 8.0, m.c[7]);
    fio(t, (881, 80), (941, 80), 8.0, m.c[7]);
}
fn galeria_b(t: &mut Tela, m: &Tom) {
    ceu(t, m, 15);
    morro(t, m.c[2], 86.0, 34.0, 5.0, 23);
    morro(t, m.c[3], 96.0, 26.0, 6.0, 27);
    t.ret(0, 95, W, H, m.c[5]);
    t.ret(0, 95, W, 1, m.c[7]);
    // varal de fotos com luzinhas
    for x in [604, 938] { t.ret(x, 6, 4, 90, m.c[8]); t.ret(x, 6, 1, 90, m.c[9]); t.ret(x - 5, 10, 14, 2, m.c[8]); }
    let y = |x: i32| { let f = (x - 606) as f32 / 332.0; (12.0 + 14.0 * 4.0 * f * (1.0 - f)) as i32 };
    fio(t, (606, 12), (940, 12), 14.0, m.c[9]);
    for (k, x) in [626, 676, 728, 784, 836, 888].into_iter().enumerate() {
        let (w, h) = if k % 2 == 0 { (32, 26) } else { (36, 30) };
        let yy = y(x + w / 2) + 3;
        t.ret(x - 4, yy - 1, w + 8, h + 12, m.c[8]);
        t.ret(x - 3, yy, w + 6, h + 10, m.papel);
        quadro(t, m, x, yy + 3, w, h - 2, [0, 2, 1, 3, 0, 1][k]);
        t.ret(x + w / 2 - 1, yy - 4, 3, 7, m.c[10]);
    }
    for x in [616, 666, 720, 774, 828, 880, 930] { let yy = y(x) + 2; t.halo(x as f32, yy as f32 + 1.0, 7.0, m.luz2, 0.9); t.ret(x - 1, yy, 2, 3, m.luz); }
    gato(t, m, 760, 98, 0.95, -1.0);
}

// ---------- Este Computador ----------
fn computador_a(t: &mut Tela, m: &Tom) {
    t.ret(0, 0, W, H, m.c[1]);
    let mesa = 84;
    // luz da luminária na parede
    t.halo(690.0, 52.0, 74.0, if m.escuro { m.c[4] } else { claro::L0 }, 1.0);
    // prateleira com livros
    t.ret(860, 34, 84, 3, m.c[7]);
    let mut x = 864;
    for k in 0..11 { let (w, h) = (4 + (hash(k, 1, 6) * 4.0) as i32, 14 + (hash(k, 2, 6) * 11.0) as i32); t.ret(x, 34 - h, w, h, m.c[5 + (k % 4) as usize]); t.ret(x + 1, 34 - h + 3, w - 2, 1, m.c[3]); x += w + 1; }
    // mesa
    t.ret(580, mesa, W, 5, m.c[8]);
    t.ret(580, mesa, W, 1, m.c[9]);
    t.ret(580, mesa + 5, W, H, m.c[3]);
    // monitor de tubo com o Simba na tela
    t.ret(752, 18, 86, 58, m.c[7]);
    t.ret(752, 18, 86, 1, m.c[9]); t.ret(752, 18, 1, 58, m.c[9]);
    t.ret(759, 24, 72, 43, m.c[10]);
    let tela = if m.escuro { m.c[1] } else { claro::L12 };
    t.ret(761, 26, 68, 39, tela);
    let txt = if m.escuro { m.c[8] } else { claro::L7 };
    for (k, w) in [22, 14, 28, 10, 19].into_iter().enumerate() { t.ret(766, 32 + k as i32 * 6, w, 2, txt); }
    t.ret(766, 62, 4, 2, m.luz);
    // carinha do gato na tela
    let g = if m.escuro { m.c[9] } else { claro::L5 };
    t.disco(812.0, 48.0, 9.0, g);
    for k in 0..8 { t.ret(803, 34 + k, k * 3 / 4 + 1, 1, g); t.ret(821 - k * 3 / 4, 34 + k, k * 3 / 4 + 1, 1, g); }
    t.ret(807, 46, 2, 3, tela); t.ret(815, 46, 2, 3, tela); t.ret(811, 51, 2, 1, tela);
    t.ret(828, 71, 4, 2, m.luz);
    t.ret(780, 76, 30, 4, m.c[8]); t.ret(770, 80, 50, 4, m.c[7]);
    // teclado e mouse
    t.ret(752, 86, 62, 6, m.c[6]);
    for k in 0..14 { t.ret(755 + k * 4, 87, 3, 1, m.c[9]); t.ret(755 + k * 4, 89, 3, 1, m.c[9]); }
    // gabinete com disquete
    t.ret(866, 46, 30, 38, m.c[6]); t.ret(866, 46, 30, 1, m.c[9]);
    t.ret(870, 51, 22, 3, m.c[9]); t.ret(870, 57, 22, 3, m.c[9]); t.ret(888, 78, 3, 2, m.luz);
    for k in 0..4 { t.ret(871, 65 + k * 3, 12, 1, m.c[8]); }
    // luminária
    t.ret(672, 81, 22, 3, m.c[9]); t.linha(683, 81, 672, 56, m.c[9]); t.linha(684, 81, 673, 56, m.c[9]); t.linha(672, 56, 690, 38, m.c[9]);
    for k in 0..9 { t.ret(689 - k / 2, 36 + k, 5 + k, 1, m.c[9]); }
    t.ret(687, 45, 9, 2, m.luz);
    gato(t, m, 722, mesa, 1.45, -1.0);
    t.ret(916, 72, 10, 12, m.c[9]); t.ret(926, 75, 3, 5, m.c[9]);
}
fn computador_b(t: &mut Tela, m: &Tom) {
    ceu(t, m, 25);
    astro(t, m, 912, 20, 8.0);
    let base = 86;
    // cidade feita de peças: chips, pentes de memória, discos e coolers
    for k in 0..50 { let h = 12 + (hash(k, 3, 7) * 34.0) as i32; let x = 560 + k * 9; t.ret(x, base - h, 8, h, m.c[3]); if k % 3 == 0 { t.ret(x + 3, base - h - 5, 1, 5, m.c[3]); } }
    let led = |t: &mut Tela, x: i32, y: i32, k: i32| t.ret(x, y, 2, 1, if hash(k, x, 9) > 0.45 { m.luz } else { m.c[8] });
    // pentes de memória
    for i in 0..3 {
        let (x, h) = (622 + i * 17, 46 + i * 6);
        t.ret(x, base - h, 13, h, m.c[5]); t.ret(x, base - h, 13, 1, m.c[8]);
        for j in 0..(h - 8) / 11 { t.ret(x + 3, base - h + 4 + j * 11, 7, 8, m.c[8]); }
        for j in 0..6 { t.px(x + 1 + j * 2, base - 2, m.luz2); }
    }
    // disco rígido aberto
    t.ret(686, base - 48, 48, 48, m.c[6]); t.ret(686, base - 48, 48, 1, m.c[9]);
    t.disco(709.0, (base - 25) as f32, 18.0, m.c[9]); t.disco(709.0, (base - 25) as f32, 16.0, m.c[4]); t.disco(709.0, (base - 25) as f32, 11.0, m.c[5]); t.disco(709.0, (base - 25) as f32, 4.0, m.c[9]);
    t.linha(729, base - 6, 714, base - 22, m.c[10]); t.linha(730, base - 6, 715, base - 22, m.c[10]);
    // processador-torre com pinos
    t.ret(752, base - 34, 54, 34, m.c[7]); t.ret(752, base - 34, 54, 1, m.c[9]);
    t.ret(761, base - 27, 36, 20, m.c[5]); t.ret(761, base - 27, 36, 1, m.c[9]);
    for k in 0..9 { t.ret(755 + k * 6, base - 38, 2, 4, m.c[8]); }
    // torre com janelas-led
    t.ret(822, base - 62, 30, 62, m.c[5]); t.ret(822, base - 62, 30, 1, m.c[8]);
    for j in 0..9 { t.ret(825, base - 58 + j * 6, 24, 4, m.c[7]); led(t, 844, base - 57 + j * 6, j); led(t, 840, base - 57 + j * 6, j + 20); }
    // cooler
    t.ret(866, base - 40, 42, 40, m.c[6]); t.ret(866, base - 40, 42, 1, m.c[8]);
    t.disco(887.0, (base - 20) as f32, 17.0, m.c[3]);
    for a in 0..7 { let a = a as f32 * 0.898; for r in 4..16 { let b = a + r as f32 * 0.05; for w in 0..3 { t.px((887.0 + (b + w as f32 * 0.09).cos() * r as f32) as i32, base - 20 + ((b + w as f32 * 0.09).sin() * r as f32) as i32, m.c[8]); } } }
    t.disco(887.0, (base - 20) as f32, 4.0, m.c[9]);
    for i in 0..2 { t.ret(922 + i * 16, base - 30, 11, 30, m.c[7]); t.ret(922 + i * 16, base - 30, 11, 2, m.c[9]); }
    // trilhas da placa como ruas
    t.ret(0, base, W, H, m.c[2]); t.ret(0, base, W, 1, m.c[8]);
    for k in 0..34 {
        let x = 500 + k * 14; let y = base + 4 + (k % 4) * 4;
        t.ret(x, y, 22, 1, m.c[6]); t.linha(x + 22, y, x + 26, y + 4, m.c[6]);
        if k % 3 == 0 { t.ret(x - 1, y - 1, 3, 3, m.c[8]); }
    }
    gato(t, m, 779, base - 38, 1.0, 1.0);
}

// ---------- Simba Remoto ----------
fn remoto_a(t: &mut Tela, m: &Tom) {
    ceu(t, m, 35);
    // dois morros com casinhas, um vale entre eles e o sinal passando
    morro(t, m.c[2], 92.0, 26.0, 6.0, 44);
    serra(t, m.c[5], |x| { let a = ((x - 668) as f32 / 78.0).powi(2); let b = ((x - 898) as f32 / 74.0).powi(2); (66.0 + 40.0 * a.min(b).min(1.0)) as i32 });
    for (x, lado) in [(640, 1), (890, -1)] {
        casa(t, m, x, 67, 34, 18, m.c[4], m.c[8]);
        janela(t, m, x + 13, 54, 9, 8);
        // antena
        let ax = if lado > 0 { x + 30 } else { x + 4 };
        t.ret(ax, 26, 1, 20, m.c[9]); t.linha(ax - 4, 30, ax + 4, 26, m.c[9]); t.disco(ax as f32 + 0.5, 25.0, 1.6, m.luz);
        arcos(t, ax, 25, lado as f32, &[9.0, 15.0, 21.0], m.c[8]);
    }
    // caminho do sinal: pontos em arco
    for k in 0..=24 { let f = k as f32 / 24.0; let x = 698.0 + f * 168.0; let y = 24.0 - 14.0 * 4.0 * f * (1.0 - f) + 0.0; t.ret(x as i32, y as i32 + 1, 2, 2, if k % 6 == 3 { m.luz } else { m.c[7] }); }
    pinheiro(t, 616, 82, 24, m.c[7]); pinheiro(t, 604, 92, 20, m.c[7]); pinheiro(t, 944, 80, 26, m.c[7]); pinheiro(t, 955, 90, 22, m.c[7]);
    gato(t, m, 697, 71, 1.0, -1.0);
    gato(t, m, 868, 73, 1.0, 1.0);
    // rio no vale
    for y in 94..H { let l = 6 + (y - 94) * 3; t.ret(783 - l, y, 2 * l, 1, m.c[3]); if y % 3 == 0 { t.ret(783 - l / 2, y, l / 2, 1, m.c[7]); } }
}
fn remoto_b(t: &mut Tela, m: &Tom) {
    ceu(t, m, 45);
    let hz = 74;
    agua(t, m, hz);
    // facho do farol até o barco
    let (lx, ly) = (886, 22);
    for x in 560..lx { let d = (lx - x) as f32; let c = ly as f32 + d * 0.13; let a = 3.0 + d * 0.075; for y in 0..hz { let k = 1.0 - ((y as f32 - c) / a).abs(); if k > 0.0 && pont(x, y, k * (0.95 - d / 420.0)) { t.px(x, y, if m.escuro { m.c[5] } else { 0xefe6cc }); } } }
    // ilha e farol
    serra(t, m.c[6], |x| if x > 826 { 90 - ((1.0 - ((x - 896) as f32 / 70.0).powi(2)).max(0.0).sqrt() * 18.0) as i32 } else { H });
    for y in 30..76 { let l = 7 + (y - 30) / 8; t.ret(lx - l, y, 2 * l + 1, 1, if (y - 30) / 9 % 2 == 0 { m.papel } else { m.c[8] }); t.px(lx - l, y, m.c[9]); t.px(lx + l, y, m.c[9]); }
    t.ret(lx - 10, 28, 21, 2, m.c[9]); t.ret(lx - 6, 17, 13, 11, m.luz); t.ret(lx - 6, 17, 1, 11, m.c[9]); t.ret(lx + 6, 17, 1, 11, m.c[9]);
    for k in 0..6 { t.ret(lx - k - 2, 11 + k, 2 * k + 5, 1, m.c[9]); }
    t.halo(lx as f32, 22.0, 20.0, m.luz2, 0.6);
    casa(t, m, 908, 76, 26, 12, m.c[4], m.c[8]); janela(t, m, 917, 66, 7, 6);
    // barco com o gato
    for k in 0..9 { t.ret(668 + k, 80 + k, 66 - 2 * k, 1, if k == 0 { m.c[10] } else { m.c[8] }); }
    t.ret(716, 34, 2, 46, m.c[9]);
    for k in 0..36 { t.ret(719, 36 + k, k * 2 / 5 + 1, 1, m.papel); t.px(719 + k * 2 / 5 + 1, 36 + k, m.c[8]); }
    t.ret(719, 72, 16, 1, m.c[8]);
    gato(t, m, 696, 80, 1.1, -1.0);
    for k in 0..5 { t.ret(664 - k * 2, 90 + k * 2, 74, 1, m.c[7]); }
}

// ---------- Nuvem ----------
fn nuvem_a(t: &mut Tela, m: &Tom) {
    ceu(t, m, 55);
    astro(t, m, 890, 24, 10.0);
    let (a, b, c) = if m.escuro { (m.c[8], m.c[5], m.c[4]) } else { (m.c[7], claro::L0, m.c[3]) };
    let (la, lb, lc) = if m.escuro { (m.c[5], m.c[3], m.c[2]) } else { (m.c[4], m.c[0], m.c[2]) };
    nuvem(t, 640, 40, 56, 11, la, lb, lc, 2);
    nuvem(t, 720, 26, 38, 8, la, lb, lc, 7);
    nuvem(t, 940, 58, 60, 13, la, lb, lc, 9);
    for k in 0..12 { nuvem(t, 520 + k * 44, 106, 60, 14 + (hash(k, 1, 5) * 8.0) as i32, la, lb, lc, k as u32); }
    // caixas guardadas na nuvem (o pé fica dentro dela)
    let cx = |t: &mut Tela, x: i32, y: i32, w: i32, h: i32| { t.ret(x, y - h, w, h, m.c[7]); t.ret(x, y - h, w, 1, m.c[9]); t.ret(x + w / 2 - 1, y - h, 3, h, m.c[9]); };
    cx(t, 806, 63, 17, 18); cx(t, 826, 68, 14, 17); cx(t, 809, 45, 12, 9);
    nuvem(t, 790, 84, 130, 27, a, b, c, 4);
    gato(t, m, 778, 61, 1.3, -1.0);
    // escadinha de corda descendo
    for y in 84..H { t.px(752, y, m.c[8]); t.px(760, y, m.c[8]); if y % 5 == 0 { t.ret(752, y, 9, 1, m.c[8]); } }
}
fn nuvem_b(t: &mut Tela, m: &Tom) {
    ceu(t, m, 65);
    let (la, lb, lc) = if m.escuro { (m.c[6], m.c[4], m.c[3]) } else { (m.c[5], claro::L0, m.c[3]) };
    serra(t, m.c[3], |x| 104 - (46.0 - ((x - 690) as f32).abs() * 0.55).max(38.0 - ((x - 915) as f32).abs() * 0.6).max(0.0) as i32);
    nuvem(t, 640, 52, 60, 12, la, lb, lc, 3);
    nuvem(t, 930, 36, 56, 11, la, lb, lc, 6);
    // balão listrado; o cesto leva o gato
    let (bx, by) = (800, 34);
    for y in 0..70 { for x in bx - 34..=bx + 34 {
        let (fx, fy) = ((x - bx) as f32, (y - by) as f32);
        let r = if fy < 0.0 { 32.0 } else { 32.0 * (1.0 - (fy / 34.0).powi(2) * 0.72) };
        if fy.abs() > 34.0 || fx.abs() > r || (fy < 0.0 && fx * fx + fy * fy > 1024.0) { continue; }
        let g = (fx / r).asin() * 3.4;
        let c = if (g + 10.5).floor() as i32 % 2 == 0 { m.c[8] } else { m.papel };
        let c = if fx / r > 0.6 && pont(x, y, 0.5) { m.c[7] } else { c };
        t.px(x, y, if fx.abs() > r - 1.2 { m.c[9] } else { c });
    } }
    t.linha(bx - 9, 68, bx - 11, 84, m.c[9]); t.linha(bx + 9, 68, bx + 11, 84, m.c[9]);
    gato(t, m, bx, 90, 0.8, 1.0);
    t.ret(bx - 12, 84, 25, 13, m.c[8]); t.ret(bx - 13, 83, 27, 2, m.c[10]);
    for k in 0..4 { t.ret(bx - 11, 87 + k * 3, 23, 1, m.c[6]); }
    for k in 0..11 { nuvem(t, 540 + k * 46, 108, 56, 11 + (hash(k, 3, 5) * 8.0) as i32, la, lb, lc, 20 + k as u32); }
}

// ---------- Rede ----------
fn poste(t: &mut Tela, m: &Tom, x: i32, topo: i32, base: i32) {
    t.ret(x, topo, 3, base - topo, m.c[8]); t.ret(x, topo, 1, base - topo, m.c[9]);
    for dy in [4, 11] { t.ret(x - 9, topo + dy, 21, 2, m.c[8]); for dx in [-8, -3, 5, 10] { t.ret(x + dx, topo + dy - 2, 1, 2, m.c[10]); } }
}
fn rede_a(t: &mut Tela, m: &Tom) {
    ceu(t, m, 75);
    astro(t, m, 720, 24, 8.0);
    morro(t, m.c[2], 90.0, 30.0, 6.0, 53);
    morro(t, m.c[3], 98.0, 22.0, 9.0, 57);
    t.ret(0, 92, W, H, m.c[5]); t.ret(0, 92, W, 1, m.c[7]);
    for (x, w, h) in [(612, 34, 18), (700, 42, 24), (836, 38, 20), (906, 36, 26)] { casa(t, m, x, 93, w, h, m.c[4], m.c[7]); janela(t, m, x + 7, 93 - h + 5, 8, 7); janela(t, m, x + w - 15, 93 - h + 5, 8, 7); }
    let p = [(560, 24), (672, 16), (790, 10), (888, 16), (985, 22)];
    for &(x, y) in &p { poste(t, m, x, y, 93); }
    for w in p.windows(2) { for (dx, dy) in [(-3, 2), (5, 9)] { fio(t, (w[0].0 + dx, w[0].1 + dy), (w[1].0 + dx, w[1].1 + dy), 9.0, m.c[8]); } }
    for (x, y) in [(624, 31), (630, 31), (724, 24), (730, 24), (737, 24), (838, 24)] { t.ret(x, y - 3, 3, 3, m.c[10]); t.px(x + 3, y - 3, m.c[10]); t.px(x - 1, y - 1, m.c[10]); }
    cerca(t, 748, 832, 97, m.c[8]);
    gato(t, m, 816, 88, 1.0, 1.0);
}
fn rede_b(t: &mut Tela, m: &Tom) {
    ceu(t, m, 85);
    astro(t, m, 852, 18, 8.0);
    morro(t, m.c[2], 78.0, 20.0, 6.0, 63);
    agua(t, m, 76);
    // ilhas ligadas por pontes em arco
    let ilhas = [(616, 24), (708, 28), (806, 32), (906, 28)];
    for w in ilhas.windows(2) {
        let (a, b) = (w[0].0 + w[0].1 - 6, w[1].0 - w[1].1 + 6);
        let n = b - a;
        for k in 0..=n { let f = k as f32 / n as f32; let y = 78 - (11.0 * 4.0 * f * (1.0 - f)) as i32; t.ret(a + k, y, 1, 3, m.c[9]); if k % 5 == 0 { t.ret(a + k, y - 6, 1, 6, m.c[8]); } t.px(a + k, y - 6, m.c[8]); }
    }
    for (i, &(x, r)) in ilhas.iter().enumerate() {
        for k in 0..12 { let l = ((1.0 - (k as f32 / 12.0).powi(2)).sqrt() * r as f32) as i32; t.ret(x - l, 80 + k, 2 * l, 1, if k == 0 { m.c[8] } else { m.c[6] }); t.ret(x - l, 80 - k / 4, 2 * l, 1, m.c[6]); }
        t.ret(x - r - 4, 93, 2 * r + 8, 1, m.c[2]);
        match i {
            0 => { casa(t, m, x - 12, 79, 24, 14, m.c[4], m.c[8]); janela(t, m, x - 4, 69, 7, 6); }
            1 => { copa(t, x - 10, 54, 11, m.c[7], m.c[9]); casa(t, m, x, 79, 22, 16, m.c[4], m.c[8]); janela(t, m, x + 7, 67, 7, 6); }
            2 => { t.ret(x + 14, 30, 2, 50, m.c[9]); t.linha(x + 6, 79, x + 14, 40, m.c[8]); t.linha(x + 23, 79, x + 15, 40, m.c[8]); t.halo(x as f32 + 15.0, 29.0, 7.0, m.luz2, 1.0); t.ret(x + 14, 28, 2, 2, m.luz); arcos(t, x + 15, 29, 1.0, &[9.0, 14.0], m.c[8]); arcos(t, x + 15, 29, -1.0, &[9.0, 14.0], m.c[8]); }
            _ => { casa(t, m, x - 18, 79, 28, 20, m.c[4], m.c[8]); janela(t, m, x - 8, 65, 8, 7); pinheiro(t, x + 18, 80, 26, m.c[7]); }
        }
    }
    gato(t, m, 792, 79, 1.05, -1.0);
}

// ---------- Lixeira ----------
fn papel_bola(t: &mut Tela, m: &Tom, x: i32, y: i32, r: f32) {
    t.disco(x as f32, y as f32, r + 1.0, m.c[8]);
    t.disco(x as f32, y as f32, r, m.papel);
    t.linha(x - 2, y - 1, x + 1, y + 1, m.c[6]); t.px(x + 1, y - 2, m.c[6]);
}
fn lata(t: &mut Tela, m: &Tom, x: i32, base: i32, w: i32, h: i32, tampa: bool) {
    t.ret(x, base - h, w, h, m.c[7]);
    for k in (3..w - 1).step_by(5) { t.ret(x + k, base - h + 3, 1, h - 5, m.c[5]); t.ret(x + k + 1, base - h + 3, 1, h - 5, m.c[8]); }
    t.ret(x - 1, base - h, w + 2, 2, m.c[9]); t.ret(x - 1, base - 2, w + 2, 2, m.c[8]);
    if tampa { t.ret(x - 3, base - h - 4, w + 6, 3, m.c[9]); t.ret(x - 1, base - h - 6, w + 2, 2, m.c[8]); t.ret(x + w / 2 - 4, base - h - 9, 8, 1, m.c[9]); t.ret(x + w / 2 - 4, base - h - 9, 1, 3, m.c[9]); t.ret(x + w / 2 + 3, base - h - 9, 1, 3, m.c[9]); }
}
fn lixeira_a(t: &mut Tela, m: &Tom) {
    // beco: muro de tijolos, poste de luz, latas
    ceu(t, m, 95);
    for k in 0..30 { let h = 40 + (hash(k, 8, 3) * 44.0) as i32; t.ret(480 + k * 17, H - h - 6, 16, h, m.c[2]); if hash(k, 9, 3) > 0.5 { t.ret(486 + k * 17, H - h + 2, 2, 3, m.luz2); } }
    let muro = 42;
    for y in muro..92 { for x in 600..W { let f = (y - muro) / 5; let j = (y - muro) % 5 == 4 || (x + (f % 2) * 6) % 12 == 0; t.px(x, y, if j { m.c[3] } else if hash((x + (f % 2) * 6) / 12, f, 4) > 0.8 { m.c[5] } else { m.c[4] }); } }
    t.ret(597, muro - 3, W, 3, m.c[7]); t.ret(597, muro - 3, W, 1, m.c[8]);
    t.ret(0, 92, W, H, m.c[3]); t.ret(0, 92, W, 1, m.c[6]);
    // luz do poste
    for y in 14..92 { let l = 6 + (y - 14) * 3 / 5; for x in 706 - l..=706 + l { if pont(x, y, 0.38 - (y - 14) as f32 / 330.0) { t.px(x, y, if m.escuro { pal::QUENTE1 } else { 0xefe6cc }); } } }
    t.ret(680, 10, 3, 84, m.c[9]); t.ret(680, 10, 28, 2, m.c[9]); t.ret(700, 11, 13, 3, m.c[9]); t.ret(702, 14, 9, 2, m.luz);
    lata(t, m, 752, 94, 32, 34, true);
    lata(t, m, 796, 94, 28, 28, false);
    for (x, y) in [(802, 64), (810, 62), (818, 65), (807, 58), (815, 57)] { papel_bola(t, m, x, y, 3.5); }
    for (x, y) in [(740, 93), (834, 92), (846, 94), (720, 95)] { papel_bola(t, m, x, y, 3.0); }
    // caixa de papelão
    t.ret(872, 72, 38, 22, m.c[7]); t.ret(872, 72, 38, 1, m.c[9]); t.ret(888, 72, 6, 22, m.c[8]); t.linha(872, 72, 862, 78, m.c[9]); t.linha(910, 72, 920, 78, m.c[9]);
    gato(t, m, 768, 52, 1.15, -1.0);
}
fn lixeira_b(t: &mut Tela, m: &Tom) {
    // papéis ao vento caindo no cesto
    t.ret(0, 0, W, H, m.c[1]);
    t.halo(800.0, 60.0, 130.0, if m.escuro { m.c[3] } else { claro::L0 }, 0.9);
    t.ret(0, 88, W, H, m.c[3]); t.ret(0, 88, W, 1, m.c[6]);
    // trajetória
    for k in 0..46 { let f = k as f32 / 45.0; if k % 2 == 0 { t.px(596 + (f * 196.0) as i32, (58.0 - 50.0 * (f * 2.6).sin() * f.sqrt() + 14.0 * f) as i32, m.c[6]); } }
    let folha = |t: &mut Tela, x: i32, y: i32, inc: i32| { for j in 0..20 { let dx = j * inc / 10; t.ret(x + dx - 1, y + j, 17, 1, m.c[8]); if j > 0 && j < 19 { t.ret(x + dx, y + j, 15, 1, m.papel); if j % 4 == 2 { t.ret(x + dx + 3, y + j, if j > 13 { 5 } else { 9 }, 1, m.c[7]); } } } };
    folha(t, 628, 44, 5); folha(t, 672, 21, -6); folha(t, 738, 15, 4); folha(t, 880, 32, -5);
    // avião de papel
    for k in 0..11 { t.ret(842 + k, 16 + k / 2, 30 - k * 5 / 2, 1, m.papel); }
    for (a, b, c, d) in [(842, 16, 872, 16), (842, 16, 853, 22), (853, 22, 872, 16), (853, 22, 855, 28), (855, 28, 861, 20)] { t.linha(a, b, c, d, m.c[9]); }
    // cesto aramado
    for y in 48..94i32 { let l = 27 - (y - 48) / 6; for x in (800 - l)..=(800i32 + l) { let d = (x + y).rem_euclid(7) == 0 || (x - y).rem_euclid(7) == 0; t.px(x, y, if (x - 800).abs() >= l - 1 { m.c[9] } else if d { m.c[8] } else { m.c[4] }); } }
    for (x, y) in [(784, 46), (793, 43), (803, 45), (813, 46), (798, 38), (808, 39)] { papel_bola(t, m, x, y, 5.0); }
    t.ret(771, 48, 59, 3, m.c[9]); t.ret(780, 93, 41, 2, m.c[9]);
    papel_bola(t, m, 852, 91, 4.0); papel_bola(t, m, 764, 92, 4.0); papel_bola(t, m, 700, 93, 4.0);
    gato(t, m, 724, 92, 1.5, -1.0);
}
