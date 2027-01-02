//! Desenho em CPU: formas, texto e ícones sobre um pixmap, em coordenadas lógicas.

use ab_glyph::{Font, FontRef, Glyph, PxScale, ScaleFont};
use std::{cell::RefCell, collections::HashMap, os::fd::AsRawFd, path::Path, process::Command};
use tiny_skia::{FillRule, FilterQuality, Paint, PathBuilder, Pixmap, PixmapPaint, Rect, Stroke, Transform};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Cor(pub u8, pub u8, pub u8, pub u8);
impl Cor {
    pub fn hex(s: &str) -> Option<Cor> {
        let s = s.trim().trim_start_matches('#');
        let v = u32::from_str_radix(s.get(..6)?, 16).ok()?;
        Some(Cor((v >> 16) as u8, (v >> 8) as u8, v as u8, 255))
    }
    pub fn alfa(self, a: f32) -> Cor { Cor(self.0, self.1, self.2, (a.clamp(0.0, 1.0) * 255.0).round() as u8) }
    pub fn mistura(self, o: Cor, t: f32) -> Cor {
        let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Cor(m(self.0, o.0), m(self.1, o.1), m(self.2, o.2), 255)
    }
    pub fn luz(self) -> f32 { (0.2126 * self.0 as f32 + 0.7152 * self.1 as f32 + 0.0722 * self.2 as f32) / 255.0 }
    pub fn saturacao(self) -> f32 {
        let (a, b) = (self.0.max(self.1).max(self.2) as f32, self.0.min(self.1).min(self.2) as f32);
        if a == 0.0 { 0.0 } else { (a - b) / a }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Ret { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }
pub fn ret(x: f32, y: f32, w: f32, h: f32) -> Ret { Ret { x, y, w, h } }
impl Ret {
    pub fn tem(&self, (x, y): (f32, f32)) -> bool { x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h }
    pub fn dentro(&self, m: f32) -> Ret { ret(self.x + m, self.y + m, self.w - 2.0 * m, self.h - 2.0 * m) }
    pub fn dir(&self) -> f32 { self.x + self.w }
    pub fn baixo(&self) -> f32 { self.y + self.h }
    pub fn cruza(&self, o: &Ret) -> Ret {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        ret(x, y, (self.dir().min(o.dir()) - x).max(0.0), (self.baixo().min(o.baixo()) - y).max(0.0))
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Al { Esq, Meio, Dir }

fn mapear(arq: &str) -> Option<&'static [u8]> {
    let f = std::fs::File::open(arq).ok()?;
    let n = f.metadata().ok()?.len() as usize;
    // Seguro: mapa só de leitura que vive até o fim do processo
    unsafe {
        let p = libc::mmap(std::ptr::null_mut(), n, libc::PROT_READ, libc::MAP_PRIVATE, f.as_raw_fd(), 0);
        (p != libc::MAP_FAILED).then(|| std::slice::from_raw_parts(p as *const u8, n))
    }
}
/// Qual arquivo (e posição nele) atende a um pedido de fonte. Perguntar abre um programa (~20 ms, várias vezes por
/// processo), então a resposta fica guardada até as fontes ou a escolha da pessoa mudarem.
fn achar_fonte(padrao: &str) -> Option<(u32, String)> {
    use std::{collections::BTreeMap, os::unix::fs::MetadataExt, path::PathBuf, sync::Mutex};
    static G: Mutex<Option<(String, BTreeMap<String, String>)>> = Mutex::new(None);
    let casa = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    let pasta = |v: &str, p: &str| std::env::var_os(v).filter(|x| !x.is_empty()).map(PathBuf::from).unwrap_or_else(|| casa.join(p));
    let arq = pasta("XDG_CACHE_HOME", ".cache").join("simba/fontes");
    let ler = |marca: &str| -> BTreeMap<String, String> {
        let t = std::fs::read_to_string(&arq).unwrap_or_default();
        let mut l = t.lines();
        if l.next() != Some(marca) { return Default::default() }
        l.filter_map(|x| x.split_once('\t')).map(|(a, b)| (a.into(), b.into())).collect()
    };
    let mut g = G.lock().unwrap_or_else(|e| e.into_inner());
    let (marca, m) = g.get_or_insert_with(|| {
        let c = pasta("XDG_CONFIG_HOME", ".config").join("fontconfig");
        let d = pasta("XDG_DATA_HOME", ".local/share").join("fonts");
        let fixas = ["/etc/fonts", "/etc/fonts/conf.d", "/etc/fonts/local.conf", "/usr/share/fonts", "/usr/share/fonts/TTF", "/var/cache/fontconfig"].map(PathBuf::from);
        let marca = fixas.into_iter().chain([c.join("fonts.conf"), c.join("conf.d"), c, d, casa.join(".fonts")])
            .map(|p| std::fs::metadata(p).map_or("-".into(), |m| format!("{}.{}", m.mtime(), m.mtime_nsec()))).collect::<Vec<_>>().join(" ");
        let m = ler(&marca);
        (marca, m)
    });
    let partir = |s: &str| s.split_once(' ').map(|(i, a)| (i.parse::<u32>().unwrap_or(0) & 0xffff, a.to_string()));
    if let Some(r) = m.get(padrao).and_then(|s| partir(s)).filter(|(_, a)| std::path::Path::new(a).is_file()) { return Some(r) }
    let s = Command::new("fc-match").args(["-f", "%{index} %{file}", padrao]).output().ok()?;
    let s = String::from_utf8_lossy(&s.stdout).trim().to_string();
    let r = partir(&s)?;
    // junta com o que outro programa da barra guardou enquanto isso
    m.extend(ler(marca));
    m.insert(padrao.into(), s);
    let novo = arq.with_extension(std::process::id().to_string());
    let t = m.iter().fold(format!("{marca}\n"), |t, (a, b)| t + a + "\t" + b + "\n");
    let _ = std::fs::create_dir_all(arq.parent()?);
    if std::fs::write(&novo, t).and_then(|_| std::fs::rename(&novo, &arq)).is_err() { let _ = std::fs::remove_file(&novo); }
    Some(r)
}
/// Emoji colorido em px×px. Os compostos (família, bandeira, tom de pele) viram um desenho só pela tabela da fonte.
fn emoji(s: &str, px: u32) -> Option<Pixmap> {
    static F: std::sync::OnceLock<Option<rustybuzz::Face<'static>>> = std::sync::OnceLock::new();
    let f = F.get_or_init(|| {
        rustybuzz::Face::from_slice(mapear(&achar_fonte("Noto Color Emoji:color=true")?.1)?, 0)
    }).as_ref()?;
    let mut b = rustybuzz::UnicodeBuffer::new();
    b.push_str(s);
    let g = rustybuzz::shape(f, &[], b);
    let id = g.glyph_infos().iter().find(|i| i.glyph_id != 0)?.glyph_id as u16;
    let i = f.glyph_raster_image(rustybuzz::ttf_parser::GlyphId(id), 136)?;
    ajustar(Pixmap::decode_png(i.data).ok()?, px)
}
/// Desenhos coloridos, que não existem nas fontes de texto; e os sinais invisíveis que só os combinam.
fn e_emoji(c: char) -> bool { ('\u{1F000}'..'\u{1FC00}').contains(&c) }
fn invisivel(c: char) -> bool { matches!(c, '\u{FE00}'..='\u{FE0F}' | '\u{200B}'..='\u{200F}' | '\u{1F3FB}'..='\u{1F3FF}') }

/// Fonte mapeada do disco: só as páginas usadas entram na memória.
struct Fonte(FontRef<'static>);
impl Fonte {
    fn abrir(padrao: &str) -> Option<Fonte> {
        let (i, arq) = achar_fonte(padrao)?;
        let mut f = FontRef::try_from_slice_and_index(mapear(&arq)?, i).ok()?;
        // num só arquivo de peso variável o negrito é um ajuste, não outra fonte
        if padrao.ends_with(":bold") { use ab_glyph::VariableFont; f.set_variation(b"wght", 700.0); }
        if padrao.ends_with(":light") { use ab_glyph::VariableFont; f.set_variation(b"wght", 300.0); }
        Some(Fonte(f))
    }
}

/// Texto montado pelas regras da própria fonte (pares ajustados), com peso exato e espaço extra entre as letras.
pub struct Moldada { f: FontRef<'static>, face: rustybuzz::Face<'static>, prontas: RefCell<HashMap<(String, u32, u32), std::rc::Rc<Linha>>> }
/// Glifos (número, onde começa no texto, a letra, avanço, desvio) e a largura total.
struct Linha { g: Vec<(u16, usize, char, f32, f32)>, w: f32 }
impl Moldada {
    pub fn abrir(familia: &str, peso: f32) -> Option<Moldada> {
        use ab_glyph::VariableFont;
        let (i, arq) = achar_fonte(familia)?;
        let d = mapear(&arq)?;
        let mut f = FontRef::try_from_slice_and_index(d, i).ok()?;
        f.set_variation(b"wght", peso);
        let mut face = rustybuzz::Face::from_slice(d, i)?;
        face.set_variations(&[rustybuzz::Variation { tag: rustybuzz::ttf_parser::Tag::from_bytes(b"wght"), value: peso }]);
        Some(Moldada { f, face, prontas: Default::default() })
    }
    fn linha(&self, l: &Letras, s: &str, px: f32, vao: f32) -> std::rc::Rc<Linha> {
        let mut m = self.prontas.borrow_mut();
        if m.len() > 500 { m.clear() }
        m.entry((s.into(), px.to_bits(), vao.to_bits())).or_insert_with(|| {
            let mut b = rustybuzz::UnicodeBuffer::new();
            b.push_str(s);
            let r = rustybuzz::shape(&self.face, &[], b);
            let e = px / self.face.units_per_em() as f32;
            let g: Vec<_> = r.glyph_infos().iter().zip(r.glyph_positions()).map(|(i, p)| {
                let k = i.cluster as usize;
                let c = s[k..].chars().next().unwrap_or(' ');
                // o que a fonte não tem (emoji, outro alfabeto) sai pelas letras comuns
                if i.glyph_id == 0 { (0, k, c, l.avanco(c, px, false) + vao, 0.0) } else { (i.glyph_id as u16, k, c, p.x_advance as f32 * e + vao, p.x_offset as f32 * e) }
            }).collect();
            let w = g.iter().map(|g| g.3).sum();
            std::rc::Rc::new(Linha { g, w })
        }).clone()
    }
    pub fn largura(&self, l: &Letras, s: &str, px: f32, vao: f32) -> f32 { self.linha(l, s, px, vao).w }
    /// Altura de uma linha e a distância do alto dela até a base das letras.
    pub fn altura(&self, px: f32) -> (f32, f32) { let e = px / self.face.units_per_em() as f32; let (a, d) = ((self.face.ascender() as f32 * e).round(), (-self.face.descender() as f32 * e).round()); (a + d, a) }
    /// Quebra entre palavras em até `n` linhas; a última leva reticências.
    pub fn quebrar(&self, l: &Letras, s: &str, px: f32, max: f32, n: usize) -> Vec<String> {
        let mut v: Vec<String> = vec![];
        for p in s.split_whitespace() {
            match v.last_mut() { Some(u) if self.largura(l, &format!("{u} {p}"), px, 0.0) <= max => { u.push(' '); u.push_str(p) } _ => v.push(p.into()) }
        }
        let sobra = v.len() > n;
        v.truncate(n);
        let k = v.len();
        for (i, u) in v.iter_mut().enumerate() {
            let mut corta = sobra && i + 1 == k;
            while (corta || self.largura(l, u, px, 0.0) > max) && !u.is_empty() {
                if corta && self.largura(l, &format!("{u}…"), px, 0.0) <= max { break }
                corta = true;
                u.pop();
            }
            if corta { u.truncate(u.trim_end().len()); u.push('…') }
        }
        v
    }
}

/// Letra já desenhada: canto em relação ao ponto de escrita, tamanho e cobertura.
struct Mascara { x: i32, y: i32, w: i32, h: i32, v: Vec<u8> }
pub struct Letras { normal: Fonte, forte: Fonte, extras: RefCell<HashMap<char, Option<&'static Fonte>>>, prontas: RefCell<HashMap<(usize, u16, u32, u8), Option<Mascara>>> }
impl Letras {
    pub fn abrir(familia: &str) -> Letras {
        let a = |e: &str| Fonte::abrir(&format!("{familia}{e}")).or_else(|| Fonte::abrir("monospace")).expect("nenhuma fonte instalada");
        Letras { normal: a(""), forte: a(":bold"), extras: Default::default(), prontas: Default::default() }
    }
    /// A mesma família em traço fino (relógio grande).
    pub fn finas(familia: &str) -> Letras {
        let mut l = Letras::abrir(familia);
        if let Some(f) = Fonte::abrir(&format!("{familia}:light")) { l.normal = f }
        l
    }
    fn para(&self, c: char, forte: bool) -> &FontRef<'static> {
        let f = if forte { &self.forte } else { &self.normal };
        if c.is_ascii() || (c < '\u{E000}' && f.0.glyph_id(c).0 != 0) { return &f.0 }
        // letra de outro alfabeto: pergunta uma vez ao fontconfig quem a tem
        let mut x = self.extras.borrow_mut();
        // antes de perguntar (abre um programa, ~30 ms), vê se uma fonte já aberta serve; símbolo só usa fonte de símbolo
        let ja = if x.contains_key(&c) { None } else { x.iter().filter(|(k, _)| (**k >= '\u{E000}') == (c >= '\u{E000}')).find_map(|(_, f)| f.filter(|f| f.0.glyph_id(c).0 != 0)) };
        let e = *x.entry(c).or_insert_with(|| {
            if ja.is_some() { return ja }
            // símbolos sempre da mesma fonte, qualquer que seja a do texto
            let familia = if c >= '\u{E000}' { "JetBrainsMono Nerd Font" } else { "" };
            Fonte::abrir(&format!("{familia}:charset={:x}", c as u32)).filter(|f| f.0.glyph_id(c).0 != 0).map(|f| &*Box::leak(Box::new(f)))
        });
        e.map(|f| &f.0).unwrap_or(&f.0)
    }
    /// Tamanho em pixels CSS (altura do quadratim) → escala da ab_glyph.
    fn escala(f: &FontRef, px: f32) -> PxScale { PxScale::from(px * f.height_unscaled() / f.units_per_em().unwrap_or(1000.0)) }
    fn avanco(&self, c: char, px: f32, forte: bool) -> f32 {
        if invisivel(c) { return 0.0 }
        if e_emoji(c) { return px * 1.3 }
        let f = self.para(c, forte);
        f.as_scaled(Self::escala(f, px)).h_advance(f.glyph_id(c))
    }
    pub fn largura(&self, s: &str, px: f32, forte: bool) -> f32 { s.chars().map(|c| self.avanco(c, px, forte)).sum() }
    pub fn cortar(&self, s: &str, px: f32, forte: bool, max: f32) -> String {
        if self.largura(s, px, forte) <= max + 0.5 { return s.to_string() }
        let fim = self.avanco('…', px, forte);
        let (mut r, mut x) = (String::new(), 0.0);
        for c in s.chars() {
            x += self.avanco(c, px, forte);
            if x + fim > max { break }
            r.push(c);
        }
        r.truncate(r.trim_end().len());
        r + "…"
    }
    /// Quebra entre palavras em até `n` linhas; a última leva reticências.
    pub fn quebrar(&self, s: &str, px: f32, max: f32, n: usize) -> Vec<String> {
        let mut v: Vec<String> = vec![];
        for p in s.split_whitespace() {
            let cheia = v.len() == n;
            match v.last_mut() {
                Some(u) if cheia || self.largura(&format!("{u} {p}"), px, false) <= max => { u.push(' '); u.push_str(p) }
                _ => v.push(p.into()),
            }
        }
        v.iter().map(|l| self.cortar(l, px, false, max)).collect()
    }
}

#[derive(Default)]
pub struct Imagens(HashMap<(String, u32), Option<Pixmap>>);
impl Imagens {
    pub fn pegar(&mut self, arq: &str, px: u32) -> Option<&Pixmap> {
        self.0.entry((arq.to_string(), px)).or_insert_with(|| carregar(arq, px)).as_ref()
    }
    pub fn tem(&self, k: &(String, u32)) -> bool { self.0.contains_key(k) }
    /// Só o que já está carregado: nunca abre arquivo.
    pub fn pegar_pronta(&self, k: &(String, u32)) -> Option<&Pixmap> { self.0.get(k)?.as_ref() }
    pub fn guardar(&mut self, k: (String, u32), p: Option<Pixmap>) { self.0.entry(k).or_insert(p); }
    pub fn esquecer_grupo(&mut self, inicio: &str) { self.0.retain(|k, _| !k.0.starts_with(inicio)) }
    pub fn esquecer(&mut self) { self.0.clear() }
    pub fn esquecer_de(&mut self, arq: &str) { self.0.retain(|k, _| k.0 != arq) }
}
pub fn carregar(arq: &str, px: u32) -> Option<Pixmap> {
    let b = std::fs::read(arq).ok()?;
    if arq.ends_with(".svg") || arq.ends_with(".svgz") {
        let mut op = resvg::usvg::Options::default();
        op.resources_dir = Path::new(arq).parent().map(Into::into);
        let t = resvg::usvg::Tree::from_data(&b, &op).ok()?;
        let e = px as f32 / t.size().width().max(t.size().height());
        let mut p = Pixmap::new(px, px)?;
        let (dx, dy) = ((px as f32 - t.size().width() * e) / 2.0, (px as f32 - t.size().height() * e) / 2.0);
        resvg::render(&t, Transform::from_scale(e, e).post_translate(dx, dy), &mut p.as_mut());
        return Some(p);
    }
    // o rasterizador já traz decodificadores de PNG/JPEG: embrulha a foto num SVG mínimo
    if let Ok(p) = Pixmap::decode_png(&b) { return ajustar(p, px) }
    if b.starts_with(&[0, 0, 1, 0]) { return ajustar(ico(&b, px)?, px) }
    embrulhada(b, px, px)
}
/// Ícone do Windows (.ico): a menor figura que cobre px, senão a maior; PNG ou mapa de bits de 1 a 32 bits.
fn ico(b: &[u8], px: u32) -> Option<Pixmap> {
    let n16 = |i: usize| Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?) as usize);
    let n32 = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize);
    let mut v: Vec<(u32, usize, &[u8])> = (0..n16(4)?).filter_map(|i| {
        let e = 6 + i * 16;
        let l = match *b.get(e)? { 0 => 256, l => l as u32 };
        let o = n32(e + 12)?;
        Some((l, n16(e + 6)?, b.get(o..o.checked_add(n32(e + 8)?)?)?))
    }).collect();
    // as que cobrem primeiro, da menor para a maior; depois as menores, da maior para a menor; mais cores na frente
    v.sort_by_key(|x| (x.0 < px, if x.0 < px { u32::MAX - x.0 } else { x.0 }, usize::MAX - x.1));
    v.into_iter().find_map(|(_, _, d)| if d.starts_with(b"\x89PNG") { Pixmap::decode_png(d).ok() } else { ico_bits(d) })
}
fn ico_bits(d: &[u8]) -> Option<Pixmap> {
    let n32 = |i: usize| Some(u32::from_le_bytes(d.get(i..i + 4)?.try_into().ok()?) as usize);
    // a altura guardada conta também a máscara
    let (cab, w, h) = (n32(0)?, n32(4)?, n32(8)? / 2);
    let bits = u16::from_le_bytes(d.get(14..16)?.try_into().ok()?) as usize;
    if cab < 40 || n32(16)? != 0 || w == 0 || h == 0 || w > 1024 || h > 1024 || ![1, 4, 8, 24, 32].contains(&bits) { return None }
    let cores = if bits > 8 { 0 } else { match n32(32)? { 0 => 1 << bits, c => c.min(256) } };
    let (linha, lm) = ((w * bits).div_ceil(32) * 4, w.div_ceil(32) * 4);
    let figura = d.get(cab.checked_add(cores * 4)?..)?;
    let paleta = &d[cab..cab + cores * 4];
    let mascara = figura.get(linha * h..)?;
    let figura = &figura[..linha * h];
    // 32 bits com a transparência toda zerada: vale a máscara
    let alfa = bits == 32 && figura.chunks_exact(4).any(|c| c[3] != 0);
    let mut p = Pixmap::new(w as u32, h as u32)?;
    for (i, q) in p.data_mut().chunks_exact_mut(4).enumerate() {
        let (x, y) = (i % w, h - 1 - i / w);
        let l = &figura[y * linha..];
        let c = if bits >= 24 { &l[x * bits / 8..] } else {
            let k = (l[x * bits / 8] >> (8 - bits - x * bits % 8)) as usize & ((1 << bits) - 1);
            paleta.get(k * 4..k * 4 + 4)?
        };
        let a = if alfa { c[3] } else if mascara.get(y * lm + x / 8).is_some_and(|m| m >> (7 - x % 8) & 1 == 1) { 0 } else { 255 };
        for k in 0..3 { q[k] = ((c[2 - k] as u16 * a as u16 + 127) / 255) as u8 }
        q[3] = a;
    }
    Some(p)
}
/// Foto cobrindo w×h, com as sobras cortadas.
pub fn foto(arq: &str, w: u32, h: u32) -> Option<Pixmap> {
    // quatro vezes maior e depois a média: reduzir direto deixaria pontos soltos
    let g = cobrir(arq, w * 4, h * 4)?;
    let gw = w * 4;
    let mut p = Pixmap::new(w, h)?;
    let (o, d) = (g.data(), p.data_mut());
    for y in 0..h { for x in 0..w { for k in 0..4 {
        let s: u32 = (0..16).map(|i| o[(((y * 4 + i / 4) * gw + x * 4 + i % 4) * 4 + k) as usize] as u32).sum();
        d[((y * w + x) * 4 + k) as usize] = (s / 16) as u8;
    } } }
    Some(p)
}
/// O mesmo sem a média: para ocupar a tela, onde quase não há redução.
pub fn cobrir(arq: &str, gw: u32, gh: u32) -> Option<Pixmap> { embrulhada(std::fs::read(arq).ok()?, gw, gh) }
/// Foto cobrindo w×h. O formato vem do conteúdo: `~/.face` não tem extensão, e pelo nome ela sairia vazia.
fn embrulhada(b: Vec<u8>, w: u32, h: u32) -> Option<Pixmap> {
    use resvg::usvg::{ImageHrefResolver, ImageKind, Options, Tree};
    let b = std::sync::Arc::new(b);
    let tipo = match b.get(..12)? {
        [0xFF, 0xD8, ..] => ImageKind::JPEG(b),
        [0x89, b'P', b'N', b'G', ..] => ImageKind::PNG(b),
        [b'G', b'I', b'F', ..] => ImageKind::GIF(b),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P'] => ImageKind::WEBP(b),
        _ => return None,
    };
    let op = Options { image_href_resolver: ImageHrefResolver { resolve_data: ImageHrefResolver::default_data_resolver(), resolve_string: Box::new(move |_, _| Some(tipo.clone())) }, ..Default::default() };
    let s = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"><image href="foto" width="{w}" height="{h}" preserveAspectRatio="xMidYMid slice"/></svg>"#);
    let t = Tree::from_str(&s, &op).ok()?;
    let mut p = Pixmap::new(w, h)?;
    resvg::render(&t, Transform::identity(), &mut p.as_mut());
    Some(p)
}
/// RGBA do desenho → BGRA da tela, um inteiro por pixel (o compilador faz oito de cada vez).
pub fn copiar(tela: &mut [u8], pm: &[u8]) {
    for (d, o) in tela.chunks_exact_mut(4).zip(pm.chunks_exact(4)) {
        let v = u32::from_le_bytes([o[0], o[1], o[2], o[3]]);
        d.copy_from_slice(&((v & 0xff00_ff00) | (v >> 16 & 0xff) | (v & 0xff) << 16).to_le_bytes())
    }
}
/// Encaixa em px×px; reduz pela metade antes para não serrilhar.
pub fn ajustar(mut p: Pixmap, px: u32) -> Option<Pixmap> {
    while p.width().min(p.height()) >= px * 2 && p.width() % 2 == 0 && p.height() % 2 == 0 {
        let mut m = Pixmap::new(p.width() / 2, p.height() / 2)?;
        let (w, l) = (p.width() as usize, m.width() as usize);
        let (o, d) = (p.data(), m.data_mut());
        for (i, q) in d.chunks_exact_mut(4).enumerate() {
            let k = ((i / l) * 2 * w + (i % l) * 2) * 4;
            for c in 0..4 { q[c] = ((o[k + c] as u16 + o[k + 4 + c] as u16 + o[k + w * 4 + c] as u16 + o[k + w * 4 + 4 + c] as u16 + 2) / 4) as u8 }
        }
        p = m;
    }
    if (p.width(), p.height()) == (px, px) { return Some(p) }
    let e = px as f32 / p.width().max(p.height()) as f32;
    let mut r = Pixmap::new(px, px)?;
    let t = Transform::from_scale(e, e).post_translate((px as f32 - p.width() as f32 * e) / 2.0, (px as f32 - p.height() as f32 * e) / 2.0);
    r.draw_pixmap(0, 0, p.as_ref(), &PixmapPaint { quality: FilterQuality::Bicubic, ..Default::default() }, t, None);
    Some(r)
}

fn caminho(e: f32, r: Ret, raio: f32) -> Option<tiny_skia::Path> {
    let (x, y, w, h) = (r.x * e, r.y * e, r.w * e, r.h * e);
    if w <= 0.0 || h <= 0.0 { return None }
    let q = (raio * e).min(w / 2.0).min(h / 2.0);
    let mut b = PathBuilder::new();
    if q <= 0.1 { b.push_rect(Rect::from_xywh(x, y, w, h)?); return b.finish() }
    let k = q * 0.4477;
    b.move_to(x + q, y);
    b.line_to(x + w - q, y); b.cubic_to(x + w - k, y, x + w, y + k, x + w, y + q);
    b.line_to(x + w, y + h - q); b.cubic_to(x + w, y + h - k, x + w - k, y + h, x + w - q, y + h);
    b.line_to(x + q, y + h); b.cubic_to(x + k, y + h, x, y + h - k, x, y + h - q);
    b.line_to(x, y + q); b.cubic_to(x, y + k, x + k, y, x + q, y);
    b.close();
    b.finish()
}
/// Estica uma imagem pequena até `w`×`h` e arredonda os cantos (o vidro do Menu Iniciar).
pub fn esticar(p: &Pixmap, w: u32, h: u32, raio: f32) -> Option<Pixmap> {
    let mut r = Pixmap::new(w, h)?;
    let q = caminho(1.0, ret(0.0, 0.0, w as f32, h as f32), raio)?;
    let e = Transform::from_scale(w as f32 / p.width() as f32, h as f32 / p.height() as f32);
    let tinta = Paint { shader: tiny_skia::Pattern::new(p.as_ref(), tiny_skia::SpreadMode::Pad, FilterQuality::Bilinear, 1.0, e), anti_alias: true, ..Default::default() };
    r.fill_path(&q, &tinta, FillRule::Winding, Transform::identity(), None);
    Some(r)
}

pub struct Tela<'a> {
    pub pm: Pixmap,
    pub esc: f32,
    pub letras: &'a Letras,
    pub imagens: &'a mut Imagens,
    pub corte: Option<Ret>,
}

/// Troca a cor de tudo por `c`, mantendo só o recorte.
fn pintar(p: &mut Pixmap, c: Cor) {
    for q in p.data_mut().chunks_exact_mut(4) {
        let a = q[3] as u16 * c.3 as u16 / 255;
        let m = |v: u8| (v as u16 * a / 255) as u8;
        q.copy_from_slice(&[m(c.0), m(c.1), m(c.2), a as u8]);
    }
}
impl Tela<'_> {
    fn tinta(c: Cor) -> Paint<'static> {
        let mut p = Paint::default();
        p.set_color_rgba8(c.0, c.1, c.2, c.3);
        p.anti_alias = true;
        p
    }
    /// Na escala quebrada, as beiradas caem no meio de um pixel: encosta no pixel inteiro mais perto.
    fn fixar(&self, r: Ret) -> Ret {
        let e = self.esc;
        if e.fract() == 0.0 || r.w <= 0.0 || r.h <= 0.0 { return r }
        let (x, y) = ((r.x * e).round(), (r.y * e).round());
        // traço fino não some; peça pequena (ponto, bolinha) mantém a proporção
        let l = |t: f32, a: f32, b: f32| if t * e < 40.0 { (t * e).round().max(1.0) } else { (b * e).round() - a };
        ret(x / e, y / e, l(r.w, x, r.dir()) / e, l(r.h, y, r.baixo()) / e)
    }
    /// Caixa grande em pixels inteiros: linhas chapadas, e suavização só nos cantos.
    /// Com `corte`, vale para qualquer tamanho (encosta no pixel inteiro) e só pinta o que fica dentro dele.
    fn caixa_exata(&mut self, r: Ret, raio: f32, c: Cor, corte: Option<[i32; 4]>) -> bool {
        let e = self.esc;
        let v = [r.x * e, r.y * e, r.w * e, r.h * e];
        if corte.is_none() && (r.w * r.h < 1500.0 || v.iter().any(|x| (x - x.round()).abs() > 0.01)) { return false }
        let [x, y, w, h] = v.map(|x| x.round() as i32);
        let q = (raio * e).min(w as f32 / 2.0).min(h as f32 / 2.0).max(0.0);
        let n = q.ceil() as i32;
        let (lw, lh) = (self.pm.width() as i32, self.pm.height() as i32);
        let [kx, ky, kf, kb] = corte.unwrap_or([0, 0, lw, lh]);
        let d = self.pm.data_mut();
        // cor já multiplicada pela opacidade
        let cor = |a: u32| [c.0 as u32 * a / 255, c.1 as u32 * a / 255, c.2 as u32 * a / 255, a];
        let por = |p: &mut [u8], k: [u32; 4]| { let i = 255 - k[3]; for j in 0..4 { p[j] = (k[j] + (p[j] as u32 * i + 127) / 255) as u8 } };
        let cheia = cor(c.3 as u32);
        for l in y.max(ky)..(y + h).min(kb) {
            let dy = l - y;
            let canto = if dy < n { Some(q - dy as f32 - 0.5) } else if dy >= h - n { Some(q - (h - dy) as f32 + 0.5) } else { None };
            let m = if canto.is_some() { n } else { 0 };
            let linha = &mut d[(l * lw * 4) as usize..((l + 1) * lw * 4) as usize];
            let (i, f) = ((x + m).max(kx), (x + w - m).min(kf));
            if i < f {
                let faixa = &mut linha[(i * 4) as usize..(f * 4) as usize];
                if c.3 == 255 { let k = [c.0, c.1, c.2, 255]; for p in faixa.chunks_exact_mut(4) { p.copy_from_slice(&k) } } else { for p in faixa.chunks_exact_mut(4) { por(p, cheia) } }
            }
            let Some(cy) = canto else { continue };
            for j in 0..m {
                let cx = q - j as f32 - 0.5;
                let a = (q - (cx * cx + cy * cy).sqrt() + 0.5).clamp(0.0, 1.0);
                if a <= 0.0 { continue }
                let k = cor((c.3 as f32 * a).round() as u32);
                for px in [x + j, x + w - 1 - j] { if px >= kx && px < kf { por(&mut linha[(px * 4) as usize..][..4], k) } }
            }
        }
        true
    }
    /// `None` = cabe inteiro; `Some(None)` = fica todo fora; `Some(Some(k))` = só o pedaço `k`, em pixels, aparece.
    fn passa_do_corte(&self, r: Ret) -> Option<Option<[i32; 4]>> {
        let k = self.corte?;
        let v = r.cruza(&k);
        if v.w <= 0.0 || v.h <= 0.0 { return Some(None) }
        if r.x >= k.x && r.y >= k.y && r.dir() <= k.dir() + 0.01 && r.baixo() <= k.baixo() + 0.01 { return None }
        let p = |x: f32, m: u32| ((x * self.esc).round() as i32).clamp(0, m as i32);
        let (w, h) = (self.pm.width(), self.pm.height());
        Some(Some([p(k.x, w), p(k.y, h), p(k.dir(), w), p(k.baixo(), h)]))
    }
    pub fn caixa(&mut self, r: Ret, raio: f32, c: Cor) {
        if c.3 == 0 { return }
        let r = self.fixar(r);
        let corte = match self.passa_do_corte(r) { Some(None) => return, Some(k) => k, None => None };
        if self.caixa_exata(r, raio, c, corte) { return }
        if let Some(p) = caminho(self.esc, r, raio) { self.pm.fill_path(&p, &Self::tinta(c), FillRule::Winding, Transform::identity(), None); }
    }
    /// Contorno grande de 1 pixel em posição inteira: lados retos direto, cantos suavizados.
    fn borda_exata(&mut self, r: Ret, raio: f32, c: Cor, corte: Option<[i32; 4]>) -> bool {
        let g = self.esc.round().max(1.0);
        let v = [r.x * self.esc, r.y * self.esc, r.w * self.esc, r.h * self.esc];
        if corte.is_none() && (r.w * r.h < 1500.0 || v.iter().any(|x| (x - x.round()).abs() > 0.01)) { return false }
        let ([x, y, w, h], g) = (v.map(|x| x.round() as i32), g as i32);
        let q = (raio * self.esc).min(w as f32 / 2.0).min(h as f32 / 2.0).max(0.0);
        let n = (q.ceil() as i32).max(g);
        let (lw, lh) = (self.pm.width() as i32, self.pm.height() as i32);
        let [kx, ky, kf, kb] = corte.unwrap_or([0, 0, lw, lh]);
        let d = self.pm.data_mut();
        let mut por = |px: i32, py: i32, a: f32| {
            if px < kx || py < ky || px >= kf || py >= kb || a <= 0.0 { return }
            let a = (c.3 as f32 * a.min(1.0)).round() as u32;
            for (p, k) in d[((py * lw + px) * 4) as usize..][..4].iter_mut().zip([c.0 as u32, c.1 as u32, c.2 as u32, 255]) { *p = (k * a / 255 + (*p as u32 * (255 - a) + 127) / 255) as u8 }
        };
        for i in 0..g {
            for px in x + n..x + w - n { por(px, y + i, 1.0); por(px, y + h - 1 - i, 1.0) }
            for py in y + n..y + h - n { por(x + i, py, 1.0); por(x + w - 1 - i, py, 1.0) }
        }
        for j in 0..n {
            for i in 0..n {
                let (cx, cy) = (q - i as f32 - 0.5, q - j as f32 - 0.5);
                let e = (cx.max(0.0).powi(2) + cy.max(0.0).powi(2)).sqrt();
                let a = (q - e + 0.5).clamp(0.0, 1.0) - (q - g as f32 - e + 0.5).clamp(0.0, 1.0);
                for px in [x + i, x + w - 1 - i] { for py in [y + j, y + h - 1 - j] { por(px, py, a) } }
            }
        }
        true
    }
    pub fn borda(&mut self, r: Ret, raio: f32, c: Cor) {
        let r = self.fixar(r);
        let corte = match self.passa_do_corte(r) { Some(None) => return, Some(k) => k, None => None };
        if self.borda_exata(r, raio, c, corte) { return }
        if let Some(p) = caminho(self.esc, r.dentro(0.5), raio - 0.5) {
            self.pm.stroke_path(&p, &Self::tinta(c), &Stroke { width: self.esc, ..Default::default() }, Transform::identity(), None);
        }
    }
    pub fn imagem(&mut self, arq: &str, r: Ret, alfa: f32) {
        let px = (r.w.max(r.h) * self.esc).round() as u32;
        let (x, y) = ((r.x * self.esc).round() as i32, (r.y * self.esc).round() as i32);
        let Some(p) = self.imagens.pegar(arq, px) else { return };
        colar(&mut self.pm, p, x, y, alfa, self.corte, self.esc);
    }
    /// Ícone de uma cor só (`-symbolic`): vale o recorte, pintado com `c`.
    pub fn imagem_de(&mut self, arq: &str, r: Ret, c: Cor) {
        let px = (r.w.max(r.h) * self.esc).round() as u32;
        let (x, y) = ((r.x * self.esc).round() as i32, (r.y * self.esc).round() as i32);
        let Some(mut p) = self.imagens.pegar(arq, px).cloned() else { return };
        pintar(&mut p, c);
        colar(&mut self.pm, &p, x, y, 1.0, self.corte, self.esc);
    }
    /// O mesmo que `imagem_de`, para a imagem que o programa manda pronta.
    pub fn pixels_de(&mut self, p: &Pixmap, r: Ret, c: Cor) {
        let Some(mut p) = ajustar(p.clone(), (r.w * self.esc).round() as u32) else { return };
        pintar(&mut p, c);
        colar(&mut self.pm, &p, (r.x * self.esc).round() as i32, (r.y * self.esc).round() as i32, 1.0, self.corte, self.esc);
    }
    pub fn pixels(&mut self, p: &Pixmap, r: Ret) {
        let Some(p) = ajustar(p.clone(), (r.w * self.esc).round() as u32) else { return };
        colar(&mut self.pm, &p, (r.x * self.esc).round() as i32, (r.y * self.esc).round() as i32, 1.0, self.corte, self.esc);
    }
    /// Imagem já no tamanho certo, centrada na área.
    pub fn colado(&mut self, p: &Pixmap, r: Ret, alfa: f32) {
        let x = ((r.x + r.w / 2.0) * self.esc - p.width() as f32 / 2.0).round() as i32;
        let y = ((r.y + r.h / 2.0) * self.esc - p.height() as f32 / 2.0).round() as i32;
        colar(&mut self.pm, p, x, y, alfa, self.corte, self.esc);
    }
    /// Foto recortada em círculo.
    pub fn redonda(&mut self, arq: &str, r: Ret) -> bool { self.redonda_com(arq, r, 1.0) }
    pub fn redonda_com(&mut self, arq: &str, r: Ret, alfa: f32) -> bool {
        let px = (r.w * self.esc).round() as u32;
        let Some(p) = self.imagens.pegar(arq, px) else { return false };
        let mut p = p.clone();
        let m = px as f32 / 2.0;
        for (i, q) in p.data_mut().chunks_exact_mut(4).enumerate() {
            let (dx, dy) = ((i as u32 % px) as f32 + 0.5 - m, (i as u32 / px) as f32 + 0.5 - m);
            let a = (m - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
            for c in q { *c = (*c as f32 * a) as u8 }
        }
        colar(&mut self.pm, &p, (r.x * self.esc).round() as i32, (r.y * self.esc).round() as i32, alfa, self.corte, self.esc);
        true
    }
    pub fn emoji(&mut self, s: &str, r: Ret) {
        let px = (r.w * self.esc).round() as u32;
        let k = (format!("emoji:{s}"), px);
        if !self.imagens.tem(&k) { self.imagens.guardar(k.clone(), emoji(s, px)) }
        let Some(p) = self.imagens.pegar(&k.0, px) else { return };
        colar(&mut self.pm, p, (r.x * self.esc).round() as i32, (r.y * self.esc).round() as i32, 1.0, self.corte, self.esc);
    }
    /// Uma linha de texto centrada na altura da caixa; o que não cabe vira reticências.
    pub fn texto(&mut self, s: &str, px: f32, forte: bool, c: Cor, r: Ret, al: Al) -> f32 {
        let s = self.letras.cortar(s, px, forte, r.w);
        let w = self.letras.largura(&s, px, forte);
        let mut x = match al { Al::Esq => r.x, Al::Meio => r.x + (r.w - w) / 2.0, Al::Dir => r.dir() - w } * self.esc;
        let l = self.letras;
        let b = l.para('x', forte);
        let m = b.as_scaled(Letras::escala(b, px * self.esc));
        let y = ((r.y + r.h / 2.0) * self.esc + (m.ascent() + m.descent()) / 2.0).round();
        for ch in s.chars() {
            if invisivel(ch) { continue }
            if e_emoji(ch) {
                let l = px * 1.15;
                self.emoji(ch.encode_utf8(&mut [0; 4]), ret(x / self.esc + px * 0.07, r.y + (r.h - l) / 2.0, l, l));
                x += px * 1.3 * self.esc;
                continue;
            }
            let f = l.para(ch, forte);
            let e = Letras::escala(f, px * self.esc);
            let id = f.glyph_id(ch);
            self.glifo_em(f, Glyph { id, scale: e, position: ab_glyph::point(x, y) }, c);
            x += f.as_scaled(e).h_advance(id);
        }
        w
    }
    /// Uma linha de `Moldada` a partir de (x, topo); a cor vem da posição de cada letra no texto.
    #[allow(clippy::too_many_arguments)]
    pub fn moldada(&mut self, m: &Moldada, s: &str, px: f32, vao: f32, x: f32, topo: f32, cor: impl Fn(usize) -> Cor) {
        let (l, (alt, asc), e) = (m.linha(self.letras, s, px, vao), m.altura(px), self.esc);
        let mut x = x;
        for &(id, k, c, av, dx) in &l.g {
            if id == 0 { self.texto(c.encode_utf8(&mut [0; 4]), px, false, cor(k), ret(x, topo, av + px, alt), Al::Esq); }
            else { self.glifo_em(&m.f, Glyph { id: ab_glyph::GlyphId(id), scale: Letras::escala(&m.f, px * e), position: ab_glyph::point((x + dx) * e, (topo + asc) * e) }, cor(k)) }
            x += av;
        }
    }
    /// Pixels prontos (já multiplicados pela opacidade) por cima, a partir do pixel (x, y); podem passar das beiradas.
    pub fn sobrepor(&mut self, p: &[u8], w: i32, x: i32, y: i32) {
        let (lw, lh) = (self.pm.width() as i32, self.pm.height() as i32);
        let (i, f) = (x.max(0), (x + w).min(lw));
        if w <= 0 || i >= f { return }
        let d = self.pm.data_mut();
        for (l, o) in p.chunks_exact(w as usize * 4).enumerate() {
            let t = y + l as i32;
            if t < 0 || t >= lh { continue }
            let q = &mut d[((t * lw + i) * 4) as usize..((t * lw + f) * 4) as usize];
            for (q, o) in q.chunks_exact_mut(4).zip(o[((i - x) * 4) as usize..].chunks_exact(4)) {
                let r = 255 - o[3] as u32;
                // soma com teto: o brilho do orbe é luz, passa da própria opacidade
                for k in 0..4 { q[k] = (o[k] as u32 + (q[k] as u32 * r + 127) / 255).min(255) as u8 }
            }
        }
    }
    /// Símbolo centrado pelo desenho real, não pela caixa da letra (os da Nerd Font vazam).
    pub fn simbolo(&mut self, g: char, px: f32, c: Cor, r: Ret) {
        let l = self.letras;
        let f = l.para(g, false);
        let gl = Glyph { id: f.glyph_id(g), scale: Letras::escala(f, px * self.esc), position: ab_glyph::point(0.0, 0.0) };
        let Some(o) = f.outline_glyph(gl.clone()) else { return };
        let b = o.px_bounds();
        let x = ((r.x + r.w / 2.0) * self.esc - (b.min.x + b.max.x) / 2.0).round();
        let y = ((r.y + r.h / 2.0) * self.esc - (b.min.y + b.max.y) / 2.0).round();
        self.glifo_em(f, Glyph { position: ab_glyph::point(x, y), ..gl }, c);
    }
    fn glifo_em(&mut self, f: &FontRef, g: Glyph, c: Cor) {
        // quartos de pixel bastam para o espaçamento e deixam reaproveitar o desenho
        let (px, py) = (g.position.x.floor(), g.position.y.round());
        let q = (((g.position.x - px) * 4.0) as u8).min(3);
        let mut l = self.letras.prontas.borrow_mut();
        if l.len() > 3000 { l.clear() }
        let m = l.entry((f as *const _ as usize, g.id.0, g.scale.y.to_bits(), q)).or_insert_with(|| {
            let o = f.outline_glyph(Glyph { position: ab_glyph::point(q as f32 / 4.0, 0.0), ..g })?;
            let b = o.px_bounds();
            let (w, h) = (b.width().ceil() as i32, b.height().ceil() as i32);
            let mut v = vec![0u8; (w * h) as usize];
            o.draw(|x, y, a| if let Some(p) = v.get_mut((y as i32 * w + x as i32) as usize) { *p = (a.clamp(0.0, 1.0) * 255.0).round() as u8 });
            Some(Mascara { x: b.min.x as i32, y: b.min.y as i32, w, h, v })
        });
        let Some(m) = m else { return };
        let (w, h) = (self.pm.width() as i32, self.pm.height() as i32);
        let k = limites(self.corte, self.esc, w, h);
        let (x0, y0) = (px as i32 + m.x, py as i32 + m.y);
        let d = self.pm.data_mut();
        for y in y0.max(k.1)..(y0 + m.h).min(k.3) {
            for x in x0.max(k.0)..(x0 + m.w).min(k.2) {
                let a = m.v[((y - y0) * m.w + x - x0) as usize] as u32 * c.3 as u32 / 255;
                if a == 0 { continue }
                let q = &mut d[((y * w + x) * 4) as usize..][..4];
                for (q, s) in q.iter_mut().zip([c.0, c.1, c.2, 255]) { *q = ((s as u32 * a + *q as u32 * (255 - a) + 127) / 255) as u8 }
            }
        }
    }
}
fn limites(k: Option<Ret>, e: f32, w: i32, h: i32) -> (i32, i32, i32, i32) {
    k.map_or((0, 0, w, h), |k| (((k.x * e) as i32).max(0), ((k.y * e) as i32).max(0), ((k.dir() * e) as i32).min(w), ((k.baixo() * e) as i32).min(h)))
}
fn colar(d: &mut Pixmap, p: &Pixmap, x: i32, y: i32, alfa: f32, corte: Option<Ret>, e: f32) {
    let (w, h) = (d.width() as i32, d.height() as i32);
    let k = limites(corte, e, w, h);
    let dd = d.data_mut();
    for (i, s) in p.data().chunks_exact(4).enumerate() {
        if s[3] == 0 { continue }
        let (px, py) = (x + i as i32 % p.width() as i32, y + i as i32 / p.width() as i32);
        if px < k.0 || py < k.1 || px >= k.2 || py >= k.3 { continue }
        let q = &mut dd[((py * w + px) * 4) as usize..][..4];
        let a = 1.0 - s[3] as f32 / 255.0 * alfa;
        for c in 0..4 { q[c] = (s[c] as f32 * alfa + q[c] as f32 * a).round().min(255.0) as u8 }
    }
}

#[cfg(test)]
mod testes_ico {
    use super::*;
    /// 2×2, 24 bits: embaixo vermelho e verde; em cima azul e um ponto transparente pela máscara.
    fn exemplo() -> Vec<u8> {
        let mut f = vec![];
        for n in [40u32, 2, 4] { f.extend(n.to_le_bytes()) }
        f.extend([1, 0, 24, 0]);
        f.extend([0; 24]);
        f.extend([0, 0, 255, 0, 255, 0, 0, 0, 255, 0, 0, 9, 9, 9, 0, 0]);
        f.extend([0, 0, 0, 0, 0x40, 0, 0, 0]);
        let mut b = vec![0, 0, 1, 0, 1, 0, 2, 2, 0, 0, 1, 0, 24, 0];
        b.extend((f.len() as u32).to_le_bytes());
        b.extend(22u32.to_le_bytes());
        b.extend(f);
        b
    }
    #[test]
    fn ico_de_24_bits_com_mascara() {
        let p = ico(&exemplo(), 2).unwrap();
        assert_eq!(p.data(), [0, 0, 255, 255, 0, 0, 0, 0, 255, 0, 0, 255, 0, 255, 0, 255]);
    }
    #[test]
    fn ico_cortado_nao_derruba() { let b = exemplo(); for n in 0..b.len() { let _ = ico(&b[..n], 32); } }
    /// SIMBA_ICO=arquivo SIMBA_ICO_SAIDA=pasta: grava a figura em cada tamanho, para conferir a olho.
    #[test]
    fn ico_de_verdade() {
        let (Ok(a), Ok(s)) = (std::env::var("SIMBA_ICO"), std::env::var("SIMBA_ICO_SAIDA")) else { return };
        for px in [16, 32, 48, 64, 128, 256] { carregar(&a, px).unwrap().save_png(format!("{s}/{px}.png")).unwrap() }
    }
}
