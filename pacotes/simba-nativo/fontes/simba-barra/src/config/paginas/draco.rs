//! A tela do Draco, o assistente de voz, em tela cheia: na primeira vez um passo a passo (conhecer, escolher a IA,
//! escolher a voz, experimentar); depois, um menu ao lado com cada assunto. Janela própria (`configuracoes draco [parte]`).
//! As IAs são as do app "Agentes de IA". Tudo passa pelo `config.py` do Draco; aqui só se mostra e se escolhe. As chaves
//! vão pela entrada padrão do comando (nunca na linha de comando) e não voltam para a tela.
use super::*;
use serde_json::Value;
use smithay_client_toolkit::seat::keyboard::Keysym;
use std::{collections::HashMap, time::Instant};

fn config_py() -> String { std::env::var("DRACO_CONFIG_PY").unwrap_or_else(|_| "/usr/share/draco/lib/config.py".into()) }
/// Por que a janela abriu (sem IA pronta, ou o limite acabou): o Draco deixa o texto aqui.
fn motivo() -> String {
    let p = std::path::PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or("/tmp".into())).join("draco/motivo");
    let s = std::fs::read_to_string(&p).unwrap_or_default();
    let _ = std::fs::remove_file(&p);
    s.trim().chars().take(300).collect()
}
fn config(args: &[&str], entrada: Option<String>) -> Tarefa<String> {
    let mut v = vec![config_py()];
    v.extend(args.iter().map(|s| s.to_string()));
    Tarefa::nova(move || {
        use std::{io::Write, process::{Command, Stdio}};
        let Ok(mut f) = Command::new("python3").args(&v).stdin(if entrada.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { return String::new() };
        if let (Some(s), Some(mut i)) = (entrada, f.stdin.take()) { let _ = i.write_all(s.as_bytes()); }
        f.wait_with_output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
    })
}
fn com_fala<'a>(a: &[&'a str], fala: bool) -> Vec<&'a str> { a.iter().copied().chain(fala.then_some("--fala")).collect() }
/// Texto do config.py no idioma da pessoa, com a primeira letra maiúscula.
fn dizer(s: &str) -> String { let s = t(s); if s.contains('@') { return s } let mut c = s.chars(); c.next().map(|p| p.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() }
fn st<'a>(v: &'a Value, ch: &str) -> &'a str { v[ch].as_str().unwrap_or("") }
fn sim(v: &Value, ch: &str) -> bool { v[ch].as_bool().unwrap_or(false) }

pub const GLIFO: char = MICROPHONE;
const ICONE: &str = "/usr/share/icons/hicolor/scalable/apps/com.simba.Draco.svg";
const AVISO_GRATIS: &str = "No modo grátis o provedor pode usar suas conversas para melhorar os modelos. Para privacidade, use a sua conta ou a IA local.";
const PONTOS: f32 = 23.0;

enum Depois { Nada, Testar(String), TestarFala(String), Resultado(String), Falar }
#[derive(Clone)]
enum Estado { Ocupado(String), Certo(String), Errado(String) }
#[derive(Clone, Copy, PartialEq)]
enum Tom { Ocupado, Certo, Errado, Aviso, Info }
#[derive(Clone, Copy, PartialEq)]
enum Etiqueta { Realce, Bom, Neutra }
#[derive(Clone, Copy, PartialEq, Debug)]
enum Aba { Inicio, Ia, Voz, Microfone, Permissoes, Atalhos }
const ABAS: [(Aba, &str, char); 6] = [(Aba::Inicio, "Início", HOME), (Aba::Ia, "Inteligência", CREATION), (Aba::Voz, "Voz", VOLUME_HIGH), (Aba::Microfone, "Microfone", MICROPHONE),
    (Aba::Permissoes, "Permissões e memória", SHIELD), (Aba::Atalhos, "Como usar", KEYBOARD_OUTLINE)];
/// Coisas para pedir, mostradas como exemplo: tocar faz de verdade.
const PEDIDOS: [(&str, char); 6] = [("Que horas são?", CLOCK_OUTLINE), ("Abaixa o volume", VOLUME_LOW), ("Me avisa em 20 minutos", BELL), ("Vai chover hoje?", WEATHER_SUNNY), ("Toca uma música calma", MUSIC), ("Abre o navegador", WEB)];

// ── peças desta janela ──────────────────────────────────────────────────────
fn bom(c: &Tema) -> Cor { if c.sucesso == c.realce { if c.escuro { Cor(0x6e, 0xe7, 0xa8, 255) } else { Cor(0x1f, 0x8a, 0x4c, 255) } } else { c.sucesso } }
fn alerta(c: &Tema) -> Cor { if c.aviso == c.realce { if c.escuro { Cor(0xff, 0xc4, 0x6b, 255) } else { Cor(0x9a, 0x62, 0, 255) } } else { c.aviso } }
fn linha_de(px: f32) -> f32 { (px * 1.32).round() }
fn larg_botao(k: &Kit, s: &str, g: char, px: f32) -> f32 { k.largura(s, px, false) + if px < T_CORPO { 24.0 } else { 32.0 } + if g != '\0' { 24.0 } else { 0.0 } }
impl Kit<'_, '_> {
    /// Texto que quebra linhas em (x, y); devolve a altura que ocupou.
    #[allow(clippy::too_many_arguments)]
    fn bloco(&mut self, s: &str, px: f32, forte: bool, cor: Cor, x: f32, y: f32, w: f32, al: Al) -> f32 {
        let (l, lh) = (self.quebrar(s, px, w), linha_de(px));
        for (i, s) in l.iter().enumerate() { self.texto(s, px, forte, cor, ret(x, y + i as f32 * lh, w, lh), al); }
        l.len() as f32 * lh
    }
    /// Caixa que abraça o que tem dentro (a altura vem do quadro anterior); devolve a área dela.
    fn moldura(&mut self, id: &str, (mx, my): (f32, f32), raio: f32, cores: impl FnOnce(&mut Self, Ret) -> (Cor, Cor), f: impl FnOnce(&mut Self)) -> Ret {
        let h = self.m.alturas.get(id).copied().unwrap_or(0.0);
        let r = ret(self.x, self.y, self.w, h);
        if h > 0.0 && self.visivel(r) { let (fundo, borda) = cores(self, r); self.t.caixa(r, raio, fundo); self.t.borda(r, raio, borda) }
        let (x, w) = (self.x, self.w);
        (self.x, self.w) = (x + mx, w - 2.0 * mx);
        self.y += my;
        f(self);
        (self.x, self.w) = (x, w);
        self.y += my;
        let n = self.y - r.y;
        if (n - h).abs() > 0.5 { self.m.alturas.insert(id.into(), n); self.de_novo = true }
        r
    }
    fn bloco_cartao(&mut self, id: &str, f: impl FnOnce(&mut Self)) {
        let c = self.c;
        self.moldura(id, (20.0, 20.0), c.raio_grande, |_, _| (c.superficie, c.linha), f);
        self.espaco(12.0);
    }
    /// Título de seção: maiúsculas pequenas, com as letras afastadas.
    fn rotulo(&mut self, s: &str) {
        self.espaco(8.0);
        let r = self.reservar(15.0);
        if self.visivel(r) {
            let mut x = r.x + 4.0;
            for l in s.to_uppercase().chars() { let l = l.to_string(); let cor = self.c.texto3; self.texto(&l, T_LEGENDA, true, cor, ret(x, r.y, 20.0, 15.0), Al::Esq); x += self.largura(&l, T_LEGENDA, true) + 1.2 }
        }
        self.espaco(12.0);
    }
    /// Etiqueta pequena ("grátis"); devolve onde a próxima começa.
    fn etiqueta(&mut self, x: f32, y: f32, s: &str, tom: Etiqueta) -> f32 {
        let c = self.c;
        let w = self.largura(s, T_LEGENDA, false) + 14.0;
        let r = ret(x, y, w, 20.0);
        let (f, l) = match tom { Etiqueta::Bom => (bom(&c).alfa(0.14), bom(&c)), Etiqueta::Neutra => (c.texto.alfa(0.08), c.texto2), Etiqueta::Realce => (c.realce.alfa(0.14), c.realce) };
        if self.visivel(r) { self.t.caixa(r, if c.raio > 0.0 { 10.0 } else { 2.0 }, f); self.texto(s, T_LEGENDA, false, l, r, Al::Meio); }
        x + w + 8.0
    }
    /// Uma linha de estado (ícone e texto) em (x, y); devolve a altura.
    fn estado_em(&mut self, x: f32, y: f32, w: f32, tom: Tom, s: &str) -> f32 {
        let c = self.c;
        let (g, cor) = match tom { Tom::Certo => (CHECK_CIRCLE, bom(&c)), Tom::Errado => ('\u{f0159}', c.perigo), Tom::Aviso => (ALERT, alerta(&c)), _ => (INFORMATION_OUTLINE, c.texto3) };
        if tom == Tom::Ocupado { self.vivo(ret(x, y + 5.0, PONTOS, 5.0), Mexe::Pontos(c.texto3)) } else { self.glifo(g, 15.0, cor, ret(x, y, 18.0, 17.0)) }
        let dx = if tom == Tom::Ocupado { 32.0 } else { 24.0 };
        self.bloco(s, 12.0, false, cor, x + dx, y + 1.0, w - dx, Al::Esq).max(18.0)
    }
    /// Área que dobra e desdobra; `n` a distingue das outras.
    fn dobra(&mut self, n: i32, aberta: bool, f: impl FnOnce(&mut Self)) {
        let id = format!("dobra{n}");
        let v = self.animar(30, ret(-(n as f32) - 1.0, -self.rolo.unwrap_or(0.0), 0.0, 0.0), aberta as u8 as f32, 180.0, Curva::Suave);
        if v <= 0.0 { return }
        let (y, h) = (self.y, self.m.alturas.get(&id).copied().unwrap_or(0.0));
        let (corte, vista) = (self.t.corte, self.vista);
        if v < 1.0 { let r = ret(vista.x, y, vista.w, h * v).cruza(&vista); self.vista = r; self.t.corte = Some(r) }
        f(self);
        let n = self.y - y;
        (self.t.corte, self.vista) = (corte, vista);
        self.m.alturas.insert(id, n);
        if v < 1.0 { self.y = y + n * v }
    }
    /// Botão encostado à direita de `dir`, no meio de (y, h); `px` 12 = o pequeno. Devolve (tocado, onde começa).
    #[allow(clippy::too_many_arguments)]
    fn botao_dir(&mut self, dir: f32, y: f32, h: f32, s: &str, g: char, px: f32, tipo: Tipo, hab: bool, ocupado: bool) -> (bool, f32) {
        let w = if s.is_empty() { 30.0 } else { larg_botao(self, s, g, px).max(36.0) };
        let bh = if px < T_CORPO { 30.0 } else { 36.0 };
        (self.botao_px(ret(dir - w, y + (h - bh) / 2.0, w, bh), s, g, px, tipo, hab, ocupado), dir - w)
    }
    /// Título e explicação à esquerda, um controle à direita; devolve (y, altura) para pôr o controle.
    fn par(&mut self, titulo: &str, dica: &str, larg_ctl: f32) -> (f32, f32) {
        let (x, y, w, c) = (self.x, self.y, self.w - if larg_ctl > 0.0 { larg_ctl + 16.0 } else { 0.0 }, self.c);
        let mut h = self.bloco(titulo, T_SUBTITULO, true, c.texto, x, y, w, Al::Esq);
        if !dica.is_empty() { h += 4.0 + self.bloco(dica, 12.0, false, c.texto3, x, y + h + 4.0, w, Al::Esq) }
        self.y += h;
        (y, h)
    }
}

impl Kit<'_, '_> {
    /// Título grande da parte e a frase embaixo.
    fn titulo_grande(&mut self, s: &str, sub: &str) {
        let c = self.c;
        let (x, w) = (self.x, self.w);
        self.y += self.bloco(s, T_TITULAO, true, c.texto, x, self.y, w, Al::Esq) + 4.0;
        if !sub.is_empty() { self.y += self.bloco(sub, T_SUBTITULO, false, c.texto2, x, self.y, w, Al::Esq) }
        self.espaco(20.0);
    }
    /// A logo da IA num quadrado.
    fn logo(&mut self, a: &Value, r: Ret) {
        let c = self.c;
        if !self.visivel(r) { return }
        self.t.caixa(r, c.raio_pequeno + 4.0, c.superficie_max);
        let (arq, d) = (st(a, "icone"), ret_meio(r, r.w * 0.58, r.w * 0.58));
        if arq.is_empty() { self.glifo(if st(a, "base") == "nuvem" { CLOUD } else { CREATION }, r.w * 0.5, c.texto, r) }
        else if arq.ends_with("-symbolic.svg") { self.t.imagem_de(arq, d, c.texto) } else { self.t.imagem(arq, d, 1.0) }
    }
    /// Tecla desenhada; devolve a largura.
    fn tecla(&mut self, x: f32, y: f32, s: &str, h: f32) -> f32 {
        let c = self.c;
        let px = if h > 40.0 { 20.0 } else { 12.0 };
        let q = ret(x, y, (self.largura(s, px, true) + h * 0.62).max(h + 2.0), h);
        let raio = if h > 40.0 { c.raio_pequeno + 4.0 } else { (c.raio_pequeno - 1.0).max(0.0) };
        if self.visivel(q) { self.t.caixa(ret(q.x, q.y + 2.0, q.w, q.h), raio, c.linha_forte); self.t.caixa(q, raio, c.superficie_alta); self.t.borda(q, raio, c.linha_forte) }
        self.texto(s, px, true, c.texto, q, Al::Meio);
        q.w
    }
    /// Cartão que se toca: fundo, borda e o brilho do mouse.
    fn cartao_vivo(&mut self, r: Ret, marcado: bool, toca: bool) {
        let c = self.c;
        if !self.visivel(r) { return }
        let em = if toca { self.acender(r) } else { 0.0 };
        self.t.caixa(r, c.raio_grande, if marcado { c.superficie.mistura(c.realce, 0.06) } else { entre(c.superficie, c.superficie_alta, em) });
        self.t.borda(r, c.raio_grande, if marcado { c.realce.alfa(0.8) } else { entre(c.linha, c.linha_forte, em) });
    }
    /// `n` colunas iguais em linhas de altura `h`; `f` recebe cada área.
    fn grade(&mut self, total: usize, min: f32, h: f32, mut f: impl FnMut(&mut Self, usize, Ret)) {
        if total == 0 { return }
        let n = (((self.w + 12.0) / (min + 12.0)).floor() as usize).clamp(1, 4).min(total.max(2));
        let w = (self.w - 12.0 * (n as f32 - 1.0)) / n as f32;
        let (x, y) = (self.x, self.y);
        for i in 0..total { f(self, i, ret(x + (i % n) as f32 * (w + 12.0), y + (i / n) as f32 * (h + 12.0), w, h)) }
        self.y = y + total.div_ceil(n) as f32 * (h + 12.0);
    }
}

pub fn nova() -> Box<dyn Pagina> {
    Box::new(Draco { s: Value::Null, lendo: config(&["status"], None), acoes: vec![], res: HashMap::new(), chave: HashMap::new(), aba: Aba::Inicio, trocou: false,
        passo: 0, direto: false, rever: false, esperando: None, conferir: Instant::now(), avancado: false, modelos: HashMap::new(), escolhendo: String::new(), filtro: String::new(),
        memoria: None, motivo: motivo(), falhou: false })
}
struct Draco {
    s: Value, lendo: Tarefa<String>, acoes: Vec<(Depois, Tarefa<String>)>,
    /// resultado do último teste de cada IA ou serviço
    res: HashMap<String, Estado>,
    /// o que se digita no campo da chave de cada serviço
    chave: HashMap<String, String>,
    /// parte aberta; acabou de trocar (volta ao alto)
    aba: Aba, trocou: bool,
    /// passo da primeira vez; pediram uma parte direto (pula as boas-vindas)
    passo: usize, direto: bool, rever: bool,
    /// IA que a pessoa está conectando ou instalando noutra janela, desde quando
    esperando: Option<(String, Instant)>, conferir: Instant,
    avancado: bool,
    /// modelos de cada serviço, qual lista está aberta e o que se busca nela
    modelos: HashMap<String, Tarefa<String>>, escolhendo: String, filtro: String,
    memoria: Option<f32>, motivo: String, falhou: bool,
}

impl Draco {
    fn agir(&mut self, args: &[&str], entrada: Option<String>, d: Depois) { self.acoes.push((d, config(args, entrada))) }
    fn testar(&mut self, id: &str) {
        self.res.insert(id.into(), Estado::Ocupado(t("Testando…")));
        self.agir(&["testar", id], None, Depois::Resultado(id.into()));
    }
    fn testar_fala(&mut self, id: &str) {
        self.res.insert(id.into(), Estado::Ocupado(t("Testando…")));
        self.agir(&["testar", id, "--fala"], None, Depois::Resultado(id.into()));
    }
    fn ouvir(&mut self, id: &str) {
        self.res.insert(id.into(), Estado::Ocupado(t("Fale no microfone por 4 segundos…")));
        self.agir(&["ouvir", "4", id], None, Depois::Resultado(id.into()));
    }
    fn ocupado(&self, id: &str) -> bool { matches!(self.res.get(id), Some(Estado::Ocupado(_))) }
    fn escolher_fala(&mut self, p: &Value) {
        let id = st(p, "id").to_string();
        let testa = !sim(p, "precisa_chave") || sim(p, "tem_chave");
        self.agir(&["set", "TRANSCRICAO", &id], None, if testa { Depois::TestarFala(id.clone()) } else { Depois::Nada });
        self.s["transcricao"] = serde_json::json!({"id": id, "ok": false, "msg": ""});
    }
    /// A IA passa a ser esta, e já responde um teste curto.
    fn usar(&mut self, id: &str) {
        self.motivo.clear();
        self.escolhendo.clear();
        self.s["cerebro"] = Value::String(id.into());
        self.res.insert(id.into(), Estado::Ocupado(t("Testando…")));
        self.agir(&["usar", id], None, Depois::Testar(id.into()));
    }
    fn ia(&self) -> Option<Value> { let id = st(&self.s, "cerebro"); self.s["agentes"].as_array()?.iter().find(|a| st(a, "id") == id).cloned() }
    /// Abre noutra janela o que falta (entrar, instalar, baixar) e fica de olho: quando der certo, passa a usar.
    fn resolver(&mut self, a: &Value) {
        let id = st(a, "id").to_string();
        match st(a, "estado") {
            "entrar" => soltar(&["agentes", "entrar", &id]),
            "instalar" => soltar(&["agentes", "instalar", &id]),
            "baixar" => soltar(&["simba-agentes", "--central", "ia"]),
            _ => soltar(&["simba-agentes", "--central", "nuvem"]),
        }
        (self.esperando, self.conferir) = (Some((id, Instant::now())), Instant::now());
    }
    fn primeira_vez(&self) -> bool { self.s.is_object() && (self.rever || !self.direto && !sim(&self.s, "apresentado")) }
    fn ir(&mut self, a: Aba) { if self.aba != a { (self.aba, self.trocou) = (a, true); self.escolhendo.clear() } }
    fn escolher_voz(&mut self, v: &Value) {
        let id = st(v, "id").to_string();
        self.s["voz"] = Value::String(id.clone());
        if !sim(v, "pronta") && self.s["vozBaixando"].is_null() { soltar(&["python3", &config_py(), "voz-baixar"]); self.s["vozBaixando"] = serde_json::json!(0.0) }
        self.agir(&["set", "VOZ", &id], None, if sim(v, "pronta") { Depois::Falar } else { Depois::Nada });
    }
    fn receber(&mut self, k: &mut Kit) {
        if let Some(o) = self.lendo.pronta() {
            match serde_json::from_str::<Value>(o.trim()) {
                Ok(v) if v.is_object() => { self.s = v; self.falhou = false }
                _ => self.falhou = !self.s.is_object(),
            }
            self.lendo = Tarefa::vazia();
            // o que se esperava noutra janela ficou pronto
            if let Some((id, _)) = self.esperando.clone() {
                let ok = self.s["agentes"].as_array().into_iter().flatten().any(|a| st(a, "id") == id && st(a, "estado") == "pronto");
                if ok { self.esperando = None; self.usar(&id); k.confirmar(&t("Pronto! O Draco já usa essa IA."), CHECK_CIRCLE) }
            }
        }
        let mut prontas = vec![];
        self.acoes.retain_mut(|(d, a)| match a.pronta() { Some(o) => { prontas.push((std::mem::replace(d, Depois::Nada), std::mem::take(o))); false } None => true });
        let chegou = !prontas.is_empty();
        for (d, o) in prontas {
            let v: Value = serde_json::from_str(o.trim()).unwrap_or(Value::Null);
            match d {
                Depois::Nada => {}
                Depois::Testar(id) => self.testar(&id),
                Depois::TestarFala(id) => self.testar_fala(&id),
                Depois::Resultado(id) => {
                    let m = dizer(v["msg"].as_str().unwrap_or("não respondeu"));
                    self.res.insert(id, if sim(&v, "ok") { Estado::Certo(m) } else { Estado::Errado(m) });
                }
                Depois::Falar => soltar(&["draco", "say", &t("Oi! Essa é a minha voz agora.")]),
            }
        }
        // alguém mexe noutra janela, ou a voz está baixando: confere de tempos em tempos
        if self.esperando.as_ref().is_some_and(|e| e.1.elapsed().as_secs() > 1200) { self.esperando = None }
        let baixando = !self.s["vozBaixando"].is_null() && self.s.is_object();
        let cada = if baixando { 1500 } else { 4000 };
        if self.esperando.is_some() || baixando {
            k.atualizar_em(cada);
            if self.conferir.elapsed().as_millis() as u64 >= cada && !self.lendo.rodando() { self.conferir = Instant::now(); self.lendo = config(&["status"], None) }
        }
        if chegou { self.lendo = config(&["status"], None) }
    }
    /// O que dizer de um serviço: o último teste ou o que o Draco já sabe dele.
    fn situacao(&self, id: &str, sabido: Option<&Value>) -> (Tom, String) {
        match (self.res.get(id), sabido) {
            (Some(Estado::Ocupado(m)), _) => (Tom::Ocupado, m.clone()),
            (Some(Estado::Certo(m)), _) => (Tom::Certo, m.clone()),
            (Some(Estado::Errado(m)), _) => (Tom::Errado, m.clone()),
            (None, Some(v)) => (if sim(v, "ok") { Tom::Certo } else { Tom::Aviso }, dizer(st(v, "msg"))),
            _ => (Tom::Info, String::new()),
        }
    }


    // ── inteligência ────────────────────────────────────────────────────────
    /// O estado de uma IA em poucas palavras.
    fn estado_ia(&self, a: &Value) -> (Tom, String) {
        let id = st(a, "id");
        if let Some(e) = self.res.get(id) { return match e { Estado::Ocupado(m) => (Tom::Ocupado, m.clone()), Estado::Certo(m) => (Tom::Certo, m.clone()), Estado::Errado(m) => (Tom::Errado, m.clone()) } }
        if sim(a, "instalando") { return (Tom::Ocupado, t("Instalando…")) }
        if self.esperando.as_ref().is_some_and(|e| e.0 == id) { return (Tom::Ocupado, t("Esperando você terminar na outra janela…")) }
        if !sim(a, "serve") { return (Tom::Aviso, t("Não funciona no modo só assistente de voz")) }
        (match st(a, "estado") { "pronto" => Tom::Certo, "esgotado" => Tom::Aviso, _ => Tom::Info }, dizer(st(a, "msg")))
    }
    fn cartao_ia(&mut self, k: &mut Kit, a: &Value, r: Ret) {
        if !k.visivel(r) { return }
        let c = k.c;
        let (id, estado) = (st(a, "id").to_string(), st(a, "estado"));
        let usando = id == st(&self.s, "cerebro");
        let pronta = matches!(estado, "pronto" | "esgotado") && sim(a, "serve");
        k.cartao_vivo(r, usando, pronta && !usando);
        k.logo(a, ret(r.x + 18.0, r.y + 18.0, 44.0, 44.0));
        let nome = t(st(a, "nome"));
        let x = r.x + 76.0;
        k.texto(&nome, T_TITULO, true, c.texto, ret(x, r.y + 18.0, r.dir() - x - 12.0, 22.0), Al::Esq);
        let mut ex = x;
        if usando { ex = k.etiqueta(ex, r.y + 42.0, &t("em uso"), Etiqueta::Realce) }
        if sim(a, "gratis") { ex = k.etiqueta(ex, r.y + 42.0, &t("grátis"), Etiqueta::Bom) }
        if sim(a, "local") { ex = k.etiqueta(ex, r.y + 42.0, &t("sem internet"), Etiqueta::Neutra) }
        if ex == x || (usando && r.dir() - ex > 120.0) { let m = k.t.letras.cortar(&t(st(a, "modelo")), 12.0, false, r.dir() - ex - 16.0); k.texto(&m, 12.0, false, c.texto3, ret(ex, r.y + 42.0, r.dir() - ex - 12.0, 20.0), Al::Esq); }
        k.bloco(&t(st(a, "sobre")), 12.0, false, c.texto2, r.x + 18.0, r.y + 74.0, r.w - 36.0, Al::Esq);
        // embaixo: como está, e o que fazer
        let (tom, m) = self.estado_ia(a);
        let ocupado = tom == Tom::Ocupado;
        let (rot, tipo) = match estado { _ if usando => (t("Testar"), Tipo::Normal), "pronto" => (t("Usar"), Tipo::Primario), "esgotado" => (t("Usar mesmo assim"), Tipo::Normal), "entrar" => (t("Entrar na conta"), Tipo::Normal), "instalar" => (t("Instalar"), Tipo::Normal), "baixar" => (t("Baixar um modelo"), Tipo::Normal), _ => (t("Configurar"), Tipo::Normal) };
        let (foi, esq) = k.botao_dir(r.dir() - 14.0, r.baixo() - 48.0, 34.0, &rot, '\0', T_CORPO, tipo, sim(a, "serve") || !pronta && estado != "pronto" && estado != "esgotado", ocupado && (usando || sim(a, "instalando")));
        let (corte, lx) = (k.t.corte, r.x + 18.0);
        let linhas = k.quebrar(&m, 12.0, esq - lx - 36.0).len().min(2) as f32;
        k.t.corte = Some(ret(lx, r.y + 104.0, esq - lx - 8.0, r.h - 106.0).cruza(&k.vista));
        k.estado_em(lx, r.baixo() - 31.0 - 8.0 * linhas, esq - lx - 12.0, tom, &m);
        k.t.corte = corte;
        let inteiro = pronta && !usando && k.clicou(ret(r.x, r.y, r.w, r.h - 50.0));
        if foi || inteiro { if usando { self.testar(&id) } else if pronta { self.usar(&id) } else { self.resolver(a) } }
    }
    fn lista_ias(&mut self, k: &mut Kit, sem_atual: bool) {
        let todas = self.s["agentes"].as_array().cloned().unwrap_or_default();
        let atual = st(&self.s, "cerebro").to_string();
        let (prontas, falta): (Vec<Value>, Vec<Value>) = todas.into_iter().filter(|a| !sem_atual || st(a, "id") != atual).partition(|a| matches!(st(a, "estado"), "pronto" | "esgotado"));
        for (titulo, l) in [(t("Prontas para usar"), prontas), (t("Falta só um passo"), falta)] {
            if l.is_empty() { continue }
            k.rotulo(&titulo);
            k.grade(l.len(), 330.0, 158.0, |k, i, r| self.cartao_ia(k, &l[i], r));
        }
    }
    fn inteligencia(&mut self, k: &mut Kit) {
        let c = k.c;
        k.titulo_grande(&t("Inteligência"), &t("Quem entende e responde os seus pedidos. São as mesmas IAs do app Agentes de IA: o que você conecta lá aparece aqui."));
        self.aviso_motivo(k);
        if let Some(a) = self.ia() {
            let id = st(&a, "id").to_string();
            k.rotulo(&t("Em uso agora"));
            let r = k.reservar(158.0);
            self.cartao_ia(k, &a, r);
            k.espaco(12.0);
            if st(&a, "estado") == "pronto" { k.bloco_cartao("draco-modelo", |k| {
                self.modelo(k, &t("Modelo"), &id, st(&a, "escolhido"), false, 3);
                if sim(&a, "gratis") { k.espaco(14.0); k.y += k.estado_em(k.x, k.y, k.w, Tom::Info, &t(AVISO_GRATIS)) }
            }) }
        }
        self.lista_ias(k, true);
        k.espaco(4.0);
        let r = k.reservar(16.0);
        let s = format!("{} ↗", t("Abrir a Central de Agentes"));
        if ligacao(k, r.x + 4.0, r.y, &s, c.realce) { soltar(&["simba-agentes", "--central", "geral"]) }
        k.espaco(20.0);
    }
    fn aviso_motivo(&mut self, k: &mut Kit) {
        if self.motivo.is_empty() { return }
        let (ac, m) = (alerta(&k.c), t(&self.motivo));
        k.moldura("draco-motivo", (18.0, 16.0), k.c.raio_grande, |_, _| (ac.alfa(0.08), ac.alfa(0.35)), |k| k.y += k.estado_em(k.x, k.y, k.w, Tom::Aviso, &m));
        k.espaco(12.0);
    }

    // ── voz ─────────────────────────────────────────────────────────────────
    fn vozes(&mut self, k: &mut Kit, tudo: bool) {
        let c = k.c;
        let vozes = self.s["vozes"].as_array().cloned().unwrap_or_default();
        let atual = st(&self.s, "voz").to_string();
        let baixando = self.s["vozBaixando"].as_f64();
        for (tipo, titulo, dica) in [("natural", t("Naturais, neste computador"), t("Soam como gente, começam a falar na hora e funcionam sem internet.")), ("internet", t("Naturais, pela internet"), t("Também soam como gente, mas demoram cerca de 1 segundo para começar.")), ("simples", t("Simples"), t("Leves e sem internet, porém mais robóticas."))] {
            let l: Vec<Value> = vozes.iter().filter(|v| st(v, "tipo") == tipo).cloned().collect();
            if l.is_empty() || (!tudo && tipo == "simples") { continue }
            k.rotulo(&titulo);
            k.espaco(-6.0);
            k.y += k.bloco(&dica, 12.0, false, c.texto3, k.x + 4.0, k.y, k.w - 8.0, Al::Esq) + 12.0;
            if let Some(f) = baixando.filter(|_| tipo == "natural") {
                let r = k.reservar(40.0);
                k.texto(&t("Baixando as vozes naturais… %1%").replace("%1", &format!("{:.0}", f * 100.0)), 12.0, false, c.texto2, ret(r.x + 4.0, r.y, r.w, 18.0), Al::Esq);
                k.t.caixa(ret(r.x + 4.0, r.y + 24.0, r.w - 8.0, 4.0), 2.0, c.superficie_max);
                k.t.caixa(ret(r.x + 4.0, r.y + 24.0, (r.w - 8.0) * f as f32, 4.0), 2.0, c.realce);
            }
            k.grade(l.len(), 200.0, 72.0, |k, i, r| {
                let v = &l[i];
                let marcada = st(v, "id") == atual;
                k.cartao_vivo(r, marcada, !marcada);
                let q = ret(r.x + 14.0, r.y + 16.0, 40.0, 40.0);
                let em = k.acender(r);
                if k.visivel(q) { k.t.caixa(q, if c.raio > 0.0 { 20.0 } else { 3.0 }, if marcada { c.realce } else { entre(c.superficie_max, c.superficie_max.mistura(c.realce, 0.25), em) }) }
                k.glifo(if sim(v, "pronta") { PLAY } else { DOWNLOAD }, 18.0, if marcada { c.sobre_realce } else { c.texto }, q);
                let desc = k.t.letras.cortar(&dizer(st(v, "desc")), T_LEGENDA, false, r.w - 76.0);
                k.texto(st(v, "nome"), T_SUBTITULO, true, c.texto, ret(r.x + 66.0, r.y + if desc.is_empty() { 26.0 } else { 17.0 }, r.w - 76.0, 20.0), Al::Esq);
                k.texto(&desc, T_LEGENDA, false, c.texto3, ret(r.x + 66.0, r.y + 39.0, r.w - 72.0, 16.0), Al::Esq);
                if k.clicou(r) { if marcada && sim(v, "pronta") { soltar(&["draco", "say", &t("Oi! Tô aqui, é só chamar.")]) } else { self.escolher_voz(v) } }
            });
        }
    }

    // ── início ──────────────────────────────────────────────────────────────
    /// Exemplos que se pode tocar: o Draco faz na hora.
    fn exemplos(&mut self, k: &mut Kit, pronto: bool) {
        let c = k.c;
        k.grade(PEDIDOS.len(), 250.0, 56.0, |k, i, r| {
            let (s, g) = (t(PEDIDOS[i].0), PEDIDOS[i].1);
            k.cartao_vivo(r, false, pronto);
            k.glifo(g, 18.0, c.texto3, ret(r.x + 16.0, r.y, 20.0, r.h));
            let s2 = k.t.letras.cortar(&format!("“{s}”"), T_CORPO, false, r.w - 60.0);
            k.texto(&s2, T_CORPO, false, if pronto { c.texto } else { c.texto3 }, ret(r.x + 48.0, r.y, r.w - 56.0, r.h), Al::Esq);
            if pronto && k.clicou(r) { soltar(&["draco", "perguntar", &s]) }
        });
    }
    fn inicio(&mut self, k: &mut Kit) {
        let c = k.c;
        let pronto = sim(&self.s, "pronto");
        self.aviso_motivo(k);
        // o convite
        let r = k.reservar(196.0);
        if k.visivel(r) { k.t.caixa(r, c.raio_grande, c.superficie); k.t.borda(r, c.raio_grande, c.linha) }
        k.t.imagem(ICONE, ret(r.x + 36.0, r.y + 44.0, 108.0, 108.0), 1.0);
        let x = r.x + 176.0;
        let bola = ret(x, r.y + 45.0, 8.0, 8.0);
        if pronto { k.vivo(bola, Mexe::Pulso(bom(&c))) } else { k.t.caixa(bola, 4.0, alerta(&c)) }
        k.texto(&if pronto { t("Pronto para ouvir") } else { t("A IA ainda não está pronta") }, 12.0, true, c.texto2, ret(x + 16.0, r.y + 40.0, 400.0, 18.0), Al::Esq);
        k.texto(&if pronto { t("Segure, fale e solte") } else { t("Falta escolher quem responde") }, 24.0, true, c.texto, ret(x, r.y + 64.0, r.dir() - x - 20.0, 32.0), Al::Esq);
        if pronto {
            let w = k.tecla(x, r.y + 110.0, "F10", 46.0);
            k.bloco(&t("De qualquer tela, com qualquer app aberto. Para desistir, aperte Esc."), T_CORPO, false, c.texto2, x + w + 18.0, r.y + 124.0, r.dir() - x - w - 40.0, Al::Esq);
        } else {
            let b = t("Escolher a IA");
            let w = larg_botao(k, &b, CREATION, T_CORPO) + 12.0;
            if k.botao_px(ret(x, r.y + 112.0, w, 40.0), &b, CREATION, T_CORPO, Tipo::Primario, true, false) { self.ir(Aba::Ia) }
        }
        k.espaco(12.0);
        // o que está em uso: cada um leva à sua parte
        let ia = self.ia();
        let voz = self.s["vozes"].as_array().into_iter().flatten().find(|v| v["id"] == self.s["voz"]).map_or(String::new(), |v| st(v, "nome").to_string());
        let fala = self.s["transcricoes"].as_array().into_iter().flatten().find(|p| p["id"] == self.s["transcricao"]["id"]).map_or(String::new(), |p| t(st(p, "nome")));
        let (tom, _) = ia.as_ref().map_or((Tom::Aviso, String::new()), |a| self.estado_ia(a));
        let itens = [(Aba::Ia, t("Quem responde"), ia.as_ref().map_or(t("Escolher"), |a| t(st(a, "nome"))), CREATION, matches!(tom, Tom::Aviso | Tom::Errado)), (Aba::Voz, t("Voz"), voz, VOLUME_HIGH, false), (Aba::Microfone, t("Quem escuta"), fala, MICROPHONE, !sim(&self.s["transcricao"], "ok"))];
        k.grade(3, 220.0, 84.0, |k, i, r| {
            let (aba, titulo, valor, g, atencao) = &itens[i];
            k.cartao_vivo(r, false, true);
            let q = ret(r.x + 18.0, r.y + 20.0, 44.0, 44.0);
            match (&ia, i) { (Some(a), 0) => k.logo(a, q), _ => { if k.visivel(q) { k.t.caixa(q, c.raio_pequeno + 4.0, c.superficie_max) } k.glifo(*g, 20.0, c.texto, q) } }
            k.texto(titulo, 12.0, false, c.texto3, ret(r.x + 76.0, r.y + 21.0, r.w - 100.0, 18.0), Al::Esq);
            let v = k.t.letras.cortar(valor, T_TITULO, true, r.w - 112.0);
            k.texto(&v, T_TITULO, true, c.texto, ret(r.x + 76.0, r.y + 41.0, r.w - 100.0, 22.0), Al::Esq);
            if *atencao { k.glifo(ALERT, 16.0, alerta(&c), ret(r.dir() - 36.0, r.y, 20.0, r.h)) } else { k.glifo(CHEVRON_RIGHT, 18.0, c.texto3, ret(r.dir() - 36.0, r.y, 20.0, r.h)) }
            if k.clicou(r) { self.ir(*aba) }
        });
        k.rotulo(&t("Experimente pedir"));
        self.exemplos(k, pronto);
    }

    // ── microfone, permissões, atalhos ──────────────────────────────────────
    fn microfone(&mut self, k: &mut Kit) {
        k.titulo_grande(&t("Microfone"), &t("Quem transforma a sua fala em texto. Fale e confira se ele entendeu."));
        let s = self.s.clone();
        for p in s["transcricoes"].as_array().into_iter().flatten() { self.servico(k, p, &s["transcricao"]) }
        k.espaco(4.0);
        let r = k.reservar(16.0);
        let rot = if self.avancado { t("Esconder a escolha do modelo") } else { t("Escolher o modelo (avançado)") };
        let cor = k.c.texto3;
        if ligacao(k, r.x + 4.0, r.y, &rot, cor) { self.avancado = !self.avancado }
        k.espaco(20.0);
    }
    fn permissoes(&mut self, k: &mut Kit) {
        let c = k.c;
        k.titulo_grande(&t("Permissões e memória"), &t("Até onde o Draco pode ir, e por quanto tempo ele se lembra da conversa."));
        let total = st(&self.s, "permissao") != "voz";
        let itens = [("total", DESKTOP_TOWER_MONITOR, t("Ajudar em tudo"), t("Abre apps, mexe em arquivos, manda mensagens e controla o computador.")), ("voz", MICROPHONE, t("Só conversar e tocar"), t("Responde, pesquisa, toca músicas e abre programas. Arquivos e terminal ficam bloqueados."))];
        k.grade(2, 300.0, 132.0, |k, i, r| {
            let (id, g, titulo, desc) = &itens[i];
            let marcado = (*id == "total") == total;
            k.cartao_vivo(r, marcado, !marcado);
            k.glifo(*g, 24.0, if marcado { c.realce } else { c.texto2 }, ret(r.x + 20.0, r.y + 20.0, 26.0, 26.0));
            k.texto(titulo, T_TITULO, true, c.texto, ret(r.x + 60.0, r.y + 22.0, r.w - 110.0, 22.0), Al::Esq);
            k.glifo(if marcado { CHECK_CIRCLE } else { RADIOBOX_BLANK }, 20.0, if marcado { c.realce } else { c.texto3 }, ret(r.dir() - 42.0, r.y + 22.0, 22.0, 22.0));
            k.bloco(desc, T_CORPO, false, c.texto2, r.x + 20.0, r.y + 58.0, r.w - 40.0, Al::Esq);
            if k.clicou(r) && !marcado { self.s["permissao"] = Value::String((*id).into()); self.agir(&["set", "PERMISSAO", id], None, Depois::Nada) }
        });
        k.espaco(8.0);
        k.bloco_cartao("draco-memoria", |k| {
            let v = self.memoria.unwrap_or(self.s["memoria"].as_f64().unwrap_or(10.0) as f32);
            let (dir, rot) = (k.x + k.w, if v < 1.0 { t("desligada") } else { format!("{} min", v.round()) });
            let (y, _) = k.par(&t("Memória da conversa"), &t("Dentro desse tempo ele lembra do pedido anterior (“e agora aumenta o volume”)."), 90.0);
            k.texto(&rot, T_CORPO, true, c.realce, ret(dir - 90.0, y, 90.0, 18.0), Al::Dir);
            k.espaco(8.0);
            match regua(k, "draco-memoria", v, 60.0) {
                Resposta::Moveu(v) => self.memoria = Some(v),
                Resposta::Soltou(v) => { self.memoria = Some(v); self.agir(&["set", "MEMORIA", &format!("{v}")], None, Depois::Nada) }
                _ => {}
            }
        });
    }
    fn atalhos(&mut self, k: &mut Kit) {
        let c = k.c;
        k.titulo_grande(&t("Como usar"), &t("Fale do jeito que você falaria com uma pessoa."));
        k.bloco_cartao("draco-teclas", |k| for (i, (teclas, faz)) in [(vec!["F10".to_string()], t("Segure enquanto fala e solte para enviar")), (vec![t("Esc")], t("Cancela o que ele estiver fazendo")), (vec!["Super".into(), "F10".into()], t("Abre esta tela"))].into_iter().enumerate() {
            if i > 0 { k.espaco(16.0) }
            let r = k.reservar(30.0);
            let mut x = r.x;
            for s in &teclas { x += k.tecla(x, r.y, s, 28.0) + 6.0 }
            k.texto(&faz, T_CORPO, false, c.texto2, ret(r.x + 150.0, r.y, r.w - 150.0, 28.0), Al::Esq);
        });
        k.bloco_cartao("draco-trocar", |k| {
            k.par(&t("Trocar de IA falando"), &t("Diga “usa o Claude” ou “troca para a IA local”. Quando o limite de uma IA acabar, o Draco avisa e pergunta se você quer trocar."), 0.0);
        });
        let pronto = sim(&self.s, "pronto");
        k.rotulo(&t("Experimente pedir"));
        self.exemplos(k, pronto);
        k.espaco(8.0);
        let r = k.reservar(16.0);
        if ligacao(k, r.x + 4.0, r.y, &t("Ver as boas-vindas de novo"), c.texto3) { (self.rever, self.passo, self.trocou) = (true, 0, true) }
        k.espaco(20.0);
    }
    /// Um serviço da lista: tocar escolhe; o escolhido mostra o que precisa (chave, entrar na conta).
    fn servico(&mut self, k: &mut Kit, p: &Value, sabido: &Value) {
        let id = st(p, "id").to_string();
        let marcado = id == st(sabido, "id");
        let c = k.c;
        let r = k.moldura(&format!("serv/{id}"), (16.0, 14.0), c.raio_pequeno + 2.0, |k, r| {
            if marcado { return (c.fundo, c.realce.alfa(0.7)) }
            let em = k.acender(r);
            (entre(c.texto.alfa(0.0), c.texto.alfa(0.04), em), entre(c.linha, c.linha_forte, em))
        }, |k| {
            let (x, y, w) = (k.x, k.y, k.w);
            let rd = ret(x, y + 1.0, 18.0, 18.0);
            if k.visivel(rd) { if marcado { k.t.caixa(rd, 9.0, c.realce); k.t.caixa(rd.dentro(5.0), 4.0, c.fundo) } else { k.t.caixa(rd, 9.0, c.linha_forte); k.t.caixa(rd.dentro(1.5), 7.5, c.superficie) } }
            let nome = t(st(p, "nome"));
            k.texto(&nome, T_SUBTITULO, true, c.texto, ret(x + 30.0, y, w - 30.0, 20.0), Al::Esq);
            let mut ex = x + 30.0 + k.largura(&nome, T_SUBTITULO, true) + 8.0;
            if sim(p, "recomendado") { ex = k.etiqueta(ex, y, &t("recomendado"), Etiqueta::Realce) }
            if sim(p, "gratis") { k.etiqueta(ex, y, &t("grátis"), Etiqueta::Bom); }
            k.y += 23.0;
            k.y += k.bloco(&t(st(p, "desc")), 12.0, false, c.texto3, x + 30.0, y + 23.0, w - 30.0, Al::Esq);
            if !marcado { return }
            (k.x, k.w) = (x + 30.0, w - 30.0);
            let ocupado = self.ocupado(&id);
            if sim(p, "precisa_chave") {
                k.espaco(10.0);
                let r = k.reservar(36.0);
                let mut txt = self.chave.remove(&id).unwrap_or_default();
                let tem = sim(p, "tem_chave");
                let digitou = !txt.trim().is_empty();
                let rot = if digitou { t("Salvar e testar") } else { t("Testar") };
                let (foi, esq) = k.botao_dir(r.dir(), r.y, r.h, &rot, '\0', T_CORPO, if digitou { Tipo::Primario } else { Tipo::Normal }, digitou || tem, ocupado);
                let enter = k.campo(&format!("draco-chave/{id}"), ret(r.x, r.y, esq - 8.0 - r.x, 36.0), &mut txt, &if tem { t("Chave salva. Cole outra para trocar") } else { t("Cole a chave aqui") }, true);
                let vale = !txt.trim().is_empty();
                if (foi || enter) && vale {
                    self.res.insert(id.clone(), Estado::Ocupado(t("Testando…")));
                    self.agir(&["chave", &id], Some(txt.trim().to_string()), Depois::TestarFala(id.clone()));
                    self.modelos.remove(&id);
                } else {
                    if foi { self.ouvir(&id) }
                    self.chave.insert(id.clone(), txt);
                }
                k.espaco(10.0);
                let r = k.reservar(16.0);
                let mut lx = r.x;
                let url = st(p, "url_chave");
                if !url.is_empty() {
                    let (a, b) = (t("Não tem uma chave?"), format!("{} ↗", t("Criar no site")));
                    let wa = k.largura(&a, 12.0, false) + 6.0;
                    k.texto(&a, 12.0, false, c.texto3, ret(lx, r.y, wa, 16.0), Al::Esq);
                    if ligacao(k, lx + wa, r.y, &b, c.realce) { soltar(&["xdg-open", url]) }
                    lx += wa + k.largura(&b, 12.0, true) + 20.0;
                }
                if tem && ligacao(k, lx, r.y, &t("Remover"), c.texto3) { self.res.remove(&id); self.agir(&["chave", &id], Some(String::new()), Depois::Nada) }
            }
            if !sim(p, "precisa_chave") {
                k.espaco(10.0);
                let r = k.reservar(36.0);
                let a = t("Falar e testar");
                let wa = larg_botao(k, &a, MICROPHONE, T_CORPO);
                if k.botao_px(ret(r.x, r.y, wa, 36.0), &a, MICROPHONE, T_CORPO, Tipo::Normal, true, ocupado) { self.ouvir(&id) }
            }
            let (tom, m) = self.situacao(&id, Some(sabido));
            if !m.is_empty() { k.espaco(10.0); k.y += k.estado_em(k.x, k.y, k.w, tom, &m) }
            if self.avancado { k.espaco(14.0); self.modelo(k, &t("Modelo"), &id, st(p, "modelo"), true, 10) }
            (k.x, k.w) = (x, w);
        });
        k.espaco(8.0);
        if !marcado && k.clicou(r) { self.escolher_fala(p) }
    }

    /// A escolha do modelo de um serviço: lista com busca (vem do próprio serviço, guardada por 6 h).
    fn modelo(&mut self, k: &mut Kit, titulo: &str, id: &str, agora: &str, fala: bool, n: i32) {
        let id = id.to_string();
        let c = k.c;
        let aberta = self.escolhendo == id;
        let v: Value = self.modelos.get_mut(&id).and_then(|m| m.pronta()).and_then(|o| serde_json::from_str(o.trim()).ok()).unwrap_or(Value::Null);
        let atual = Some(agora).filter(|m| !m.is_empty()).unwrap_or(st(&v, "atual")).to_string();
        let vazio = vec![];
        let todos = v["modelos"].as_array().unwrap_or(&vazio);
        let nome = todos.iter().find(|m| st(m, "id") == atual).map_or(if atual.is_empty() { t("Automático") } else { atual.clone() }, |m| t(st(m, "nome")));
        let rot = if aberta { t("Fechar") } else { t("Trocar") };
        let w = larg_botao(k, &rot, '\0', 12.0);
        let dir = k.x + k.w;
        let (y, h) = k.par(titulo, if aberta { "" } else { &nome }, w);
        if h < 30.0 { k.y += 30.0 - h }
        if k.botao_dir(dir, y, h.max(30.0), &rot, '\0', 12.0, Tipo::Normal, true, false).0 {
            self.escolhendo = if aberta { String::new() } else { id.clone() };
            self.filtro.clear();
            k.m.interna = None;
            if !aberta { self.modelos.entry(id.clone()).or_insert_with(|| config(&com_fala(&["modelos", &id], fala), None)); }
        }
        k.dobra(n, aberta, |k| {
            k.espaco(8.0);
            let lendo = self.modelos.get(&id).is_some_and(|m| m.rodando());
            let r = k.reservar(36.0);
            if k.botao_px(ret(r.dir() - 36.0, r.y, 36.0, 36.0), "", '\u{f0450}', T_CORPO, Tipo::Normal, true, lendo) { self.modelos.insert(id.clone(), config(&com_fala(&["modelos", &id, "--atualizar"], fala), None)); }
            k.campo(&format!("draco-modelo/{id}"), ret(r.x, r.y, r.w - 44.0, 36.0), &mut self.filtro, &t("Buscar modelo…"), false);
            k.espaco(8.0);
            let erro = st(&v, "erro");
            let (tom, s) = if lendo { (Tom::Ocupado, t("Buscando os modelos disponíveis…")) } else {
                let mut s = t("%1 modelos").replace("%1", &todos.len().to_string());
                for x in [st(&v, "fonte"), erro] { if !x.is_empty() { s += &format!(" · {}", t(x)) } }
                (if erro.is_empty() { Tom::Info } else { Tom::Aviso }, s)
            };
            k.y += k.estado_em(k.x, k.y, k.w, tom, &s);
            k.espaco(8.0);
            let q = self.filtro.trim().to_lowercase();
            let vistos: Vec<&Value> = todos.iter().filter(|m| q.is_empty() || format!("{} {}", st(m, "nome"), st(m, "id")).to_lowercase().contains(&q)).collect();
            let total = vistos.len() as f32 * 44.0;
            let r = k.reservar((total.max(44.0) + 8.0).min(264.0));
            let d = r.dentro(4.0);
            let max = (total - d.h).max(0.0);
            let rolo = k.m.interna.as_ref().map_or(0.0, |i| i.1).clamp(0.0, max);
            k.m.interna = Some((r.cruza(&k.vista), rolo, max));
            k.t.caixa(r, c.raio_pequeno, c.fundo);
            k.t.borda(r, c.raio_pequeno, c.linha);
            if vistos.is_empty() { if !lendo { k.texto(&t("Nenhum modelo encontrado"), 12.0, false, c.texto3, r, Al::Meio); } return }
            let (corte, vista) = (k.t.corte, k.vista);
            k.vista = d.cruza(&vista);
            k.t.corte = Some(k.vista);
            let mut escolhido = None;
            for (i, m) in vistos.iter().enumerate() {
                let r = ret(d.x, d.y + i as f32 * 44.0 - rolo, d.w - 8.0, 44.0);
                if !k.visivel(r) { continue }
                let mid = st(m, "id");
                let usa = mid == atual;
                if usa { k.t.caixa(r, (c.raio_pequeno - 2.0).max(0.0), c.realce.alfa(0.12)) } else if k.sobre(r) { k.t.caixa(r, (c.raio_pequeno - 2.0).max(0.0), c.texto.alfa(0.05)) }
                let tags: Vec<String> = usa.then(|| "em uso".to_string()).into_iter().chain(m["tags"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from))).collect();
                let lt: f32 = tags.iter().map(|s| k.largura(&t(s), T_LEGENDA, false) + 22.0).sum();
                let mut x = r.dir() - 4.0 - lt;
                let lw = (x - r.x - 20.0).max(60.0);
                for s in &tags { x = k.etiqueta(x, r.y + 12.0, &t(s), match s.as_str() { "grátis" => Etiqueta::Bom, "em uso" => Etiqueta::Neutra, _ => Etiqueta::Realce }) }
                let nome = t(st(m, "nome"));
                let dois = !mid.is_empty() && nome != mid;
                k.texto(&nome, T_CORPO, false, c.texto, ret(r.x + 12.0, r.y + if dois { 6.0 } else { 13.0 }, lw, 18.0), Al::Esq);
                if dois { k.texto(mid, 10.0, false, c.texto3, ret(r.x + 12.0, r.y + 24.0, lw, 14.0), Al::Esq); }
                if k.clicou(r) { escolhido = Some(mid.to_string()) }
            }
            (k.t.corte, k.vista) = (corte, vista);
            if max > 0.0 { let a = (d.h * d.h / total).max(24.0); k.t.caixa(ret(d.dir() - 4.0, d.y + (d.h - a) * rolo / max, 3.0, a), 1.5, c.texto3.alfa(0.5)) }
            if let Some(m) = escolhido {
                let (campo, chave) = if fala { ("transcricoes", "modelo") } else { ("agentes", "escolhido") };
                if let Some(x) = self.s[campo].as_array_mut().and_then(|l| l.iter_mut().find(|x| x["id"].as_str() == Some(id.as_str()))) { x[chave] = Value::String(m.clone()) }
                self.agir(&com_fala(&["modelo", &id, &m], fala), None, if fala { Depois::TestarFala(id.clone()) } else { Depois::Testar(id.clone()) });
                self.escolhendo.clear();
                self.filtro.clear();
                k.m.interna = None;
            }
        });
    }


    // ── primeira vez ────────────────────────────────────────────────────────
    fn boas_vindas(&mut self, k: &mut Kit) {
        let c = k.c;
        let (x0, w0) = (k.x, k.w);
        match self.passo {
            0 | 3 => {
                let w = k.w.min(640.0);
                (k.x, k.w) = ((k.vista.x + (k.vista.w - w) / 2.0).round(), w);
                let id = if self.passo == 0 { "draco-oi" } else { "draco-fim" };
                let alto = k.m.alturas.get(id).copied().unwrap_or(420.0);
                k.y += ((k.vista.h - alto) / 2.0 - 10.0).max(12.0).round();
                let y0 = k.y;
                if self.passo == 0 {
                    let r = k.reservar(120.0);
                    k.t.imagem(ICONE, ret_meio(r, 120.0, 120.0), 1.0);
                    k.espaco(28.0);
                    k.y += k.bloco(&t("Oi! Eu sou o Draco."), 34.0, true, c.texto, k.x, k.y, w, Al::Meio);
                    k.espaco(12.0);
                    k.y += k.bloco(&t("Seu assistente de voz. Você segura uma tecla, fala, e eu faço: abro um app, mudo o volume, mando uma mensagem, tiro uma dúvida."), T_TITULO, false, c.texto2, k.x, k.y, w, Al::Meio);
                    k.espaco(28.0);
                    k.y += k.bloco(&t("Em um minuto a gente deixa tudo pronto."), T_CORPO, false, c.texto3, k.x, k.y, w, Al::Meio);
                } else {
                    let r = k.reservar(72.0);
                    let wt = k.largura("F10", 20.0, true) + 46.0 * 0.62;
                    k.tecla((r.x + (r.w - wt) / 2.0).round(), r.y + 12.0, "F10", 46.0);
                    k.espaco(16.0);
                    k.y += k.bloco(&t("Segure, fale e solte"), 30.0, true, c.texto, k.x, k.y, w, Al::Meio);
                    k.espaco(10.0);
                    k.y += k.bloco(&t("Tente agora com a tecla F10, ou toque num destes pedidos:"), T_TITULO, false, c.texto2, k.x, k.y, w, Al::Meio);
                    k.espaco(28.0);
                    let pronto = sim(&self.s, "pronto");
                    self.exemplos(k, pronto);
                }
                let h = k.y - y0;
                if (h - alto).abs() > 0.5 { k.m.alturas.insert(id.into(), h); k.de_novo = true }
            }
            1 => {
                k.titulo_grande(&t("Quem vai responder?"), &t("Escolha uma IA. A grátis já funciona; se você tem conta em alguma, use a sua. Dá para trocar quando quiser."));
                self.aviso_motivo(k);
                self.lista_ias(k, false);
                k.espaco(12.0);
            }
            _ => {
                k.titulo_grande(&t("Como eu devo soar?"), &t("Toque numa voz para ouvir. A última que você tocar é a que fica."));
                self.vozes(k, false);
                k.espaco(12.0);
            }
        }
        (k.x, k.w) = (x0, w0);
    }
    fn concluir(&mut self) {
        self.s["apresentado"] = Value::Bool(true);
        self.rever = false;
        self.agir(&["set", "APRESENTADO", "1"], None, Depois::Nada);
        (self.aba, self.trocou) = (Aba::Inicio, true);
    }
}
/// Texto que funciona como ligação; o sublinhado aparece com o mouse em cima.
fn ligacao(k: &mut Kit, x: f32, y: f32, s: &str, cor: Cor) -> bool {
    let r = ret(x, y, k.largura(s, 12.0, true), 16.0);
    k.texto(s, 12.0, true, cor, ret(r.x, r.y, r.w + 4.0, r.h), Al::Esq);
    if k.visivel(r) && k.sobre(r) { k.t.caixa(ret(r.x, r.baixo() - 1.0, r.w, 1.0), 0.0, cor) }
    k.clicou(r)
}
/// Deslizante de 0 a `ate`, da largura toda, de 1 em 1.
fn regua(k: &mut Kit, id: &str, valor: f32, ate: f32) -> Resposta {
    let c = k.c;
    let r = k.reservar(24.0);
    let ativo = k.m.arrasto.as_deref() == Some(id);
    let (f, cy) = ((valor / ate).clamp(0.0, 1.0), r.y + 12.0);
    let quente = ativo || k.sobre(r);
    let raio = k.animar(9, r, if ativo { 10.0 } else { 9.0 }, RAPIDO, Curva::Suave);
    if k.visivel(r) {
        let x = r.x + 9.0 + f * (r.w - 18.0);
        k.t.caixa(ret(r.x, cy - 2.0, r.w, 4.0), 2.0, c.texto.alfa(0.12));
        k.t.caixa(ret(r.x, cy - 2.0, x - r.x, 4.0), 2.0, c.realce);
        k.t.caixa(ret(x - raio, cy - raio, raio * 2.0, raio * 2.0), raio, if quente { c.realce } else { c.superficie.mistura(c.texto, 0.3) });
        k.t.caixa(ret(x - raio, cy - raio, raio * 2.0, raio * 2.0).dentro(2.0), raio - 2.0, c.fundo);
    }
    if !ativo && k.e.desceu.is_some_and(|p| r.cruza(&k.vista).tem(p)) { k.m.arrasto = Some(id.into()) }
    if k.m.arrasto.as_deref() != Some(id) { return Resposta::Nada }
    let Some((mx, _)) = k.e.mouse else { return Resposta::Nada };
    let v = (((mx - r.x - 9.0) / (r.w - 18.0).max(1.0)).clamp(0.0, 1.0) * ate).round();
    k.de_novo = true;
    if !k.e.apertado { k.m.arrasto = None; return Resposta::Soltou(v) }
    if v != valor { Resposta::Moveu(v) } else { Resposta::Nada }
}

impl Pagina for Draco {
    fn abrir_em(&mut self, onde: &str) {
        let m = motivo();
        if !m.is_empty() { self.motivo = m }
        if !self.lendo.rodando() { self.lendo = config(&["status"], None) }
        if let Some(n) = onde.strip_prefix("boas-vindas") { (self.rever, self.passo, self.trocou) = (true, n.parse().unwrap_or(0).min(3), true); return }
        let a = match onde { "ia" | "dracoIa" | "trocar" => Aba::Ia, "voz" | "dracoVoz" => Aba::Voz, "fala" | "microfone" | "dracoFala" | "geral" | "avancado" => Aba::Microfone, "permissao" | "dracoPermissao" => Aba::Permissoes, "atalhos" => Aba::Atalhos, "inicio" => Aba::Inicio, _ => return };
        (self.direto, self.rever, self.trocou) = (true, false, true);
        self.aba = a;
    }
    fn lateral(&self, lw: f32) -> f32 { if !self.s.is_object() || self.primeira_vez() { 0.0 } else if lw < 880.0 { 68.0 } else { 280.0 } }
    fn menu(&mut self, k: &mut Kit, r: Ret) {
        let c = k.c;
        let curto = r.w < 100.0;
        let q = if curto { ret(r.x + 14.0, 18.0, 40.0, 40.0) } else { ret(r.x + 18.0, 20.0, 48.0, 48.0) };
        k.t.imagem(ICONE, q, 1.0);
        if !curto {
            k.texto("Draco", 18.0, true, c.texto, ret(r.x + 80.0, 22.0, r.w - 90.0, 24.0), Al::Esq);
            k.texto(&t("Assistente de voz"), 12.0, false, c.texto3, ret(r.x + 80.0, 47.0, r.w - 90.0, 16.0), Al::Esq);
        }
        for (i, (a, nome, g)) in ABAS.iter().enumerate() {
            let b = ret(r.x + 12.0, 96.0 + i as f32 * 44.0, r.w - 24.0, 40.0);
            let sel = *a == self.aba;
            let em = k.acender(b);
            if sel { k.t.caixa(b, c.raio, c.superficie_max); k.t.caixa(ret(b.x, b.y + 11.0, 3.0, 18.0), 1.5, c.realce) } else if em > 0.0 { k.t.caixa(b, c.raio, entre(Cor(0, 0, 0, 0), c.hover, em)) }
            let cor = if sel { c.texto } else { c.texto2 };
            if curto { k.glifo(*g, 18.0, cor, b) } else {
                k.glifo(*g, 18.0, cor, ret(b.x + 14.0, b.y, 22.0, b.h));
                k.texto(&t(nome), T_SUBTITULO, sel, cor, ret(b.x + 48.0, b.y, b.w - 54.0, b.h), Al::Esq);
            }
            if k.clicou(b) { self.ir(*a) }
        }
        // no pé: a ponte com os Agentes
        let b = ret(r.x + 12.0, r.baixo() - 56.0, r.w - 24.0, 40.0);
        let em = k.acender(b);
        if em > 0.0 { k.t.caixa(b, c.raio, entre(Cor(0, 0, 0, 0), c.hover, em)) }
        if curto { k.glifo(OPEN_IN_NEW, 16.0, c.texto3, b) } else {
            k.glifo(OPEN_IN_NEW, 16.0, c.texto3, ret(b.x + 14.0, b.y, 22.0, b.h));
            k.texto(&t("Central de Agentes"), T_CORPO, false, c.texto2, ret(b.x + 48.0, b.y, b.w - 54.0, b.h), Al::Esq);
        }
        if k.clicou(b) { soltar(&["simba-agentes", "--central", "geral"]) }
    }
    fn molduras(&self) -> (f32, f32) { if self.primeira_vez() { (72.0, 84.0) } else { (48.0, 0.0) } }
    fn cabecalho(&mut self, k: &mut Kit, r: Ret, _: f32, _: f32) {
        // em que passo está
        let c = k.c;
        let n = 4.0;
        let w = n * 40.0 + (n - 1.0) * 8.0;
        for i in 0..4 { k.t.caixa(ret(r.x + (r.w - w) / 2.0 + i as f32 * 48.0, r.y + 36.0, 40.0, 4.0), 2.0, if i <= self.passo { c.realce } else { c.superficie_max }) }
    }
    fn rodape(&mut self, k: &mut Kit, r: Ret, x: f32, w: f32) {
        let c = k.c;
        k.t.caixa(ret(r.x, r.y, r.w, 1.0), 0.0, c.linha);
        let pronto = sim(&self.s, "pronto") && self.ia().is_some_and(|a| !matches!(self.res.get(st(&a, "id")), Some(Estado::Errado(_))));
        let rot = match self.passo { 0 => t("Começar"), 3 => t("Concluir"), _ => t("Continuar") };
        let hab = self.passo != 1 || pronto;
        let wb = larg_botao(k, &rot, ARROW_RIGHT, T_SUBTITULO).max(150.0);
        let b = ret(x + w - wb, r.y + 20.0, wb, 44.0);
        let enter = hab && k.teclas_livres().iter().any(|t| matches!(t.sym, Keysym::Return | Keysym::KP_Enter));
        if k.botao_px(b, &rot, if self.passo == 3 { CHECK } else { ARROW_RIGHT }, T_SUBTITULO, Tipo::Primario, hab, false) || enter {
            if self.passo == 3 { self.concluir() } else { self.passo += 1; self.trocou = true }
        }
        if self.passo > 0 {
            let s = t("Voltar");
            let wv = larg_botao(k, &s, ARROW_LEFT, T_SUBTITULO);
            if k.botao_px(ret(x, r.y + 20.0, wv, 44.0), &s, ARROW_LEFT, T_SUBTITULO, Tipo::Fantasma, true, false) { self.passo -= 1; self.trocou = true }
        } else {
            let s = t("Pular");
            let wv = larg_botao(k, &s, '\0', T_SUBTITULO);
            if k.botao_px(ret(x, r.y + 20.0, wv, 44.0), &s, '\0', T_SUBTITULO, Tipo::Fantasma, true, false) { self.concluir() }
        }
        if self.passo == 1 {
            let s = match self.ia() { Some(a) if pronto => t("Escolhida: %1").replace("%1", &t(st(&a, "nome"))), _ => t("Escolha uma IA para continuar") };
            k.texto(&s, T_CORPO, false, c.texto2, ret(x + 130.0, r.y + 20.0, w - wb - 150.0, 44.0), Al::Dir);
        }
    }
    fn desenhar(&mut self, k: &mut Kit) {
        if k.teclas_livres().iter().any(|t| t.sym == Keysym::Escape) { k.m.fechar = true }
        self.receber(k);
        let c = k.c;
        if std::mem::take(&mut self.trocou) { k.m.topo = true }
        if !self.s.is_object() {
            let v = k.vista;
            let m = ret(v.x, v.y + v.h / 2.0 - 46.0, v.w, 72.0);
            k.t.imagem(ICONE, ret_meio(m, 72.0, 72.0), 0.85);
            if self.falhou { k.texto(&t("O Draco não está instalado neste computador."), T_CORPO, false, c.texto2, ret(v.x, m.baixo() + 16.0, v.w, 20.0), Al::Meio); }
            else { k.vivo(ret((v.x + v.w / 2.0 - 11.5).round(), m.baixo() + 20.0, PONTOS, 5.0), Mexe::Pontos(c.texto3)) }
            return;
        }
        if self.primeira_vez() { return self.boas_vindas(k) }
        match self.aba {
            Aba::Inicio => self.inicio(k),
            Aba::Ia => self.inteligencia(k),
            Aba::Voz => { k.titulo_grande(&t("Voz"), &t("Toque numa voz para ouvir e passar a usar.")); self.vozes(k, true) }
            Aba::Microfone => self.microfone(k),
            Aba::Permissoes => self.permissoes(k),
            Aba::Atalhos => self.atalhos(k),
        }
    }
}
