//! Grupos: várias janelas no mesmo lugar, uma visível por vez, com abas em cima.
//! Só a janela da frente tem lugar de verdade; as outras ficam com `atras` ligado e
//! recebem o lugar dela quando a aba é escolhida.

use crate::{desenho::{por, Cursores, Elem}, estado::Simba, geometria::*, janelas::{Jan, Mon}};
use ab_glyph::{point, Font, FontRef, ScaleFont};
use serde_json::Value;
use smithay::{
    backend::{allocator::Fourcc, renderer::{element::{memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement}, Kind}, gles::GlesRenderer}},
    utils::{Physical, Point, Transform},
};
use std::collections::HashMap;

/// Altura das abas.
pub const ALTURA_ABAS: i32 = 22;

impl Simba {
    pub fn membros(&self, id: u64) -> &[u64] {
        self.jans.get(&id).and_then(|j| self.grupos.get(&j.grupo?)).map_or(&[], Vec::as_slice)
    }
    fn marcar(&mut self, id: u64, grupo: Option<u64>, atras: bool) {
        let Some(j) = self.jans.get_mut(&id) else { return };
        let fora = j.externa();
        (j.grupo, j.atras) = (grupo, atras);
        if !j.cheia { j.geo = conteudo(fora, j.alt_barra()) }
        if j.mapeada { self.aplicar(id, None) }
        self.lista_mudou(id);
    }

    /// SUPER+G: começa um grupo com a janela, ou desfaz o que ela tem.
    fn agrupar(&mut self, id: u64) {
        if self.e_android(id) || !self.jans[&id].mapeada { return }
        match self.jans[&id].grupo {
            Some(g) => {
                for i in self.grupos.remove(&g).unwrap_or_default() {
                    if i != id { self.copiar_lugar(id, i) }
                    self.marcar(i, None, false);
                }
                self.focar(Some(id));
            }
            None => { self.grupos.insert(id, vec![id]); self.marcar(id, Some(id), false) }
        }
    }

    pub fn entrar_no_grupo(&mut self, id: u64, g: u64) {
        if self.e_android(id) || self.jans[&id].grupo == Some(g) || !self.grupos.contains_key(&g) { return }
        self.sair_do_grupo(id);
        let frente = self.grupos[&g].iter().copied().find(|i| !self.jans[i].atras);
        let l = self.grupos.get_mut(&g).unwrap();
        // logo depois da aba que está na frente
        let onde = frente.and_then(|f| l.iter().position(|i| *i == f)).map_or(l.len(), |p| p + 1);
        l.insert(onde, id);
        self.marcar(id, Some(g), frente.is_some());
        for i in self.grupos[&g].clone() { self.lista_mudou(i) }
    }

    /// Tira a janela do grupo dela; se era a da frente, a vizinha assume o lugar.
    pub fn sair_do_grupo(&mut self, id: u64) {
        let Some(g) = self.jans.get(&id).and_then(|j| j.grupo) else { return };
        let l = self.grupos.get_mut(&g).unwrap();
        let p = l.iter().position(|i| *i == id).unwrap_or(0);
        l.retain(|i| *i != id);
        let vizinha = l.get(p.min(l.len().saturating_sub(1))).copied();
        if l.is_empty() { self.grupos.remove(&g); }
        if !self.jans[&id].atras {
            if let Some(v) = vizinha {
                self.copiar_lugar(id, v);
                self.marcar(v, Some(g), false);
                self.por_abaixo(v, id);
            }
        } else if let Some(f) = self.grupos.get(&g).and_then(|l| l.iter().copied().find(|i| !self.jans[i].atras)) { self.copiar_lugar(f, id) }
        self.marcar(id, None, false);
    }

    /// `para` passa a ocupar o mesmo lugar de `de`.
    fn copiar_lugar(&mut self, de: u64, para: u64) {
        let j = &self.jans[&de];
        let (fora, modo, solta, area, min) = (j.externa(), j.modo, j.solta, j.area.clone(), j.minimizada);
        let (fora, cheia) = if j.cheia { (j.solta.unwrap_or(fora), true) } else { (fora, false) };
        let Some(j) = self.jans.get_mut(&para) else { return };
        (j.modo, j.solta, j.area, j.minimizada, j.anim) = (modo, solta, area, min, None);
        j.geo = conteudo(fora, j.alt_barra());
        j.cheia = false;
        if cheia { self.jans.get_mut(&de).unwrap().cheia = false }
    }
    fn por_abaixo(&mut self, id: u64, de: u64) {
        self.ordem.retain(|i| *i != id);
        let p = self.ordem.iter().position(|i| *i == de).unwrap_or(self.ordem.len());
        self.ordem.insert(p, id);
    }

    /// A aba `id` vem para a frente. Quem chama cuida do foco.
    pub fn trazer_aba(&mut self, id: u64) {
        let Some(frente) = self.membros(id).iter().copied().find(|i| !self.jans[i].atras).filter(|f| *f != id) else { return };
        let g = self.jans[&id].grupo;
        self.copiar_lugar(frente, id);
        self.marcar(id, g, false);
        self.marcar(frente, g, true);
        self.jans.get_mut(&frente).unwrap().anim = None;
    }

    pub fn acao_de_grupo(&mut self, acao: &str, id: u64, campo: Option<&Value>) {
        let l = self.membros(id).to_vec();
        let p = l.iter().position(|i| *i == id).unwrap_or(0);
        let n = l.len();
        let vai = match acao {
            "toggle" => return self.agrupar(id),
            "next" if n > 1 => l[(p + 1) % n],
            "prev" if n > 1 => l[(p + n - 1) % n],
            "active" => match campo.and_then(Value::as_f64).and_then(|k| l.get((k as usize).checked_sub(1)?)) { Some(i) => *i, None => return },
            _ => return,
        };
        self.trazer(vai);
    }

    /// Para o grupo do lado pedido; se a vizinha não tem grupo, os dois começam um.
    pub fn juntar(&mut self, id: u64, lado: &str) {
        let outra = |s: &Self, i: &u64| *i != id && s.visivel(&s.jans[i]) && !s.e_android(*i) && s.jans[i].area == s.jans[&id].area;
        // maximizadas ficam uma sobre a outra: sem vizinha no lado, vale a de baixo
        let v = self.vizinha(id, lado).filter(|i| outra(self, i))
            .or_else(|| self.ordem.iter().rev().copied().find(|i| outra(self, i) && self.jans[i].modo == Modo::Max && self.jans[&id].modo == Modo::Max));
        let Some(v) = v else { return };
        if self.e_android(id) { return }
        if self.jans[&v].grupo.is_none() { self.agrupar(v) }
        if let Some(g) = self.jans[&v].grupo { self.entrar_no_grupo(id, g); self.trazer(id) }
    }

    /// Caixa da aba `k` de `n`, nas coordenadas da área de trabalho.
    fn caixa_da_aba(e: Ret, k: usize, n: usize) -> Ret {
        let x = |k: usize| (e.size.w as i64 * k as i64 / n.max(1) as i64) as i32;
        ret(e.loc.x + x(k), e.loc.y, x(k + 1) - x(k), ALTURA_ABAS)
    }
    pub fn aba_em(&self, id: u64, x: f64) -> Option<u64> {
        let (l, e) = (self.membros(id), self.jans[&id].externa());
        (0..l.len()).find(|k| { let c = Self::caixa_da_aba(e, *k, l.len()); x >= c.loc.x as f64 && x < (c.loc.x + c.size.w) as f64 }).map(|k| l[k])
    }

    /// As abas da janela da frente. `e` é a caixa dela, já com a animação.
    pub fn abas(&self, r: &mut GlesRenderer, m: &Mon, j: &Jan, e: Ret, alfa: f32, def: Option<(Point<i32, Physical>, f64, f64)>, v: &mut Vec<Elem>) {
        let (l, t) = (self.membros(j.id), &self.tema);
        let esc = m.output.current_scale().fractional_scale();
        let mistura = |k: f32| -> [f32; 4] { let c: [f32; 3] = std::array::from_fn(|i| t.fundo[i] + (t.frente[i] - t.fundo[i]) * k); [c[0], c[1], c[2], alfa] };
        for (k, id) in l.iter().enumerate().take(80) {
            let (c, frente) = (Self::caixa_da_aba(e, k, l.len()), *id == j.id);
            let [a, b, d] = t.frente;
            let tinta = [a, b, d, alfa * if frente { 1.0 } else { 0.6 }];
            let titulo = self.jans.get(id).map(|x| if x.titulo.is_empty() { &x.classe } else { &x.titulo }).map_or("", String::as_str);
            let (larg, alt) = (((c.size.w - 16) as f64 * esc) as i32, (c.size.h as f64 * esc).round() as i32);
            if larg > 12 {
                if let Some(buf) = self.cursores.titulo(titulo, larg, alt, 12.0 * esc as f32, tinta) {
                    let p = (c.loc + Point::from((8, 0)) - m.tela().loc).to_f64().to_physical(esc).to_i32_round::<i32>();
                    let pontos = ((larg as f64 / esc).round() as i32, (alt as f64 / esc).round() as i32);
                    if let Ok(x) = MemoryRenderBufferRenderElement::from_buffer(r, p.to_f64(), &buf, None, None, Some(pontos.into()), Kind::Unspecified) { por(v, [x], def) }
                }
            }
            if frente && l.len() > 1 {
                let [a, b, d] = t.realce;
                por(v, [self.cursores.cor(j.id, 11 + 2 * k as u8, ret(c.loc.x, c.loc.y + c.size.h - 2, c.size.w, 2), m, [a, b, d, alfa])], def);
            }
            por(v, [self.cursores.cor(j.id, 10 + 2 * k as u8, c, m, mistura(if frente { 0.14 } else { 0.04 }))], def);
        }
    }
}

/// Títulos já desenhados, e a fonte (só aberta quando existe o primeiro grupo).
#[derive(Default)]
pub struct Letreiro { fonte: Option<Option<FontRef<'static>>>, prontos: HashMap<(String, i32, i32, [u8; 4]), MemoryRenderBuffer> }

impl Cursores {
    fn titulo(&self, s: &str, larg: i32, alt: i32, px: f32, cor: [f32; 4]) -> Option<MemoryRenderBuffer> {
        let mut l = self.letreiro.borrow_mut();
        let cor = cor.map(|v| (v * 255.0).round() as u8);
        let chave = (s.to_string(), larg, alt, cor);
        if let Some(b) = l.prontos.get(&chave) { return Some(b.clone()) }
        let f = l.fonte.get_or_insert_with(abrir_fonte).clone()?;
        let px = escrever(&f, s, larg, alt, px, cor);
        let b = MemoryRenderBuffer::from_slice(&px, Fourcc::Abgr8888, (larg, alt), 1, Transform::Normal, None);
        if l.prontos.len() > 64 { l.prontos.clear() }
        l.prontos.insert(chave, b.clone());
        Some(b)
    }
}

fn abrir_fonte() -> Option<FontRef<'static>> {
    let s = std::process::Command::new("fc-match").args(["-f", "%{index} %{file}", "sans-serif"]).output().ok()?;
    let s = String::from_utf8_lossy(&s.stdout).into_owned();
    let (i, arq) = s.split_once(' ')?;
    let dados: &'static [u8] = Box::leak(std::fs::read(arq).ok()?.into_boxed_slice());
    FontRef::try_from_slice_and_index(dados, i.parse::<u32>().unwrap_or(0) & 0xffff).ok()
}

/// Uma linha centralizada, cortada com reticências. RGBA premultiplicado.
fn escrever(f: &FontRef, s: &str, larg: i32, alt: i32, px: f32, cor: [u8; 4]) -> Vec<u8> {
    let f = f.as_scaled(px * f.height_unscaled() / f.units_per_em().unwrap_or(1000.0));
    let anda = |c: char| f.h_advance(f.glyph_id(c));
    let letras: Vec<char> = s.chars().filter(|c| !c.is_control()).collect();
    let mut texto = letras.clone();
    if letras.iter().map(|c| anda(*c)).sum::<f32>() > larg as f32 {
        let mut x = anda('…');
        texto = letras.into_iter().take_while(|c| { x += anda(*c); x <= larg as f32 }).collect();
        texto.push('…');
    }
    let mut x = ((larg as f32 - texto.iter().map(|c| anda(*c)).sum::<f32>()) / 2.0).max(0.0);
    let base = ((alt as f32 + f.ascent() + f.descent()) / 2.0).round();
    let mut b = vec![0u8; (larg * alt * 4) as usize];
    for c in texto {
        let g = f.glyph_id(c).with_scale_and_position(f.scale(), point(x, base));
        x += anda(c);
        let Some(o) = f.outline_glyph(g) else { continue };
        let q = o.px_bounds();
        o.draw(|gx, gy, k| {
            let (px, py) = (q.min.x as i32 + gx as i32, q.min.y as i32 + gy as i32);
            if px < 0 || py < 0 || px >= larg || py >= alt { return }
            let i = ((py * larg + px) * 4) as usize;
            let a = k.min(1.0) * cor[3] as f32;
            if a as u8 <= b[i + 3] { return }
            for n in 0..3 { b[i + n] = (cor[n] as f32 * a / 255.0) as u8 }
            b[i + 3] = a as u8;
        });
    }
    b
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn titulo_longo_nao_vaza_e_tem_tinta() {
        let Some(f) = abrir_fonte() else { return };
        for s in ["oi", "um título comprido demais para caber aqui"] {
            let b = escrever(&f, s, 80, 22, 12.0, [255; 4]);
            assert_eq!(b.len(), 80 * 22 * 4);
            assert!(b.iter().skip(3).step_by(4).filter(|a| **a > 100).count() > 10);
        }
    }
}
