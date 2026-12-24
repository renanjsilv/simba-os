//! A janela do Draco, o assistente de voz: boas-vindas, qual IA responde, a voz, as permissões, o
//! reconhecimento de fala e a memória. Janela própria (`configuracoes draco`), sem a barra lateral.
//! Tudo passa pelo `config.py` do Draco; aqui só se mostra e se escolhe. As chaves vão pela entrada padrão
//! do comando (nunca na linha de comando) e não voltam para a tela.
use super::*;
use serde_json::Value;
use smithay_client_toolkit::seat::keyboard::Keysym;
use std::collections::HashMap;

fn config_py() -> String { std::env::var("DRACO_CONFIG_PY").unwrap_or_else(|_| "/usr/share/draco/lib/config.py".into()) }
/// Por que a janela abriu (F10 sem nenhuma IA pronta): o Draco deixa o texto aqui.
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
/// Texto do config.py no idioma da pessoa, com a primeira letra maiúscula.
fn dizer(s: &str) -> String { let s = t(s); let mut c = s.chars(); c.next().map(|p| p.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() }
fn st<'a>(v: &'a Value, ch: &str) -> &'a str { v[ch].as_str().unwrap_or("") }
fn sim(v: &Value, ch: &str) -> bool { v[ch].as_bool().unwrap_or(false) }

pub const GLIFO: char = MICROPHONE;
const ICONE: &str = "/usr/share/icons/hicolor/scalable/apps/com.simba.Draco.svg";
const AVISO_GRATIS: &str = "No modo grátis o provedor pode usar suas conversas para melhorar os modelos. Para privacidade, conecte sua conta.";
const PONTOS: f32 = 23.0;

enum Depois { Nada, Testar(String), Resultado(String), Falar, Comecar(String), Comecou }
#[derive(Clone)]
enum Estado { Ocupado(String), Certo(String), Errado(String) }
#[derive(Clone, PartialEq)]
enum Comeco { Nao, Ocupado, Erro(String) }
#[derive(Clone, Copy, PartialEq)]
enum Tom { Ocupado, Certo, Errado, Aviso, Info }
#[derive(Clone, Copy, PartialEq)]
enum Etiqueta { Realce, Bom, Neutra }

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
    fn risco(&mut self) { let r = self.reservar(1.0); if self.visivel(r) { let c = self.c.linha; self.t.caixa(r, 0.0, c) } }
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

pub fn nova() -> Box<dyn Pagina> {
    Box::new(Draco { s: Value::Null, lendo: config(&["status"], None), acoes: vec![], res: HashMap::new(), chave: HashMap::new(),
        lista: false, avancado: false, pular: false, comeco: Comeco::Nao, festa: false, estava: true, ir_para: String::new(),
        modelos: HashMap::new(), escolhendo: String::new(), filtro: String::new(), memoria: None, motivo: motivo(), falhou: false })
}
struct Draco {
    s: Value, lendo: Tarefa<String>, acoes: Vec<(Depois, Tarefa<String>)>,
    /// resultado do último teste de cada serviço
    res: HashMap<String, Estado>,
    /// o que se digita no campo da chave de cada serviço
    chave: HashMap<String, String>,
    /// lista de IAs aberta, parte avançada aberta, boas-vindas dispensadas
    lista: bool, avancado: bool, pular: bool,
    comeco: Comeco,
    /// acabou de ficar pronto (mostra "Tudo pronto!") e se já estava antes
    festa: bool, estava: bool,
    /// parte que pediram para mostrar ao abrir
    ir_para: String,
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
    fn ouvir(&mut self, id: &str) {
        self.res.insert(id.into(), Estado::Ocupado(t("Fale no microfone por 4 segundos…")));
        self.agir(&["ouvir", "4", id], None, Depois::Resultado(id.into()));
    }
    fn ocupado(&self, id: &str) -> bool { matches!(self.res.get(id), Some(Estado::Ocupado(_))) }
    fn ouvindo(&self) -> bool { self.res.values().any(|e| matches!(e, Estado::Ocupado(m) if *m == t("Fale no microfone por 4 segundos…"))) }
    fn escolher(&mut self, p: &Value, chave: &str) {
        let id = st(p, "id").to_string();
        // só testa já quando há o que testar
        let testa = (!sim(p, "precisa_chave") || sim(p, "tem_chave")) && !sim(p, "login");
        self.agir(&["set", chave, &id], None, if testa { Depois::Testar(id.clone()) } else { Depois::Nada });
        let campo = if chave == "CEREBRO" { "cerebro" } else { "transcricao" };
        self.s[campo] = serde_json::json!({"id": id, "ok": false, "msg": ""});
    }
    fn entrar(&mut self, id: &str) {
        self.res.insert(id.into(), Estado::Ocupado(t("Termine o login no navegador…")));
        self.agir(&["login"], None, Depois::Testar(id.into()));
    }
    fn gratis(&self) -> Option<Value> { self.s["cerebros"].as_array()?.iter().find(|p| sim(p, "semConta")).cloned() }
    fn comecar(&mut self) {
        if self.comeco == Comeco::Ocupado { return }
        let Some(p) = self.gratis() else { return };
        let id = st(&p, "id").to_string();
        self.comeco = Comeco::Ocupado;
        self.agir(&["set", "CEREBRO", &id], None, Depois::Comecar(id.clone()));
    }
    fn dispensar(&mut self) { self.comeco = Comeco::Nao; self.pular = true; self.lista = true }
    /// As boas-vindas aparecem só enquanto nenhuma IA foi escolhida.
    fn boas_vindas(&self) -> bool { self.s.is_object() && (self.comeco != Comeco::Nao || (!self.pular && !sim(&self.s["cerebro"], "ok") && st(&self.s["cerebro"], "id").is_empty())) }
    fn receber(&mut self) {
        if let Some(o) = self.lendo.pronta() {
            match serde_json::from_str::<Value>(o.trim()) {
                Ok(v) if v.is_object() => {
                    let pronto = sim(&v, "pronto");
                    if self.s.is_object() && !self.estava && pronto && self.comeco == Comeco::Nao { self.festa = true }
                    self.estava = pronto;
                    self.s = v;
                    self.falhou = false;
                }
                _ => self.falhou = true,
            }
            self.lendo = Tarefa::vazia();
        }
        let mut prontas = vec![];
        self.acoes.retain_mut(|(d, a)| match a.pronta() { Some(o) => { prontas.push((std::mem::replace(d, Depois::Nada), std::mem::take(o))); false } None => true });
        if prontas.is_empty() { return }
        for (d, o) in prontas {
            let v: Value = serde_json::from_str(o.trim()).unwrap_or(Value::Null);
            match d {
                Depois::Nada => {}
                Depois::Testar(id) => self.testar(&id),
                Depois::Resultado(id) => {
                    let m = dizer(v["msg"].as_str().unwrap_or("não respondeu"));
                    self.res.insert(id, if sim(&v, "ok") { Estado::Certo(m) } else { Estado::Errado(m) });
                }
                Depois::Falar => soltar(&["draco", "say", &t("Oi! Essa é a minha voz agora.")]),
                // na primeira vez o teste instala o que falta, então pode levar um minuto
                Depois::Comecar(id) => self.agir(&["testar", &id], None, Depois::Comecou),
                Depois::Comecou => if sim(&v, "ok") { (self.comeco, self.pular, self.festa) = (Comeco::Nao, true, true) } else { self.comeco = Comeco::Erro(v["msg"].as_str().unwrap_or("não respondeu").into()) },
            }
        }
        self.lendo = config(&["status"], None);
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

    /// Um serviço da lista: tocar escolhe; o escolhido mostra o que precisa (chave, entrar na conta).
    fn servico(&mut self, k: &mut Kit, p: &Value, chave: &str, sabido: &Value, com_modelo: bool) {
        let id = st(p, "id").to_string();
        let marcado = id == st(sabido, "id");
        let voz = chave == "TRANSCRICAO";
        let c = k.c;
        let r = k.moldura(&format!("serv/{chave}/{id}"), (16.0, 14.0), c.raio_pequeno + 2.0, |k, r| {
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
                    self.agir(&["chave", &id], Some(txt.trim().to_string()), Depois::Testar(id.clone()));
                    self.modelos.remove(&id);
                } else {
                    if foi { if voz { self.ouvir(&id) } else { self.testar(&id) } }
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
            if sim(p, "login") {
                k.espaco(10.0);
                let r = k.reservar(36.0);
                let ok = sim(sabido, "ok");
                let (a, b) = (if ok { t("Entrar com outra conta") } else { t("Entrar na conta") }, t("Verificar"));
                let (wa, wb) = (larg_botao(k, &a, ACCOUNT_CIRCLE, T_CORPO), larg_botao(k, &b, '\0', T_CORPO));
                if k.botao_px(ret(r.x, r.y, wa, 36.0), &a, ACCOUNT_CIRCLE, T_CORPO, if ok { Tipo::Normal } else { Tipo::Primario }, true, ocupado) { self.entrar(&id) }
                if k.botao_px(ret(r.x + wa + 8.0, r.y, wb, 36.0), &b, '\0', T_CORPO, Tipo::Fantasma, !ocupado, false) { self.testar(&id) }
            }
            if voz && !sim(p, "precisa_chave") && !sim(p, "login") {
                k.espaco(10.0);
                let r = k.reservar(36.0);
                let a = t("Falar e testar");
                let wa = larg_botao(k, &a, MICROPHONE, T_CORPO);
                if k.botao_px(ret(r.x, r.y, wa, 36.0), &a, MICROPHONE, T_CORPO, Tipo::Normal, true, ocupado) { self.ouvir(&id) }
            }
            let (tom, m) = self.situacao(&id, Some(sabido));
            if !m.is_empty() { k.espaco(10.0); k.y += k.estado_em(k.x, k.y, k.w, tom, &m) }
            if com_modelo && sim(p, "tem_modelos") { k.espaco(14.0); self.modelo(k, &t("Modelo"), p, 10 + voz as i32) }
            (k.x, k.w) = (x, w);
        });
        k.espaco(8.0);
        if !marcado && k.clicou(r) { self.escolher(p, chave) }
    }

    /// A escolha do modelo de um serviço: lista com busca (vem do próprio serviço, guardada por 6 h).
    fn modelo(&mut self, k: &mut Kit, titulo: &str, p: &Value, n: i32) {
        let id = st(p, "id").to_string();
        let c = k.c;
        let aberta = self.escolhendo == id;
        let v: Value = self.modelos.get_mut(&id).and_then(|m| m.pronta()).and_then(|o| serde_json::from_str(o.trim()).ok()).unwrap_or(Value::Null);
        let atual = Some(st(p, "modelo")).filter(|m| !m.is_empty()).unwrap_or(st(&v, "atual")).to_string();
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
            if !aberta { self.modelos.entry(id.clone()).or_insert_with(|| config(&["modelos", &id], None)); }
        }
        k.dobra(n, aberta, |k| {
            k.espaco(8.0);
            let lendo = self.modelos.get(&id).is_some_and(|m| m.rodando());
            let r = k.reservar(36.0);
            if k.botao_px(ret(r.dir() - 36.0, r.y, 36.0, 36.0), "", '\u{f0450}', T_CORPO, Tipo::Normal, true, lendo) { self.modelos.insert(id.clone(), config(&["modelos", &id, "--atualizar"], None)); }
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
                let campo = if self.s["cerebros"].as_array().is_some_and(|l| l.iter().any(|x| st(x, "id") == id)) { "cerebros" } else { "transcricoes" };
                if let Some(x) = self.s[campo].as_array_mut().and_then(|l| l.iter_mut().find(|x| x["id"].as_str() == Some(id.as_str()))) { x["modelo"] = Value::String(m.clone()) }
                self.agir(&["modelo", &id, &m], None, Depois::Testar(id.clone()));
                self.escolhendo.clear();
                self.filtro.clear();
                k.m.interna = None;
            }
        });
    }

    /// Primeira vez: um toque para começar grátis, ou escolher a própria IA.
    fn receber_pessoa(&mut self, k: &mut Kit) {
        let c = k.c;
        let w = k.w.min(520.0);
        let x = (k.vista.x + (k.vista.w - w) / 2.0).round();
        let alto = k.m.alturas.get("draco-oi").copied().unwrap_or(560.0);
        k.y += ((k.vista.h - alto) / 2.0 - 16.0).max(24.0).round();
        (k.x, k.w) = (x, w);
        let y0 = k.y;
        let r = k.reservar(72.0);
        if k.visivel(r) { k.t.imagem(ICONE, ret_meio(r, 72.0, 72.0), 1.0) }
        k.espaco(24.0);
        k.y += k.bloco(&t("Oi! Eu sou o Draco."), 26.0, true, c.texto, x, k.y, w, Al::Meio);
        k.espaco(8.0);
        k.y += k.bloco(&t("Seu assistente de voz. Segure F10 e peça: abrir um app, mudar o volume, tirar uma dúvida."), 14.0, false, c.texto2, x, k.y, w, Al::Meio);
        let gratis = self.gratis();
        if let Some(p) = &gratis {
            k.espaco(40.0);
            let ocupado = self.comeco == Comeco::Ocupado;
            let r = k.reservar(80.0);
            let em = if ocupado { 0.0 } else { k.acender(r) };
            if k.visivel(r) {
                k.t.caixa(r, c.raio_grande, c.realce.mistura(c.fundo, if !ocupado && k.apertando(r) { 0.2 } else { 0.1 * em }));
                let q = ret(r.x + 20.0, r.y + 18.0, 44.0, 44.0);
                k.t.caixa(q, if c.raio > 0.0 { 22.0 } else { c.raio_pequeno }, c.sobre_realce.alfa(0.14));
                k.glifo('\u{f14de}', 22.0, c.sobre_realce, q);
                let (a, b) = if ocupado { (t("Preparando o Draco…"), t("Na primeira vez pode levar um minuto.")) } else { (t("Começar grátis"), t("Pronto em 1 clique, sem conta nem chave.")) };
                k.texto(&a, 17.0, true, c.sobre_realce, ret(r.x + 80.0, r.y + 18.0, r.w - 130.0, 23.0), Al::Esq);
                k.texto(&b, 12.0, false, c.sobre_realce.alfa(0.75), ret(r.x + 80.0, r.y + 45.0, r.w - 130.0, 16.0), Al::Esq);
                if ocupado { k.vivo(ret(r.dir() - 44.0, r.y + 38.0, PONTOS, 5.0), Mexe::Pontos(c.sobre_realce)) } else { k.glifo('\u{f0054}', 20.0, c.sobre_realce, ret(r.dir() - 44.0 + 3.0 * em, r.y, 24.0, r.h)) }
            }
            if k.clicou(r) || k.teclas_livres().iter().any(|t| matches!(t.sym, Keysym::Return | Keysym::KP_Enter)) { self.comecar() }
            if let Comeco::Erro(m) = self.comeco.clone() {
                k.espaco(12.0);
                let pc = c.perigo;
                k.moldura("draco-oi-erro", (14.0, 12.0), c.raio_pequeno + 2.0, |_, _| (pc.alfa(0.08), pc.alfa(0.35)), |k| {
                    k.y += k.estado_em(k.x, k.y, k.w, Tom::Errado, &t("Não deu certo: %1").replace("%1", &t(&m)));
                    k.espaco(10.0);
                    let r = k.reservar(30.0);
                    let (a, b) = (t("Tentar de novo"), t("Escolher outra IA"));
                    let (wa, wb) = (larg_botao(k, &a, '\u{f0450}', 12.0), larg_botao(k, &b, '\0', 12.0));
                    if k.botao_px(ret(r.x + 24.0, r.y, wa, 30.0), &a, '\u{f0450}', 12.0, Tipo::Normal, true, false) { self.comecar() }
                    if k.botao_px(ret(r.x + 32.0 + wa, r.y, wb, 30.0), &b, '\0', 12.0, Tipo::Fantasma, true, false) { self.dispensar() }
                });
            }
            k.espaco(12.0);
            k.glifo(SHIELD, 14.0, c.texto3, ret(x + 4.0, k.y, 16.0, 16.0));
            k.y += k.bloco(&t(p["aviso"].as_str().unwrap_or(AVISO_GRATIS)), 12.0, false, c.texto3, x + 28.0, k.y, w - 32.0, Al::Esq);
            k.espaco(24.0);
            let r = k.reservar(16.0);
            let ou = t("ou");
            let l = (r.w - k.largura(&ou, 12.0, false) - 24.0) / 2.0;
            if k.visivel(r) { k.t.caixa(ret(r.x, r.y + 8.0, l, 1.0), 0.0, c.linha); k.t.caixa(ret(r.dir() - l, r.y + 8.0, l, 1.0), 0.0, c.linha) }
            k.texto(&ou, 12.0, false, c.texto3, r, Al::Meio);
        }
        // sem a IA grátis, este é o caminho principal
        let principal = gratis.is_none();
        k.espaco(if principal { 40.0 } else { 24.0 });
        let r = k.reservar(if principal { 80.0 } else { 64.0 });
        let em = k.acender(r);
        let tinta = if principal { c.sobre_realce } else { c.texto };
        if k.visivel(r) {
            if principal { k.t.caixa(r, c.raio_grande, c.realce.mistura(c.fundo, 0.1 * em)) } else { k.t.caixa(r, c.raio_grande, entre(c.superficie, c.superficie_alta, em)); k.t.borda(r, c.raio_grande, entre(c.linha, c.linha_forte, em)) }
        }
        k.glifo('\u{f0306}', 20.0, if principal { tinta } else { c.texto2 }, ret(r.x + 20.0, r.y, 44.0, r.h));
        let (px, a) = if principal { (17.0, t("Escolher a IA")) } else { (14.0, t("Usar minha conta ou chave")) };
        let outras: Vec<String> = self.s["cerebros"].as_array().into_iter().flatten().filter(|p| !sim(p, "semConta")).map(|p| t(st(p, "nome"))).collect();
        let b = format!("{}{}", outras.iter().take(3).cloned().collect::<Vec<_>>().join(", "), if outras.len() > 3 { format!(" {}", t("e outras")) } else { String::new() });
        let my = r.y + r.h / 2.0;
        k.texto(&a, px, true, tinta, ret(r.x + 80.0, my - 2.0 - linha_de(px), r.w - 130.0, linha_de(px)), Al::Esq);
        let b = k.t.letras.cortar(&b, 12.0, false, r.w - 130.0);
        k.texto(&b, 12.0, false, if principal { tinta.alfa(0.75) } else { c.texto3 }, ret(r.x + 80.0, my + 1.0, r.w - 130.0, 16.0), Al::Esq);
        k.glifo('\u{f0142}', 18.0, if principal { tinta } else { c.texto3 }, ret(r.dir() - 44.0, r.y, 24.0, r.h));
        if k.clicou(r) && self.comeco != Comeco::Ocupado { self.dispensar() }
        k.espaco(32.0);
        k.y += k.bloco(&t("Dá para mudar tudo depois em Super + F10."), T_LEGENDA, false, c.texto3, x, k.y, w, Al::Meio);
        let h = k.y - y0;
        if (h - alto).abs() > 0.5 { k.m.alturas.insert("draco-oi".into(), h); k.de_novo = true }
    }

    /// Se pediram para abrir nesta parte, rola até aqui.
    fn parada(&mut self, k: &mut Kit, nome: &str) { if self.ir_para == nome { self.ir_para.clear(); k.m.rolar = Some((k.y - k.vista.y + k.rolo.unwrap_or(0.0) - 32.0).max(0.0)); k.anima = true } }

    fn inteligencia(&mut self, k: &mut Kit) {
        let c = k.c;
        let s = self.s.clone();
        let vazio = vec![];
        let ias = s["cerebros"].as_array().unwrap_or(&vazio);
        let ia = &s["cerebro"];
        let id = st(ia, "id").to_string();
        let p = ias.iter().find(|p| st(p, "id") == id);
        self.parada(k, "ia");
        k.rotulo(&t("Inteligência"));
        k.bloco_cartao("draco-ia", |k| {
            let ocupado = self.ocupado(&id);
            let (tom, m) = if p.is_none() { (Tom::Aviso, t("Escolha quem vai entender e responder seus pedidos.")) } else { self.situacao(&id, Some(ia)) };
            let r = k.reservar(44.0);
            let q = ret(r.x, r.y, 44.0, 44.0);
            if k.visivel(q) { k.t.caixa(q, if c.raio > 0.0 { 22.0 } else { c.raio_pequeno }, c.realce.alfa(0.12)) }
            k.glifo('\u{f09d1}', 22.0, c.realce, q);
            let rot = if self.lista { t("Fechar") } else if p.is_some() { t("Trocar") } else { t("Escolher") };
            let (foi, mut esq) = k.botao_dir(r.dir(), r.y, r.h, &rot, if self.lista { '\u{f0143}' } else { '\u{f0140}' }, T_CORPO, if p.is_some() { Tipo::Fantasma } else { Tipo::Primario }, true, false);
            if foi { self.lista = !self.lista }
            if p.is_some() { let (foi, e) = k.botao_dir(esq - 16.0, r.y, r.h, &t("Testar"), '\0', T_CORPO, Tipo::Normal, true, ocupado); esq = e; if foi { self.testar(&id) } }
            let nome = p.map_or(t("Nenhuma IA escolhida"), |p| t(st(p, "nome")));
            k.texto(&nome, 16.0, true, c.texto, ret(r.x + 60.0, r.y, esq - r.x - 76.0, 22.0), Al::Esq);
            if p.is_some_and(|p| sim(p, "gratis")) { k.etiqueta(r.x + 68.0 + k.largura(&nome, 16.0, true), r.y + 1.0, &t("grátis"), Etiqueta::Bom); }
            let h = k.estado_em(r.x + 60.0, r.y + 26.0, esq - r.x - 76.0, tom, &m);
            k.y += (h - 18.0).max(0.0);
            // não está funcionando: um conserto claro
            if let Some(p) = p.filter(|_| !ocupado && !self.lista && matches!(tom, Tom::Aviso | Tom::Errado)) {
                k.espaco(16.0);
                let r = k.reservar(52.0);
                let ac = alerta(&c);
                if k.visivel(r) { k.t.caixa(r, c.raio_pequeno + 2.0, ac.alfa(0.08)); k.t.borda(r, c.raio_pequeno + 2.0, ac.alfa(0.3)) }
                let (a, b) = if sim(p, "login") { (t("Entre na sua conta para o Draco poder responder."), t("Entrar na conta")) } else if sim(p, "precisa_chave") { (t("Falta a chave desse serviço."), t("Colar a chave")) } else { (t("A IA ainda não respondeu. Teste de novo."), t("Testar de novo")) };
                let (foi, esq) = k.botao_dir(r.dir() - 8.0, r.y, r.h, &b, '\0', 12.0, Tipo::Primario, true, false);
                k.texto(&a, 12.0, false, c.texto2, ret(r.x + 14.0, r.y, esq - r.x - 26.0, r.h), Al::Esq);
                if foi { if sim(p, "login") { self.entrar(&id) } else if sim(p, "precisa_chave") { self.lista = true; k.m.foco = Some(format!("draco-chave/{id}")) } else { self.testar(&id) } }
            }
            // modo grátis: o que acontece com as conversas, e como melhorar
            if let Some(p) = p.filter(|p| sim(p, "semConta") && !self.lista) {
                k.espaco(16.0);
                k.moldura("draco-privacidade", (14.0, 12.0), c.raio_pequeno + 2.0, |_, _| (c.texto.alfa(0.03), c.linha), |k| {
                    let (b, g) = (t("Melhorar"), '\u{f0ae2}');
                    let lb = larg_botao(k, &b, g, 12.0);
                    let (x, y) = (k.x, k.y);
                    k.glifo(SHIELD, 16.0, c.texto3, ret(x, y, 20.0, 20.0));
                    let h = k.bloco(&t(p["aviso"].as_str().unwrap_or(AVISO_GRATIS)), 12.0, false, c.texto2, x + 24.0, y, k.w - lb - 30.0, Al::Esq).max(30.0);
                    if k.botao_dir(x + k.w + 6.0, y, h, &b, g, 12.0, Tipo::Normal, true, false).0 { self.lista = true }
                    k.y += h;
                });
            }
            k.dobra(1, self.lista, |k| {
                k.espaco(16.0);
                k.risco();
                k.espaco(4.0);
                let grupos: [(String, String, Vec<&Value>); 3] = [
                    (t("Sem conta nem chave"), String::new(), ias.iter().filter(|p| sim(p, "semConta")).collect()),
                    (t("Com a sua conta"), String::new(), ias.iter().filter(|p| sim(p, "login") && !sim(p, "semConta")).collect()),
                    (t("Com uma chave do serviço"), t("Você cria a chave no site do serviço e cola aqui. Ela fica só neste computador."), ias.iter().filter(|p| !sim(p, "login") && !sim(p, "semConta")).collect()),
                ];
                for (titulo, dica, itens) in grupos {
                    if itens.is_empty() { continue }
                    k.espaco(12.0);
                    k.y += k.bloco(&titulo, 12.0, true, c.texto2, k.x, k.y, k.w, Al::Esq) + 8.0;
                    if !dica.is_empty() { k.y += k.bloco(&dica, T_LEGENDA, false, c.texto3, k.x, k.y, k.w, Al::Esq) + 8.0 }
                    for p in itens { self.servico(k, p, "CEREBRO", ia, false) }
                }
                k.espaco(-8.0);
            });
        });
    }

    fn voz(&mut self, k: &mut Kit) {
        let c = k.c;
        self.parada(k, "voz");
        k.rotulo(&t("Voz"));
        let vozes = self.s["vozes"].as_array().cloned().unwrap_or_default();
        let atual = st(&self.s, "voz").to_string();
        k.bloco_cartao("draco-voz", |k| {
            let (b, g) = (t("Ouvir"), '\u{f040a}');
            let dir = k.x + k.w;
            let (y, h) = k.par(&t("Voz do Draco"), &t("Toque numa voz para ouvir como ela soa."), larg_botao(k, &b, g, 12.0));
            if k.botao_dir(dir, y, h, &b, g, 12.0, Tipo::Normal, true, false).0 { soltar(&["draco", "say", &t("Oi! Tô aqui, é só chamar.")]) }
            for (tipo, titulo, dica) in [("natural", t("Naturais"), t("Soam como gente. Grátis, pela internet; começam a falar ~1 s depois. Sem internet, a voz do computador assume.")), ("local", t("No computador"), t("Instantâneas e sem internet, mas mais robóticas."))] {
                let l: Vec<&Value> = vozes.iter().filter(|v| st(v, "tipo") == tipo).collect();
                if l.is_empty() { continue }
                k.espaco(16.0);
                let r = k.reservar(16.0);
                let w = k.largura(&titulo, 12.0, true);
                k.texto(&titulo, 12.0, true, c.texto2, ret(r.x, r.y, w + 4.0, 16.0), Al::Esq);
                let dica = k.t.letras.cortar(&dica, T_LEGENDA, false, r.w - w - 8.0);
                k.texto(&dica, T_LEGENDA, false, c.texto3, ret(r.x + w + 8.0, r.y, r.w - w - 6.0, 16.0), Al::Esq);
                k.espaco(8.0);
                let (mut x, mut faixa) = (0.0, k.reservar(48.0));
                for v in l {
                    let (nome, desc) = (st(v, "nome").to_string(), t(st(v, "desc")));
                    let marcada = st(v, "id") == atual;
                    let w = (k.largura(&nome, T_CORPO, true).max(k.largura(&desc, T_LEGENDA, false)) + 54.0).min(k.w);
                    if x > 0.0 && x + w > k.w { x = 0.0; k.espaco(8.0); faixa = k.reservar(48.0) }
                    let r = ret(faixa.x + x, faixa.y, w, 48.0);
                    let em = k.acender(r);
                    if k.visivel(r) {
                        k.t.caixa(r, c.raio_pequeno + 2.0, if marcada { c.fundo.mistura(c.realce, 0.10) } else { entre(c.fundo, c.superficie_alta, em) });
                        k.t.borda(r, c.raio_pequeno + 2.0, if marcada { c.realce } else { entre(c.linha, c.linha_forte, em) });
                    }
                    k.glifo(if marcada { CHECK_CIRCLE } else { VOLUME_HIGH }, 16.0, if marcada { c.realce } else { c.texto3 }, ret(r.x + 13.0, r.y, 18.0, 48.0));
                    let ny = r.y + if desc.is_empty() { 15.0 } else { 7.0 };
                    k.texto(&nome, T_CORPO, true, c.texto, ret(r.x + 40.0, ny, w - 50.0, 18.0), Al::Esq);
                    k.texto(&desc, T_LEGENDA, false, c.texto3, ret(r.x + 40.0, r.y + 26.0, w - 46.0, 15.0), Al::Esq);
                    if k.clicou(r) { let id = st(v, "id").to_string(); self.agir(&["set", "VOZ", &id], None, Depois::Falar); self.s["voz"] = Value::String(id) }
                    x += w + 8.0;
                }
            }
        });
    }

    fn avancados(&mut self, k: &mut Kit) {
        let c = k.c;
        self.parada(k, "avancado");
        k.espaco(8.0);
        let r = k.reservar(52.0);
        let em = k.acender(r);
        if k.visivel(r) { k.t.caixa(r, c.raio_grande, c.texto.alfa(0.04 * em)); k.t.borda(r, c.raio_grande, c.linha) }
        k.glifo('\u{f062e}', 18.0, c.texto2, ret(r.x + 16.0, r.y, 20.0, r.h));
        k.texto(&t("Avançado"), T_SUBTITULO, true, c.texto, ret(r.x + 48.0, r.y + if self.avancado { 17.0 } else { 9.0 }, r.w - 100.0, 18.0), Al::Esq);
        if !self.avancado { k.texto(&t("Modelo, reconhecimento de voz, tempos e sensibilidade"), T_LEGENDA, false, c.texto3, ret(r.x + 48.0, r.y + 29.0, r.w - 100.0, 15.0), Al::Esq); }
        k.glifo(if self.avancado { '\u{f0143}' } else { '\u{f0140}' }, 18.0, c.texto3, ret(r.dir() - 36.0, r.y, 20.0, r.h));
        if !sim(&self.s["transcricao"], "ok") { let s = t("precisa de atenção"); let w = k.largura(&s, T_LEGENDA, false) + 14.0; k.etiqueta(r.dir() - 48.0 - w, r.y + 16.0, &s, Etiqueta::Neutra); }
        if k.clicou(r) { self.avancado = !self.avancado; if self.avancado { self.ir_para = "avancado".into() } }
        k.dobra(2, self.avancado, |k| {
            k.espaco(12.0);
            let s = self.s.clone();
            let vazio = vec![];
            if let Some(p) = s["cerebros"].as_array().unwrap_or(&vazio).iter().find(|p| p["id"] == s["cerebro"]["id"] && sim(p, "tem_modelos")) { k.bloco_cartao("draco-modelo", |k| self.modelo(k, &t("Modelo da IA"), p, 3)) }
            self.parada(k, "fala");
            k.bloco_cartao("draco-fala", |k| {
                let ouvindo = self.ouvindo();
                let b = if ouvindo { t("Ouvindo…") } else { t("Testar microfone") };
                let dir = k.x + k.w;
                let (y, h) = k.par(&t("Reconhecimento de voz"), &t("Transforma a sua fala em texto."), larg_botao(k, &b, MICROPHONE, 12.0));
                if k.botao_dir(dir, y, h, &b, MICROPHONE, 12.0, Tipo::Normal, true, ouvindo).0 { let id = st(&s["transcricao"], "id").to_string(); self.ouvir(&id) }
                k.espaco(16.0);
                for p in s["transcricoes"].as_array().unwrap_or(&vazio) { self.servico(k, p, "TRANSCRICAO", &s["transcricao"], true) }
                k.espaco(-8.0);
            });
            k.bloco_cartao("draco-memoria", |k| {
                let v = self.memoria.unwrap_or(s["memoria"].as_f64().unwrap_or(10.0) as f32);
                let (dir, rot) = (k.x + k.w, format!("{} min", v.round()));
                let (y, _) = k.par(&t("Memória da conversa"), &t("Dentro desse tempo ele lembra do pedido anterior (“e agora aumenta o volume”). 0 = esquece sempre."), 0.0);
                k.texto(&rot, T_CORPO, true, c.realce, ret(dir - 80.0, y, 80.0, 18.0), Al::Dir);
                k.espaco(6.0);
                match regua(k, "draco-memoria", v, 60.0) {
                    Resposta::Moveu(v) => self.memoria = Some(v),
                    Resposta::Soltou(v) => { self.memoria = Some(v); self.agir(&["set", "MEMORIA", &format!("{v}")], None, Depois::Nada) }
                    _ => {}
                }
            });
        });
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
        match onde {
            "ia" | "dracoIa" => { (self.pular, self.lista) = (true, true); self.ir_para = "ia".into() }
            "dracoVoz" => { self.pular = true; self.ir_para = "voz".into() }
            "dracoPermissao" => { self.pular = true; self.ir_para = "permissao".into() }
            "dracoFala" => { (self.pular, self.avancado) = (true, true); self.ir_para = "fala".into() }
            "geral" | "avancado" => { (self.pular, self.avancado) = (true, true); self.ir_para = "avancado".into() }
            _ => {}
        }
    }
    fn molduras(&self) -> (f32, f32) { if !self.s.is_object() || self.boas_vindas() { (0.0, 0.0) } else { (80.0, 64.0) } }
    fn cabecalho(&mut self, k: &mut Kit, r: Ret, x: f32, _: f32) {
        let c = k.c;
        k.t.imagem(ICONE, ret(x, r.y + 18.0, 44.0, 44.0), 1.0);
        k.texto(&t("Draco"), 20.0, true, c.texto, ret(x + 60.0, r.y + 18.0, 300.0, 26.0), Al::Esq);
        let pronto = sim(&self.s, "pronto");
        let bola = ret(x + 60.0, r.y + 51.0, 8.0, 8.0);
        if pronto { k.vivo(bola, Mexe::Pulso(bom(&c))) } else { k.t.caixa(bola, 4.0, alerta(&c)) }
        let s = if pronto { t("Pronto para ouvir") } else if !st(&self.s["cerebro"], "id").is_empty() { t("A IA ainda não está pronta") } else { t("Falta escolher a IA") };
        k.texto(&s, 12.0, false, c.texto2, ret(x + 76.0, r.y + 47.0, 400.0, 16.0), Al::Esq);
    }
    fn rodape(&mut self, k: &mut Kit, r: Ret, x: f32, w: f32) {
        let c = k.c;
        k.t.caixa(ret(r.x, r.y, r.w, 1.0), 0.0, c.linha);
        let (foi, esq) = k.botao_dir(x + w, r.y, r.h, &t("Concluído"), '\0', T_CORPO, if sim(&self.s, "pronto") { Tipo::Primario } else { Tipo::Normal }, true, false);
        if foi { k.m.fechar = true }
        k.glifo(LOCK, 13.0, c.texto3, ret(x - 2.0, r.y, 14.0, r.h));
        let s = k.t.letras.cortar(&t("Suas chaves ficam só neste computador."), T_LEGENDA, false, esq - x - 26.0);
        k.texto(&s, T_LEGENDA, false, c.texto3, ret(x + 17.0, r.y, esq - x - 22.0, r.h), Al::Esq);
    }
    fn desenhar(&mut self, k: &mut Kit) {
        if k.teclas_livres().iter().any(|t| t.sym == Keysym::Escape) { k.m.fechar = true }
        self.receber();
        let c = k.c;
        if !self.s.is_object() {
            let v = k.vista;
            let m = ret(v.x, v.y + v.h / 2.0 - 46.0, v.w, 56.0);
            k.t.imagem(ICONE, ret_meio(m, 56.0, 56.0), 0.85);
            if self.falhou { k.texto(&t("O Draco não está instalado neste computador."), T_CORPO, false, c.texto2, ret(v.x, m.baixo() + 16.0, v.w, 20.0), Al::Meio); }
            else { k.vivo(ret((v.x + v.w / 2.0 - 11.5).round(), m.baixo() + 20.0, PONTOS, 5.0), Mexe::Pontos(c.texto3)) }
            return;
        }
        if self.boas_vindas() { return self.receber_pessoa(k) }
        let pronto = sim(&self.s, "pronto");
        if self.festa && pronto {
            let r = k.reservar(56.0);
            if k.visivel(r) { k.t.caixa(r, c.raio_grande, bom(&c).alfa(0.10)); k.t.borda(r, c.raio_grande, bom(&c).alfa(0.35)) }
            k.glifo(CHECK_CIRCLE, 20.0, bom(&c), ret(r.x + 16.0, r.y, 22.0, r.h));
            k.texto(&t("Tudo pronto! Segure F10 e fale."), T_CORPO, true, c.texto, ret(r.x + 50.0, r.y, r.w - 100.0, r.h), Al::Esq);
            if k.botao_dir(r.dir() - 8.0, r.y, r.h, "", CLOSE, 12.0, Tipo::Fantasma, true, false).0 { self.festa = false }
            k.espaco(12.0);
        }
        if !self.motivo.is_empty() && !pronto {
            let (ac, m) = (alerta(&c), t(&self.motivo));
            k.moldura("draco-motivo", (16.0, 12.0), c.raio_grande, |_, _| (ac.alfa(0.08), ac.alfa(0.35)), |k| k.y += k.estado_em(k.x, k.y, k.w, Tom::Aviso, &m));
            k.espaco(12.0);
        }
        self.inteligencia(k);
        self.parada(k, "permissao");
        k.rotulo(&t("Permissões no computador"));
        k.bloco_cartao("draco-perm", |k| {
            let total = st(&self.s, "permissao") != "voz";
            let desc = if total { t("Modo completo: o Draco pode ler e editar arquivos, executar comandos e controlar o computador.") }
                else { t("Modo só assistente de voz: arquivos e terminal estão bloqueados. O Draco apenas responde, busca na web, toca músicas e abre programas.") };
            let dir = k.x + k.w;
            let (y, h) = k.par(&t("Pode mexer nos arquivos e no sistema"), &desc, 46.0);
            if let Some(v) = k.interruptor(ret(dir - 46.0, (y + (h - 26.0) / 2.0).round(), 46.0, 26.0), total) {
                let v = if v { "total" } else { "voz" };
                self.s["permissao"] = Value::String(v.into());
                self.agir(&["set", "PERMISSAO", v], None, Depois::Nada);
            }
        });
        self.voz(k);
        k.rotulo(&t("Como chamar"));
        k.bloco_cartao("draco-teclas", |k| for (i, (teclas, faz)) in [(vec!["F10".to_string()], t("Segure enquanto fala e solte para enviar")), (vec![t("Esc")], t("Cancela o que ele estiver fazendo")), (vec!["Super".into(), "F10".into()], t("Abre estas configurações"))].into_iter().enumerate() {
            if i > 0 { k.espaco(12.0) }
            let r = k.reservar(26.0);
            let mut x = r.x;
            for s in &teclas {
                let q = ret(x, r.y, (k.largura(s, 12.0, true) + 16.0).max(28.0), 26.0);
                let raio = (c.raio_pequeno - 1.0).max(0.0);
                if k.visivel(q) { k.t.caixa(q, raio, c.fundo); k.t.borda(q, raio, c.linha_forte); k.t.caixa(ret(q.x, q.baixo() - 2.0, q.w, 2.0), 0.0, c.linha) }
                k.texto(s, 12.0, true, c.texto, q, Al::Meio);
                x += q.w + 4.0;
            }
            k.texto(&faz, 12.0, false, c.texto2, ret(r.x + 132.0, r.y, r.w - 132.0, 26.0), Al::Esq);
        });
        self.avancados(k);
    }
}
