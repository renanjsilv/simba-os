//! Abertura de um app Android: um cartão do tamanho e no lugar da janela que vai nascer, com o ícone do app
//! pulsando, enquanto o Android liga e o app sobe. Quando a janela aparece por baixo, ele se desfaz em cima dela.
//! `simba-barra abrindo <pacote> [pid] [nome]`; quem abre o app (`apk/play.py`) conta o andamento pelo soquete
//! `$XDG_RUNTIME_DIR/simba-abrindo.sock`: `ligando <segundos>`, `abrindo`, `pronto`, `erro <texto>`, `fim`.

use crate::{compositor, dados::{self, t}, sobreposta::{self, *}, tela::*, ui::*};
use smithay_client_toolkit::shell::wlr_layer::Layer;
use std::{f32::consts::TAU, time::{Duration, Instant}};
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};

const BARRA: f32 = 32.0; // barra de título, acima do conteúdo
const RAIO: f32 = 12.0;
const LIMITE: Duration = Duration::from_secs(240);

/// Largura e altura do conteúdo da janela, como o `alvo()` do janelas.py.
fn tamanho(modo: &serde_json::Value, ori: &serde_json::Value, util: (f32, f32)) -> (f32, f32) {
    let (mw, mh) = (util.0, util.1 - BARRA);
    let deitado = ori["escolha"].as_str().or(ori["apk"].as_str()) == Some("paisagem");
    if deitado && modo["max"] == true { return (mw, mh) }
    let alto = (mh * 0.92).floor();
    if !deitado { return ((alto * 9.0 / 16.0).floor(), alto) }
    let w = (mw * 0.8).floor();
    if w * 10.0 / 16.0 > alto { ((alto * 1.6).floor(), alto) } else { (w, (w * 10.0 / 16.0).floor()) }
}
/// A cor que mais aparece no ícone, sem contar cinzas; `None` em ícone sem cor.
fn cor_do_icone(p: &Pixmap) -> Option<Cor> {
    let (mut s, mut n) = ([0.0f32; 3], 0.0);
    for q in p.pixels().iter().filter(|q| q.alpha() > 200) {
        let q = q.demultiply();
        let v = [q.red(), q.green(), q.blue()].map(|v| v as f32);
        let k = (v[0].max(v[1]).max(v[2]) - v[0].min(v[1]).min(v[2])) / 255.0;
        if k < 0.2 { continue }
        for i in 0..3 { s[i] += v[i] * k * k }
        n += k * k;
    }
    (n > p.pixels().len() as f32 * 0.01).then(|| Cor((s[0] / n).round() as u8, (s[1] / n).round() as u8, (s[2] / n).round() as u8, 255))
}
/// Luz redonda que some para fora.
fn luz(px: u32, c: Cor) -> Option<Pixmap> {
    let mut p = Pixmap::new(px, px)?;
    let m = px as f32 / 2.0;
    for (i, q) in p.data_mut().chunks_exact_mut(4).enumerate() {
        let (x, y) = ((i as u32 % px) as f32 + 0.5 - m, (i as u32 / px) as f32 + 0.5 - m);
        let a = (1.0 - (x * x + y * y).sqrt() / m).max(0.0).powi(2);
        // granulado de meio tom: sem ele, a passagem suave vira degraus na tela
        let g = ((i as u32).wrapping_mul(0x9E37_79B1) >> 24) as f32 / 255.0;
        for (k, v) in [c.0, c.1, c.2, 255].into_iter().enumerate() { q[k] = (v as f32 * a + g).min(a * 255.0) as u8 }
    }
    Some(p)
}
fn suave(k: f32) -> f32 { 1.0 - (1.0 - k.clamp(0.0, 1.0)).powi(3) }
/// Passa um pouco do ponto e volta.
fn mola(k: f32) -> f32 { let k = k.clamp(0.0, 1.0) - 1.0; 1.0 + 2.4 * k * k * k + 1.4 * k * k }

#[derive(PartialEq, Clone, Copy)]
enum Etapa { Chamando, Ligando, Abrindo, Pronto, Erro }
struct Abrindo {
    nome: String, icone: Option<Pixmap>, cor: Option<Cor>, luz: Option<Pixmap>, util: Ret, tam: (f32, f32), pid: i32,
    etapa: Etapa, recado: String, mudou: Instant, antes: String, nasceu: Instant, ligou: Instant, previsto: f32, feito: f32, visto: Instant,
    sai: Option<Instant>, real: Option<Ret>, letras: Moldada, forte: Moldada, conferiu: Instant, fim: Option<i32>,
}
impl Abrindo {
    fn texto(&self) -> String {
        match self.etapa {
            Etapa::Ligando if self.ligou.elapsed().as_secs_f32() > self.previsto * 1.5 => t("Quase lá, só mais um pouco"),
            Etapa::Ligando => t("Ligando o Android"),
            Etapa::Erro => self.recado.clone(),
            _ => t("Abrindo"),
        }
    }
    fn ir(&mut self, e: Etapa) {
        if self.etapa == e || self.sai.is_some() { return }
        let antes = self.texto();
        (self.etapa, self.mudou) = (e, Instant::now());
        self.antes = if antes == self.texto() { String::new() } else { antes };
    }
    fn sair(&mut self) { self.sai.get_or_insert_with(Instant::now); }
    /// Onde a janela do Android nasceu, com a barra de título.
    fn janela() -> Option<Ret> {
        let v: serde_json::Value = serde_json::from_str(&compositor::pedir("j/clients")).ok()?;
        let j = v.as_array()?.iter().find(|c| c["class"] == "Waydroid")?;
        let n = |k: &str, i: usize| j[k][i].as_f64().map(|v| v as f32);
        Some(ret(n("at", 0)?, n("at", 1)? - BARRA, n("size", 0)?, n("size", 1)? + BARRA))
    }
    fn lugar(&self) -> Ret {
        let (w, h) = (self.tam.0, self.tam.1 + BARRA);
        let r = ret((self.util.x + (self.util.w - w) / 2.0).round(), (self.util.y + (self.util.h - h) / 2.0).round(), w, h);
        let Some(q) = self.real else { return r };
        let k = suave(self.mudou.elapsed().as_secs_f32() / 0.18);
        let m = |a: f32, b: f32| a + (b - a) * k;
        ret(m(r.x, q.x), m(r.y, q.y), m(r.w, q.w), m(r.h, q.h))
    }
}
impl Cena for Abrindo {
    fn fim(&self) -> Option<i32> { self.fim }
    fn mao(&self) -> bool { true }
    fn tocavel(&self) -> Option<Ret> { self.sai.is_none().then(|| self.lugar()) }
    fn clique(&mut self, a: Option<Acao>) { if a == Some(Acao::Id("esconder")) { self.sair() } }
    fn pedido(&mut self, p: &str) {
        let (c, resto) = p.split_once(' ').unwrap_or((p, ""));
        match c {
            "ligando" => { self.previsto = resto.trim().parse().unwrap_or(20.0f32).clamp(4.0, 120.0); if self.etapa != Etapa::Ligando { self.ligou = Instant::now() } self.ir(Etapa::Ligando) }
            "abrindo" => self.ir(Etapa::Abrindo),
            "pronto" => { self.ir(Etapa::Pronto); self.real = Self::janela(); self.sair() }
            "erro" => { self.recado = resto.into(); self.ir(Etapa::Erro) }
            "fim" => self.sair(),
            _ => {}
        }
    }
    fn passo(&mut self) -> Option<Duration> {
        // quem estava abrindo o app morreu sem avisar: o cartão não fica preso na tela
        if self.conferiu.elapsed() > Duration::from_secs(1) {
            self.conferiu = Instant::now();
            let vivo = self.pid <= 0 || std::path::Path::new(&format!("/proc/{}", self.pid)).exists();
            if (!vivo && self.etapa != Etapa::Erro) || self.nasceu.elapsed() > LIMITE { self.sair() }
        }
        if self.etapa == Etapa::Erro && self.mudou.elapsed() > Duration::from_secs(8) { self.sair() }
        if self.sai.is_some_and(|s| s.elapsed() > Duration::from_millis(if self.etapa == Etapa::Pronto { 520 } else { 240 })) { self.fim = Some(0) }
        // entrando, trocando de etapa ou saindo: todo quadro. Parado esperando: 20 por segundo bastam,
        // e o processador fica para o Android, que é quem está com pressa
        let mexe = self.sai.is_some() || self.nasceu.elapsed().as_secs_f32() < 0.9 || self.mudou.elapsed().as_secs_f32() < 0.6;
        Some(if mexe { Duration::ZERO } else { Duration::from_millis(50) })
    }
    fn desenhar(&mut self, ui: &mut Ui, o: &Onde) {
        if self.util.w == 0.0 { self.util = ret(0.0, 0.0, o.w, o.h) }
        let (c, e, agora) = (ui.c, ui.t.esc, self.nasceu.elapsed().as_secs_f32());
        let dt = self.visto.elapsed().as_secs_f32().min(0.1);
        self.visto = Instant::now();
        // o quanto falta: enquanto liga, pela última vez que ligou; depois completa depressa
        let alvo = match self.etapa { Etapa::Chamando => 0.0, Etapa::Ligando => 0.9 * (1.0 - (-2.2 * self.ligou.elapsed().as_secs_f32() / self.previsto).exp()), _ => 1.0 };
        self.feito += (alvo - self.feito) * (dt * 6.0).min(1.0);

        let entra = suave(agora / 0.22);
        let pronto = self.etapa == Etapa::Pronto;
        let sai = self.sai.map_or(0.0, |s| (s.elapsed().as_secs_f32() / if pronto { 0.5 } else { 0.22 }).min(1.0));
        let forca = entra * (1.0 - sai * sai * (3.0 - 2.0 * sai));
        let cheio = self.lugar();
        let enc = (1.0 - entra) * 0.05 + if pronto { 0.0 } else { sai * 0.04 };
        let r = ret(cheio.x + cheio.w * enc / 2.0, cheio.y + cheio.h * enc / 2.0, cheio.w * (1.0 - enc), cheio.h * (1.0 - enc));
        let tinta = self.cor.unwrap_or(c.texto);
        let fundo = c.fundo.mistura(tinta, if self.cor.is_some() { 0.10 } else { 0.03 }).alfa(1.0);
        ui.cartao_de(r, RAIO, fundo, true);

        // luz da cor do ícone, respirando
        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h * 0.42);
        let lado = (r.w.min(r.h) * 0.98).round();
        if self.luz.is_none() { self.luz = luz(((lado * e) as u32).clamp(64, 900), tinta) }
        let corte = ui.t.corte.replace(r);
        if let Some(l) = &self.luz { ui.t.colado(l, ret(cx - lado / 2.0, cy - lado / 2.0, lado, lado), (if c.escuro() { 0.30 } else { 0.24 }) + 0.07 * (agora * TAU / 3.2).sin()) }

        let ic = (r.w * 0.27).clamp(72.0, 112.0);
        if self.etapa != Etapa::Erro {
            for i in 0..2 {
                let k = (agora / 2.6 + i as f32 / 2.0).fract();
                let (m, a) = (k * ic * 0.62, (1.0 - k).powi(2) * (k * 8.0).min(1.0) * 0.38);
                let q = ret(cx - ic / 2.0 - m, cy - ic / 2.0 - m, ic + 2.0 * m, ic + 2.0 * m);
                ui.t.borda(q, q.w / 2.0, tinta.alfa(a));
            }
        }
        if let Some(p) = &self.icone {
            let nasce = mola((agora - 0.05) / 0.45).max(0.0);
            let k = nasce * (1.0 + 0.022 * (agora * TAU / 2.6).sin()) * (1.0 + if pronto { 0.35 * suave(sai) } else { 0.0 }) * ic * e / p.width() as f32;
            let m = p.width() as f32 * k / 2.0;
            ui.t.pm.draw_pixmap(0, 0, p.as_ref(), &PixmapPaint { quality: FilterQuality::Bilinear, ..Default::default() }, Transform::from_scale(k, k).post_translate(cx * e - m, cy * e - m), None);
        }
        // nome e etapa
        let l = ui.t.letras;
        let mut y = cy + ic / 2.0 + 34.0;
        let sobe = 10.0 * (1.0 - suave((agora - 0.12) / 0.35));
        for s in self.forte.quebrar(l, &self.nome, 20.0, r.w - 48.0, 2) {
            ui.t.moldada(&self.forte, &s, 20.0, 0.0, cx - self.forte.largura(l, &s, 20.0, 0.0) / 2.0, y + sobe, |_| c.texto.alfa(suave((agora - 0.12) / 0.35)));
            y += self.forte.altura(20.0).0;
        }
        y += 8.0;
        let troca = if self.antes.is_empty() { 1.0 } else { suave(self.mudou.elapsed().as_secs_f32() / 0.3) };
        let erro = self.etapa == Etapa::Erro;
        for (s, a, dy) in [(self.antes.clone(), 1.0 - troca, -6.0 * troca), (self.texto(), troca, 6.0 * (1.0 - troca))] {
            if a < 0.02 || s.is_empty() { continue }
            for (i, s) in self.letras.quebrar(l, &s, 14.0, r.w - 56.0, 4).iter().enumerate() {
                ui.t.moldada(&self.letras, s, 14.0, 0.0, cx - self.letras.largura(l, s, 14.0, 0.0) / 2.0, y + dy + i as f32 * self.letras.altura(14.0).0, |_| c.texto.alfa(0.7 * a));
            }
        }
        if !erro {
            let b = ret(cx - 80.0, y + 38.0, 160.0, 4.0);
            ui.t.caixa(b, 2.0, c.texto.alfa(0.12));
            let forte = if self.cor.is_some() { c.texto.mistura(tinta, 0.8) } else { c.texto }.alfa(0.95);
            if matches!(self.etapa, Etapa::Ligando | Etapa::Pronto) || self.feito < 0.97 && self.ligou > self.nasceu {
                ui.t.caixa(ret(b.x, b.y, (b.w * self.feito).max(4.0), 4.0), 2.0, forte);
            } else {
                // sem conta de tempo: um traço que passeia
                let k = 0.5 - 0.5 * (agora * TAU / 1.7).cos();
                let w = 34.0 + 30.0 * (agora * TAU / 1.7).sin().abs();
                ui.t.caixa(ret(b.x + (b.w - w) * k, b.y, w, 4.0), 2.0, forte);
            }
            if self.etapa == Etapa::Ligando && r.h > 420.0 {
                let a = suave((self.ligou.elapsed().as_secs_f32() - 1.2) / 0.6);
                let s = t("Depois de ligado, os apps abrem na hora");
                let v = self.letras.quebrar(l, &s, 12.0, r.w - 48.0, 2);
                let h = self.letras.altura(12.0).0;
                for (i, s) in v.iter().enumerate() { ui.t.moldada(&self.letras, s, 12.0, 0.0, cx - self.letras.largura(l, s, 12.0, 0.0) / 2.0, r.baixo() - 26.0 - h * (v.len() - i) as f32, |_| c.texto.alfa(0.45 * a)); }
            }
        }
        // esconder: o app continua abrindo
        let x = ret(r.dir() - 40.0, r.y + 6.0, 32.0, 28.0);
        let em = ui.toque(x, 8.0, Acao::Id("esconder"));
        ui.t.simbolo('\u{F0156}', 15.0, c.texto.alfa(if em { 0.9 } else { 0.45 }), x);
        ui.t.corte = corte;

        if forca < 0.999 {
            let (pw, ph, m) = (ui.t.pm.width() as i32, ui.t.pm.height() as i32, (forca * 256.0) as u32);
            let (x0, x1) = ((((r.x - 5.0) * e) as i32).clamp(0, pw), (((r.dir() + 6.0) * e) as i32).clamp(0, pw));
            for y in (((r.y - 5.0) * e) as i32).clamp(0, ph)..(((r.baixo() + 6.0) * e) as i32).clamp(0, ph) {
                for v in &mut ui.t.pm.data_mut()[((y * pw + x0) * 4) as usize..((y * pw + x1) * 4) as usize] { *v = (*v as u32 * m >> 8) as u8 }
            }
        }
    }
}

fn pasta_dados() -> std::path::PathBuf { std::env::var_os("XDG_DATA_HOME").map(Into::into).unwrap_or(dados::casa().join(".local/share")) }
/// Nome do app Android, do atalho que o Waydroid cria.
pub fn nome_do_app(pkg: &str) -> Option<String> {
    let d = std::fs::read_to_string(pasta_dados().join(format!("applications/waydroid.{pkg}.desktop"))).ok()?;
    let v = |k: String| d.lines().find_map(|l| l.strip_prefix(&k).map(|s| s.trim().to_string()));
    let i = dados::idioma();
    v(format!("Name[{i}]=")).or(v(format!("Name[{}]=", i.split('_').next().unwrap_or("")))).or(v("Name=".into()))
}
/// `simba-barra abrindo <pacote> [pid] [nome]`
pub fn rodar(a: &[String]) -> i32 {
    let Some(pkg) = a.first().filter(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || "._".contains(c))) else { return 2 };
    // outro app já está abrindo: o cartão dele dá lugar a este
    // (a saída é animada: espera ele largar a trava, em vez de um tempo fixo)
    let mut l = None;
    let ate = Instant::now() + Duration::from_secs(3);
    while l.is_none() && Instant::now() < ate {
        l = sobreposta::unica("abrindo", "fim");
        if l.is_none() { std::thread::sleep(Duration::from_millis(40)) }
    }
    let Some(l) = l else { return 0 };
    let pasta = dados::estado().join("simba-android");
    let dado = pasta_dados();
    let icone = [dado.join(format!("waydroid/data/icons/{pkg}.png")), "/usr/share/icons/hicolor/scalable/apps/simba-android.svg".into()].iter().find_map(|p| carregar(&p.to_string_lossy(), 224));
    let nome = a.get(2).filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| nome_do_app(pkg).unwrap_or(pkg.clone()));
    // área livre do monitor em foco (sem a barra)
    let mons: serde_json::Value = serde_json::from_str(&compositor::pedir("j/monitors")).unwrap_or_default();
    let util = mons.as_array().and_then(|v| v.iter().find(|m| m["focused"] == true).or(v.first())).map(|m| {
        let (n, r) = (|k: &str| m[k].as_f64().unwrap_or(0.0) as f32, |i: usize| m["reserved"][i].as_f64().unwrap_or(0.0) as f32);
        let s = if n("scale") > 0.0 { n("scale") } else { 1.0 };
        ret(r(0), r(1), (n("width") / s).round() - r(0) - r(2), (n("height") / s).round() - r(1) - r(3))
    }).unwrap_or(ret(0.0, 0.0, 0.0, 0.0));
    let tam = tamanho(&dados::json(pasta.join("modo.json")), &dados::json(pasta.join("orientacoes.json"))[pkg.as_str()], if util.w > 0.0 { (util.w, util.h) } else { (1280.0, 720.0) });
    let m = |peso| Moldada::abrir("Adwaita Sans", peso).or_else(|| Moldada::abrir("sans-serif", peso)).expect("nenhuma fonte instalada");
    let agora = Instant::now();
    let cena = Abrindo { nome, cor: icone.as_ref().and_then(cor_do_icone), icone, luz: None, util, tam, pid: a.get(1).and_then(|p| p.parse().ok()).unwrap_or(0),
        etapa: Etapa::Chamando, recado: String::new(), mudou: agora, antes: String::new(), nasceu: agora, ligou: agora, previsto: 20.0, feito: 0.0, visto: agora,
        sai: None, real: None, letras: m(400.0), forte: m(600.0), conferiu: agora, fim: None };
    sobreposta::rodar(Box::new(cena), Opcoes { teclado: false, mouse: false, surgir: false, camada: Layer::Top, ..Opcoes::cheia("simba-abrindo") }, Some(l))
}

#[cfg(test)]
mod testes {
    use super::*;
    use serde_json::json;
    #[test]
    fn tamanho_igual_ao_da_janela() {
        let u = (1366.0, 736.0);
        assert_eq!(tamanho(&json!({}), &json!({}), u), (363.0, 647.0));
        assert_eq!(tamanho(&json!({"max": true}), &json!({"apk": "retrato"}), u), (363.0, 647.0));
        assert_eq!(tamanho(&json!({}), &json!({"apk": "paisagem"}), u), (1035.0, 647.0));
        assert_eq!(tamanho(&json!({"max": true}), &json!({"apk": "livre", "escolha": "paisagem"}), u), (1366.0, 704.0));
        assert_eq!(tamanho(&json!({}), &json!({"apk": "paisagem", "escolha": "retrato"}), u), (363.0, 647.0));
    }
    #[test]
    fn cor_ignora_cinza() {
        let mut p = Pixmap::new(10, 10).unwrap();
        p.fill(tiny_skia::Color::from_rgba8(90, 90, 90, 255));
        assert!(cor_do_icone(&p).is_none());
        for q in p.data_mut().chunks_exact_mut(4).take(30) { q.copy_from_slice(&[220, 20, 30, 255]) }
        assert_eq!(cor_do_icone(&p), Some(Cor(220, 20, 30, 255)));
    }
}
