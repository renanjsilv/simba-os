//! Contas: backup e sincronização no Google Drive, tudo pelo comando `conta`.
//! Os dois diálogos (programas em backup, sair da conta) ficam por cima da página: enquanto um está
//! aberto a página para no lugar, não recebe toques, e a rolagem da janela passa a rolar a lista do diálogo.
use super::*;
use serde_json::{json, Value};
use smithay_client_toolkit::seat::keyboard::Keysym;
use std::{collections::HashSet, time::{Duration, Instant}};

const COR_OK: Cor = Cor(0x8c, 0xc9, 0xa0, 255);
const COR_AZUL: Cor = Cor(0x8f, 0xb4, 0xe8, 255);
const COR_AMBAR: Cor = Cor(0xd9, 0xb5, 0x6c, 255);
const COR_AVISO: Cor = Cor(0xd9, 0x9a, 0x8f, 255);
const BRANCO: Cor = Cor(255, 255, 255, 255);

/// Entrada vazia: a página por baixo de um diálogo não vê o mouse nem o teclado.
static VAZIA: Entrada = Entrada { mouse: None, apertado: false, desceu: None, soltou: None, direito: None, teclas: Vec::new() };

pub fn nova() -> Box<dyn Pagina> {
    Box::new(Contas {
        s: Value::Null, status: rodar(&["conta", "status"]), proximo: Instant::now() + Duration::from_secs(5),
        usar_cripto: false, senha: String::new(), acoes: Vec::new(), pasta: Tarefa::vazia(),
        modal: Modal::Nada, cong: None, pac: Tarefa::vazia(), lista: Vec::new(), marcados: HashSet::new(), todos: true, busca: String::new(), salvando: false,
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Modal { Nada, Sair, Pacotes }
#[derive(Clone, Copy, PartialEq)]
enum Depois { Nada, Entrou, Saiu, Pacotes }
/// Comando em andamento e o que dizer quando terminar (ok / falhou).
struct Acao { t: Tarefa<(i32, String)>, ok: Option<(String, char)>, falha: Option<(String, char)>, depois: Depois }
struct Pac { id: String, nome: String, desc: String, tipo: String, busca: String }

struct Contas {
    s: Value, status: Tarefa<(i32, String)>, proximo: Instant,
    usar_cripto: bool, senha: String, acoes: Vec<Acao>, pasta: Tarefa<(i32, String)>,
    modal: Modal,
    /// (y da página quando o diálogo abriu, y de referência para a rolagem da lista)
    cong: Option<(f32, f32)>,
    pac: Tarefa<(i32, String)>, lista: Vec<Pac>, marcados: HashSet<String>, todos: bool, busca: String, salvando: bool,
}

// ── auxiliares ──────────────────────────────────────────────────────────────
fn verdade(v: &Value) -> bool {
    match v { Value::Null => false, Value::Bool(b) => *b, Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0), Value::String(s) => !s.is_empty(), _ => true }
}
fn num(v: &Value) -> f64 { v.as_f64().unwrap_or(0.0) }
fn mul(c: Cor, a: f32) -> Cor { Cor(c.0, c.1, c.2, (c.3 as f32 * a).round() as u8) }

fn mb(b: f64) -> String {
    let dec = |x: f64| { let s = format!("{x:.1}"); if crate::dados::portugues() { s.replace('.', ",") } else { s } };
    if b <= 0.0 { return "0 MB".into() }
    if b >= 1099511627776.0 { return format!("{} TB", dec(b / 1099511627776.0)) }
    if b >= 1073741824.0 { return format!("{} GB", dec(b / 1073741824.0)) }
    format!("{} MB", (b / 1048576.0).round().max(1.0))
}

fn dias(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}
fn local(seg: i64) -> libc::tm {
    // Seguro: localtime_r só escreve no tm que recebe
    unsafe { let s = seg as libc::time_t; let mut r = std::mem::zeroed(); libc::localtime_r(&s, &mut r); r }
}
fn agora() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) }
/// Data ISO 8601 ("2026-12-21T10:00:00-03:00", com ou sem fuso) → segundos desde 1970.
fn epoca(iso: &str) -> Option<i64> {
    let (d, resto) = iso.trim().split_once(['T', ' '])?;
    let mut p = d.split('-').map(|x| x.parse::<i64>().ok());
    let (y, m, dd) = (p.next()??, p.next()??, p.next()??);
    let (hora, fuso) = match resto.find(['+', '-', 'Z', 'z']) { Some(i) => (&resto[..i], Some(&resto[i..])), None => (resto, None) };
    let mut h = hora.split(':');
    let hh: i64 = h.next()?.parse().ok()?;
    let mi: i64 = h.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    let ss: f64 = h.next().and_then(|x| x.parse().ok()).unwrap_or(0.0);
    let base = dias(y, m, dd) * 86400 + hh * 3600 + mi * 60 + ss as i64;
    match fuso {
        Some(f) if f.eq_ignore_ascii_case("z") => Some(base),
        Some(f) => {
            let sinal = if f.starts_with('-') { -1 } else { 1 };
            let f = f[1..].replace(':', "");
            let oh: i64 = f.get(..2)?.parse().ok()?;
            let om: i64 = f.get(2..4).and_then(|x| x.parse().ok()).unwrap_or(0);
            Some(base - sinal * (oh * 3600 + om * 60))
        }
        None => Some(base - local(base).tm_gmtoff),
    }
}
fn quando(iso: &str) -> String {
    let Some(e) = epoca(iso).filter(|_| !iso.is_empty()) else { return t("nunca") };
    let min = ((agora() - e) as f64 / 60.0).round() as i64;
    if min < 1 { return t("agora mesmo") }
    if min < 60 { return format!("{}{min} min", t("há ")) }
    if min < 1440 { return format!("{}{} h", t("há "), (min as f64 / 60.0).round()) }
    let tm = local(e);
    format!("{}{}{}", crate::dados::formatar(&t("dd/MM/yyyy"), &tm), t(" às "), crate::dados::formatar("HH:mm", &tm))
}

/// Como `rodar`, mas escrevendo `entrada` na entrada padrão do comando (a senha nunca vai na linha de comando).
fn rodar_com(cmd: Vec<String>, entrada: Option<String>) -> Tarefa<(i32, String)> {
    Tarefa::nova(move || {
        use std::{io::Write, process::{Command, Stdio}};
        let Ok(mut f) = Command::new(&cmd[0]).args(&cmd[1..]).stdin(if entrada.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { return (-1, String::new()) };
        if let (Some(s), Some(mut i)) = (entrada, f.stdin.take()) { let _ = i.write_all(s.as_bytes()); }
        f.wait_with_output().map(|o| (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned())).unwrap_or((-1, String::new()))
    })
}

// ── peças desta página (botão desligado/compacto, aviso com ações) ──
fn px_botao(compacto: bool) -> f32 { if compacto { T_CORPO - 1.0 } else { T_CORPO } }
fn largura_botao(k: &Kit, texto: &str, g: char, compacto: bool) -> f32 {
    let h = if compacto { 28.0 } else { 34.0 };
    if texto.is_empty() { return h }
    k.largura(texto, px_botao(compacto), true) + if g != '\0' { 22.0 } else { 0.0 } + if compacto { 20.0 } else { 28.0 }
}
#[allow(clippy::too_many_arguments)]
fn botao(k: &mut Kit, r: Ret, texto: &str, g: char, tipo: Tipo, ativo: bool, compacto: bool) -> bool {
    let c = k.c;
    let a = if ativo { 1.0 } else { 0.4 };
    let (em, ap) = if ativo { (k.acender(r), k.apertando(r)) } else { (0.0, false) };
    let rr = c.raio_pequeno + 1.0;
    let fundo = match tipo {
        Tipo::Primario => if ap { c.realce.mistura(Cor(0, 0, 0, 255), 0.12) } else { entre(c.realce, c.realce.mistura(BRANCO, 0.08), em) },
        Tipo::Perigo => c.perigo.alfa(if ap { 0.36 } else { 0.18 + 0.10 * em }),
        Tipo::Fantasma => if ap { c.pressionado } else { entre(Cor(0, 0, 0, 0), c.hover, em) },
        Tipo::Normal => if ap { c.pressionado } else { entre(c.superficie_alta, c.superficie_max, em) },
    };
    let cor = mul(match tipo { Tipo::Primario => c.sobre_realce, Tipo::Perigo => c.perigo, _ => c.texto }, a);
    if k.visivel(r) {
        k.t.caixa(r, rr, mul(fundo, a));
        if tipo == Tipo::Normal { k.t.borda(r, rr, mul(c.linha, a)) }
        let px = px_botao(compacto);
        let gp = if compacto { 14.0 } else { 15.0 };
        if texto.is_empty() { k.glifo(g, gp + 1.0, cor, r) } else {
            let tw = k.largura(texto, px, tipo == Tipo::Primario) + if g != '\0' { 22.0 } else { 0.0 };
            let x = (r.x + (r.w - tw) / 2.0).max(r.x + 6.0);
            if g != '\0' { k.glifo(g, gp, cor, ret(x, r.y, 16.0, r.h)) }
            let tx = x + if g != '\0' { 22.0 } else { 0.0 };
            k.texto(texto, px, tipo == Tipo::Primario, cor, ret(tx, r.y, r.dir() - tx - 4.0, r.h), Al::Esq);
        }
    }
    ativo && k.clicou(r)
}
/// Aviso com botões à direita; devolve qual botão foi tocado.
fn aviso(k: &mut Kit, g: char, texto: &str, tom: Cor, acoes: &[(String, Tipo, bool)]) -> Option<usize> {
    let c = k.c;
    let ws: Vec<f32> = acoes.iter().map(|a| largura_botao(k, &a.0, '\0', false)).collect();
    let bw: f32 = ws.iter().sum::<f32>() + 6.0 * (ws.len().max(1) - 1) as f32;
    let tw = k.w - 12.0 - 16.0 - 10.0 - if acoes.is_empty() { 0.0 } else { bw + 10.0 } - 10.0;
    let l = k.quebrar(texto, T_CORPO, tw);
    let h = (l.len() as f32 * 19.0 + 22.0).max(44.0);
    let r = k.reservar(h);
    if k.visivel(r) { k.t.caixa(r, c.raio, tom.alfa(0.09)); k.t.borda(r, c.raio, tom.alfa(0.28)) }
    k.glifo(g, 16.0, tom, ret(r.x + 12.0, r.y, 16.0, h));
    let ty = r.y + (h - l.len() as f32 * 19.0) / 2.0;
    for (i, s) in l.iter().enumerate() { k.texto(s, T_CORPO, false, c.texto, ret(r.x + 38.0, ty + i as f32 * 19.0, tw, 19.0), Al::Esq); }
    let mut x = r.dir() - 10.0 - bw;
    let mut res = None;
    for (i, (s, tp, ativo)) in acoes.iter().enumerate() {
        if botao(k, ret(x, r.y + (h - 34.0) / 2.0, ws[i], 34.0), s, '\0', *tp, *ativo, false) { res = Some(i) }
        x += ws[i] + 6.0;
    }
    k.espaco(10.0);
    res
}
fn bolinha(k: &mut Kit, x: f32, cy: f32, cor: Cor) { k.t.caixa(ret(x, cy - 3.5, 7.0, 7.0), 3.5, cor) }
fn divisoria_em(k: &mut Kit, r: Ret) { let c = k.c.linha; if k.visivel(r) { k.t.caixa(ret(r.x + 14.0, r.y, r.w - 28.0, 1.0), 0.0, c) } }
/// Título de grupo com uma nota à direita.
fn titulo_grupo(k: &mut Kit, titulo: &str, nota: &str) {
    let c = k.c;
    let r = k.reservar(22.0);
    k.texto(titulo, T_SUBTITULO, true, c.texto, r, Al::Esq);
    if !nota.is_empty() { k.texto(nota, T_LEGENDA + 1.0, false, c.texto3, r, Al::Dir); }
    k.espaco(10.0);
}
/// Texto centrado que quebra linhas a partir de `y`; devolve a altura usada.
fn centrado(k: &mut Kit, s: &str, px: f32, cor: Cor, cx: f32, y: f32, w: f32) -> f32 {
    let lh = (px * 1.45).round();
    let l = k.quebrar(s, px, w);
    for (i, x) in l.iter().enumerate() { k.texto(x, px, false, cor, ret(cx - w / 2.0, y + i as f32 * lh, w, lh), Al::Meio); }
    l.len() as f32 * lh
}

impl Contas {
    fn st(&self, k: &str) -> &Value { &self.s[k] }
    fn b(&self, k: &str) -> bool { verdade(self.st(k)) }
    fn cat(&self, id: &str) -> Option<bool> { self.s["categorias"].get(id).and_then(Value::as_bool) }
    fn conectado(&self) -> bool { self.b("conectado") }
    fn entrando(&self) -> bool { self.b("entrando") }
    fn ocupado(&self) -> bool { self.b("rodando") || self.entrando() }
    fn pausado(&self) -> bool { self.b("pausado") }
    fn sincronizando(&self) -> bool { self.b("rodando") || self.b("sincronizando") }
    fn conflito(&self) -> bool { self.b("conflito") }
    fn precisa_senha(&self) -> bool { let e = self.st("erro").as_str().unwrap_or("").to_lowercase(); self.b("cripto") && (e.contains("senha") || e.contains("password")) }
    fn erro(&self) -> bool { self.b("erro") && !self.precisa_senha() }
    fn cor_estado(&self) -> Cor { if self.sincronizando() { COR_AZUL } else if self.pausado() { COR_AMBAR } else if self.conflito() || self.erro() { COR_AVISO } else { COR_OK } }

    fn acao(&mut self, cmd: &[&str], ok: Option<(&str, char)>, falha: Option<(&str, char)>, depois: Depois) {
        self.acoes.push(Acao { t: rodar(cmd), ok: ok.map(|(s, g)| (t(s), g)), falha: falha.map(|(s, g)| (t(s), g)), depois });
        self.logo();
    }
    /// Status de novo daqui a pouco (atrasoStatus).
    fn logo(&mut self) { self.proximo = self.proximo.min(Instant::now() + Duration::from_millis(600)) }
    fn alternar_categoria(&mut self, id: &str, v: bool) {
        if self.s["categorias"].is_object() { self.s["categorias"][id] = json!(v) }
        self.acao(&["conta", "categoria", id, if v { "liga" } else { "desliga" }], None, None, Depois::Nada);
    }
    fn entrar(&mut self) {
        let mut cmd: Vec<String> = vec!["conta".into(), "entrar".into()];
        let mut entrada = None;
        if self.usar_cripto && self.senha.chars().count() >= 6 { cmd.extend(["--cripto".into(), "-".into()]); entrada = Some(format!("{}\n", self.senha)) }
        self.acoes.push(Acao { t: rodar_com(cmd, entrada), ok: Some((t("Conta conectada"), ACCOUNT_CIRCLE)), falha: None, depois: Depois::Entrou });
        self.logo();
    }
    fn abrir_pacotes(&mut self) {
        self.modal = Modal::Pacotes;
        self.pac = rodar(&["conta", "pacotes-listar"]);
        self.busca.clear();
        self.lista.clear();
        self.marcados.clear();
    }
    fn salvar_pacotes(&mut self) {
        self.salvando = true;
        if self.todos {
            self.acao(&["conta", "pacotes-selecionar", "--modo", "todos"], Some(("Todos os programas incluídos no backup", CHECK_CIRCLE)), Some(("Todos os programas incluídos no backup", CHECK_CIRCLE)), Depois::Pacotes);
        } else {
            let sel: Vec<&str> = self.lista.iter().filter(|p| self.marcados.contains(&p.id)).map(|p| p.id.as_str()).collect();
            let ids = serde_json::to_string(&sel).unwrap_or("[]".into());
            let msg = format!("{} {}", sel.len(), t("programas salvos para backup"));
            self.acoes.push(Acao { t: rodar(&["conta", "pacotes-selecionar", "--modo", "escolher", "--json-ids", &ids]), ok: Some((msg.clone(), CHECK_CIRCLE)), falha: Some((msg, CHECK_CIRCLE)), depois: Depois::Pacotes });
            self.logo();
        }
    }

    /// Resultados que chegaram e o status periódico (2 s durante operações, 5 s parado).
    fn receber(&mut self, k: &mut Kit) {
        if let Some((_, o)) = self.status.pronta() {
            if let Ok(v) = serde_json::from_str::<Value>(o.trim()) { if v.is_object() { self.s = v } }
            self.status = Tarefa::vazia();
        }
        let mut i = 0;
        while i < self.acoes.len() {
            let Some(code) = self.acoes[i].t.pronta().map(|x| x.0) else { i += 1; continue };
            let a = self.acoes.remove(i);
            match a.depois {
                Depois::Entrou => self.senha.clear(),
                Depois::Saiu => self.s = json!({}),
                Depois::Pacotes => { self.salvando = false; self.fechar_modal(k) }
                Depois::Nada => {}
            }
            if let Some((s, g)) = if code == 0 { a.ok } else { a.falha } { k.confirmar(&s, g) }
            self.proximo = Instant::now();
        }
        if let Some((code, o)) = self.pasta.pronta().cloned() {
            self.pasta = Tarefa::vazia();
            let p = o.trim().to_string();
            if code == 0 && !p.is_empty() { self.acao(&["conta", "pasta", "adicionar", &p], Some(("Pasta adicionada à sincronização", CHECK_CIRCLE)), Some(("Pasta adicionada à sincronização", CHECK_CIRCLE)), Depois::Nada) }
        }
        if let Some((_, o)) = self.pac.pronta() {
            if let Ok(v) = serde_json::from_str::<Value>(o.trim()) {
                self.todos = v["modo"].as_str().unwrap_or("todos") == "todos";
                self.lista = v["itens"].as_array().into_iter().flatten().map(|it| {
                    let s = |k: &str| it[k].as_str().unwrap_or("").to_string();
                    let (id, nome, desc) = (s("id"), s("nome"), s("desc"));
                    Pac { busca: format!("{nome} {id} {desc}").to_lowercase(), id, nome, desc, tipo: s("tipo") }
                }).collect();
                let todos = self.todos;
                self.marcados = v["itens"].as_array().into_iter().flatten().filter(|it| todos || verdade(&it["selecionado"])).filter_map(|it| it["id"].as_str().map(String::from)).collect();
            }
            self.pac = Tarefa::vazia();
        }
        let agora = Instant::now();
        if !self.status.rodando() && agora >= self.proximo {
            self.status = rodar(&["conta", "status"]);
            self.proximo = agora + Duration::from_millis(if self.ocupado() { 2000 } else { 5000 });
        }
        k.atualizar_em(self.proximo.saturating_duration_since(agora).as_millis() as u64 + 10);
    }
    fn fechar_modal(&mut self, k: &mut Kit) {
        self.modal = Modal::Nada;
        if k.m.foco.as_deref() == Some("contas-busca") { k.m.foco = None }
    }

    // ── desconectado ────────────────────────────────────────────────────────
    fn desconectado(&mut self, k: &mut Kit) {
        let c = k.c;
        for a in ["conta", "contaEntrar", "contaItens", "contaRestaurar", "contaBoasVindas", "contaFormatada"] { k.ancora(a) }
        let largura_p = (k.w - 64.0).min(580.0);
        let p_linhas = k.quebrar(&t("Entre com sua conta Google. Suas pastas ficam guardadas no Drive e se atualizam sozinhas. Trocou de computador? É só entrar de novo."), 14.0, largura_p).len() as f32;
        let h = 64.0 + 16.0 + 12.0 + 32.0 + 12.0 + p_linhas * 20.0 + 12.0 + 6.0 + 12.0 + 34.0 + 12.0 + 8.0 + 18.0;
        let r = k.reservar(h);
        if k.visivel(r) {
            // degradê da esquerda (22%) para a direita (6%): camadas cada vez mais curtas
            k.t.caixa(r, c.raio_grande, c.realce.alfa(0.06));
            // passos de 1/255 de opacidade: sem faixas visíveis
            let n = 41;
            for i in 0..n { let w = r.w * (n - i) as f32 / n as f32; k.t.caixa(ret(r.x, r.y, w.max(c.raio_grande * 2.0), r.h), c.raio_grande, Cor(c.realce.0, c.realce.1, c.realce.2, 1)) }
            k.t.borda(r, c.raio_grande, c.realce.alfa(0.40));
        }
        let cx = r.x + r.w / 2.0;
        let mut y = r.y + 32.0;
        k.texto(&t("SUA CONTA"), 12.0, true, c.texto3, ret(r.x, y, r.w, 16.0), Al::Meio);
        y += 28.0;
        k.texto(&t("Seus arquivos em todos os computadores"), 24.0, true, c.texto, ret(r.x, y, r.w, 32.0), Al::Meio);
        y += 44.0;
        y += centrado(k, &t("Entre com sua conta Google. Suas pastas ficam guardadas no Drive e se atualizam sozinhas. Trocou de computador? É só entrar de novo."), 14.0, c.texto2, cx, y, largura_p);
        y += 12.0 + 6.0 + 12.0;
        let entrando = self.entrando();
        let rotulo = if entrando { t("Termine o login no navegador…") } else { t("Entrar com Google") };
        let bw = largura_botao(k, &rotulo, ACCOUNT_CIRCLE, false);
        let ativo = !self.ocupado() && (!self.usar_cripto || self.senha.chars().count() >= 6);
        if botao(k, ret(cx - bw / 2.0, y, bw, 34.0), &rotulo, ACCOUNT_CIRCLE, Tipo::Primario, ativo, false) { self.entrar() }
        y += 34.0 + 12.0 + 8.0;
        k.texto(&t("O Simba OS só acessa a pasta “Simba Conta” que ele mesmo cria no seu Drive."), T_CORPO, false, c.texto3, ret(r.x, y, r.w, 18.0), Al::Meio);
        k.espaco(8.0);

        k.secao_desc(&t("Segurança e criptografia"), &t("Opcional: proteja o backup com uma chave adicional."));
        let usar = self.usar_cripto;
        let mut senha = std::mem::take(&mut self.senha);
        let mut novo = None;
        k.cartao("contas-cripto", |k| {
            if let Resposta::Ligou(v) = k.linha(SHIELD, &t("Criptografar o backup com uma senha"), &t("Ninguém lê seus arquivos no Drive sem a senha — nem o Google. Também permite guardar chaves SSH e de API."), Controle::Interruptor(usar)) { novo = Some(v) }
            if usar {
                let n = senha.chars().count();
                let desc = if n > 0 && n < 6 { t("Use pelo menos 6 caracteres") } else { t("Anote num lugar seguro. Sem ela o backup não pode ser recuperado.") };
                let a = k.linha_area(LOCK, &t("Senha do backup"), &desc, 240.0);
                k.campo("contas-senha", ret_meio(a, 240.0, 34.0), &mut senha, &t("mínimo 6 caracteres"), true);
            }
        });
        self.senha = senha;
        if let Some(v) = novo { self.usar_cripto = v }
    }

    // ── conectado ───────────────────────────────────────────────────────────
    fn cabecalho(&mut self, k: &mut Kit) {
        let c = k.c;
        for a in ["conta", "contaEntrar", "contaRestaurar", "contaBoasVindas", "contaFormatada"] { k.ancora(a) }
        let r = k.reservar(98.0);
        if k.visivel(r) { k.t.caixa(r, c.raio_grande, c.superficie); k.t.borda(r, c.raio_grande, c.linha) }
        let cor = self.cor_estado();
        let (sinc, pausado) = (self.sincronizando(), self.pausado());
        let q = ret(r.x + 18.0, r.y + (r.h - 44.0) / 2.0, 44.0, 44.0);
        k.t.caixa(q, 22.0, cor.alfa(0.14));
        k.glifo(if sinc { SYNC } else if pausado { PAUSE } else if self.conflito() || self.erro() { ALERT } else { CHECK_CIRCLE }, 22.0, cor, q);
        // botões, da direita para a esquerda
        let pausar = if pausado { t("Retomar") } else { t("Pausar") };
        let botoes = [(pausar, if pausado { SYNC } else { PAUSE }, if pausado { Tipo::Primario } else { Tipo::Fantasma }, !self.entrando()),
            (t("Abrir no Drive"), OPEN_IN_NEW, Tipo::Fantasma, true), (t("Sair"), LOGOUT, Tipo::Fantasma, !self.ocupado())];
        let ws: Vec<f32> = botoes.iter().map(|b| largura_botao(k, &b.0, b.1, true)).collect();
        let mut x = r.dir() - 18.0 - ws.iter().sum::<f32>() - 16.0 * 2.0;
        let fim_texto = x - 16.0;
        let mut tocado = None;
        for (i, (s, g, tp, ativo)) in botoes.iter().enumerate() {
            if botao(k, ret(x, r.y + (r.h - 28.0) / 2.0, ws[i], 28.0), s, *g, *tp, *ativo, true) { tocado = Some(i) }
            x += ws[i] + 16.0;
        }
        match tocado {
            Some(0) if pausado => self.acao(&["conta", "retomar"], Some(("Sincronização retomada", CHECK_CIRCLE)), Some(("Sincronização retomada", CHECK_CIRCLE)), Depois::Nada),
            Some(0) => self.acao(&["conta", "pausar", "24"], Some(("Sincronização pausada", PAUSE)), Some(("Sincronização pausada", PAUSE)), Depois::Nada),
            Some(1) => soltar(&["xdg-open", "https://drive.google.com/drive/search?q=%22Simba%20Conta%22"]),
            Some(2) => self.modal = Modal::Sair,
            _ => {}
        }
        // textos
        let tx = q.dir() + 16.0;
        let tw = (fim_texto - tx).max(40.0);
        let estado = if sinc { self.st("progresso").as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| t("Sincronizando…")) }
            else if pausado { t("Pausado") } else if self.conflito() { t("Precisa de você") } else if self.erro() { t("Atenção") } else { t("Tudo em dia") };
        let sub = if pausado && self.b("pausado_ate") { format!("{}{}", t("pausado até "), quando(self.st("pausado_ate").as_str().unwrap_or(""))) }
            else if sinc { t("em andamento") } else { format!("{}{}", t("sincronizado "), quando(self.st("ultima").as_str().unwrap_or(""))) };
        let email = self.st("email").as_str().filter(|s| !s.is_empty()).unwrap_or("Google Drive");
        let y = r.y + 17.0;
        k.texto(&estado, 17.0, true, c.texto, ret(tx, y, tw, 22.0), Al::Esq);
        k.texto(&format!("{email} · {sub}"), T_CORPO, false, c.texto3, ret(tx, y + 24.0, tw, 18.0), Al::Esq);
        let total = if self.b("cota_total") { num(self.st("cota_total")) } else { 15.0 * 1073741824.0 };
        let usado = if self.s.get("cota_usado").is_some() { num(self.st("cota_usado")) } else { num(self.st("tamanho")) };
        let fr = if total > 0.0 { usado / total } else { 0.0 };
        let barra = ret(tx, y + 50.0, 200.0f32.min(tw), 6.0);
        k.t.caixa(barra, 3.0, c.linha);
        k.t.caixa(ret(barra.x, barra.y, (barra.w * fr.clamp(0.02, 1.0) as f32).max(6.0), 6.0), 3.0, cor);
        let cota = format!("{} {} {}", mb(usado), t("de"), if self.b("cota_total") { mb(total) } else { "15 GB".into() });
        k.texto(&cota, T_LEGENDA + 1.0, false, c.texto2, ret(barra.dir() + 10.0, y + 45.0, (tw - barra.w - 10.0).max(0.0), 16.0), Al::Esq);
        k.espaco(12.0);
    }

    fn avisos(&mut self, k: &mut Kit) {
        let (c, ocupado, entrando) = (k.c, self.ocupado(), self.entrando());
        if self.conflito() {
            let maq = self.s["conflito"]["maquina_remota"].as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| t("Outro computador"));
            let txt = format!("{} {maq} {}", t("Conflito de alterações:"), t("enviou configurações concorrentes. Escolha qual manter:"));
            match aviso(k, ALERT, &txt, c.aviso, &[(t("Manter deste computador"), Tipo::Primario, !ocupado), (t("Usar da nuvem"), Tipo::Fantasma, !ocupado)]) {
                Some(0) => self.acao(&["conta", "resolver", "local"], Some(("Versão deste computador mantida", CHECK_CIRCLE)), Some(("Versão deste computador mantida", CHECK_CIRCLE)), Depois::Nada),
                Some(_) => self.acao(&["conta", "resolver", "remoto"], Some(("Alterações da nuvem aplicadas", CHECK_CIRCLE)), Some(("Alterações da nuvem aplicadas", CHECK_CIRCLE)), Depois::Nada),
                None => {}
            }
        }
        if self.b("reconectar") && aviso(k, ALERT, &t("Entre de novo na conta Google para continuar sincronizando: o acesso antigo está sendo desativado pelo Google. Suas pastas e escolhas ficam como estão."),
            c.aviso, &[(t("Reconectar"), Tipo::Primario, !entrando)]).is_some() { self.acao(&["conta", "reconectar"], None, None, Depois::Nada) }
        if self.b("brave_pendente") && aviso(k, SYNC, &t("Novos favoritos recebidos da nuvem estão prontos para o navegador."), c.realce, &[(t("Aplicar agora"), Tipo::Primario, !ocupado)]).is_some() {
            self.acao(&["conta", "brave"], Some(("Favoritos aplicados!", CHECK_CIRCLE)), Some(("Falha ao aplicar", ALERT)), Depois::Nada)
        }
    }

    fn coluna_esquerda(&mut self, k: &mut Kit) {
        let c = k.c;
        titulo_grupo(k, &t("Pastas sincronizadas"), &t("iguais em todos os computadores"));
        let (cor, sinc, pausado, entrando) = (self.cor_estado(), self.sincronizando(), self.pausado(), self.entrando());
        let pastas = self.st("pastas_info").as_array().cloned().unwrap_or_default();
        let mut remover = None;
        let mut adicionar = false;
        k.cartao("contas-pastas", |k| {
            for (i, p) in pastas.iter().enumerate() {
                let r = k.reservar(52.0);
                if i > 0 { divisoria_em(k, r) }
                let del = (!verdade(&p["padrao"])).then(|| ret(r.dir() - 14.0 - 34.0, r.y + 9.0, 34.0, 34.0));
                let sobre_del = del.is_some_and(|d| k.sobre(d));
                if k.sobre(r) && !sobre_del { k.t.caixa(r.dentro(2.0), c.raio, if k.apertando(r) { c.pressionado } else { c.hover }) }
                let estado = if sinc { t("Enviando") } else if pausado { t("Pausado") } else { t("Em dia") };
                let fim = del.map_or(r.dir() - 14.0, |d| d.x - 6.0);
                let ew = k.largura(&estado, T_CORPO, false);
                k.texto(&estado, T_CORPO, false, c.texto2, ret(fim - ew, r.y, ew, r.h), Al::Esq);
                bolinha(k, fim - ew - 13.0, r.y + r.h / 2.0, cor);
                let tw = fim - ew - 25.0 - (r.x + 14.0);
                k.texto(p["nome"].as_str().unwrap_or(""), 14.0, false, c.texto, ret(r.x + 14.0, r.y + 6.0, tw, 20.0), Al::Esq);
                let n = num(&p["arquivos"]) as i64;
                let arq = if n == 1 { t("1 arquivo") } else { format!("{n} {}", t("arquivos")) };
                k.texto(&format!("{} · {arq}", mb(num(&p["tamanho"]))), T_CORPO, false, c.texto3, ret(r.x + 14.0, r.y + 27.0, tw, 18.0), Al::Esq);
                if let Some(d) = del {
                    if botao(k, d, "", DELETE_OUTLINE, Tipo::Fantasma, !entrando, false) { remover = p["id"].as_str().map(String::from) }
                    else if !sobre_del && k.clicou(r) { soltar(&["xdg-open", p["caminho"].as_str().unwrap_or("")]) }
                } else if k.clicou(r) { soltar(&["xdg-open", p["caminho"].as_str().unwrap_or("")]) }
            }
            let r = k.reservar(44.0);
            divisoria_em(k, r);
            let em = k.sobre(r);
            if em { k.t.caixa(r.dentro(2.0), c.raio, c.hover) }
            k.texto(&t("Adicionar pasta…"), 14.0, false, if em { c.realce } else { c.texto2 }, r, Al::Meio);
            if k.clicou(r) { adicionar = true }
        });
        if let Some(id) = remover { self.acao(&["conta", "pasta", "remover", &id], None, None, Depois::Nada) }
        if adicionar && !self.pasta.rodando() {
            self.pasta = rodar(&["zenity", "--file-selection", "--directory", &format!("--title={}", t("Escolha uma pasta para sincronizar"))]);
        }

        k.espaco(10.0);
        titulo_grupo(k, &t("Seus computadores"), "");
        let disp = self.st("dispositivos").as_array().cloned().unwrap_or_default();
        let ocupado = self.ocupado();
        let mut trazer = false;
        k.cartao("contas-computadores", |k| {
            for (i, d) in disp.iter().enumerate() {
                let r = k.reservar(52.0);
                if i > 0 { divisoria_em(k, r) }
                let este = verdade(&d["este_dispositivo"]);
                // direita: "Ativo" ou "Trazer para cá"
                let dir = if este {
                    let w = k.largura(&t("Ativo"), T_CORPO, false);
                    k.texto(&t("Ativo"), T_CORPO, false, c.texto2, ret(r.dir() - 14.0 - w, r.y, w, r.h), Al::Esq);
                    bolinha(k, r.dir() - 14.0 - w - 13.0, r.y + r.h / 2.0, COR_OK);
                    w + 13.0
                } else {
                    let s = t("Trazer para cá");
                    let w = largura_botao(k, &s, '\0', true);
                    if botao(k, ret(r.dir() - 14.0 - w, r.y + 12.0, w, 28.0), &s, '\0', Tipo::Fantasma, !ocupado, true) { trazer = true }
                    w
                };
                let tw = r.w - 28.0 - dir - 12.0;
                let nome = d["maquina"].as_str().unwrap_or("");
                let nw = k.largura(nome, 14.0, false).min(tw);
                k.texto(nome, 14.0, false, c.texto, ret(r.x + 14.0, r.y + 6.0, nw, 20.0), Al::Esq);
                if este {
                    let s = t("Este computador");
                    let bw = k.largura(&s, T_LEGENDA, false) + 10.0;
                    let b = ret(r.x + 14.0 + nw + 6.0, r.y + 7.0, bw, 18.0);
                    if b.dir() < r.x + 14.0 + tw { k.t.caixa(b, 4.0, BRANCO.alfa(0.08)); k.texto(&s, T_LEGENDA, false, c.texto2, b, Al::Meio); }
                }
                let sub = if este { t("Ativo agora") } else {
                    let data = d["data"].as_str().unwrap_or("");
                    let base = if !data.is_empty() { format!("{}{}", t("Visto "), quando(data)) } else { t("Vinculado") };
                    if verdade(&d["tamanho"]) { format!("{base} · {}", mb(num(&d["tamanho"]))) } else { base }
                };
                k.texto(&sub, T_CORPO, false, c.texto3, ret(r.x + 14.0, r.y + 27.0, tw, 18.0), Al::Esq);
            }
        });
        if trazer { self.acao(&["conta", "restaurar", "--sim", "--sem-pacotes"], Some(("Configurações trazidas com sucesso", BACKUP_RESTORE)), None, Depois::Nada) }
    }

    fn coluna_direita(&mut self, k: &mut Kit) {
        let c = k.c;
        k.ancora("contaItens");
        titulo_grupo(k, &t("Aplicativos e configurações"), &t("backup automático"));
        let cat = |id: &str| self.cat(id);
        let herda = |id: &str, pai: &str| !(cat(id) == Some(false) || (self.s["categorias"].get(id).is_none() && cat(pai) == Some(false)));
        let linhas = [
            ("config", "Aparência", "Papel de parede, tema e barra", cat("config") != Some(false)),
            ("brave", "Navegador", "Favoritos e histórico", herda("brave", "historico")),
            ("terminal", "Terminal e atalhos", "Atalhos de teclado, terminal e Neovim", herda("terminal", "config")),
            ("draco", "Draco e Agentes de IA", "Preferências e conversas, sem chaves", herda("draco", "config")),
        ];
        let pac_ligado = cat("pacotes") != Some(false);
        let pac_desc = if !pac_ligado { t("Backup de programas desativado") } else {
            let qtd = if self.b("qtd_pacotes") { num(self.st("qtd_pacotes")) as i64 } else { 215 };
            if self.st("pacotes_modo").as_str() == Some("escolher") { format!("{} {} {qtd} {}", num(self.st("qtd_pacotes_selecionados")) as i64, t("de"), t("selecionados")) }
            else { format!("{}{qtd} {}", t("Todos os "), t("programas")) }
        };
        let segredos = self.b("cripto") && verdade(&self.s["categorias"]["segredos"]);
        let entrando = self.entrando();
        let mut mudou: Option<(&str, bool)> = None;
        let mut abrir = false;
        let interr = |k: &mut Kit, r: Ret, v: bool| { let n = k.interruptor(ret(r.dir() - 14.0 - 44.0, r.y + 15.0, 44.0, 22.0), v); if entrando { None } else { n } };
        let textos = |k: &mut Kit, r: Ret, titulo: &str, desc: &str| {
            k.texto(titulo, 14.0, false, c.texto, ret(r.x + 14.0, r.y + 6.0, r.w - 28.0 - 56.0, 20.0), Al::Esq);
            k.texto(desc, T_CORPO, false, c.texto3, ret(r.x + 14.0, r.y + 27.0, r.w - 28.0 - 56.0, 18.0), Al::Esq);
        };
        k.cartao("contas-categorias", |k| {
            for (i, (id, titulo, desc, v)) in linhas.iter().enumerate() {
                let r = k.reservar(52.0);
                if i > 0 { divisoria_em(k, r) }
                textos(k, r, &t(titulo), &t(desc));
                if let Some(n) = interr(k, r, *v) { mudou = Some((id, n)) }
            }
            // programas instalados: a linha abre a escolha
            let r = k.reservar(52.0);
            divisoria_em(k, r);
            let sw = ret(r.dir() - 14.0 - 44.0, r.y + 15.0, 44.0, 22.0);
            let em = pac_ligado && k.sobre(r) && !k.sobre(sw);
            if em { k.t.caixa(r.dentro(2.0), c.raio, c.hover) }
            k.texto(&t("Programas instalados"), 14.0, false, c.texto, ret(r.x + 14.0, r.y + 6.0, r.w - 84.0, 20.0), Al::Esq);
            let dw = k.texto(&pac_desc, T_CORPO, false, c.texto3, ret(r.x + 14.0, r.y + 27.0, r.w - 84.0, 18.0), Al::Esq);
            if pac_ligado { k.texto(&format!("· {}", t("Escolher…")), T_CORPO, false, if em { c.realce } else { c.texto2 }, ret(r.x + 14.0 + dw + 6.0, r.y + 27.0, (r.w - 90.0 - dw).max(0.0), 18.0), Al::Esq); }
            if let Some(n) = interr(k, r, pac_ligado) { mudou = Some(("pacotes", n)) } else if pac_ligado && !k.sobre(sw) && k.clicou(r) { abrir = true }
            let r = k.reservar(52.0);
            divisoria_em(k, r);
            textos(k, r, &t("Chaves SSH e de API"), &t("Só com uma senha de backup"));
            if let Some(n) = interr(k, r, segredos) { mudou = Some(("segredos", n)) }
        });
        match mudou {
            Some(("segredos", true)) if !self.b("cripto") => k.confirmar(&t("Ative a criptografia do backup para guardar chaves"), SHIELD),
            Some((id, v)) => self.alternar_categoria(id, v),
            None => {}
        }
        if abrir { self.abrir_pacotes() }
        k.espaco(-4.0);
        let nota = format!("{}{}{}", t("Último backup "), quando(self.st("ultima").as_str().unwrap_or("")), t(". Os logins do navegador não vão para a nuvem; as senhas, só se você ligar isso no Simba Web."));
        k.paragrafo(&nota, T_CORPO, c.texto3);
    }

    fn conectado_pg(&mut self, k: &mut Kit) {
        self.cabecalho(k);
        self.avisos(k);
        let (x0, w0, y0) = (k.x, k.w, k.y);
        let cw = ((w0 - 24.0) / 2.0).floor();
        k.w = cw;
        self.coluna_esquerda(k);
        let y_esq = k.y;
        (k.x, k.y) = (x0 + cw + 24.0, y0);
        self.coluna_direita(k);
        let y_dir = k.y;
        (k.x, k.w, k.y) = (x0, w0, y_esq.max(y_dir));

        k.secao_desc(&t("Backup e conta"), &t("Configurações gerais de sincronização e desconexão."));
        let (auto, fundo, ocupado) = (self.b("auto"), self.st("sincronizar_fundo").as_bool() != Some(false), self.ocupado());
        let mut cmd: Option<[&str; 3]> = None;
        let mut sair = false;
        k.cartao("contas-geral", |k| {
            if let Resposta::Ligou(v) = k.linha(SYNC, &t("Sincronização dinâmica e backup automático"), &t("Assim que um arquivo muda ele vai para a nuvem, e as pastas ficam iguais em todos os seus computadores. As configurações também vão para o backup."), Controle::Interruptor(auto)) {
                cmd = Some(["conta", "auto", if v { "liga" } else { "desliga" }]);
            }
            if let Resposta::Ligou(v) = k.linha(WALLPAPER, &t("Sincronizar papel de parede na hora"), &t("Ao trocar o papel de parede aqui, muda na hora nos seus outros computadores."), Controle::Interruptor(fundo)) {
                cmd = Some(["conta", "fundo", if v { "liga" } else { "desliga" }]);
            }
            let s = t("Sair da conta…");
            let w = largura_botao(k, &s, LOGOUT, false);
            let a = k.linha_area(LOGOUT, &t("Sair da conta"), &t("Para de fazer backup neste computador. Os dados no Drive continuam lá."), w);
            if botao(k, ret_meio(a, w, 34.0), &s, LOGOUT, Tipo::Perigo, !ocupado, false) { sair = true }
        });
        if let Some(c) = cmd { self.acao(&c, None, None, Depois::Nada) }
        if sair { self.modal = Modal::Sair }
    }

    // ── diálogos ────────────────────────────────────────────────────────────
    /// Fundo escuro; clicar fora do cartão ou Esc fecha. Devolve se fechou.
    fn fundo_modal(&mut self, k: &mut Kit, cartao: Ret) -> bool {
        let v = k.vista;
        k.t.caixa(v, 0.0, Cor(0, 0, 0, 166));
        for (i, a) in [(3.0, 0.08), (2.0, 0.14), (1.0, 0.22)] { k.t.borda(ret(cartao.x - i, cartao.y - i, cartao.w + 2.0 * i, cartao.h + 2.0 * i), k.c.raio_grande + i, Cor(0, 0, 0, 255).alfa(a)) }
        k.t.caixa(cartao, k.c.raio_grande, k.c.superficie);
        k.t.borda(cartao, k.c.raio_grande, k.c.linha);
        let fora = k.e.soltou.is_some_and(|p| v.tem(p) && !cartao.tem(p)) && k.m.inicio_aperto.is_some_and(|p| !cartao.tem(p));
        let esc = k.teclas_livres().iter().any(|t| t.sym == Keysym::Escape);
        if fora || esc { k.de_novo = true; return true }
        false
    }

    fn modal_sair(&mut self, k: &mut Kit) {
        let c = k.c;
        let v = k.vista;
        let w = 480.0f32.min(v.w - 48.0);
        let texto = t("O Simba OS vai parar de fazer backup e sincronizar pastas e configurações neste computador.\n\nSeus dados salvos no Google Drive continuarão seguros e intactos. Você pode se reconectar novamente a qualquer momento.");
        let linhas = k.quebrar(&texto, 14.0, w - 48.0).len() as f32;
        let h = 24.0 + 44.0 + 16.0 + linhas * 20.0 + 16.0 + 8.0 + 34.0 + 24.0;
        let r = ret((v.x + (v.w - w) / 2.0).round(), (v.y + (v.h - h) / 2.0).max(v.y + 8.0).round(), w, h);
        if self.fundo_modal(k, r) { self.fechar_modal(k); return }
        let (x, mut y) = (r.x + 24.0, r.y + 24.0);
        let q = ret(x, y, 44.0, 44.0);
        k.t.caixa(q, 22.0, c.perigo.alfa(0.15));
        k.glifo(LOGOUT, 22.0, c.perigo, q);
        k.texto(&t("Sair da conta Google?"), 18.0, true, c.texto, ret(x + 58.0, y + 1.0, w - 106.0, 24.0), Al::Esq);
        let email = self.st("email").as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| t("Simba Conta"));
        k.texto(&email, T_CORPO, false, c.texto3, ret(x + 58.0, y + 25.0, w - 106.0, 18.0), Al::Esq);
        y += 44.0 + 16.0;
        for (i, s) in k.quebrar(&texto, 14.0, w - 48.0).iter().enumerate() { k.texto(s, 14.0, false, c.texto2, ret(x, y + i as f32 * 20.0, w - 48.0, 20.0), Al::Esq); }
        y += linhas * 20.0 + 24.0;
        let (s1, s2) = (t("Cancelar"), t("Sair da conta"));
        let (w1, w2) = (largura_botao(k, &s1, '\0', false), largura_botao(k, &s2, LOGOUT, false));
        let fim = r.dir() - 24.0;
        if botao(k, ret(fim - w2 - 10.0 - w1, y, w1, 34.0), &s1, '\0', Tipo::Fantasma, true, false) { self.fechar_modal(k) }
        if botao(k, ret(fim - w2, y, w2, 34.0), &s2, LOGOUT, Tipo::Perigo, true, false) {
            self.fechar_modal(k);
            self.acao(&["conta", "sair"], Some(("Você saiu da conta", LOGOUT)), Some(("Você saiu da conta", LOGOUT)), Depois::Saiu);
        }
    }

    /// Devolve quanto a lista pode rolar.
    fn modal_pacotes(&mut self, k: &mut Kit, rolo: f32) -> f32 {
        let c = k.c;
        let v = k.vista;
        let (w, h) = (680.0f32.min(v.w - 40.0), 620.0f32.min(v.h - 40.0));
        let r = ret((v.x + (v.w - w) / 2.0).round(), (v.y + (v.h - h) / 2.0).round(), w, h);
        if self.fundo_modal(k, r) { self.fechar_modal(k); return 0.0 }
        let (x, iw, mut y) = (r.x + 20.0, w - 40.0, r.y + 20.0);
        // cabeçalho
        let q = ret(x, y, 38.0, 38.0);
        k.t.caixa(q, 19.0, c.realce.alfa(0.15));
        k.glifo(APPLICATION, 20.0, c.realce, q);
        k.texto(&t("Programas em backup"), 17.0, true, c.texto, ret(x + 50.0, y - 1.0, iw - 90.0, 22.0), Al::Esq);
        k.texto(&t("Defina se quer guardar todos os programas ou escolher manualmente."), T_CORPO, false, c.texto3, ret(x + 50.0, y + 21.0, iw - 90.0, 18.0), Al::Esq);
        if botao(k, ret(x + iw - 28.0, y + 5.0, 28.0, 28.0), "", CLOSE, Tipo::Fantasma, true, true) { self.fechar_modal(k); return 0.0 }
        y += 38.0 + 12.0;
        let ops = [format!("{} ({})", t("Todos os programas"), self.lista.len()), t("Escolher quais programas")];
        let refs: Vec<&str> = ops.iter().map(String::as_str).collect();
        if let Some(n) = k.segmentado_em(ret(x, y, iw, 36.0), &refs, if self.todos { 0 } else { 1 }) { self.todos = n == 0 }
        y += 36.0 + 12.0;
        let rodape = r.baixo() - 20.0 - 34.0;
        let baixo = rodape - 12.0;
        let mut maxl = 0.0;
        if self.todos {
            let p = ret(x, y, iw, baixo - y);
            k.t.caixa(p, c.raio, c.superficie_alta);
            k.t.borda(p, c.raio, c.linha);
            let texto = t("O Simba OS faz o backup da lista completa de pacotes nativos (pacman), pacotes AUR e Flatpaks instalados nesta máquina. Em uma nova máquina ou após formatar, todos serão reinstalados automaticamente.");
            let tw = 460.0f32.min(iw - 48.0);
            let n = k.quebrar(&texto, T_CORPO, tw).len() as f32;
            let alto = 52.0 + 12.0 + 22.0 + 12.0 + n * 19.0;
            let mut cy = p.y + (p.h - alto) / 2.0;
            let cx = p.x + p.w / 2.0;
            let b = ret(cx - 26.0, cy, 52.0, 52.0);
            k.t.caixa(b, 26.0, COR_OK.alfa(0.15));
            k.glifo(CHECK_CIRCLE, 28.0, COR_OK, b);
            cy += 64.0;
            k.texto(&t("Backup completo de programas"), 16.0, true, c.texto, ret(p.x, cy, p.w, 22.0), Al::Meio);
            cy += 34.0;
            centrado(k, &texto, T_CORPO, c.texto2, cx, cy, tw);
        } else {
            // busca e ações rápidas
            let (m, dm) = (t("Marcar todos"), t("Desmarcar todos"));
            let (w1, w2) = (largura_botao(k, &m, '\0', true), largura_botao(k, &dm, '\0', true));
            let campo = ret(x, y, iw - w1 - w2 - 20.0, 34.0);
            let mut busca = std::mem::take(&mut self.busca);
            k.campo_com("contas-busca", campo, &mut busca, &t("Buscar programa por nome ou pacote…"), false, MAGNIFY);
            self.busca = busca;
            if botao(k, ret(campo.dir() + 10.0, y + 3.0, w1, 28.0), &m, '\0', Tipo::Fantasma, true, true) { self.marcados = self.lista.iter().map(|p| p.id.clone()).collect() }
            if botao(k, ret(campo.dir() + 20.0 + w1, y + 3.0, w2, 28.0), &dm, '\0', Tipo::Fantasma, true, true) { self.marcados.clear() }
            y += 34.0 + 12.0;
            let b = self.busca.trim().to_lowercase();
            let filtrados: Vec<usize> = (0..self.lista.len()).filter(|&i| b.is_empty() || self.lista[i].busca.contains(&b)).collect();
            let sel = self.lista.iter().filter(|p| self.marcados.contains(&p.id)).count();
            k.texto(&format!("{sel} {} {} {}", t("de"), self.lista.len(), t("programas selecionados para backup")), T_LEGENDA + 1.0, false, c.texto2, ret(x, y, iw * 0.7, 16.0), Al::Esq);
            if !b.is_empty() { k.texto(&format!("{} {}", filtrados.len(), t("encontrados")), T_LEGENDA + 1.0, false, c.texto3, ret(x, y, iw, 16.0), Al::Dir); }
            y += 16.0 + 12.0;
            // a lista
            let p = ret(x, y, iw, baixo - y);
            k.t.caixa(p, c.raio, c.superficie_alta);
            k.t.borda(p, c.raio, c.linha);
            let dentro = p.dentro(4.0);
            maxl = (filtrados.len() as f32 * 50.0 - 2.0 - dentro.h).max(0.0);
            let rolo = rolo.min(maxl).round();
            if self.pac.rodando() { k.texto(&t("Carregando…"), T_CORPO, false, c.texto3, p, Al::Meio); }
            let corte = k.t.corte;
            k.t.corte = Some(corte.map_or(dentro, |x| x.cruza(&dentro)));
            let lw = dentro.w - if maxl > 0.0 { 12.0 } else { 0.0 };
            let primeiro = ((rolo / 50.0).floor() as usize).min(filtrados.len());
            let mut alternar = None;
            for (n, &i) in filtrados.iter().enumerate().skip(primeiro) {
                let lr = ret(dentro.x, dentro.y + n as f32 * 50.0 - rolo, lw, 48.0);
                if lr.y > dentro.baixo() { break }
                let pk = &self.lista[i];
                let marcado = self.marcados.contains(&pk.id);
                let vis = lr.cruza(&dentro);
                let em = vis.h > 0.0 && k.sobre(vis);
                k.t.caixa(lr, c.raio_pequeno, if em { c.hover } else if marcado { c.realce.alfa(0.08) } else { Cor(0, 0, 0, 0) });
                let cb = ret(lr.x + 10.0, lr.y + 14.0, 20.0, 20.0);
                if marcado { k.t.caixa(cb, 4.0, c.realce); k.t.simbolo(CHECK, 14.0, c.sobre_realce, cb) } else { k.t.borda(cb, 4.0, if em { c.texto } else { c.texto3 }) }
                // selo do tipo
                let (selo, fundo, cor) = match pk.tipo.as_str() {
                    "aur" => ("AUR".to_string(), Cor(229, 153, 51, 41), Cor(0xe5, 0x98, 0x66, 255)),
                    "flatpak" => ("Flatpak".to_string(), Cor(51, 178, 204, 41), Cor(0x5d, 0xad, 0xe2, 255)),
                    _ => (t("Nativo"), BRANCO.alfa(0.08), c.texto2),
                };
                let sw = k.largura(&selo, T_LEGENDA, false) + 8.0;
                let sr = ret(lr.dir() - 10.0 - sw, lr.y + 15.0, sw, 18.0);
                k.t.caixa(sr, 4.0, fundo);
                k.t.texto(&selo, T_LEGENDA, false, cor, sr, Al::Meio);
                let tx = cb.dir() + 12.0;
                let tw = sr.x - 12.0 - tx;
                let nome = if pk.nome.is_empty() { &pk.id } else { &pk.nome };
                let nw = k.largura(nome, T_CORPO, true).min(tw);
                k.t.texto(nome, T_CORPO, true, c.texto, ret(tx, lr.y + 6.0, nw, 18.0), Al::Esq);
                if *nome != pk.id && tw - nw > 30.0 { k.t.texto(&format!("({})", pk.id), T_LEGENDA + 1.0, false, c.texto3, ret(tx + nw + 8.0, lr.y + 6.0, tw - nw - 8.0, 18.0), Al::Esq); }
                k.t.texto(&pk.desc, T_LEGENDA + 1.0, false, c.texto3, ret(tx, lr.y + 25.0, tw, 17.0), Al::Esq);
                if vis.h > 0.0 && k.clicou(vis) { alternar = Some(pk.id.clone()) }
            }
            k.t.corte = corte;
            if let Some(id) = alternar { if !self.marcados.remove(&id) { self.marcados.insert(id); } }
            if maxl > 0.0 {
                let a = (dentro.h * dentro.h / (dentro.h + maxl)).max(30.0);
                k.t.caixa(ret(dentro.dir() - 6.0, dentro.y + (dentro.h - a) * (rolo / maxl), 4.0, a), 2.0, c.texto3.alfa(0.4));
            }
        }
        // rodapé
        let (s1, s2) = (t("Cancelar"), if self.salvando { t("Salvando…") } else { t("Salvar escolhas") });
        let (w1, w2) = (largura_botao(k, &s1, '\0', false), largura_botao(k, &s2, CHECK, false));
        let fim = r.dir() - 20.0;
        if botao(k, ret(fim - w2 - 10.0 - w1, rodape, w1, 34.0), &s1, '\0', Tipo::Fantasma, !self.salvando, false) { self.fechar_modal(k); return 0.0 }
        if botao(k, ret(fim - w2, rodape, w2, 34.0), &s2, CHECK, Tipo::Primario, !self.salvando && !self.pac.rodando(), false) { self.salvar_pacotes() }
        maxl
    }
}

impl Pagina for Contas {
    fn subtitulo(&self) -> String { t("Entre com o Google para guardar suas pastas e configurações no Drive e trazer tudo de volta numa máquina formatada.") }
    fn desenhar(&mut self, k: &mut Kit) {
        self.receber(k);
        // diálogo aberto: a página fica parada onde estava e a rolagem da janela vira a rolagem da lista
        let y_ini = k.y;
        let aberto = self.modal != Modal::Nada;
        let mut rolo = 0.0;
        let mut fechando = None;
        let entrada = k.e;
        if aberto {
            let cg = self.cong.get_or_insert((y_ini, y_ini));
            if y_ini > cg.1 { cg.1 = y_ini }
            rolo = cg.1 - y_ini;
            k.y = cg.0;
            k.e = &VAZIA;
        } else if let Some((py, _)) = self.cong {
            // acabou de fechar: devolve a rolagem da janela para onde estava
            if py - y_ini > 0.5 { k.y = py; fechando = Some(py - y_ini) } else { self.cong = None }
        }

        if self.conectado() { self.conectado_pg(k) } else { self.desconectado(k) }

        k.e = entrada;
        if aberto {
            let maxl = match self.modal { Modal::Pacotes => self.modal_pacotes(k, rolo), _ => { self.modal_sair(k); 0.0 } };
            k.y = k.vista.baixo() - 40.0 + maxl - rolo;
        } else if let Some(d) = fechando {
            k.y = k.vista.baixo() - 40.0 - d;
        }
    }
}
