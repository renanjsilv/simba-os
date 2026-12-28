//! Regras de posição das janelas (maximizar, encaixar, restaurar), sem nada de Wayland:
//! só contas, para poderem ser testadas sozinhas.

use smithay::utils::{Logical, Rectangle};

pub type Ret = Rectangle<i32, Logical>;

pub const ALTURA_BARRA: i32 = 24;
pub const LARGURA_BOTAO: i32 = 36;
pub const METADES: &str = "0 0 0.5 1;0.5 0 0.5 1";

pub fn ret(x: i32, y: i32, w: i32, h: i32) -> Ret {
    Rectangle::new((x, y).into(), (w.max(1), h.max(1)).into())
}

/// Fração da área útil: x, y, largura, altura (0 a 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zona {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Modo {
    Solta,
    Max,
    Zona(Zona),
}

/// Os cinco layouts de encaixe (Super+Z e o menu que aparece ao arrastar a janela para o topo).
pub const LAYOUTS: [&[Zona]; 5] = [
    &[Zona { x: 0.0, y: 0.0, w: 0.5, h: 1.0 }, Zona { x: 0.5, y: 0.0, w: 0.5, h: 1.0 }],
    &[Zona { x: 0.0, y: 0.0, w: 0.6667, h: 1.0 }, Zona { x: 0.6667, y: 0.0, w: 0.3333, h: 1.0 }],
    &[
        Zona { x: 0.0, y: 0.0, w: 0.3333, h: 1.0 },
        Zona { x: 0.3333, y: 0.0, w: 0.3334, h: 1.0 },
        Zona { x: 0.6667, y: 0.0, w: 0.3333, h: 1.0 },
    ],
    &[
        Zona { x: 0.0, y: 0.0, w: 0.5, h: 1.0 },
        Zona { x: 0.5, y: 0.0, w: 0.5, h: 0.5 },
        Zona { x: 0.5, y: 0.5, w: 0.5, h: 0.5 },
    ],
    &[
        Zona { x: 0.0, y: 0.0, w: 0.5, h: 0.5 },
        Zona { x: 0.5, y: 0.0, w: 0.5, h: 0.5 },
        Zona { x: 0.0, y: 0.5, w: 0.5, h: 0.5 },
        Zona { x: 0.5, y: 0.5, w: 0.5, h: 0.5 },
    ],
];

/// Medidas do menu de layouts que aparece ao arrastar a janela até o topo (estilo Snap Layouts).
pub const PALETA_TOPO: i32 = 30;
pub const PALETA_PAD: i32 = 10;
pub const PALETA_OPCAO: (i32, i32) = (64, 42);
pub const PALETA_VAO: i32 = 8;
pub const PALETA_W: i32 = 5 * PALETA_OPCAO.0 + 4 * PALETA_VAO + 2 * PALETA_PAD;
pub const PALETA_H: i32 = PALETA_OPCAO.1 + 2 * PALETA_PAD;

/// Retângulo do menu no topo da tela.
pub fn paleta(tela: Ret) -> Ret {
    ret(tela.loc.x + (tela.size.w - PALETA_W) / 2, tela.loc.y + PALETA_TOPO, PALETA_W, PALETA_H)
}

/// Retângulo da miniatura do layout `l` dentro do menu.
pub fn opcao_da_paleta(tela: Ret, l: usize) -> Ret {
    let p = paleta(tela);
    ret(p.loc.x + PALETA_PAD + l as i32 * (PALETA_OPCAO.0 + PALETA_VAO), p.loc.y + PALETA_PAD, PALETA_OPCAO.0, PALETA_OPCAO.1)
}

/// Retângulo desenhado da zona `z` dentro da miniatura `o` (com folga para separar as zonas).
pub fn zona_da_opcao(o: Ret, z: Zona) -> Ret {
    let x = o.loc.x + (z.x * o.size.w as f64).round() as i32 + 2;
    let y = o.loc.y + (z.y * o.size.h as f64).round() as i32 + 2;
    let x2 = o.loc.x + ((z.x + z.w) * o.size.w as f64).round() as i32 - 2;
    let y2 = o.loc.y + ((z.y + z.h) * o.size.h as f64).round() as i32 - 2;
    ret(x, y, x2 - x, y2 - y)
}

/// O ponteiro chegou ao topo da tela: abre o menu de layouts.
pub fn no_topo_da_tela(tela: Ret, cursor: (f64, f64)) -> bool {
    let (x, y) = cursor;
    y >= tela.loc.y as f64 && y <= tela.loc.y as f64 + 6.0 && x >= tela.loc.x as f64 && x <= (tela.loc.x + tela.size.w) as f64
}

/// Se o menu deve ficar aberto: abre no topo e continua aberto enquanto o ponteiro está no
/// caminho até ele ou dentro dele (para dar tempo de descer do topo até uma miniatura).
pub fn paleta_aberta(tela: Ret, cursor: (f64, f64), ja_aberta: bool) -> bool {
    if no_topo_da_tela(tela, cursor) { return true }
    if !ja_aberta { return false }
    let p = paleta(tela);
    let (x, y) = cursor;
    x >= p.loc.x as f64 - 24.0 && x <= (p.loc.x + p.size.w) as f64 + 24.0 && y >= tela.loc.y as f64 && y <= (p.loc.y + p.size.h) as f64
}

/// Layout e zona sob o ponteiro, se ele estiver sobre uma miniatura do menu.
pub fn escolha_na_paleta(tela: Ret, cursor: (f64, f64)) -> Option<(usize, usize)> {
    let p = paleta(tela);
    let (x, y) = cursor;
    if x < p.loc.x as f64 || y < p.loc.y as f64 || x >= (p.loc.x + p.size.w) as f64 || y >= (p.loc.y + p.size.h) as f64 { return None }
    for l in 0..LAYOUTS.len() {
        let o = opcao_da_paleta(tela, l);
        if x < o.loc.x as f64 || y < o.loc.y as f64 || x >= (o.loc.x + o.size.w) as f64 || y >= (o.loc.y + o.size.h) as f64 { continue }
        let fx = ((x - o.loc.x as f64) / o.size.w as f64).clamp(0.0, 1.0);
        let fy = ((y - o.loc.y as f64) / o.size.h as f64).clamp(0.0, 1.0);
        let z = LAYOUTS[l].iter().position(|z| fx >= z.x && fx <= z.x + z.w && fy >= z.y && fy <= z.y + z.h).unwrap_or(0);
        return Some((l, z));
    }
    None
}

/// "x y l a;x y l a;..." → zonas; pedaços inválidos são ignorados.
pub fn zonas_de(texto: &str) -> Vec<Zona> {
    texto
        .split(';')
        .filter_map(|p| {
            let n: Vec<f64> = p.split_whitespace().filter_map(|v| v.parse().ok()).collect();
            match n[..] {
                [x, y, w, h] if w > 0.0 && h > 0.0 => Some(Zona { x, y, w, h }),
                _ => None,
            }
        })
        .collect()
}

/// Caixa externa (com barra de título) da zona. `vao` só entra nos lados internos.
pub fn caixa(area: Ret, zona: Option<Zona>, vao: i32) -> Ret {
    let Some(z) = zona else { return area };
    let (ax, ay, aw, ah) = (area.loc.x, area.loc.y, area.size.w, area.size.h);
    let em = |base: i32, tam: i32, f: f64| (base as f64 + tam as f64 * f).round() as i32;
    let (mut x, mut y) = (em(ax, aw, z.x), em(ay, ah, z.y));
    let (mut x2, mut y2) = (em(ax, aw, z.x + z.w), em(ay, ah, z.y + z.h));
    if x > ax + 1 { x += vao }
    if y > ay + 1 { y += vao }
    if x2 < ax + aw - 1 { x2 -= vao }
    if y2 < ay + ah - 1 { y2 -= vao }
    ret(x, y, x2 - x, y2 - y)
}

/// Caixa externa → conteúdo do app (desconta a barra de título).
pub fn conteudo(externa: Ret, barra: i32) -> Ret {
    ret(externa.loc.x, externa.loc.y + barra, externa.size.w, externa.size.h - barra)
}

/// Conta da regra `move`: números, + - * / ( ) e as medidas do monitor e da janela.
pub fn calcular(conta: &str, medida: &dyn Fn(&str) -> Option<f64>) -> Option<f64> {
    fn pular(t: &mut &str) { *t = t.trim_start() }
    fn soma(t: &mut &str, m: &dyn Fn(&str) -> Option<f64>, fundo: u8) -> Option<f64> {
        let mut v = produto(t, m, fundo)?;
        loop {
            pular(t);
            if let Some(r) = t.strip_prefix('+') { *t = r; v += produto(t, m, fundo)? }
            else if let Some(r) = t.strip_prefix('-') { *t = r; v -= produto(t, m, fundo)? }
            else { return Some(v) }
        }
    }
    fn produto(t: &mut &str, m: &dyn Fn(&str) -> Option<f64>, fundo: u8) -> Option<f64> {
        let mut v = valor(t, m, fundo)?;
        loop {
            pular(t);
            if let Some(r) = t.strip_prefix('*') { *t = r; v *= valor(t, m, fundo)? }
            else if let Some(r) = t.strip_prefix('/') { *t = r; v /= valor(t, m, fundo)? }
            else { return Some(v) }
        }
    }
    fn valor(t: &mut &str, m: &dyn Fn(&str) -> Option<f64>, fundo: u8) -> Option<f64> {
        if fundo > 20 { return None }
        pular(t);
        if let Some(r) = t.strip_prefix('-') { *t = r; return Some(-valor(t, m, fundo + 1)?) }
        if let Some(r) = t.strip_prefix('(') {
            *t = r;
            let v = soma(t, m, fundo + 1)?;
            pular(t);
            *t = t.strip_prefix(')')?;
            return Some(v);
        }
        let fim = t.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.')).unwrap_or(t.len());
        let (p, r) = t.split_at(fim);
        *t = r;
        p.parse().ok().or_else(|| m(p))
    }
    let mut t = conta;
    let v = soma(&mut t, medida, 0)?;
    (t.trim().is_empty() && v.is_finite()).then_some(v)
}

/// Onde a regra `move` põe uma janela deste tamanho; `area` já é a tela sem as barras.
pub fn no_lugar(lugar: &(String, String), area: Ret, w: i32, h: i32) -> Option<Ret> {
    let medida = |n: &str| Some(match n {
        "monitor_w" => area.size.w, "monitor_h" => area.size.h, "window_w" => w, "window_h" => h, _ => return None,
    } as f64);
    let (x, y) = (calcular(&lugar.0, &medida)?, calcular(&lugar.1, &medida)?);
    Some(manter_na_area(ret(area.loc.x + x.round() as i32, area.loc.y + y.round() as i32, w, h), area))
}

pub fn externa(conteudo: Ret, barra: i32) -> Ret {
    ret(conteudo.loc.x, conteudo.loc.y - barra, conteudo.size.w, conteudo.size.h + barra)
}

/// 70% da área, no centro: para onde vai a janela que nunca teve lugar de solta.
pub fn centro_70(area: Ret) -> Ret {
    let (w, h) = ((area.size.w as f64 * 0.7) as i32, (area.size.h as f64 * 0.7) as i32);
    centralizar(area, w, h)
}

pub fn centralizar(area: Ret, w: i32, h: i32) -> Ret {
    let (w, h) = (w.min(area.size.w), h.min(area.size.h));
    ret(area.loc.x + (area.size.w - w) / 2, area.loc.y + (area.size.h - h) / 2, w, h)
}

/// Ocupa quase a área inteira: conta como maximizada.
pub fn cobre(externa: Ret, area: Ret) -> bool {
    externa.size.w as f64 >= area.size.w as f64 * 0.95 && externa.size.h as f64 >= area.size.h as f64 * 0.95
}

/// Traz a caixa para dentro da área sem mudar o tamanho (canto de cima tem prioridade).
pub fn manter_na_area(mut r: Ret, area: Ret) -> Ret {
    r.loc.x = r.loc.x.min(area.loc.x + area.size.w - r.size.w).max(area.loc.x);
    r.loc.y = r.loc.y.min(area.loc.y + area.size.h - r.size.h).max(area.loc.y);
    r
}

/// Onde a janela fica ao restaurar: o lugar lembrado, ou 70% no centro quando ele não
/// serve mais (não existe, saiu da tela ou é do tamanho da tela toda).
pub fn restaurada(lembrada: Option<Ret>, area: Ret, barra: i32) -> Ret {
    match lembrada {
        Some(g) if !cobre(externa(g, barra), area) && area.contains_rect(externa(g, barra)) => g,
        _ => conteudo(centro_70(area), barra),
    }
}

/// Arrastar a barra de uma maximizada: volta ao tamanho de solta com o cursor no mesmo
/// ponto relativo da barra.
pub fn soltar_sob_cursor(lembrada: Option<Ret>, area: Ret, barra: i32, cursor: (f64, f64), fx: f64, fy: f64) -> Ret {
    let t = restaurada(lembrada, area, barra).size;
    let x = (cursor.0 - t.w as f64 * fx).round() as i32;
    let y = (cursor.1 - fy).round() as i32 + barra;
    ret(x, y.max(area.loc.y + barra), t.w, t.h)
}

/// Encaixe ao encostar o cursor na borda durante o arrasto (como no Windows 11).
pub fn encaixe_da_borda(tela: Ret, cursor: (f64, f64)) -> Option<Modo> {
    let (x, y) = (cursor.0 as i32 - tela.loc.x, cursor.1 as i32 - tela.loc.y);
    let (w, h) = (tela.size.w, tela.size.h);
    let (esq, dir, topo, base) = (x <= 2, x >= w - 3, y <= 2, y >= h - 3);
    let z = |x, y, w, h| Some(Modo::Zona(Zona { x, y, w, h }));
    let canto = h / 6;
    match () {
        _ if esq && y < canto => z(0.0, 0.0, 0.5, 0.5),
        _ if esq && y > h - canto => z(0.0, 0.5, 0.5, 0.5),
        _ if dir && y < canto => z(0.5, 0.0, 0.5, 0.5),
        _ if dir && y > h - canto => z(0.5, 0.5, 0.5, 0.5),
        _ if esq => z(0.0, 0.0, 0.5, 1.0),
        _ if dir => z(0.5, 0.0, 0.5, 1.0),
        _ if topo && !base => Some(Modo::Max),
        _ => None,
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    const AREA: fn() -> Ret = || ret(0, 0, 1366, 736);

    #[test]
    fn regra_move_faz_as_contas() {
        let l = |x: &str, y: &str| no_lugar(&(x.into(), y.into()), AREA(), 244, 38);
        assert_eq!(l("(monitor_w-window_w-16)", "(monitor_h-window_h-16)"), Some(ret(1106, 682, 244, 38)));
        assert_eq!(l("monitor_w - monitor_h*4/25 - 400", "20"), Some(ret(848, 20, 244, 38)));
        assert_eq!(l("5000", "-9"), Some(ret(1122, 0, 244, 38)));   // nunca fora da tela
        for ruim in ["", "(1", "1+", "lixo", "1 2", "1/0"] { assert_eq!(l(ruim, "0"), None, "{ruim}") }
        assert_eq!(l(&"(".repeat(9999), "0"), None);
    }

    #[test]
    fn metades_cobrem_a_area_sem_sobrepor() {
        let z = zonas_de(METADES);
        let (a, b) = (caixa(AREA(), Some(z[0]), 0), caixa(AREA(), Some(z[1]), 0));
        assert_eq!(a, ret(0, 0, 683, 736));
        assert_eq!(b.loc.x, a.loc.x + a.size.w);
        assert_eq!(b.loc.x + b.size.w, 1366);
    }
    #[test]
    fn vao_so_nos_lados_internos() {
        let z = zonas_de(METADES);
        assert_eq!(caixa(AREA(), Some(z[0]), 5), ret(0, 0, 678, 736));
        assert_eq!(caixa(AREA(), Some(z[1]), 5), ret(688, 0, 678, 736));
    }
    #[test]
    fn maximizada_desconta_a_barra() {
        assert_eq!(conteudo(caixa(AREA(), None, 5), ALTURA_BARRA), ret(0, 24, 1366, 712));
        assert_eq!(externa(conteudo(AREA(), 24), 24), AREA());
    }
    #[test]
    fn restaurar_volta_ao_lugar_ou_ao_centro() {
        let g = ret(100, 100, 600, 400);
        assert_eq!(restaurada(Some(g), AREA(), 24), g);
        let c = conteudo(centro_70(AREA()), 24);
        assert_eq!(restaurada(None, AREA(), 24), c);
        assert_eq!(restaurada(Some(ret(0, 24, 1366, 712)), AREA(), 24), c);
        assert_eq!(restaurada(Some(ret(1200, 100, 600, 400)), AREA(), 24), c);
        // a barra de título ficaria fora da tela
        assert_eq!(restaurada(Some(ret(100, 10, 600, 400)), AREA(), 24), c);
    }
    #[test]
    fn dialogo_maior_que_a_tela_mostra_o_topo() {
        let r = manter_na_area(ret(500, 500, 400, 900), AREA());
        assert_eq!((r.loc.x, r.loc.y), (500, 0));
    }
    #[test]
    fn cursor_fica_no_mesmo_ponto_da_barra() {
        let r = soltar_sob_cursor(Some(ret(100, 100, 600, 400)), AREA(), 24, (683.0, 10.0), 0.5, 10.0);
        assert_eq!((r.loc.x, r.loc.y, r.size.w), (383, 24, 600));
    }
    #[test]
    fn bordas_encaixam() {
        let t = ret(0, 0, 1366, 768);
        assert_eq!(encaixe_da_borda(t, (683.0, 0.0)), Some(Modo::Max));
        assert!(matches!(encaixe_da_borda(t, (0.0, 384.0)), Some(Modo::Zona(z)) if z.w == 0.5 && z.h == 1.0));
        assert!(matches!(encaixe_da_borda(t, (1365.0, 5.0)), Some(Modo::Zona(z)) if z.x == 0.5 && z.h == 0.5));
        assert_eq!(encaixe_da_borda(t, (683.0, 384.0)), None);
    }
    #[test]
    fn zonas_invalidas_sao_ignoradas() {
        assert_eq!(zonas_de("0 0 1 1;lixo;0 0 0 1").len(), 1);
    }
    #[test]
    fn layouts_cobrem_a_area_inteira() {
        for l in LAYOUTS {
            let area: f64 = l.iter().map(|z| z.w * z.h).sum();
            assert!((area - 1.0).abs() < 0.01, "{area}");
            for (i, a) in l.iter().enumerate() {
                for b in &l[i + 1..] {
                    let sobrepoe = a.x < b.x + b.w - 0.001 && b.x < a.x + a.w - 0.001 && a.y < b.y + b.h - 0.001 && b.y < a.y + a.h - 0.001;
                    assert!(!sobrepoe);
                }
            }
        }
    }
    #[test]
    fn paleta_de_layouts_aparece_no_topo() {
        let t = ret(0, 0, 1366, 768);
        assert!(!paleta_aberta(t, (683.0, 40.0), false));
        assert!(paleta_aberta(t, (683.0, 0.0), false));
        assert!(paleta_aberta(t, (683.0, 40.0), true));
        assert!(!paleta_aberta(t, (100.0, 40.0), true));
        assert_eq!(escolha_na_paleta(t, (520.0, 60.0)), Some((0, 0)));
        let o = opcao_da_paleta(t, 2);
        assert_eq!(escolha_na_paleta(t, ((o.loc.x + o.size.w / 2) as f64, (o.loc.y + o.size.h / 2) as f64)), Some((2, 1)));
        let q = opcao_da_paleta(t, 4);
        assert_eq!(escolha_na_paleta(t, ((q.loc.x + q.size.w - 8) as f64, (q.loc.y + q.size.h - 4) as f64)), Some((4, 3)));
        assert_eq!(escolha_na_paleta(t, (683.0, 300.0)), None);
    }
}
