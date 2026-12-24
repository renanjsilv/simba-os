// Amplia a tela lógica (vizinho mais próximo) para o buffer XRGB8888, só nas linhas que mudaram.

use crate::pixel::{Tela, TRANSP};

pub struct Ampliador {
    pub esc: i32,
    ant: Vec<u32>,
}

/// Escala inteira para manter o "pixel" grande (~360 linhas lógicas, como os fundos do Simba).
pub fn escala_para(_sw: i32, sh: i32) -> i32 {
    ((sh as f32 / 360.0).round() as i32).max(1)
}

impl Ampliador {
    pub fn new(esc: i32) -> Self {
        Ampliador { esc, ant: Vec::new() }
    }
    pub fn esquecer(&mut self) {
        self.ant.clear();
    }
    /// Faixas (em pixels reais) diferentes do quadro mostrado, que passa a ser este.
    pub fn mudou(&self, t: &Tela, mostrado: &mut Vec<u32>, sh: i32) -> Vec<(i32, i32)> {
        if mostrado.len() != t.p.len() {
            *mostrado = t.p.clone();
            return vec![(0, sh)];
        }
        let w = t.w as usize;
        let mut faixas: Vec<(i32, i32)> = Vec::new();
        for ly in 0..t.h {
            let i = ly as usize * w;
            if mostrado[i..i + w] == t.p[i..i + w] {
                continue;
            }
            let (y0, y1) = (ly * self.esc, if ly + 1 == t.h { sh } else { ((ly + 1) * self.esc).min(sh) });
            match faixas.last_mut() {
                Some(f) if f.1 == y0 => f.1 = y1,
                _ => faixas.push((y0, y1)),
            }
        }
        mostrado.copy_from_slice(&t.p);
        faixas
    }
    /// Devolve faixas de linhas da tela (em pixels reais) que foram atualizadas.
    pub fn ampliar(&mut self, t: &Tela, buf: &mut [u8], stride: usize, sw: i32, sh: i32) -> Vec<(i32, i32)> {
        let e = self.esc;
        let todo = self.ant.len() != t.p.len();
        let mut faixas: Vec<(i32, i32)> = Vec::new();
        let mut linha = vec![0u8; (sw as usize) * 4];
        for ly in 0..t.h {
            let ini = (ly * t.w) as usize;
            let fim = ini + t.w as usize;
            if !todo && self.ant[ini..fim] == t.p[ini..fim] {
                continue;
            }
            for x in 0..sw {
                let lx = (x / e).min(t.w - 1);
                let mut c = t.p[ini + lx as usize];
                if c == TRANSP {
                    c = 0;
                }
                let o = x as usize * 4;
                linha[o] = (c & 0xff) as u8;
                linha[o + 1] = ((c >> 8) & 0xff) as u8;
                linha[o + 2] = ((c >> 16) & 0xff) as u8;
                linha[o + 3] = 255;
            }
            let y0 = ly * e;
            let y1 = ((ly + 1) * e).min(sh);
            for y in y0..y1 {
                let o = y as usize * stride;
                buf[o..o + sw as usize * 4].copy_from_slice(&linha);
            }
            match faixas.last_mut() {
                Some(f) if f.1 == y0 => f.1 = y1,
                _ => faixas.push((y0, y1)),
            }
        }
        // linhas reais além da última linha lógica (tela não divisível)
        if todo && t.h * e < sh {
            let src = ((t.h * e - 1) as usize) * stride;
            for y in t.h * e..sh {
                let (a, b) = buf.split_at_mut(y as usize * stride);
                b[..sw as usize * 4].copy_from_slice(&a[src..src + sw as usize * 4]);
            }
            faixas.push((t.h * e, sh));
        }
        if todo {
            self.ant = t.p.clone();
        } else {
            self.ant.copy_from_slice(&t.p);
        }
        faixas
    }
}
