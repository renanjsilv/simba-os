//! Personalização: tema, loja de temas, papel de parede, tipografia, ícones,
//! menu Iniciar e tema de inicialização. Tudo aplicado na hora pelos comandos do Simba.
use super::*;
use serde_json::{json, Value};
use std::{cell::RefCell, collections::HashMap, time::{Duration, Instant}};
use tiny_skia::Pixmap;

const BIN: &str = "/usr/share/simba-apps/configuracoes";
fn bin(n: &str) -> String { format!("{BIN}/{n}") }

pub fn nova() -> Box<dyn Pagina> {
    let mut p = Pers::default();
    p.texto_tam = 12.0;
    p.estilo_barra = "tema".into();
    p.loja_limite = 24;
    p.compositor = [0.0, 1.0, 1.0, 2.0];
    p.carregar();
    p.carregar_boot();
    p.carregar_icones();
    p.ler_nome();
    p.compositor_t = Tarefa::nova(|| {
        let v = |o: &str, ch: &str, padrao: f32| serde_json::from_str::<Value>(&crate::compositor::pedir(&format!("j/getoption {o}"))).ok().and_then(|v| v[ch].as_f64()).map_or(padrao, |x| x as f32);
        [v("decoration:rounding", "int", 0.0), v("decoration:active_opacity", "float", 1.0), v("decoration:inactive_opacity", "float", 1.0), v("general:border_size", "int", 2.0)]
    });
    p.quando = Some(Instant::now());
    Box::new(p)
}

/// O que fazer quando um comando termina.
enum Depois {
    LerTemas, LerFundos, LerFontes, LerFonte, LerTam, LerIcones, LerBarra, LerBoot, PreviasBoot(u8),
    Tema(String), Fundo, ProximoFundo, Escolher, RemoverTema(String), RemoverFundo, Fonte(String), Tamanho(f32), TamanhoReset,
    AplicarIcones, InstalarIcones(String, bool), ReverIcones, Loja, Previas(Vec<String>), InstalarLoja(String), Boot(String), Nada,
}

/// Fotos carregadas em segundo plano, já no tamanho e com os cantos arredondados.
#[derive(Default)]
struct Fotos { prontas: HashMap<String, Option<Pixmap>>, fila: HashMap<String, Tarefa<Option<Pixmap>>> }
impl Fotos {
    fn pegar(&mut self, chave: &str, f: impl FnOnce() -> Option<Pixmap> + Send + 'static) -> Option<&Pixmap> {
        if !self.prontas.contains_key(chave) {
            if let Some(t) = self.fila.get_mut(chave) {
                if t.pronta().is_some() { let v = self.fila.remove(chave).and_then(|t| t.valor).flatten(); self.prontas.insert(chave.into(), v); }
            } else if self.fila.len() < 4 {
                if self.prontas.len() > 400 { self.prontas.clear() }
                self.fila.insert(chave.into(), Tarefa::nova(f));
            }
        }
        self.prontas.get(chave)?.as_ref()
    }
}
/// Apaga os cantos (alfa pré-multiplicado).
fn arredondar(p: &mut Pixmap, raio: f32) {
    if raio <= 0.0 { return }
    let (w, h) = (p.width() as i32, p.height() as i32);
    let n = raio.ceil() as i32;
    let d = p.data_mut();
    for y in 0..h { for x in 0..w {
        let cx = if x < n { raio - x as f32 - 0.5 } else if x >= w - n { raio - (w - x) as f32 + 0.5 } else { continue };
        let cy = if y < n { raio - y as f32 - 0.5 } else if y >= h - n { raio - (h - y) as f32 + 0.5 } else { continue };
        if cx <= 0.0 || cy <= 0.0 { continue }
        let a = (raio - (cx * cx + cy * cy).sqrt() + 0.5).clamp(0.0, 1.0);
        for c in &mut d[((y * w + x) * 4) as usize..][..4] { *c = (*c as f32 * a).round() as u8 }
    } }
}
/// Foto cobrindo `r` (cortada), cantos com `raio`. Devolve se já estava pronta.
fn foto(fotos: &mut Fotos, k: &mut Kit, arq: &str, r: Ret, raio: f32, extra: &str) -> bool {
    if arq.is_empty() || !k.visivel(r) { return false }
    let e = k.t.esc;
    let (w, h, rr) = ((r.w * e).round().max(1.0) as u32, (r.h * e).round().max(1.0) as u32, raio * e);
    let a = arq.to_string();
    let chave = format!("{arq}|{w}x{h}|{rr}|{extra}");
    match fotos.pegar(&chave, move || { let mut p = cobrir(&a, w, h)?; arredondar(&mut p, rr); Some(p) }) { Some(p) => { k.t.colado(p, r, 1.0); true } None => false }
}
/// Foto cobrindo w×h: PNG decodificado direto e reduzido pela metade até perto do tamanho (bem mais rápido que
/// `tela::foto`); o resto (JPEG, WebP…) vai por ela.
fn cobrir(arq: &str, w: u32, h: u32) -> Option<Pixmap> {
    let Some(mut p) = std::fs::read(arq).ok().and_then(|b| Pixmap::decode_png(&b).ok()) else { return crate::tela::foto(arq, w, h) };
    while p.width() >= w * 4 && p.height() >= h * 4 && p.width() % 2 == 0 && p.height() % 2 == 0 {
        let mut m = Pixmap::new(p.width() / 2, p.height() / 2)?;
        let (lw, l) = (p.width() as usize, m.width() as usize);
        let (o, d) = (p.data(), m.data_mut());
        for (i, q) in d.chunks_exact_mut(4).enumerate() {
            let k = ((i / l) * 2 * lw + (i % l) * 2) * 4;
            for c in 0..4 { q[c] = ((o[k + c] as u16 + o[k + 4 + c] as u16 + o[k + lw * 4 + c] as u16 + o[k + lw * 4 + 4 + c] as u16 + 2) / 4) as u8 }
        }
        p = m;
    }
    let e = (w as f32 / p.width() as f32).max(h as f32 / p.height() as f32);
    let mut r = Pixmap::new(w, h)?;
    let t = tiny_skia::Transform::from_scale(e, e).post_translate((w as f32 - p.width() as f32 * e) / 2.0, (h as f32 - p.height() as f32 * e) / 2.0);
    r.draw_pixmap(0, 0, p.as_ref(), &tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() }, t, None);
    Some(r)
}
/// Ícone encaixado num quadrado.
fn icone(fotos: &mut Fotos, k: &mut Kit, arq: &str, r: Ret) {
    if arq.is_empty() || !k.visivel(r) { return }
    let px = (r.w * k.t.esc).round() as u32;
    let a = arq.to_string();
    if let Some(p) = fotos.pegar(&format!("{arq}|ic{px}"), move || crate::tela::carregar(&a, px)) { k.t.colado(p, r, 1.0) }
}

/// Roda e devolve (código, saída, erros).
fn cmd(v: &[&str]) -> Tarefa<(i32, String, String)> {
    let v: Vec<String> = v.iter().map(|s| s.to_string()).collect();
    Tarefa::nova(move || {
        std::process::Command::new(&v[0]).args(&v[1..]).stdin(std::process::Stdio::null()).output()
            .map(|o| (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned()))
            .unwrap_or((-1, String::new(), String::new()))
    })
}
fn sh(s: &str) -> Tarefa<(i32, String, String)> { cmd(&["bash", "-c", s]) }
fn decodificar(s: &str) -> String {
    let b = s.as_bytes();
    let mut o = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && s.is_char_boundary(i + 3) {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) { o.push(v); i += 3; continue }
        }
        o.push(b[i]); i += 1;
    }
    String::from_utf8_lossy(&o).into_owned()
}

#[derive(Default)]
struct Pers {
    pend: Vec<(Tarefa<(i32, String, String)>, Depois)>,
    fotos: Fotos,
    quando: Option<Instant>,
    nome_tema: String,
    cores: HashMap<String, String>,
    compositor: [f32; 4],
    compositor_t: Tarefa<[f32; 4]>,
    temas: Vec<Value>,
    fundos: Value,
    fontes: Vec<String>,
    fonte_atual: String,
    texto_tam: f32,
    aplicando_tema: String,
    aplicando_fundo: String,
    filtro: usize,
    confirmar_remover_tema: Option<Value>,
    confirmar_remover_fundo: Option<Value>,
    // loja
    loja_aberta: bool,
    loja: Option<Value>,
    loja_erro: String,
    loja_carregando: bool,
    loja_busca: String,
    loja_filtro: usize,
    loja_limite: usize,
    loja_previas: HashMap<String, Option<String>>,
    instalando_loja: String,
    // ícones
    icones: Option<Value>,
    estilo_barra: String,
    instalando_icones: String,
    rever: Option<(Instant, u32)>,
    confirmar_icones: Option<Value>,
    cor_hover: String,
    // inicialização
    temas_boot: Vec<(String, String, bool)>,
    previas_boot: u32,
    aplicando_boot: String,
    confirmar_boot: Option<(String, String)>,
    // deslizantes enquanto arrastam
    vivo: HashMap<String, f32>,
}
impl Default for Tarefa<[f32; 4]> { fn default() -> Self { Tarefa::vazia() } }

impl Pers {
    fn rodar(&mut self, t: Tarefa<(i32, String, String)>, d: Depois) { self.pend.push((t, d)) }
    fn carregar(&mut self) {
        self.rodar(cmd(&[&bin("ajudante"), "temas"]), Depois::LerTemas);
        self.carregar_fundos();
        self.rodar(cmd(&[&bin("ajudante"), "fontes"]), Depois::LerFontes);
        self.rodar(cmd(&["simba-font-current"]), Depois::LerFonte);
        self.rodar(cmd(&["simba-display-text-size"]), Depois::LerTam);
        self.cores = crate::dados::toml_tema("colors.toml");
    }
    fn carregar_fundos(&mut self) {
        if self.pend.iter().any(|p| matches!(p.1, Depois::LerFundos)) { return }
        self.rodar(cmd(&[&bin("ajudante"), "fundos"]), Depois::LerFundos)
    }
    fn carregar_icones(&mut self) {
        self.rodar(cmd(&[&bin("icones"), "catalogo"]), Depois::LerIcones);
        self.rodar(cmd(&["barra-tarefas", "estado"]), Depois::LerBarra);
    }
    fn carregar_boot(&mut self) {
        self.rodar(cmd(&["tema-boot", "listar"]), Depois::LerBoot);
        // prévias geradas uma vez; as que usam o papel de parede ("Vidro", "Papel") sempre, depois
        self.rodar(sh(&format!("{GERAR}for i in $(tema-boot listar | cut -d'|' -f1); do [[ $i == simba-vidro || $i == simba-papel ]] && continue; r=$m; [[ $i == simba ]] && r=/usr/share/plymouth/themes/simba/logo.png; [[ -f $d/$i.png && $d/$i.png -nt $r ]] || tema-boot previa $i \"$d/$i.png\"; done")), Depois::PreviasBoot(1));
    }
    fn ler_nome(&mut self) -> bool {
        let n = std::fs::read_to_string(crate::dados::estado().join("simba/current/theme.name")).map(|s| s.trim().to_string()).unwrap_or_default();
        let mudou = n != self.nome_tema;
        self.nome_tema = n;
        mudou
    }
    fn aplicar_tema(&mut self, slug: &str, nome: &str) {
        if !self.aplicando_tema.is_empty() { return }
        self.aplicando_tema = slug.into();
        self.rodar(cmd(&["simba-theme-set", slug]), Depois::Tema(nome.into()));
    }
    fn aplicar_fundo(&mut self, caminho: &str) {
        self.aplicando_fundo = caminho.into();
        self.rodar(cmd(&["simba-theme-bg-set", caminho]), Depois::Fundo);
    }
    fn escolher_imagem(&mut self) {
        if self.pend.iter().any(|p| matches!(p.1, Depois::Escolher)) { return }
        self.rodar(cmd(&["simba-file-select", "--title", &t("Escolher papel de parede"), "--extensions", "png jpg jpeg webp bmp gif"]), Depois::Escolher);
    }
    fn proximo_fundo(&mut self) { self.rodar(cmd(&["simba-theme-bg-next"]), Depois::ProximoFundo) }
    fn escolha_icones(&self) -> Value {
        let mut e = json!({ "tema": "simba", "cor": "auto", "modo": "auto" });
        if let Some(o) = pref("icones").as_object() { for (a, b) in o { e[a] = b.clone() } }
        e
    }
    fn escolher_icones(&mut self, mudanca: Value) {
        let mut e = self.escolha_icones();
        if let Some(o) = mudanca.as_object() { for (a, b) in o { e[a] = b.clone() } }
        gravar_pref("icones", e.clone());
        self.rodar(cmd(&[&bin("icones"), "aplicar", &e.to_string()]), Depois::AplicarIcones);
    }
    fn instalar_icones(&mut self, f: &Value) {
        let id = f["id"].as_str().unwrap_or("").to_string();
        self.instalando_icones = id.clone();
        self.rodar(cmd(&[&bin("icones"), "instalar", &id]), Depois::InstalarIcones(id, f["fonte"].as_str() == Some("oficial")));
    }
    fn carregar_loja(&mut self, renovar: bool) {
        self.loja_carregando = true;
        self.loja_erro.clear();
        let b = bin("loja-temas");
        let mut v = vec![b.as_str(), "catalogo"];
        if renovar { v.push("--renovar") }
        self.rodar(cmd(&v), Depois::Loja);
    }
    fn instalar_da_loja(&mut self, t: &Value) {
        if !self.instalando_loja.is_empty() { return }
        let nome = t["nome"].as_str().unwrap_or("").to_string();
        if let Some(i) = t["instalado"].as_str().filter(|s| !s.is_empty()) { if i != self.nome_tema { let i = i.to_string(); self.aplicar_tema(&i, &nome) } return }
        let repo = t["repo"].as_str().unwrap_or("").to_string();
        self.instalando_loja = repo.clone();
        self.rodar(cmd(&[&bin("loja-temas"), "instalar", &repo]), Depois::InstalarLoja(nome));
    }
    fn pedir_previas(&mut self, visiveis: &[Value]) {
        let faltam: Vec<&Value> = visiveis.iter().filter(|t| !self.loja_previas.contains_key(t["repo"].as_str().unwrap_or(""))).collect();
        if faltam.is_empty() { return }
        let repos: Vec<String> = faltam.iter().map(|t| t["repo"].as_str().unwrap_or("").to_string()).collect();
        let args: Vec<String> = faltam.iter().map(|t| format!("{}@{}", t["repo"].as_str().unwrap_or(""), t["ramo"].as_str().unwrap_or(""))).collect();
        for r in &repos { self.loja_previas.insert(r.clone(), None); }
        let b = bin("loja-temas");
        let mut v = vec![b.as_str(), "previas"];
        v.extend(args.iter().map(String::as_str));
        self.rodar(cmd(&v), Depois::Previas(repos));
    }
    fn aplicar_boot(&mut self, id: &str, titulo: &str) {
        if !self.aplicando_boot.is_empty() { return }
        self.aplicando_boot = id.into();
        self.rodar(cmd(&["tema-boot", "aplicar", id]), Depois::Boot(titulo.into()));
    }

    /// Recolhe os comandos que terminaram.
    fn tratar_prontos(&mut self, k: &mut Kit) {
        let mut prontos = vec![];
        let mut i = 0;
        while i < self.pend.len() {
            if self.pend[i].0.pronta().is_some() { let (t, d) = self.pend.remove(i); prontos.push((t.valor.unwrap_or_default(), d)) } else { i += 1 }
        }
        for ((cod, o, e), d) in prontos { self.tratar(k, cod, o, e, d) }
    }
    fn tratar(&mut self, k: &mut Kit, cod: i32, o: String, e: String, d: Depois) {
        let js = || serde_json::from_str::<Value>(o.trim()).ok();
        match d {
            Depois::LerTemas => if let Some(Value::Array(v)) = js() { self.temas = v },
            Depois::LerFundos => if let Some(v) = js().filter(Value::is_object) { self.fundos = v },
            Depois::LerFontes => if let Some(v) = js().and_then(|v| serde_json::from_value::<Vec<String>>(v).ok()) { self.fontes = v },
            Depois::LerFonte => if !o.trim().is_empty() { self.fonte_atual = o.trim().into() },
            Depois::LerTam => {
                let l = o.to_lowercase();
                if let Some(n) = l.split("text size:").nth(1).and_then(|r| r.trim().split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse::<f32>().ok())) { self.texto_tam = n }
            }
            Depois::LerIcones => if let Some(v) = js().filter(Value::is_object) { self.icones = Some(v) },
            Depois::LerBarra => if let Some(v) = js() { if v["opcoes"].is_object() { self.estilo_barra = v["opcoes"]["estiloIcones"].as_str().unwrap_or("tema").into() } },
            Depois::LerBoot => {
                self.temas_boot = o.lines().filter(|l| !l.is_empty()).map(|l| { let c: Vec<&str> = l.split('|').collect(); (c[0].to_string(), c.get(1).unwrap_or(&"").to_string(), c.get(2) == Some(&"1")) }).collect();
            }
            Depois::PreviasBoot(n) => {
                self.previas_boot += 1;
                if n == 1 { self.rodar(sh(&format!("{GERAR}tema-boot previa simba-vidro \"$d/simba-vidro.png\"; tema-boot previa simba-papel \"$d/simba-papel.png\"")), Depois::PreviasBoot(2)) }
            }
            Depois::Tema(nome) => {
                self.aplicando_tema.clear();
                if cod == 0 { k.confirmar(&format!("{}{nome}{}", t("Tema "), t(" aplicado")), PALETTE) } else { k.confirmar(&t("Não foi possível aplicar o tema"), ALERT) }
                self.ler_nome();
                self.carregar();
                self.carregar_icones();
            }
            Depois::Fundo => { self.aplicando_fundo.clear(); self.carregar_fundos(); if cod == 0 { k.confirmar(&t("Papel de parede alterado"), WALLPAPER) } }
            Depois::ProximoFundo => self.carregar_fundos(),
            Depois::Escolher => {
                let p = o.trim().lines().next().unwrap_or("").to_string();
                if cod == 0 && !p.is_empty() { let p = decodificar(p.trim_start_matches("file://")); self.aplicar_fundo(&p) }
            }
            Depois::RemoverTema(nome) => {
                if cod == 0 { k.confirmar(&format!("{}{nome}", t("Tema removido: ")), DELETE_OUTLINE) }
                else { k.confirmar(&js().and_then(|v| v["erro"].as_str().map(String::from)).unwrap_or_else(|| t("Não foi possível remover")), ALERT) }
                self.carregar();
                if self.loja_aberta { self.carregar_loja(false) }
            }
            Depois::RemoverFundo => {
                if cod == 0 { k.confirmar(&if o.trim().is_empty() { t("Papel de parede excluído") } else { o.trim().into() }, DELETE_OUTLINE) }
                else { k.confirmar(&if e.trim().is_empty() { t("Não foi possível excluir") } else { e.trim().into() }, ALERT) }
                self.carregar_fundos();
            }
            Depois::Fonte(v) => if cod == 0 { recarregar_tema(); k.confirmar(&format!("{}{v}", t("Fonte alterada para ")), FORMAT_FONT) },
            Depois::Tamanho(v) => { self.texto_tam = v; recarregar_tema(); if cod == 0 { k.confirmar(&format!("{}{v} px", t("Texto em ")), FORMAT_SIZE) } }
            Depois::TamanhoReset => { self.texto_tam = 12.0; recarregar_tema() }
            Depois::AplicarIcones => { self.carregar_icones(); k.confirmar(&format!("{}{}", t("Ícones: "), o.trim()), SHAPE_OUTLINE) }
            Depois::InstalarIcones(id, oficial) => {
                if !oficial {
                    // AUR: o terminal fica aberto; confere de novo daqui a pouco
                    k.confirmar(&t("Instale no terminal que abriu (pede a senha)"), TERMINAL);
                    self.rever = Some((Instant::now(), 0));
                    return;
                }
                self.instalando_icones.clear();
                self.carregar_icones();
                if cod == 0 { self.escolher_icones(json!({ "tema": id })) } else { k.confirmar(&t("Instalação cancelada"), ALERT) }
            }
            Depois::ReverIcones => if let Some(v) = js().filter(Value::is_object) {
                let pronto = v["familias"].as_array().into_iter().flatten().any(|f| f["id"].as_str() == Some(&self.instalando_icones) && f["instalado"].as_bool() == Some(true));
                self.icones = Some(v);
                if pronto { let id = std::mem::take(&mut self.instalando_icones); self.rever = None; self.escolher_icones(json!({ "tema": id })) }
            },
            Depois::Loja => {
                self.loja_carregando = false;
                match js() { Some(v) if v["temas"].is_array() => self.loja = Some(v), v => self.loja_erro = v.and_then(|v| v["erro"].as_str().map(String::from)).unwrap_or_else(|| t("Não foi possível carregar a lista de temas")) }
            }
            Depois::Previas(repos) => {
                let v = js().unwrap_or(Value::Null);
                for r in repos { let p = v[&r].as_str().unwrap_or("").to_string(); self.loja_previas.insert(r, Some(p)); }
            }
            Depois::InstalarLoja(nome) => {
                self.instalando_loja.clear();
                let v = js();
                match v.as_ref().and_then(|v| v["slug"].as_str()) {
                    Some(slug) if cod == 0 => { let slug = slug.to_string(); self.carregar(); self.carregar_loja(false); self.aplicar_tema(&slug, &nome) }
                    _ => k.confirmar(&v.and_then(|v| v["erro"].as_str().map(String::from)).unwrap_or_else(|| t("Não foi possível instalar")), ALERT),
                }
            }
            Depois::Boot(titulo) => {
                self.aplicando_boot.clear();
                self.carregar_boot();
                if cod == 0 { k.confirmar(&format!("{}{titulo}", t("Tela de inicialização: ")), MONITOR_LOCK) } else { k.confirmar(&t("Não foi possível aplicar (senha cancelada?)"), ALERT) }
            }
            Depois::Nada => {}
        }
    }
}
const GERAR: &str = "d=\"$HOME/.cache/temas-boot\"; m=/usr/share/simba-apps/temas-boot/tema.script; mkdir -p \"$d\"; ";

// ── peças desta página ──────────────────────────────────────────────────────
/// Colunas e largura de cada item numa grade que cabe em `larg` (nunca pelo número de itens).
fn grade(larg: f32, minimo: f32, vao: f32) -> (usize, f32) {
    let c = (((larg + vao) / (minimo + vao)).floor() as usize).max(1);
    (c, ((larg - (c as f32 - 1.0) * vao) / c as f32).floor())
}
/// Contorno de 2 px (seleção) ou 1 px.
fn contorno(k: &mut Kit, r: Ret, raio: f32, cor: Cor, grosso: bool) {
    borda(k, r, raio, cor);
    if grosso { borda(k, r.dentro(1.0), (raio - 1.0).max(0.0), cor) }
}
/// Borda que respeita a parte visível (a do kit não recorta): cortada, vira quatro linhas retas.
fn borda(k: &mut Kit, r: Ret, raio: f32, cor: Cor) {
    if !k.visivel(r) { return }
    let v = k.vista;
    if r.y >= v.y && r.baixo() <= v.baixo() { k.t.borda(r, raio, cor); return }
    for l in [ret(r.x, r.y, r.w, 1.0), ret(r.x, r.baixo() - 1.0, r.w, 1.0), ret(r.x, r.y, 1.0, r.h), ret(r.dir() - 1.0, r.y, 1.0, r.h)] { k.t.caixa(l, 0.0, cor) }
}
fn bolinha(k: &mut Kit, r: Ret, cor: Cor, cor_borda: Cor) {
    let c = k.c;
    let raio = if c.raio > 0.0 { r.w / 2.0 } else { 0.0 };
    k.t.caixa(r, raio, cor);
    borda(k, r, raio, cor_borda);
}
/// Selo redondo com ícone (o ✓ no canto das miniaturas).
fn selo(k: &mut Kit, r: Ret, g: char) {
    let c = k.c;
    k.t.caixa(r, if c.raio > 0.0 { r.w / 2.0 } else { 0.0 }, c.realce);
    k.glifo(g, 13.0, c.sobre_realce, r);
}
/// Botão redondo que aparece ao passar o mouse (lixeira, GitHub). Devolve se foi clicado.
fn botao_redondo(k: &mut Kit, r: Ret, g: char, perigo: bool) -> bool {
    let c = k.c;
    let em = k.sobre(r);
    let fundo = if em { if perigo { c.perigo } else { c.realce } } else { c.fundo.alfa(0.85) };
    let cor = if em { if perigo { Cor(255, 255, 255, 255) } else { c.sobre_realce } } else { c.texto };
    k.t.caixa(r, if c.raio > 0.0 { r.w / 2.0 } else { 0.0 }, fundo);
    k.glifo(g, r.w * 0.53, cor, r);
    k.clicou(r)
}
fn hex(s: Option<&str>) -> Option<Cor> { s.and_then(Cor::hex) }
/// Linha de bolinhas sobrepostas com as cores de um tema.
fn amostras(k: &mut Kit, cores: &Value, dir: f32, cy: f32, cor_borda: Cor) -> f32 {
    let nomes = ["background", "accent", "red", "green", "blue"];
    let x0 = dir - (nomes.len() as f32 * 10.0 + 4.0);
    for (i, n) in nomes.iter().enumerate() {
        if let Some(c) = hex(cores[*n].as_str()) { bolinha(k, ret(x0 + i as f32 * 10.0, cy - 7.0, 14.0, 14.0), c, cor_borda) }
    }
    x0
}
/// Texto com outra fonte (prévia da tipografia): cada família é aberta uma vez e fica guardada.
fn texto_fonte(k: &mut Kit, familia: &str, s: &str, px: f32, cor: Cor, r: Ret) {
    thread_local! { static FONTES: RefCell<HashMap<String, &'static crate::tela::Letras>> = RefCell::new(HashMap::new()) }
    let l = FONTES.with(|f| *f.borrow_mut().entry(familia.to_string()).or_insert_with(|| Box::leak(Box::new(crate::tela::Letras::abrir(familia)))));
    let antes = k.t.letras;
    k.t.letras = l;
    k.texto(s, px, false, cor, r, Al::Esq);
    k.t.letras = antes;
}
/// Linha de dois botões (Cancelar + ação) para as confirmações.
fn confirmacao(k: &mut Kit, id: &str, g: char, titulo: &str, desc: &str, acao: &str, tipo: Tipo) -> Option<bool> {
    let mut res = None;
    k.cartao(id, |k| {
        let canc = t("Cancelar");
        let (wc, wa) = (k.largura(&canc, T_CORPO, true) + 30.0, k.largura(acao, T_CORPO, true) + 30.0);
        let a = k.linha_area(g, titulo, desc, wc + wa + 8.0);
        let y = a.y + (a.h - 32.0) / 2.0;
        if k.botao_em(ret(a.x, y, wc, 32.0), &canc, '\0', Tipo::Fantasma) { res = Some(false) }
        if k.botao_em(ret(a.x + wc + 8.0, y, wa, 32.0), acao, '\0', tipo) { res = Some(true) }
    });
    res
}
/// Segmentado do tamanho do texto, em (x, y).
fn segmentado_livre(k: &mut Kit, x: f32, y: f32, opcoes: &[&str], atual: usize) -> (Option<usize>, f32) {
    let w = k.largura_segmentado(opcoes);
    (k.segmentado_em(ret(x, y, w, 34.0), opcoes, atual), w)
}
/// Deslizante de uma preferência: mostra o valor ao arrastar e grava ao soltar.
fn deslizante_pref(k: &mut Kit, vivo: &mut HashMap<String, f32>, chave: &str, padrao: f32, de: f32, ate: f32, sufixo: &str, r: Ret) {
    let v = vivo.get(chave).copied().unwrap_or_else(|| pref(chave).as_f64().map_or(padrao, |x| x as f32));
    match k.deslizante_em(chave, r, v, de, ate, 1.0, sufixo) {
        Resposta::Moveu(n) => { vivo.insert(chave.into(), n); }
        Resposta::Soltou(n) => { vivo.remove(chave); gravar_pref(chave, json!(n.round() as i64)) }
        _ => {}
    }
}

impl Pers {
    // ── topo: miniatura viva da área de trabalho ────────────────────────────
    fn heroi(&mut self, k: &mut Kit) {
        let c = k.c;
        let estreito = k.w < 640.0;
        let (pw, ph) = if estreito { (k.w - 32.0, ((k.w - 32.0) * 0.5).round()) } else { ((k.w * 0.4).min(340.0).round(), 196.0) };
        let h = if estreito { ph + 32.0 + 14.0 + 190.0 } else { ph + 32.0 };
        let r = k.reservar(h);
        if k.visivel(r) { k.t.caixa(r, c.raio_grande, c.superficie); borda(k, r, c.raio_grande, c.linha) }
        let p = ret(r.x + 16.0, r.y + 16.0, pw, ph);
        if k.visivel(p) {
            let rr = c.raio + 2.0;
            k.t.caixa(p, rr, c.fundo);
            let atual = self.fundos["atual"].as_str().unwrap_or("").to_string();
            foto(&mut self.fotos, k, &atual, p, rr, "");
            borda(k, p, rr, c.linha);
            // barra de cima com o relógio
            let b = ret(p.x + 1.0, p.y + 1.0, p.w - 2.0, 12.0);
            k.t.caixa(b, 0.0, c.fundo.alfa(0.92));
            for i in 0..4 { k.t.caixa(ret(b.x + 6.0 + i as f32 * 8.0, b.y + 3.5, 5.0, 5.0), if c.raio > 0.0 { 2.5 } else { 0.0 }, if i == 0 { c.texto } else { c.texto3 }) }
            let hora = crate::dados::formatar("HH:mm", &crate::dados::agora());
            k.texto(&hora, 7.0, false, c.texto, b, Al::Meio);
            let [arred, op_a, op_i, esp_borda] = self.compositor;
            let raio_j = arred.min(10.0) * 0.5;
            let grossa = esp_borda * 0.6 >= 1.5;
            let cor = |n: &str, p: Cor| hex(self.cores.get(n).map(String::as_str)).unwrap_or(p);
            let j1 = ret(p.x + 8.0, p.y + 20.0, (p.w * 0.55 - 12.0).round(), p.h - 28.0);
            k.t.caixa(j1, raio_j, c.fundo.alfa(op_a));
            contorno(k, j1, raio_j, c.acento, grossa);
            let cs = [cor("green", c.texto), c.texto2, cor("blue", c.texto3), c.texto3, cor("yellow", c.texto2), c.texto3];
            for (i, w) in [60.0, 90.0, 44.0, 70.0, 30.0, 80.0].into_iter().enumerate() { k.t.caixa(ret(j1.x + 8.0, j1.y + 8.0 + i as f32 * 8.0, w, 4.0), 2.0, cs[i]) }
            let j2 = ret((p.x + p.w * 0.55).round(), p.y + 20.0, (p.w * 0.45 - 8.0).round(), p.h - 28.0);
            k.t.caixa(j2, raio_j, c.fundo.alfa(op_i));
            contorno(k, j2, raio_j, c.texto.alfa(0.25), grossa);
            k.t.caixa(ret(j2.x + 8.0, j2.y + 8.0, j2.w - 16.0, (j2.h * 0.4).round()), 2.0, c.superficie_alta);
            k.t.caixa(ret(j2.x + 8.0, j2.y + (j2.h * 0.4).round() + 14.0, (j2.w * 0.6).round(), 4.0), 2.0, c.texto3);
        }
        // coluna do texto
        let (x, mut y, w) = if estreito { (r.x + 16.0, p.baixo() + 14.0, r.w - 32.0) } else { (p.dir() + 22.0, r.y + 16.0, r.dir() - 16.0 - p.dir() - 22.0) };
        k.texto(&t("TEMA ATUAL"), T_LEGENDA, true, c.texto3, ret(x, y, w, 16.0), Al::Esq);
        y += 22.0;
        let nome = self.temas.iter().find(|t| t["slug"].as_str() == Some(&self.nome_tema)).and_then(|t| t["nome"].as_str()).unwrap_or(&self.nome_tema).to_string();
        k.texto(&nome, 34.0, true, c.texto, ret(x, y, w, 42.0), Al::Esq);
        y += 48.0;
        let fonte = if self.fonte_atual.is_empty() { "JetBrainsMono Nerd Font".to_string() } else { self.fonte_atual.clone() };
        k.texto(&format!("{} · {fonte}", if c.escuro { t("Escuro") } else { t("Claro") }), T_CORPO, false, c.texto2, ret(x, y, w, 20.0), Al::Esq);
        y += 32.0;
        let mut sx = x;
        for n in ["background", "foreground", "accent", "red", "green", "yellow", "blue", "magenta", "cyan"] {
            if sx + 22.0 > x + w { sx = x; y += 28.0 }
            let cor = hex(self.cores.get(n).map(String::as_str)).unwrap_or(Cor(0, 0, 0, 0));
            bolinha(k, ret(sx, y, 22.0, 22.0), cor, c.linha_forte);
            sx += 28.0;
        }
        // botões no pé
        let (t1, t2) = (t("Próximo papel de parede"), t("Escolher imagem…"));
        let (w1, w2) = (k.largura(&t1, T_CORPO, true) + 56.0, k.largura(&t2, T_CORPO, true) + 56.0);
        let lado = x + w1 + 8.0 + w2 <= x + w;
        let yb = r.baixo() - 16.0 - if lado { 34.0 } else { 76.0 };
        if k.botao_em(ret(x, yb, w1, 34.0), &t1, WALLPAPER, Tipo::Primario) { self.proximo_fundo() }
        let (x2, y2) = if lado { (x + w1 + 8.0, yb) } else { (x, yb + 42.0) };
        if k.botao_em(ret(x2, y2, w2, 34.0), &t2, FOLDER_OPEN, Tipo::Normal) { self.escolher_imagem() }
        k.espaco(8.0);
    }

    // ── temas instalados ────────────────────────────────────────────────────
    fn temas(&mut self, k: &mut Kit) {
        let c = k.c;
        k.secao_desc(&t("Tema"), &format!("{}{}", self.temas.len(), t(" temas instalados. Muda cores do shell, terminais, navegador, editor e bordas.")));
        let r = k.reservar(42.0);
        let ops = [t("Todos"), com_icone(WEATHER_NIGHT, &t("Escuros")), com_icone(WHITE_BALANCE_SUNNY, &t("Claros"))];
        let refs: Vec<&str> = ops.iter().map(String::as_str).collect();
        let (e, ws) = segmentado_livre(k, r.x, r.y, &refs, self.filtro);
        if let Some(i) = e { self.filtro = i }
        let tl = if self.loja_aberta { t("Fechar a loja") } else { t("Mais temas…") };
        let wl = k.largura(&tl, T_CORPO, true) + 56.0;
        if k.botao_em(ret(r.x + ws + 8.0, r.y + 1.0, wl, 32.0), &tl, STOREFRONT_OUTLINE, if self.loja_aberta { Tipo::Normal } else { Tipo::Primario }) {
            self.loja_aberta = !self.loja_aberta;
            if self.loja_aberta && self.loja.is_none() { self.carregar_loja(false) }
        }
        k.espaco(4.0);
        let filtro = self.filtro;
        let lista: Vec<Value> = self.temas.iter().filter(|t| { let claro = t["modo"].as_str() == Some("light"); filtro == 0 || (filtro == 1 && !claro) || (filtro == 2 && claro) }).cloned().collect();
        let (cols, iw) = grade(k.w, 200.0, 12.0);
        let ih = ((iw - 10.0) * 0.625).round() + 46.0;
        for (n, tm) in lista.iter().enumerate() {
            if n % cols == 0 { if n > 0 { k.espaco(12.0) } k.reservar(ih); }
            let r = ret(k.x + (n % cols) as f32 * (iw + 12.0), k.y - ih, iw, ih);
            let slug = tm["slug"].as_str().unwrap_or("").to_string();
            let nome = tm["nome"].as_str().unwrap_or(&slug).to_string();
            let atual = slug == self.nome_tema;
            let em = k.sobre(r);
            if !k.visivel(r) { continue }
            k.t.caixa(r, c.raio_grande, c.superficie);
            let ri = ret(r.x + 5.0, r.y + 5.0, r.w - 10.0, r.h - 46.0);
            let rr = (c.raio_grande - 4.0).max(0.0);
            let prev = tm["preview"].as_str().unwrap_or("").to_string();
            if !foto(&mut self.fotos, k, &prev, ri, rr, "") { k.t.caixa(ri, rr, hex(tm["cores"]["background"].as_str()).unwrap_or(Cor(0, 0, 0, 255))) }
            if self.aplicando_tema == slug { k.t.caixa(ri, rr, c.fundo.alfa(0.7)); k.texto(&t("Aplicando…"), T_CORPO, true, c.texto, ri, Al::Meio); }
            contorno(k, r, c.raio_grande, if atual { c.realce } else if em { c.linha_forte } else { c.linha }, atual);
            let linha = ret(r.x + 10.0, r.baixo() - 9.0 - 26.0, r.w - 20.0, 26.0);
            let mut dir = linha.dir();
            if atual { k.glifo(CHECKBOX_MARKED_CIRCLE, 15.0, c.realce, ret(dir - 16.0, linha.y, 16.0, 26.0)); dir -= 22.0 }
            let x0 = amostras(k, &tm["cores"], dir, linha.y + 13.0, c.superficie);
            k.texto(&nome, T_CORPO, atual, c.texto, ret(linha.x, linha.y, x0 - linha.x - 6.0, 26.0), Al::Esq);
            // lixeira: só temas que a pessoa instalou, e não o que está em uso
            let lixo = ret(r.dir() - 11.0 - 28.0, r.y + 11.0, 28.0, 28.0);
            let mut no_lixo = false;
            if tm["usuario"].as_bool() == Some(true) && !atual && em {
                no_lixo = k.sobre(lixo);
                if botao_redondo(k, lixo, DELETE_OUTLINE, true) { self.confirmar_remover_tema = Some(tm.clone()); continue }
            }
            if !no_lixo && k.clicou(r) && !atual { self.aplicar_tema(&slug, &nome) }
        }
        k.espaco(12.0);
        if let Some(tm) = self.confirmar_remover_tema.clone() {
            let nome = tm["nome"].as_str().unwrap_or("").to_string();
            match confirmacao(k, "remover-tema", DELETE_OUTLINE, &format!("{}{nome}”?", t("Remover o tema “")), &t("Apaga a pasta do tema em ~/.config/simba/themes. Dá para instalar de novo pela loja."), &t("Remover"), Tipo::Perigo) {
                Some(true) => { self.confirmar_remover_tema = None; self.rodar(cmd(&[&bin("loja-temas"), "remover", tm["slug"].as_str().unwrap_or("")]), Depois::RemoverTema(nome)) }
                Some(false) => self.confirmar_remover_tema = None,
                None => {}
            }
        }
    }

    // ── loja de temas da comunidade ─────────────────────────────────────────
    fn loja(&mut self, k: &mut Kit) {
        let c = k.c;
        k.espaco(10.0);
        let y0 = k.y;
        let h = k.m.alturas.get("loja-caixa").copied().unwrap_or(0.0);
        let caixa = ret(k.x, y0, k.w, h);
        if h > 0.0 && k.visivel(caixa) { k.t.caixa(caixa, c.raio_grande, c.superficie); borda(k, caixa, c.raio_grande, c.linha) }
        let (x, w) = (k.x, k.w);
        (k.x, k.w) = (x + 16.0, w - 32.0);
        k.espaco(16.0);
        // cabeçalho
        let total = self.loja.as_ref().and_then(|l| l["temas"].as_array().map(Vec::len));
        let desc = format!("{}{}", total.map_or(String::new(), |n| format!("{n}{}", t(" temas feitos por outras pessoas e publicados no GitHub. "))), t("Clique para instalar e aplicar; o tema fica em ~/.config/simba/themes."));
        let linhas = k.quebrar(&desc, T_LEGENDA + 1.0, k.w - 38.0 - 40.0);
        let r = k.reservar(22.0 + linhas.len() as f32 * 16.0);
        k.glifo(STOREFRONT_OUTLINE, 26.0, c.realce, ret(r.x, r.y, 26.0, 30.0));
        k.texto(&t("Temas da comunidade"), T_SUBTITULO, true, c.texto, ret(r.x + 38.0, r.y, r.w - 80.0, 20.0), Al::Esq);
        for (i, l) in linhas.iter().enumerate() { k.texto(l, T_LEGENDA + 1.0, false, c.texto3, ret(r.x + 38.0, r.y + 22.0 + i as f32 * 16.0, r.w - 80.0, 16.0), Al::Esq); }
        let rb = ret(r.dir() - 28.0, r.y, 28.0, 28.0);
        if self.loja_carregando { k.t.caixa(rb, c.raio_pequeno + 1.0, c.hover.alfa(0.02)); k.glifo(REFRESH, 14.0, c.texto3, rb) }
        else if k.botao_em(rb, "", REFRESH, Tipo::Fantasma) { self.carregar_loja(true) }
        k.espaco(12.0);
        // busca e filtro
        let r = k.reservar(36.0);
        let wb = r.w.min(320.0);
        let antes = self.loja_busca.clone();
        k.campo_com("loja-busca", ret(r.x, r.y + 1.0, wb, 34.0), &mut self.loja_busca, &t("Buscar por nome ou autor"), false, MAGNIFY);
        if antes != self.loja_busca { self.loja_limite = 24 }
        let ops = [t("Todos"), t("Escuros"), t("Claros")];
        let refs: Vec<&str> = ops.iter().map(String::as_str).collect();
        let ws = k.largura_segmentado(&refs);
        let (sx, sy) = if wb + 8.0 + ws <= r.w { (r.x + wb + 8.0, r.y) } else { k.reservar(42.0); (r.x, r.y + 42.0) };
        if let Some(i) = k.segmentado_em(ret(sx, sy + 1.0, ws, 34.0), &refs, self.loja_filtro) { self.loja_filtro = i; self.loja_limite = 24 }
        k.espaco(12.0);
        // lista
        let busca = self.loja_busca.trim().to_lowercase();
        let filtro = self.loja_filtro;
        let filtrados: Vec<Value> = self.loja.as_ref().and_then(|l| l["temas"].as_array()).into_iter().flatten().filter(|t| {
            let claro = t["modo"].as_str() == Some("light");
            if (filtro == 1 && claro) || (filtro == 2 && !claro) { return false }
            busca.is_empty() || t["nome"].as_str().unwrap_or("").to_lowercase().contains(&busca) || t["autor"].as_str().unwrap_or("").to_lowercase().contains(&busca)
        }).cloned().collect();
        if self.loja_carregando || !self.loja_erro.is_empty() || (self.loja.is_some() && filtrados.is_empty()) {
            let s = if self.loja_carregando { t("Procurando temas no GitHub… (a primeira vez leva uns 15 segundos)") } else if !self.loja_erro.is_empty() { self.loja_erro.clone() } else { t("Nenhum tema encontrado") };
            k.espaco(8.0);
            for l in k.quebrar(&s, T_CORPO, k.w) { let r = k.reservar(19.0); k.texto(&l, T_CORPO, false, if self.loja_erro.is_empty() { c.texto3 } else { c.perigo }, r, Al::Meio); }
            k.espaco(8.0);
        }
        if !self.loja_carregando {
            let visiveis: Vec<Value> = filtrados.iter().take(self.loja_limite).cloned().collect();
            self.pedir_previas(&visiveis);
            let (cols, iw) = grade(k.w, 200.0, 12.0);
            let ih = ((iw - 10.0) * 0.625).round() + 62.0;
            for (n, tm) in visiveis.iter().enumerate() {
                if n % cols == 0 { if n > 0 { k.espaco(12.0) } k.reservar(ih); }
                let r = ret(k.x + (n % cols) as f32 * (iw + 12.0), k.y - ih, iw, ih);
                if !k.visivel(r) { continue }
                let repo = tm["repo"].as_str().unwrap_or("").to_string();
                let instalado = tm["instalado"].as_str().filter(|s| !s.is_empty()).map(String::from);
                let em_uso = instalado.as_deref() == Some(self.nome_tema.as_str());
                let instalando = self.instalando_loja == repo;
                let em = k.sobre(r);
                k.t.caixa(r, c.raio_grande, c.superficie_alta);
                let ri = ret(r.x + 5.0, r.y + 5.0, r.w - 10.0, r.h - 62.0);
                let rr = (c.raio_grande - 4.0).max(0.0);
                let previa = self.loja_previas.get(&repo).cloned();
                let tem = matches!(&previa, Some(Some(p)) if !p.is_empty()) && foto(&mut self.fotos, k, previa.as_ref().unwrap().as_ref().unwrap(), ri, rr, "");
                if !tem {
                    let cores = &tm["cores"];
                    let fg = hex(cores["foreground"].as_str());
                    k.t.caixa(ri, rr, hex(cores["background"].as_str()).unwrap_or(Cor(0, 0, 0, 255)));
                    if matches!(&previa, Some(Some(p)) if p.is_empty()) {
                        // sem prévia: um desenho com as cores do tema
                        for (i, (n, wl)) in [("accent", 70.0), ("foreground", 110.0), ("green", 50.0), ("blue", 90.0), ("yellow", 40.0), ("red", 80.0), ("magenta", 60.0)].into_iter().enumerate() {
                            let y = ri.y + 12.0 + i as f32 * 11.0;
                            if y + 5.0 > ri.baixo() { break }
                            k.t.caixa(ret(ri.x + 12.0, y, (wl * ri.w / 240.0).min(ri.w - 24.0), 5.0), 2.5, hex(cores[n].as_str()).or(fg).unwrap_or(Cor(136, 136, 136, 255)));
                        }
                    } else {
                        k.texto(&t("Carregando prévia…"), T_LEGENDA, false, fg.unwrap_or(c.texto3).alfa(0.6), ri, Al::Meio);
                    }
                }
                if instalando { k.t.caixa(ri, rr, c.fundo.alfa(0.75)); k.texto(&t("Instalando…"), T_CORPO, true, c.texto, ri, Al::Meio); }
                else if instalado.is_some() {
                    let s = if em_uso { t("Em uso") } else { t("Instalado") };
                    let sw = k.largura(&s, T_LEGENDA, true) + 16.0;
                    let rs = ret(ri.x + 6.0, ri.y + 6.0, sw, 22.0);
                    k.t.caixa(rs, if c.raio > 0.0 { 11.0 } else { 0.0 }, c.realce);
                    k.texto(&s, T_LEGENDA, true, c.sobre_realce, rs, Al::Meio);
                }
                contorno(k, r, c.raio_grande, if em_uso { c.realce } else if em { c.linha_forte } else { c.linha }, em_uso);
                let l1 = ret(r.x + 10.0, r.baixo() - 8.0 - 38.0, r.w - 20.0, 21.0);
                let x0 = amostras(k, &tm["cores"], l1.dir(), l1.y + 10.5, c.superficie_alta);
                k.texto(tm["nome"].as_str().unwrap_or(""), T_CORPO, false, c.texto, ret(l1.x, l1.y, x0 - l1.x - 6.0, 21.0), Al::Esq);
                let l2 = ret(l1.x, l1.baixo() + 1.0, l1.w, 16.0);
                let estrelas = tm["estrelas"].as_i64().map(|n| n.to_string()).or_else(|| tm["estrelas"].as_str().map(String::from)).unwrap_or_default();
                let we = k.largura(&estrelas, T_LEGENDA, false);
                k.texto(&estrelas, T_LEGENDA, false, c.texto3, ret(l2.dir() - we, l2.y, we, 16.0), Al::Esq);
                k.glifo(STAR_OUTLINE, 12.0, c.texto3, ret(l2.dir() - we - 18.0, l2.y, 14.0, 16.0));
                k.texto(&format!("{}{}", t("por "), tm["autor"].as_str().unwrap_or("")), T_LEGENDA, false, c.texto3, ret(l2.x, l2.y, l2.w - we - 24.0, 16.0), Al::Esq);
                // abrir a página do repositório
                let gh = ret(r.dir() - 11.0 - 28.0, r.y + 11.0, 28.0, 28.0);
                let mut no_gh = false;
                if em {
                    no_gh = k.sobre(gh);
                    if botao_redondo(k, gh, GITHUB, false) { soltar(&["xdg-open", &format!("https://github.com/{repo}")]); continue }
                }
                if !no_gh && k.clicou(r) { self.instalar_da_loja(tm) }
            }
            if filtrados.len() > self.loja_limite {
                k.espaco(12.0);
                let s = format!("{}{}{}", t("Mostrar mais ("), filtrados.len() - self.loja_limite, t(" restantes)"));
                let wm = k.largura(&s, T_CORPO, true) + 32.0;
                let r = k.reservar(34.0);
                if k.botao_em(ret(r.x + (r.w - wm) / 2.0, r.y, wm, 34.0), &s, '\0', Tipo::Normal) { self.loja_limite += 24 }
            }
        }
        k.espaco(16.0);
        (k.x, k.w) = (x, w);
        let n = k.y - y0;
        if (n - h).abs() > 0.5 { k.m.alturas.insert("loja-caixa".into(), n); k.de_novo = true }
    }
}
/// Amostras das cores dos temas de ícones (só para os botões de cor) e os nomes.
const CORES_ICONES: &[(&str, &str, &str)] = &[
    ("standard", "", "Padrão"), ("black", "#2b2b2b", "Preto"), ("blue", "#3d8fe5", "Azul"), ("brown", "#9c6b4e", "Marrom"), ("dracula", "#9b7ad8", "Dracula"),
    ("green", "#4caf50", "Verde"), ("grey", "#8a8a8a", "Cinza"), ("manjaro", "#26a269", "Manjaro"), ("nord", "#81a1c1", "Nord"), ("orange", "#f08a24", "Laranja"),
    ("pink", "#e66da5", "Rosa"), ("purple", "#8e5bd8", "Roxo"), ("red", "#e5484d", "Vermelho"), ("ubuntu", "#e95420", "Ubuntu"), ("yellow", "#e7b416", "Amarelo"),
    ("teal", "#1fa59a", "Verde-água"), ("magenta", "#b34cb3", "Magenta"), ("olive", "#7b8a2c", "Oliva"), ("prussiangreen", "#2a7f7a", "Verde-prússia"),
    ("sage", "#7a9a7e", "Sálvia"), ("wartybrown", "#9b7b56", "Marrom Warty"),
];
fn nome_cor(id: &str) -> String { CORES_ICONES.iter().find(|c| c.0 == id).map_or(id.to_string(), |c| t(c.2)) }
fn amostra_cor(id: &str, acento: Cor) -> Cor { CORES_ICONES.iter().find(|c| c.0 == id).and_then(|c| Cor::hex(c.1)).unwrap_or(acento) }

/// Moldura das miniaturas de 196×136 (ícones, Iniciar, inicialização): devolve (área da imagem, se foi clicada).
fn miniatura(k: &mut Kit, r: Ret, ativo: bool, titulo: &str, selo_g: Option<char>) -> (Ret, bool, bool) {
    let c = k.c;
    let em = k.sobre(r);
    let img = ret(r.x + 3.0, r.y + 3.0, r.w - 6.0, 106.0);
    let moldura = ret(r.x, r.y, r.w, 112.0);
    if ativo || em { contorno(k, moldura, c.raio + 3.0, if ativo { c.realce } else { c.linha_forte }, ativo) }
    if let Some(g) = selo_g { selo(k, ret(r.dir() - 30.0, r.y + 82.0, 22.0, 22.0), g) }
    k.texto(titulo, T_CORPO, false, if ativo { c.texto } else { c.texto2 }, ret(r.x + 4.0, r.y + 116.0, r.w - 8.0, 20.0), Al::Esq);
    (img, k.clicou(r), em)
}
/// Posições de uma fileira de miniaturas de 196×136 com vão de 10.
fn fileira(k: &mut Kit, n: usize) -> Vec<Ret> {
    let cols = (((k.w + 10.0) / 206.0).floor() as usize).max(1);
    let mut v = vec![];
    for i in 0..n {
        if i % cols == 0 { if i > 0 { k.espaco(10.0) } k.reservar(136.0); }
        v.push(ret(k.x + (i % cols) as f32 * 206.0, k.y - 136.0, 196.0, 136.0));
    }
    v
}

impl Pers {
    // ── papéis de parede ────────────────────────────────────────────────────
    fn fundos(&mut self, k: &mut Kit) {
        let c = k.c;
        k.secao_desc(&t("Papel de parede"), &t("Clique numa imagem para usá-la; passe o mouse para excluir. Os do tema mudam junto quando você troca de tema."));
        let atual = self.fundos["atual"].as_str().unwrap_or("").to_string();
        let grupos = self.fundos["grupos"].as_array().cloned().unwrap_or_default();
        for g in &grupos {
            k.espaco(4.0);
            let r = k.reservar(18.0);
            k.texto(g["titulo"].as_str().unwrap_or(""), T_LEGENDA + 1.0, false, c.texto2, r, Al::Esq);
            k.espaco(8.0);
            let itens = g["itens"].as_array().cloned().unwrap_or_default();
            let (cols, iw) = grade(k.w, 150.0, 8.0);
            let ih = (iw * 0.625).round();
            for (n, f) in itens.iter().enumerate() {
                if n % cols == 0 { if n > 0 { k.espaco(8.0) } k.reservar(ih); }
                let r = ret(k.x + (n % cols) as f32 * (iw + 8.0), k.y - ih, iw, ih);
                if !k.visivel(r) { continue }
                let caminho = f["caminho"].as_str().unwrap_or("").to_string();
                let real = f["real"].as_str().unwrap_or("").to_string();
                let e_atual = (!real.is_empty() && real == atual) || caminho == atual;
                let em = k.sobre(r);
                let ri = r.dentro(3.0);
                if !foto(&mut self.fotos, k, &caminho, ri, c.raio, "") { k.t.caixa(ri, c.raio, c.superficie_alta) }
                if e_atual || em { contorno(k, r, c.raio + 3.0, if e_atual { c.realce } else { c.linha_forte }, e_atual) }
                // selo dos fundos animados (capas animado-<cena>.png e vídeos <nome>.video.png)
                let base = if real.is_empty() { &caminho } else { &real };
                let nome_arq = base.rsplit('/').next().unwrap_or("");
                let video = real.ends_with(".video.png");
                if (nome_arq.starts_with("animado-") && nome_arq.ends_with(".png")) || base.ends_with(".video.png") {
                    let s = if video { t("VÍDEO") } else { t("ANIMADO") };
                    let sw = k.largura(&s, 9.0, true) + 23.0;
                    let rs = ret(r.x + 9.0, r.y + 9.0, sw, 18.0);
                    k.t.caixa(rs, if c.raio > 0.0 { 6.0 } else { 0.0 }, Cor(10, 10, 11, 184));
                    k.vivo(ret(rs.x + 6.0, rs.y + 6.0, 6.0, 6.0), Mexe::Pulso(Cor(0x7f, 0xd4, 0x8a, 255)));
                    k.texto(&s, 9.0, true, Cor(0xee, 0xee, 0xee, 255), ret(rs.x + 17.0, rs.y, sw - 17.0, 18.0), Al::Esq);
                }
                let aplicando = self.aplicando_fundo == caminho;
                if e_atual || aplicando { selo(k, ret(r.dir() - 30.0, r.baixo() - 30.0, 22.0, 22.0), if aplicando { TIMER } else { CHECK }) }
                let lixo = ret(r.dir() - 8.0 - 26.0, r.y + 8.0, 26.0, 26.0);
                let mut no_lixo = false;
                if f["removivel"].as_bool() == Some(true) && !e_atual && em {
                    no_lixo = k.sobre(lixo);
                    if botao_redondo(k, lixo, DELETE_OUTLINE, true) { self.confirmar_remover_fundo = Some(f.clone()); continue }
                }
                if !no_lixo && k.clicou(r) && !e_atual { self.aplicar_fundo(&caminho) }
            }
            k.espaco(8.0);
        }
        if let Some(f) = self.confirmar_remover_fundo.clone() {
            let real = f["real"].as_str().unwrap_or("");
            let desc = if real.contains("/usr/share/backgrounds/simba/") || real.contains("/simba/sistema/papeis/") { t("É um papel do Simba: some de todos os temas e não volta quando o tema muda.") } else { t("A imagem vai para a lixeira (dá para recuperar).") };
            match confirmacao(k, "remover-fundo", DELETE_OUTLINE, &t("Excluir este papel de parede?"), &desc, &t("Excluir"), Tipo::Perigo) {
                Some(true) => { self.confirmar_remover_fundo = None; self.rodar(cmd(&[&bin("fundos"), "remover", f["caminho"].as_str().unwrap_or("")]), Depois::RemoverFundo) }
                Some(false) => self.confirmar_remover_fundo = None,
                None => {}
            }
        }
        k.espaco(6.0);
        let mut proximo = false;
        let mut escolher = false;
        k.cartao("papel", |k| {
            proximo = k.linha(IMAGE_MULTIPLE, &t("Próximo papel de parede"), &t("Também pelo clique direito na área de trabalho"), Controle::Botao(&t("Trocar"), Tipo::Normal)) == Resposta::Clicou;
            escolher = k.linha(FOLDER_OPEN, &t("Escolher imagem do computador"), &t("Qualquer imagem PNG, JPG ou WebP"), Controle::Botao(&t("Procurar…"), Tipo::Normal)) == Resposta::Clicou;
        });
        if proximo { self.proximo_fundo() }
        if escolher { self.escolher_imagem() }
    }

    // ── tipografia ──────────────────────────────────────────────────────────
    fn tipografia(&mut self, k: &mut Kit) {
        k.secao(&t("Tipografia"));
        let mut acao: Option<Depois> = None;
        let mut tarefa = None;
        let fontes = self.fontes.clone();
        let mut fonte_atual = self.fonte_atual.clone();
        let tam = self.vivo.get("texto").copied().unwrap_or(self.texto_tam);
        let mut vivo = None;
        k.cartao("tipografia", |k| {
            let c = k.c;
            let a = k.linha_area(FORMAT_FONT, &t("Fonte do sistema"), &t("Barra, menus, notificações, terminais e este app"), 250.0);
            let i = fontes.iter().position(|f| *f == fonte_atual).unwrap_or(usize::MAX);
            let mut ops = fontes.clone();
            if i == usize::MAX && !fonte_atual.is_empty() { ops.push(fonte_atual.clone()) }
            let i = ops.iter().position(|f| *f == fonte_atual).unwrap_or(0);
            if let Some(n) = k.selecao_em("fonte-sistema", ret_meio(a, 250.0, 32.0), &ops, i) {
                fonte_atual = ops[n].clone();
                tarefa = Some(cmd(&["simba-font-set", &fonte_atual]));
                acao = Some(Depois::Fonte(fonte_atual.clone()));
            }
            // amostra
            let r = k.reservar(76.0);
            if k.visivel(r) { k.t.caixa(ret(r.x + 16.0, r.y, r.w - 32.0, 1.0), 0.0, c.linha) }
            let fam = if fonte_atual.is_empty() { "monospace".to_string() } else { fonte_atual.clone() };
            if k.visivel(r) {
                texto_fonte(k, &fam, &t("Aa Bb Cc Çç 0123 → ≠ ≥ {}"), 22.0, c.texto, ret(r.x + 64.0, r.y + 10.0, r.w - 80.0, 30.0));
                texto_fonte(k, &fam, &t("O rápido jabuti xereta viu a dúzia de pôneis felizes."), T_CORPO, c.texto2, ret(r.x + 64.0, r.y + 42.0, r.w - 80.0, 20.0));
            }
            let a = k.linha_area(FORMAT_SIZE, &t("Tamanho do texto"), &t("Shell, apps GTK e terminais juntos · padrão 12 px"), 220.0 + 36.0);
            if (tam - 12.0).abs() > 0.1 && k.botao_em(ret(a.x, a.y + (a.h - 28.0) / 2.0, 28.0, 28.0), "", UNDO, Tipo::Fantasma) {
                tarefa = Some(cmd(&["simba-display-text-size", "reset"]));
                acao = Some(Depois::TamanhoReset);
            }
            match k.deslizante_em("texto-tamanho", ret(a.dir() - 220.0, a.y + (a.h - 28.0) / 2.0, 220.0, 28.0), tam, 9.0, 20.0, 1.0, " px") {
                Resposta::Moveu(v) => vivo = Some(Some(v)),
                Resposta::Soltou(v) => { vivo = Some(None); tarefa = Some(cmd(&["simba-display-text-size", &format!("{}", v.round() as i32)])); acao = Some(Depois::Tamanho(v.round())) }
                _ => {}
            }
        });
        self.fonte_atual = fonte_atual;
        match vivo { Some(Some(v)) => { self.vivo.insert("texto".into(), v); } Some(None) => { self.vivo.remove("texto"); } None => {} }
        if let (Some(t), Some(d)) = (tarefa, acao) { self.rodar(t, d) }
    }

    // ── ícones ──────────────────────────────────────────────────────────────
    fn icones(&mut self, k: &mut Kit) {
        let c = k.c;
        k.secao_desc(&t("Ícones"), &t("Barra de tarefas, menu Iniciar, Arquivos e apps. “Do tema” segue o tema atual; os outros guardam a sua escolha quando o tema muda."));
        let escolha = self.escolha_icones();
        let tema_esc = escolha["tema"].as_str().unwrap_or("simba").to_string();
        let mut familias = vec![];
        if let Some(ic) = &self.icones {
            familias.push(json!({ "id": "simba", "nome": t("Do tema"), "desc": t("O do tema atual"), "instalado": true, "previa": ic["doTema"]["previa"], "variante": ic["doTema"]["variante"], "fonte": "" }));
            familias.extend(ic["familias"].as_array().cloned().unwrap_or_default());
        }
        let pos = fileira(k, familias.len());
        for (f, r) in familias.iter().zip(pos) {
            if !k.visivel(r) { continue }
            let id = f["id"].as_str().unwrap_or("").to_string();
            let ativo = tema_esc == id;
            let instalando = self.instalando_icones == id;
            let instalado = f["instalado"].as_bool() == Some(true);
            let img = ret(r.x + 3.0, r.y + 3.0, r.w - 6.0, 106.0);
            k.t.caixa(img, c.raio, c.superficie_alta);
            if instalado {
                let previa: Vec<String> = f["previa"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(String::from)).collect();
                let n = previa.len().min(8);
                let cols = n.min(4);
                let linhas = n.div_ceil(4);
                let (gw, gh) = (cols as f32 * 30.0 + (cols.max(1) - 1) as f32 * 10.0, linhas as f32 * 30.0 + (linhas.max(1) - 1) as f32 * 10.0);
                let (x0, y0) = (img.x + (img.w - gw) / 2.0, img.y + (img.h - gh) / 2.0);
                for (i, p) in previa.iter().take(8).enumerate() { icone(&mut self.fotos, k, p, ret(x0 + (i % 4) as f32 * 40.0, y0 + (i / 4) as f32 * 40.0, 30.0, 30.0)) }
            } else {
                k.glifo(if instalando { TIMER } else { UPDATE }, 22.0, c.texto2, ret(img.x, img.y + 14.0, img.w, 24.0));
                let s = if instalando { t("Instalando…") } else { format!("{}{}", t("Instalar · "), if f["fonte"].as_str() == Some("oficial") { "oficial" } else { "AUR" }) };
                k.texto(&s, T_LEGENDA, false, c.texto2, ret(img.x, img.y + 42.0, img.w, 16.0), Al::Meio);
                let ls = k.quebrar(f["desc"].as_str().unwrap_or(""), T_LEGENDA - 1.0, 170.0);
                for (i, l) in ls.iter().take(3).enumerate() { k.texto(l, T_LEGENDA - 1.0, false, c.texto3, ret(img.x, img.y + 62.0 + i as f32 * 14.0, img.w, 14.0), Al::Meio); }
            }
            let (_, clicou, _) = miniatura(k, r, ativo, f["nome"].as_str().unwrap_or(""), ativo.then_some(CHECK));
            if clicou && !instalando {
                if instalado { self.escolher_icones(json!({ "tema": id, "cor": "auto" })) } else { self.confirmar_icones = Some(f.clone()) }
            }
        }
        if !familias.is_empty() { k.espaco(10.0) }
        if let Some(f) = self.confirmar_icones.clone() {
            let nome = f["nome"].as_str().unwrap_or("");
            let pacote = f["pacote"].as_str().unwrap_or("");
            let desc = if f["fonte"].as_str() == Some("oficial") { format!("{}{pacote}{}", t("Do repositório oficial ("), t("). Pede a senha de administrador.")) }
                else { format!("{}{pacote}{}", t("Do AUR ("), t("): abre um terminal, compila e pede a senha. Leva alguns minutos.")) };
            match confirmacao(k, "instalar-icones", UPDATE, &format!("{}{nome}”?", t("Instalar os ícones “")), &desc, &t("Instalar"), Tipo::Primario) {
                Some(true) => { self.confirmar_icones = None; self.instalar_icones(&f) }
                Some(false) => self.confirmar_icones = None,
                None => {}
            }
        }
        let Some(ic) = self.icones.clone() else { return };
        let familia = ic["familias"].as_array().into_iter().flatten().find(|f| f["id"].as_str() == Some(&tema_esc)).cloned();
        let cor_esc = escolha["cor"].as_str().unwrap_or("auto").to_string();
        let modo_esc = escolha["modo"].as_str().unwrap_or("auto").to_string();
        let mut mudanca = None;
        let mut estilo = None;
        let mut hover = String::new();
        k.cartao("icones-opcoes", |k| {
            if let Some(f) = familia.as_ref().filter(|f| f["cores"].as_array().is_some_and(|a| !a.is_empty())) {
                let desc = if cor_esc == "auto" { let a = f["corAuto"].as_str().unwrap_or(""); format!("{}{}{}", t("Automática: "), nome_cor(a), t(", a mais perto da cor do tema")) } else { t("Escolhida por você") };
                let mut cores = vec!["auto".to_string()];
                cores.extend(f["cores"].as_array().into_iter().flatten().filter_map(|c| c.as_str().map(String::from)));
                // bolinhas da direita para a esquerda, quebrando em 330 px
                let larg = |s: &str| if s == "auto" { 64.0 } else { 24.0 };
                let mut filas: Vec<Vec<String>> = vec![vec![]];
                let mut usado = 0.0;
                for s in &cores { let w = larg(s); if usado + w > 330.0 && !filas.last().unwrap().is_empty() { filas.push(vec![]); usado = 0.0 } filas.last_mut().unwrap().push(s.clone()); usado += w + 6.0; }
                let hf = filas.len() as f32 * 30.0 - 6.0;
                let a = k.linha_area(PALETTE, &t("Cor dos ícones"), &desc, 330.0);
                let extra = (hf + 16.0 - a.h).max(0.0);
                k.espaco(extra);
                let y0 = if extra > 0.0 { a.y + 8.0 } else { a.y + (a.h - hf) / 2.0 };
                for (fi, fila) in filas.iter().enumerate() {
                    let mut x = a.dir();
                    for s in fila {
                        let w = larg(s);
                        x -= w;
                        let r = ret(x, y0 + fi as f32 * 30.0, w, 24.0);
                        x -= 6.0;
                        let sel = cor_esc == *s;
                        let fundo = if s == "auto" { c.superficie_alta } else { amostra_cor(s, c.acento) };
                        k.t.caixa(r, 12.0, fundo);
                        contorno(k, r, 12.0, if sel { c.texto } else { c.linha_forte }, sel);
                        if s == "auto" { k.texto(&t("Auto"), T_LEGENDA, false, c.texto, r, Al::Meio); } else if sel { k.glifo(CHECK, 12.0, Cor(255, 255, 255, 255), r) }
                        if k.sobre(r) && s != "auto" { hover = s.clone() }
                        if k.clicou(r) { mudanca = Some(json!({ "cor": s })) }
                    }
                }
            }
            if tema_esc == "simba" || familia.as_ref().is_some_and(|f| f["modos"].as_bool() == Some(true)) {
                let desc = format!("{}{})", t("Automática acompanha o tema (agora "), if ic["escuro"].as_bool() == Some(true) { "escuro" } else { "claro" });
                let ops = [t("Automática"), t("Clara"), t("Escura")];
                let refs: Vec<&str> = ops.iter().map(String::as_str).collect();
                let vals = ["auto", "claro", "escuro"];
                if let Resposta::Escolheu(n) = k.linha(THEME_LIGHT_DARK, &t("Variante clara ou escura"), &desc, Controle::Segmentado(&refs, vals.iter().position(|v| *v == modo_esc).unwrap_or(0))) { mudanca = Some(json!({ "modo": vals[n] })) }
            }
            let ops = [t("Monocromáticos"), t("Coloridos")];
            let refs: Vec<&str> = ops.iter().map(String::as_str).collect();
            let col = self.estilo_barra == "coloridos";
            let desc = if col { t("Os do tema de ícones escolhido acima") } else { t("Silhuetas na cor do tema (ignoram o tema de ícones)") };
            if let Resposta::Escolheu(n) = k.linha(DOCK_BOTTOM, &t("Ícones na barra de tarefas"), &desc, Controle::Segmentado(&refs, col as usize)) { estilo = Some(if n == 1 { "coloridos" } else { "tema" }) }
            let ativo = ic["ativo"].as_str().unwrap_or("");
            let simba = ic["simba"].as_str().unwrap_or("");
            let desc = if !simba.is_empty() && simba != ic["doTema"]["variante"].as_str().unwrap_or("") && tema_esc == "simba" {
                format!("{ativo}{}{simba}{}", t(" (o tema do Simba pede “"), t("”, que não está instalado; usando o mais parecido)"))
            } else { ativo.to_string() };
            k.linha_area(INFORMATION_OUTLINE, &t("Tema de ícones em uso"), &desc, 0.0);
        });
        if hover != self.cor_hover {
            if !hover.is_empty() { k.confirmar(&nome_cor(&hover), '\0') }
            self.cor_hover = hover;
        }
        if let Some(m) = mudanca { self.escolher_icones(m) }
        if let Some(v) = estilo {
            self.estilo_barra = v.into();
            self.rodar(cmd(&["barra-tarefas", "opcao", "estiloIcones", &format!("\"{v}\"")]), Depois::Nada);
        }
    }
}
/// Tela em miniatura de cada estilo do menu Iniciar.
fn desenho_iniciar(k: &mut Kit, id: &str, tela: Ret) {
    let c = k.c;
    let (c1, c2) = (c.texto.alfa(0.18), c.texto.alfa(0.32));
    k.t.caixa(tela, c.raio, c.fundo.mistura(c.texto, 0.10));
    k.t.caixa(ret(tela.x, tela.baixo() - 8.0, tela.w, 8.0), 0.0, c.texto.alfa(0.10));
    let q = |k: &mut Kit, x: f32, y: f32, w: f32, h: f32, r: f32, cor: Cor| k.t.caixa(ret(tela.x + x, tela.y + y, w, h), r, cor);
    if id == "telaCheia" {
        q(k, (tela.w - 70.0) / 2.0, 8.0, 70.0, 7.0, 3.0, c1);
        let gx = (tela.w - (8.0 * 13.0 + 7.0 * 6.0)) / 2.0;
        for i in 0..32 { q(k, gx + (i % 8) as f32 * 19.0, 22.0 + (i / 8) as f32 * 19.0, 13.0, 13.0, 3.0, c2) }
        return;
    }
    let mw = match id { "moderno" => 104.0, "compacto" => 100.0, _ => 84.0 };
    let mh = tela.h - 22.0;
    let m = ret(tela.x + 8.0, tela.y + 8.0, mw, mh);
    k.t.caixa(m, 4.0, c.fundo.mistura(c.texto, if c.escuro { 0.05 } else { 0.0 }));
    borda(k, m, 4.0, c.linha);
    let p = |k: &mut Kit, x: f32, y: f32, w: f32, h: f32, r: f32, cor: Cor| k.t.caixa(ret(m.x + x, m.y + y, w, h), r, cor);
    if id == "compacto" {
        p(k, 0.0, 0.0, 10.0, mh, 4.0, c1);
        for i in 0..9 { p(k, 15.0, 6.0 + i as f32 * 8.0, 34.0, 4.0, 2.0, c1) }
        for i in 0..9 { p(k, 55.0 + (i % 3) as f32 * 15.0, 6.0 + (i / 3) as f32 * 15.0, 12.0, 12.0, 2.0, c2) }
        return;
    }
    p(k, 6.0, 5.0, mw - 12.0, 6.0, 3.0, c1);
    let (cols, n) = if id == "moderno" { (8, 8) } else { (6, 12) };
    for i in 0..n { p(k, 7.0 + (i % cols) as f32 * 12.0, 16.0 + (i / cols) as f32 * 12.0, 9.0, 9.0, 2.0, c2) }
    if id == "classico" { for i in 0..4 { p(k, 7.0 + (i % 2) as f32 * 36.0, 46.0 + (i / 2) as f32 * 9.0, 32.0, 5.0, 2.0, c1) } }
    else {
        for i in 0..3 { p(k, 7.0 + i as f32 * 31.0, 32.0, 27.0, 5.0, 2.0, c1) }
        for i in 0..3 { p(k, 7.0 + i as f32 * 31.0, 44.0, 27.0, 20.0, 3.0, c1) }
    }
    p(k, 0.0, mh - 9.0, mw, 9.0, 4.0, c1);
}

impl Pers {
    // ── menu Iniciar ────────────────────────────────────────────────────────
    fn iniciar(&mut self, k: &mut Kit) {
        k.secao_desc(&t("Iniciar"), &t("O menu do Super+Espaço e do botão Iniciar da barra. As cores seguem o tema (claro ou escuro)."));
        let estilos = [("classico", t("Clássico")), ("moderno", t("Moderno")), ("compacto", t("Compacto")), ("telaCheia", t("Tela cheia"))];
        let atual = pref("iniciar.estilo").as_str().unwrap_or("classico").to_string();
        let pos = fileira(k, estilos.len());
        for ((id, titulo), r) in estilos.iter().zip(pos) {
            if !k.visivel(r) { continue }
            let ativo = atual == *id;
            desenho_iniciar(k, id, ret(r.x + 3.0, r.y + 3.0, r.w - 6.0, 106.0));
            let (_, clicou, _) = miniatura(k, r, ativo, titulo, ativo.then_some(CHECK));
            if clicou { gravar_pref("iniciar.estilo", json!(id)); k.confirmar(&format!("{}{titulo}", t("Menu Iniciar: ")), APPS) }
        }
        k.espaco(10.0);
        let mut vivo = std::mem::take(&mut self.vivo);
        k.cartao("iniciar", |k| {
            if k.linha(APPS, &t("Ver o menu Iniciar"), &t("Super+Espaço ou o botão Iniciar da barra · botão direito num app fixa ou desafixa"), Controle::Botao(&t("Abrir"), Tipo::Normal)) == Resposta::Clicou {
                soltar(&["configuracoes", "menu-iniciar", "abrir"])
            }
            let seg = |k: &mut Kit, g: char, titulo: &str, desc: &str, chave: &str, vals: &[&str], rotulos: &[String], atual: &str| {
                let refs: Vec<&str> = rotulos.iter().map(String::as_str).collect();
                if let Resposta::Escolheu(n) = k.linha(g, titulo, desc, Controle::Segmentado(&refs, vals.iter().position(|v| *v == atual).unwrap_or(0))) { Some(vals[n].to_string()).map(|v| gravar_pref(chave, json!(v))); }
            };
            let material = pref("iniciar.material").as_str().unwrap_or("transparente").to_string();
            seg(k, BLUR, &t("Fundo do menu"), &t("Acrílico desfoca o que está atrás; Transparente só deixa ver"), "iniciar.material", &["solido", "acrilico", "transparente"], &[t("Sólido"), t("Acrílico"), t("Transparente")], &material);
            if material != "solido" {
                let a = k.linha_area(OPACITY, &t("Transparência"), "", 220.0);
                deslizante_pref(k, &mut vivo, "iniciar.transparencia", 28.0, 0.0, 85.0, " %", ret_meio(a, 220.0, 28.0));
            }
            if material == "acrilico" {
                let a = k.linha_area(BLUR, &t("Intensidade do desfoque"), "", 220.0);
                deslizante_pref(k, &mut vivo, "iniciar.intensidade", 70.0, 0.0, 100.0, " %", ret_meio(a, 220.0, 28.0));
            }
            let tom = pref("iniciar.tom").as_str().unwrap_or("tema").to_string();
            seg(k, PALETTE, &t("Tonalidade"), &t("Cor do fundo do menu"), "iniciar.tom", &["tema", "destaque"], &[t("Do tema"), t("Cor de destaque")], &tom);
            let a = k.linha_area(ROUNDED_CORNER, &t("Cantos arredondados"), "", 220.0);
            deslizante_pref(k, &mut vivo, "iniciar.cantos", 10.0, 0.0, 24.0, " px", ret_meio(a, 220.0, 28.0));
            let b = |ch: &str, p: bool| pref(ch).as_bool().unwrap_or(p);
            if let Resposta::Ligou(v) = k.linha(BORDER_ALL, &t("Borda"), "", Controle::Interruptor(b("iniciar.borda", true))) { gravar_pref("iniciar.borda", json!(v)) }
            let centro = if b("iniciar.centro", false) { "centro" } else { "esquerda" };
            let ops = [t("Esquerda"), t("Centro")];
            let refs: Vec<&str> = ops.iter().map(String::as_str).collect();
            if let Resposta::Escolheu(n) = k.linha(DOCK_BOTTOM, &t("Posição"), &t("Ao lado do botão Iniciar ou no meio da tela"), Controle::Segmentado(&refs, (centro == "centro") as usize)) { gravar_pref("iniciar.centro", json!(n == 1)) }
            if let Resposta::Ligou(v) = k.linha(HISTORY, &t("Mostrar arquivos recentes"), &t("Em “Recomendado” e na pesquisa"), Controle::Interruptor(b("iniciar.recentes", true))) { gravar_pref("iniciar.recentes", json!(v)) }
            if let Resposta::Ligou(v) = k.linha(STAR, &t("Mostrar apps mais usados"), &t("No topo da lista do estilo Compacto"), Controle::Interruptor(b("iniciar.maisUsados", true))) { gravar_pref("iniciar.maisUsados", json!(v)) }
            if k.linha(PIN, &t("Apps fixados"), &t("Volta aos apps fixados de fábrica"), Controle::Botao(&t("Restaurar"), Tipo::Fantasma)) == Resposta::Clicou {
                gravar_pref("iniciar.fixados", Value::Null);
                k.confirmar(&t("Fixados restaurados"), PIN);
            }
        });
        self.vivo = vivo;
    }

    // ── inicialização (Plymouth) ────────────────────────────────────────────
    fn boot(&mut self, k: &mut Kit) {
        k.secao_desc(&t("Inicialização"), &t("Tela que aparece ao ligar, desligar e reiniciar. Pede a senha de administrador e vale a partir do próximo boot. “Vidro” usa o papel de parede atual."));
        let cache = crate::dados::casa().join(".cache/temas-boot");
        let temas = self.temas_boot.clone();
        let pos = fileira(k, temas.len());
        for ((id, titulo, ativo), r) in temas.iter().zip(pos) {
            if !k.visivel(r) { continue }
            let aplicando = self.aplicando_boot == *id;
            let img = ret(r.x + 3.0, r.y + 3.0, r.w - 6.0, 106.0);
            if self.previas_boot > 0 { foto(&mut self.fotos, k, &cache.join(format!("{id}.png")).to_string_lossy(), img, k.c.raio, &self.previas_boot.to_string()); }
            let (_, clicou, _) = miniatura(k, r, *ativo, titulo, if aplicando { Some(TIMER) } else if *ativo { Some(CHECK) } else { None });
            if clicou && !*ativo && self.aplicando_boot.is_empty() { self.confirmar_boot = Some((id.clone(), titulo.clone())) }
        }
        k.espaco(10.0);
        if let Some((id, titulo)) = self.confirmar_boot.clone() {
            match confirmacao(k, "confirmar-boot", MONITOR_LOCK, &format!("{}{titulo}{}", t("Usar “"), t("” ao iniciar?")), &t("Pede a senha de administrador e leva cerca de 1 minuto (o sistema refaz a imagem de inicialização)."), &t("Aplicar"), Tipo::Primario) {
                Some(true) => { self.confirmar_boot = None; self.aplicar_boot(&id, &titulo) }
                Some(false) => self.confirmar_boot = None,
                None => {}
            }
        }
        k.cartao("boot-cores", |k| {
            if k.linha(MONITOR_LOCK, &t("Cores do tema de inicialização original"), &t("Recolore o tema “Simba (original)” com as cores de um tema do sistema."), Controle::Botao(&t("Escolher…"), Tipo::Normal)) == Resposta::Clicou {
                soltar(&["bash", "-c", "unlock=$(simba-plymouth-switcher); if [[ $unlock == default ]]; then simba-launch-floating-terminal-with-presentation simba-plymouth-reset; elif [[ -n $unlock ]]; then simba-launch-floating-terminal-with-presentation \"simba-plymouth-set-by-theme $(printf %q \"$unlock\")\"; fi"]);
            }
        });
    }
}

impl Pagina for Pers {
    fn subtitulo(&self) -> String { t("Tema, papel de parede e tipografia. Tudo é aplicado na hora, no sistema inteiro.") }
    fn desenhar(&mut self, k: &mut Kit) {
        self.tratar_prontos(k);
        if let Some(h) = self.compositor_t.pronta() { self.compositor = *h; self.compositor_t = Tarefa::vazia() }
        // a cada 3 s: papéis de parede e o nome do tema (trocado por fora → recarrega tudo)
        if self.quando.is_none_or(|q| q.elapsed() >= Duration::from_secs(3)) {
            self.quando = Some(Instant::now());
            self.carregar_fundos();
            if self.ler_nome() { self.carregar(); self.carregar_icones() }
        }
        // depois de mandar instalar ícones do AUR: confere a cada 10 s, por até 10 min
        if let Some((q, n)) = self.rever {
            if self.instalando_icones.is_empty() || n > 60 { self.rever = None; self.instalando_icones.clear() }
            else if q.elapsed() >= Duration::from_secs(10) {
                self.rever = Some((Instant::now(), n + 1));
                self.rodar(cmd(&[&bin("icones"), "catalogo"]), Depois::ReverIcones);
            }
            k.atualizar_em(1000);
        }
        k.atualizar_em(3000);

        self.heroi(k);
        self.temas(k);
        if self.loja_aberta { self.loja(k) }
        self.fundos(k);
        self.tipografia(k);
        self.icones(k);
        self.iniciar(k);
        self.boot(k);
    }
}
