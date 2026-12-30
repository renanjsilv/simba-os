// Desenha as capas do Explorador (Início, Galeria…) no traço dos fundos do Simba.
// Uso: capas <pasta de saída>   → <lugar>-<opção>-<claro|escuro>.png, 960×104, assunto à direita.
#![allow(dead_code)]
#[path = "../../../../simba-fundo/src/pixel.rs"]
mod pixel;
mod cenas;

use pixel::*;

pub const W: i32 = 960;
pub const H: i32 = 104;

/// Tons por contraste: 0 = fundo, 10 = mais forte.
pub struct Tom {
    pub escuro: bool,
    pub c: [Cor; 11],
    pub luz: Cor,
    pub luz2: Cor,
    pub papel: Cor,
    pub gato: [Cor; 4],
}

pub fn escuro() -> Tom {
    use pal::*;
    Tom { escuro: true, c: [P2, P3, P4, P5, P7, P8, P9, 0x4a4e56, P10, P11, P12], luz: 0xc9b98a, luz2: QUENTE2, papel: P12, gato: GATO_ESCURO }
}
pub fn claro() -> Tom {
    use pixel::claro::*;
    Tom { escuro: false, c: [L1, L2, L3, L5, L6, L7, L8, L9, 0x7a7a75, L10, L12], luz: 0xe2cf9c, luz2: 0xcfc4a8, papel: L0, gato: GATO_CLARO }
}

fn main() {
    let dir = std::env::args().nth(1).expect("pasta de saída");
    std::fs::create_dir_all(&dir).unwrap();
    for (nome, f) in cenas::CENAS {
        for tom in [claro(), escuro()] {
            let mut t = Tela::new(W, H, tom.c[0]);
            f(&mut t, &tom);
            let arq = format!("{dir}/{nome}-{}.png", if tom.escuro { "escuro" } else { "claro" });
            let mut e = png::Encoder::new(std::fs::File::create(arq).unwrap(), W as u32, H as u32);
            e.set_color(png::ColorType::Rgb);
            e.set_depth(png::BitDepth::Eight);
            let b: Vec<u8> = t.p.iter().flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8]).collect();
            e.write_header().unwrap().write_image_data(&b).unwrap();
        }
    }
}
