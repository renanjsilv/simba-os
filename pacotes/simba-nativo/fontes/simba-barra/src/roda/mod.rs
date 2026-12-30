//! Roda de Arquivos (Shift + botão direito num arquivo): converter, ferramentas e ações em círculo, em volta do mouse.
//! `simba-barra roda [arquivos…]` abre a roda; `simba-barra roda-trabalho <modo> <opção> <arquivos…>` faz o serviço e mostra
//! o cartão de andamento; `roda-fazer` faz o mesmo sem tela, para scripts e testes. Sem arquivos, a roda deixa escolher.

mod motor;
mod trabalho;
pub use trabalho::{fazer, trabalhar};

use crate::{compositor, dados::{self, soltar, t}, escolher, sobreposta::{self, *}, tela::*, ui::*};
use motor::{Falta, Modo::{self, *}, Motores, Tipo};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym, Modifiers};
use std::{f32::consts::{PI, TAU}, io::Write, path::{Path, PathBuf}, process::{Command, Stdio}, sync::mpsc, time::Duration};
use tiny_skia::{FillRule, Paint, PathBuilder, Transform};

const FORA: f32 = 190.0;
const DENTRO: f32 = 84.0;
const ABAS: [(Modo, &str, &str); 3] = [(Converter, "Converter", "Shift"), (Ferramentas, "Ferramentas", "Ctrl"), (Acoes, "Ações", "Alt")];
const PERGUNTA: [&str; 2] = ["Mover para a Lixeira", "Cancelar"];

/// Este programa. Quem ficou aberto durante uma atualização se vê como "… (deleted)": o novo está no mesmo lugar.
pub fn eu() -> String { std::env::current_exe().map(|p| p.to_string_lossy().trim_end_matches(" (deleted)").to_string()).unwrap_or("simba-barra".into()) }
fn avisar(glifo: &str, s: &str) { soltar(&["simba-notification-send", "-g", glifo, s]) }
fn nome(p: &Path) -> String { p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned() }
fn quantos(l: &[PathBuf]) -> String { if let [a] = l { nome(a) } else { format!("{} {}", l.len(), t("arquivos")) } }
/// O texto fica com o `wl-copy`, que continua vivo depois que a roda some.
fn copiar(s: &str) -> bool {
    let Ok(mut f) = Command::new("wl-copy").args(["--type", "text/plain;charset=utf-8"]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else { return false };
    let ok = f.stdin.take().is_some_and(|mut i| i.write_all(s.as_bytes()).is_ok());
    ok && f.wait().is_ok_and(|s| s.success())
}
fn endereco(p: &Path) -> String { crate::area::uri(&p.to_string_lossy()) }
fn mostrar(l: &[PathBuf]) {
    let ok = zbus::blocking::Connection::session().and_then(|c| c.call_method(Some("org.freedesktop.FileManager1"), "/org/freedesktop/FileManager1", Some("org.freedesktop.FileManager1"), "ShowItems", &(l.iter().map(|p| endereco(p)).collect::<Vec<_>>(), "")));
    if ok.is_err() { if let Some(p) = l.first().and_then(|p| p.parent()) { soltar(&["xdg-open", &p.to_string_lossy()]) } }
}
/// O auxiliar da área de trabalho já sabe abrir atalhos e não deixa a pasta pessoal ir para a lixeira.
fn aux_area() -> String { std::env::var("SIMBA_AREA_AUX").unwrap_or(aux("area")) }
fn ver(p: &Path) {
    let (d, c, i) = ("org.gnome.NautilusPreviewer", "/org/gnome/NautilusPreviewer", "org.gnome.NautilusPreviewer2");
    let u = endereco(p);
    let ok = zbus::blocking::Connection::session().is_ok_and(|b| b.call_method(Some(d), c, Some(i), "ShowFile", &(&u, "", false, "")).or_else(|_| b.call_method(Some(d), c, Some(i), "ShowFile", &(&u, "", false))).is_ok());
    if !ok { soltar(&[&*aux_area(), "abrir", &p.to_string_lossy()]) }
}

pub fn glifo(op: &str) -> char {
    match op {
        "JPG" | "PNG" | "WEBP" | "HEIC" | "TIFF" | "AVIF" | "BMP" => '\u{F02E9}',
        "MP4" | "MOV" | "MKV" | "WEBM" | "AVI" | "WMV" | "GIF" => '\u{F0567}',
        "MP3" | "M4A" | "WAV" | "FLAC" | "OGG" | "OPUS" | "AIFF" | "WMA" => '\u{F0387}',
        "PDF" => '\u{F0226}', "PPTX" => '\u{F0428}', "EPUB" => '\u{F14F7}', "HTML" => '\u{F031D}', "MD" => '\u{F0354}', "SRT" | "VTT" => '\u{F0A16}',
        "XLSX" | "ODS" | "CSV" | "TSV" => '\u{F04EB}', "ZIP" | "TAR" | "GZIP" => '\u{F05C4}', "SHA-256" => '\u{F0423}',
        "Copiar caminho" => '\u{F0339}', "Mostrar na pasta" => '\u{F0770}', "Abrir" => '\u{F03CC}', "Pré-visualizar" => '\u{F0208}', "Excluir" | "Mover para a Lixeira" => '\u{F0A7A}', "Cancelar" => '\u{F0156}',
        "Reduzir para 1280" => '\u{F0A68}', "Comprimir" => '\u{F0615}', "Tirar metadados" => '\u{F1221}', "Girar 90°" => '\u{F0467}', "Tons de cinza" => '\u{F0197}',
        "Tirar o som" => '\u{F0581}', "Primeiros 10 s" | "Primeiros 30 s" => '\u{F051B}', "Extrair quadro" => '\u{F0100}', "Normalizar" => '\u{F147D}', "Mono" => '\u{F04C3}',
        "Copiar texto" => '\u{F018F}', "Contar palavras" => '\u{F0199}',
        _ => '\u{F0219}',
    }
}

struct Roda {
    arqs: Vec<PathBuf>, modo: Modo, motores: Option<Motores>, chega: mpsc::Receiver<Motores>,
    ops: Vec<&'static str>, faltas: Vec<Option<Falta>>, sel: Option<usize>, excluir: bool, aviso: Option<Falta>,
    /// Onde o mouse estava ao abrir, na tela; e o centro da roda, que não sai dela.
    alvo: (f32, f32), centro: (f32, f32), mudou: bool, rato: (f32, f32), fim: Option<i32>,
}
impl Roda {
    fn refazer(&mut self) {
        (self.sel, self.aviso) = (None, None);
        self.ops = if self.excluir { PERGUNTA.to_vec() } else { motor::opcoes(&self.arqs, self.modo) };
        self.faltas = self.ops.iter().map(|o| if self.excluir { None } else { self.arqs.iter().find_map(|a| self.motores.as_ref()?.falta(a, self.modo, o)) }).collect();
    }
    fn trocar(&mut self, m: Modo) { if !self.excluir && self.modo != m { self.modo = m; self.refazer() } }
    fn andar(&mut self, d: isize) { let n = self.ops.len() as isize; self.aviso = None; self.sel = Some(match self.sel { None => if d > 0 { 0 } else { n - 1 }, Some(i) => (i as isize + d).rem_euclid(n) } as usize) }
    /// Qual pedaço está neste ponto da tela.
    fn em(&self, p: (f32, f32)) -> Option<usize> {
        let (x, y) = (p.0 - self.centro.0, p.1 - self.centro.1);
        if !(DENTRO..=FORA).contains(&x.hypot(y)) { return None }
        let passo = TAU / self.ops.len() as f32;
        Some((((y.atan2(x) + PI / 2.0 + passo / 2.0).rem_euclid(TAU)) / passo) as usize % self.ops.len())
    }
    fn aplicar(&mut self) {
        let Some(i) = self.sel else { return };
        if self.arqs.is_empty() { self.escolher(); return }
        if let Some(f) = self.faltas[i].clone() { self.aviso = Some(f); return }
        let op = self.ops[i];
        let cam: Vec<String> = self.arqs.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        match op {
            _ if self.modo != Acoes => {
                // num escopo só dele: fechar o programa de onde veio o clique não derruba a conversão
                let mut c = vec!["simba-app".to_string(), "--".into(), eu(), "roda-trabalho".into(), trabalho::modo_nome(self.modo).into(), op.into()];
                c.extend(cam);
                soltar(&c);
            }
            "Copiar caminho" => { let ok = copiar(&cam.join("\n")); avisar("󰌹", &t(if !ok { "Não foi possível copiar" } else if cam.len() > 1 { "Caminhos copiados" } else { "Caminho copiado" })) }
            "Mostrar na pasta" => mostrar(&self.arqs),
            "Abrir" => for c in &cam { dados::saida(&[&aux_area(), "abrir", c]); },
            "Pré-visualizar" => ver(&self.arqs[0]),
            "Excluir" => { self.excluir = true; self.refazer(); return }
            "Mover para a Lixeira" => {
                let a = aux_area();
                let mut c = vec![&*a, "lixeira"];
                c.extend(cam.iter().map(|s| &**s));
                dados::saida(&c);
                let ficou = self.arqs.iter().filter(|p| p.symlink_metadata().is_ok()).count();
                if ficou > 0 { avisar("󰀨", &format!("{} {ficou}", t("Não foram para a Lixeira:"))) } else { avisar("󰩺", &format!("{} {}", quantos(&self.arqs), t("na Lixeira"))) }
            }
            _ => { self.excluir = false; self.refazer(); return }
        }
        self.fim = Some(0);
    }
    fn voltar(&mut self) { if self.excluir || self.aviso.is_some() { self.excluir = false; self.refazer() } else { self.fim = Some(0) } }
    /// A janela de escolher fica por baixo da roda, então só abre depois que ela sai; volta com os arquivos.
    fn escolher(&mut self) { soltar(&[&*eu(), "roda-escolher"]); self.fim = Some(0) }
    fn instalar(&mut self) {
        if let Some((p, _)) = self.aviso.as_ref().and_then(|f| f.pacote) { soltar(&["simba-launch-floating-terminal-with-presentation", &format!("simba-pkg-add {p}")]); self.fim = Some(0) }
    }
}
impl Cena for Roda {
    fn fim(&self) -> Option<i32> { self.fim }
    fn segue_o_mouse(&self) -> bool { self.mudou }
    fn passo(&mut self) -> Option<Duration> {
        if self.motores.is_some() { return None }
        match self.chega.try_recv() {
            Ok(m) => { self.motores = Some(m); let s = self.sel; self.refazer(); self.sel = s; Some(Duration::from_millis(1)) }
            Err(_) => Some(Duration::from_millis(60)),
        }
    }
    fn pedido(&mut self, p: &str) {
        if let Ok(l) = serde_json::from_str::<Vec<String>>(p) { self.arqs = l.into_iter().map(PathBuf::from).collect(); self.excluir = false; self.refazer() }
    }
    fn ponteiro(&mut self, _: &str, p: (f32, f32), botao: Option<(u32, bool)>) {
        self.rato = p;
        let e = self.em(p);
        self.mudou = e != self.sel && (e.is_some() || self.sel.is_some());
        if self.mudou { self.sel = e; if e.is_some() { self.aviso = None } }
        if let Some((0x111, true)) = botao { self.voltar() }
    }
    fn clique(&mut self, a: Option<Acao>) {
        match a {
            Some(Acao::Opcao(i, _)) => self.trocar(ABAS[i].0),
            Some(Acao::Id("instalar")) => self.instalar(),
            Some(Acao::Id("escolher")) => self.escolher(),
            Some(Acao::Id("roda")) if (self.rato.0 - self.centro.0).hypot(self.rato.1 - self.centro.1) <= FORA + 6.0 => self.aplicar(),
            _ => self.fim = Some(0),
        }
    }
    fn tecla(&mut self, e: &KeyEvent, m: &Modifiers) {
        match e.keysym {
            Keysym::Escape => self.voltar(),
            Keysym::Shift_L | Keysym::Shift_R => self.trocar(Converter),
            Keysym::Control_L | Keysym::Control_R => self.trocar(Ferramentas),
            Keysym::Alt_L | Keysym::Alt_R | Keysym::Meta_L => self.trocar(Acoes),
            Keysym::Tab | Keysym::ISO_Left_Tab => { let i = ABAS.iter().position(|a| a.0 == self.modo).unwrap_or(0); self.trocar(ABAS[(i + if m.shift { 2 } else { 1 }) % 3].0) }
            Keysym::Right | Keysym::Down => self.andar(1),
            Keysym::Left | Keysym::Up => self.andar(-1),
            Keysym::Return | Keysym::KP_Enter | Keysym::space => if self.aviso.is_some() { self.instalar() } else if self.arqs.is_empty() { self.escolher() } else { self.aplicar() },
            _ => {}
        }
    }
    fn desenhar(&mut self, ui: &mut Ui, o: &Onde) {
        let c = ui.c;
        // abas em cima e dica embaixo: tudo tem de caber em volta da roda
        let meio = |v: f32, antes: f32, depois: f32, max: f32| if max < antes + depois { (max - depois + antes) / 2.0 } else { v.clamp(antes, max - depois) };
        let ct = (meio(self.alvo.0, FORA + 12.0, FORA + 12.0, o.w).round(), meio(self.alvo.1, FORA + 58.0, FORA + 40.0, o.h).round());
        self.centro = ct;
        ui.t.caixa(ret(0.0, 0.0, o.w, o.h), 0.0, Cor(0, 0, 0, 255).alfa(0.16));
        let roda = |r: f32| ret(ct.0 - r, ct.1 - r, 2.0 * r, 2.0 * r);
        for (d, a) in [(10.0, 0.05), (7.0, 0.07), (4.0, 0.1)] { ui.t.caixa(ret(ct.0 - FORA - d, ct.1 - FORA - d + 3.0, 2.0 * (FORA + d), 2.0 * (FORA + d)), FORA + d, Cor(0, 0, 0, 255).alfa(a)) }
        ui.t.caixa(roda(FORA + 6.0), FORA + 6.0, c.fundo);
        ui.t.borda(roda(FORA + 6.0), FORA + 6.0, c.texto.alfa(0.14));
        ui.zona(roda(FORA + 6.0), Acao::Id("roda"));
        let n = self.ops.len();
        let passo = TAU / n as f32;
        for (i, op) in self.ops.iter().enumerate() {
            let (sel, ok) = (self.sel == Some(i), self.faltas[i].is_none() && !self.arqs.is_empty());
            let perigo = *op == "Mover para a Lixeira";
            let ang = -PI / 2.0 + i as f32 * passo;
            let fundo = match (sel, ok) { (true, true) => if perigo { c.aviso } else { c.realce() }, (true, false) => c.fundo.mistura(c.texto, 0.16), (_, true) => c.fundo.mistura(c.texto, 0.09), _ => c.fundo.mistura(c.texto, 0.04) };
            pedaco(ui.t, ct, ang, passo, fundo);
            let tinta = match (sel, ok) { (true, true) => if perigo { if c.aviso.luz() > 0.55 { Cor(0, 0, 0, 255) } else { Cor(255, 255, 255, 255) } } else { c.sobre_realce() }, (_, true) => c.texto, _ => c.texto.alfa(0.36) };
            let r = (FORA + DENTRO) / 2.0 + 1.0;
            let (x, y) = (ct.0 + ang.cos() * r, ct.1 + ang.sin() * r);
            let l = ui.t.letras.quebrar(&t(op), 11.5, if n <= 3 { 130.0 } else if n <= 6 { 108.0 } else { 88.0 }, 2);
            let alto = 26.0 + 14.0 * l.len() as f32;
            ui.t.simbolo(glifo(op), 22.0, tinta, ret(x - 14.0, y - alto / 2.0, 28.0, 24.0));
            for (j, l) in l.iter().enumerate() { ui.t.texto(l, 11.5, true, tinta, ret(x - 66.0, y - alto / 2.0 + 27.0 + 14.0 * j as f32, 132.0, 14.0), Al::Meio); }
        }
        self.miolo(ui, ct);
        self.abas(ui, ct);
        let dica = t(if self.excluir { "Dá para restaurar depois, pela Lixeira" } else { "Setas e Enter escolhem · Esc fecha" });
        let w = ui.t.letras.largura(&dica, 11.0, false) + 24.0;
        let r = ret((ct.0 - w / 2.0).round(), ct.1 + FORA + 13.0, w, 22.0);
        ui.t.caixa(r, 11.0, c.fundo.alfa(0.9));
        ui.t.texto(&dica, 11.0, false, c.texto2(), r, Al::Meio);
    }
}
impl Roda {
    /// O centro: o que o mouse aponta, por que não dá, ou de quem se está falando.
    fn miolo(&self, ui: &mut Ui, ct: (f32, f32)) {
        let c = ui.c;
        let largo = 138.0;
        let mut linhas: Vec<(String, f32, bool, Cor)> = vec![];
        let mut por = |ui: &Ui, s: &str, px: f32, forte: bool, cor: Cor, max: usize| for l in ui.t.letras.quebrar(s, px, largo, max) { linhas.push((l, px, forte, cor)) };
        let falta = self.aviso.as_ref().or_else(|| self.faltas.get(self.sel?)?.as_ref());
        let mut botao = None;
        if self.arqs.is_empty() {
            por(ui, &t("Nenhum arquivo"), 13.0, true, c.texto, 2);
            botao = Some(("Escolher…", "escolher"));
        } else if self.excluir {
            por(ui, &t("Excluir?"), 14.0, true, c.texto, 1);
            por(ui, &quantos(&self.arqs), 11.0, false, c.texto2(), 3);
        } else {
            match self.sel.or(self.aviso.as_ref().map(|_| 0)) {
                Some(i) => { if self.sel.is_some() { por(ui, &t(self.ops[i]), 14.0, true, c.texto, 2) } if let Some(f) = falta { por(ui, &f.texto, 11.0, false, c.texto2(), 4) } else { por(ui, &quantos(&self.arqs), 11.0, false, c.texto2(), 2) } }
                None => { por(ui, &quantos(&self.arqs), 13.0, true, c.texto, 3); if let [a] = &self.arqs[..] { por(ui, &t(tipo_nome(Tipo::de(a))), 11.0, false, c.texto2(), 1) } }
            }
            if self.aviso.as_ref().is_some_and(|f| f.pacote.is_some()) { botao = Some(("Instalar", "instalar")) }
        }
        let alto: f32 = linhas.iter().map(|l| l.1 + 5.0).sum::<f32>() + if botao.is_some() { 40.0 } else { 0.0 };
        let mut y = ct.1 - alto / 2.0;
        for (s, px, forte, cor) in linhas { ui.t.texto(&s, px, forte, cor, ret(ct.0 - largo / 2.0, y, largo, px + 5.0), Al::Meio); y += px + 5.0 }
        if let Some((s, id)) = botao {
            let s = t(s);
            let w = ui.t.letras.largura(&s, 12.0, true) + 28.0;
            let r = ret((ct.0 - w / 2.0).round(), (y + 10.0).round(), w, 28.0);
            ui.t.caixa(r, 14.0, c.realce());
            ui.toque(r, 14.0, Acao::Id(id));
            ui.t.texto(&s, 12.0, true, c.sobre_realce(), r, Al::Meio);
        }
    }
    fn abas(&self, ui: &mut Ui, ct: (f32, f32)) {
        if self.excluir { return }
        let c = ui.c;
        let ws: Vec<f32> = ABAS.iter().map(|a| ui.t.letras.largura(&t(a.1), 12.0, true) + ui.t.letras.largura(a.2, 10.0, false) + 32.0).collect();
        let w = ws.iter().sum::<f32>() + 8.0;
        let r = ret((ct.0 - w / 2.0).round(), ct.1 - FORA - 50.0, w, 36.0);
        ui.t.caixa(r, 18.0, c.fundo);
        ui.t.borda(r, 18.0, c.texto.alfa(0.14));
        ui.zona(r, Acao::Nada);
        let mut x = r.x + 4.0;
        for (i, (m, s, tecla)) in ABAS.iter().enumerate() {
            let q = ret(x, r.y + 4.0, ws[i], 28.0);
            let usa = *m == self.modo;
            if usa { ui.t.caixa(q, 14.0, c.realce()) }
            ui.toque(q, 14.0, Acao::Opcao(i, 0));
            let cor = if usa { c.sobre_realce() } else { c.texto };
            let l = ui.t.texto(&t(s), 12.0, true, cor, ret(q.x + 12.0, q.y, q.w - 12.0, q.h), Al::Esq);
            ui.t.texto(tecla, 10.0, false, cor.alfa(0.6), ret(q.x + 12.0 + l + 7.0, q.y, 50.0, q.h), Al::Esq);
            x += ws[i];
        }
    }
}
fn tipo_nome(k: Tipo) -> &'static str {
    use Tipo::*;
    match k { Imagem => "Imagem", Video => "Vídeo", Audio => "Áudio", Documento => "Documento", Pdf => "PDF", Slides => "Apresentação", Planilha => "Planilha", Legenda => "Legenda", Compactado => "Arquivo compactado", Outro => "Arquivo", Pasta => "Pasta" }
}
/// Um pedaço da roda, com os cantos arredondados e um vão até o vizinho.
fn pedaco(tl: &mut Tela, ct: (f32, f32), ang: f32, passo: f32, cor: Cor) {
    let vao = 2.5;   // metade do vão, em pontos: igual na borda de dentro e na de fora
    let k = 12.0;
    let ponto = |r: f32, a: f32| (ct.0 + r * a.cos(), ct.1 + r * a.sin());
    let lado = |r: f32| (vao / r).asin();
    let (ini, fim) = (ang - passo / 2.0, ang + passo / 2.0);
    let mut b = PathBuilder::new();
    let arco = |b: &mut PathBuilder, r: f32, de: f32, ate: f32| { let n = (((ate - de).abs() * r / 3.0).ceil() as usize).max(2); for i in 0..=n { let p = ponto(r, de + (ate - de) * i as f32 / n as f32); if b.is_empty() { b.move_to(p.0, p.1) } else { b.line_to(p.0, p.1) } } };
    let quina = |b: &mut PathBuilder, r: f32, a: f32, r2: f32, a2: f32| { let (q, p) = (ponto(r, a), ponto(r2, a2)); b.quad_to(q.0, q.1, p.0, p.1) };
    let (f, d) = (FORA, DENTRO);
    arco(&mut b, f, ini + lado(f) + k / f, fim - lado(f) - k / f);
    quina(&mut b, f, fim - lado(f), f - k, fim - lado(f - k));
    let p = ponto(d + k, fim - lado(d + k)); b.line_to(p.0, p.1);
    quina(&mut b, d, fim - lado(d), d, fim - lado(d) - k / d);
    arco(&mut b, d, fim - lado(d) - k / d, ini + lado(d) + k / d);
    quina(&mut b, d, ini + lado(d), d + k, ini + lado(d + k));
    let p = ponto(f - k, ini + lado(f - k)); b.line_to(p.0, p.1);
    quina(&mut b, f, ini + lado(f), f, ini + lado(f) + k / f);
    b.close();
    let Some(p) = b.finish() else { return };
    let mut tinta = Paint::default();
    tinta.set_color_rgba8(cor.0, cor.1, cor.2, cor.3);
    tinta.anti_alias = true;
    tl.pm.fill_path(&p, &tinta, FillRule::Winding, Transform::from_scale(tl.esc, tl.esc), None);
}

/// Caminhos ou endereços file://, sem repetir e só do que existe.
fn ler_arquivos(a: &[String]) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = vec![];
    for s in a.iter().skip_while(|s| *s == "--") {
        let p = crate::colar::caminho(s).unwrap_or(s.clone());
        if let Ok(p) = std::path::absolute(&p) { if p.symlink_metadata().is_ok() && !v.contains(&p) { v.push(p) } }
    }
    v
}
pub fn rodar(a: &[String]) -> i32 {
    let arqs = ler_arquivos(a);
    if arqs.is_empty() && a.iter().any(|s| s != "--") { eprintln!("simba-barra: {}", t("O arquivo não existe mais")); return 1 }
    let lista = serde_json::to_string(&arqs.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>()).unwrap_or_default();
    let Some(ouvido) = sobreposta::unica("roda", &lista) else { return 0 };
    let p = compositor::pedir("cursorpos");
    let mut n = p.split(',').filter_map(|x| x.trim().parse::<f32>().ok());
    let (x, y) = (n.next().unwrap_or(0.0), n.next().unwrap_or(0.0));
    let telas = escolher::telas();
    let onde = telas.iter().find(|(_, r)| ret(r[0] as f32, r[1] as f32, r[2] as f32, r[3] as f32).tem((x, y))).or(telas.first());
    let (monitor, alvo) = onde.map_or((String::new(), (x, y)), |(n, r)| (n.clone(), (x - r[0] as f32, y - r[1] as f32)));
    let (tx, chega) = mpsc::channel();
    std::thread::spawn(move || { let _ = tx.send(Motores::achar()); });
    let mut r = Roda { arqs, modo: Converter, motores: None, chega, ops: vec![], faltas: vec![], sel: None, excluir: false, aviso: None, alvo, centro: alvo, mudou: false, rato: alvo, fim: None };
    r.refazer();
    sobreposta::rodar(Box::new(r), Opcoes { monitor, ..Opcoes::cheia("simba-roda") }, Some(ouvido))
}
/// `roda-escolher`: a janela de arquivos e, com a escolha feita, a roda.
pub fn escolher_arquivos() -> i32 {
    let s = dados::saida(&["zenity", "--file-selection", "--multiple", "--separator=\n", &format!("--title={}", t("Escolha os arquivos"))]);
    let mut c = vec![eu(), "roda".into(), "--".into()];
    c.extend(s.lines().filter(|l| !l.is_empty()).map(String::from));
    if c.len() > 3 { soltar(&c) }
    0
}
