//! Menu do sistema (Super+Esc, Ctrl+Alt+Del, botão direito no Iniciar): os itens de sempre do
//! `simba-menu.jsonc` (mais as extensões do usuário), busca, condições `when`/`checked` e o modo de
//! escolha que os scripts usam (`simba-menu-select`, `simba-menu-input`).

use crate::{apps::Apps, dados::{self, t}, tela::*, ui::*, Msg};
use serde_json::{Map, Value};
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::{collections::HashMap, path::PathBuf, sync::Mutex};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tipo { Acao, Link, Menu, App }
#[derive(Clone, Debug)]
pub struct Item {
    pub id: String, pub pai: String, pub tipo: Tipo, pub icone: String, pub rotulo: String, pub titulo: String, pub alvo: String,
    pub descricao: String, pub acao: String, pub provedor: String, pub apelidos: Vec<String>, pub quando: String, pub marcado: String,
    pub ordem: usize, pub app: String, de: String,
}
/// Uma linha na tela.
pub struct Linha { pub i: Option<usize>, pub icone: String, pub rotulo: String, pub detalhe: String, pub tipo: Tipo, pub divisor: bool }
#[derive(Clone, Copy, PartialEq)]
pub enum Modo { Menu, Escolher, Digitar }
/// O que fazer depois de escolher.
pub enum Fazer { Nada, Rodar(String), App(String), Fechar }

pub struct Sistema {
    pub itens: Vec<Item>, indice: HashMap<String, usize>, pub ativo: String, pilha: Vec<String>, pub texto: String, pub sel: usize, pub rolo: f32, ver: bool,
    pub modo: Modo, prompt: String, opcoes: Vec<String>, largura: f32, altura: f32, pedido: Option<(PathBuf, PathBuf)>,
    pub linhas: Vec<Linha>, carregados: Vec<String>, topo: Option<f32>, mouse: Option<(f32, f32)>, tx: Option<Sender<Msg>>, cores: Option<Cores>,
}

// ── leitura dos arquivos ────────────────────────────────────────────────────
fn sem_comentarios(s: &str) -> String {
    let s: String = s.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
    // vírgula antes de } ou ]
    let (b, mut r) = (s.as_bytes(), String::with_capacity(s.len()));
    let (mut i, mut aspas) = (0, false);
    while i < b.len() {
        let c = b[i];
        if aspas { if c == b'\\' && i + 1 < b.len() { r.push_str(&s[i..i + 2]); i += 2; continue } if c == b'"' { aspas = false } }
        else if c == b'"' { aspas = true }
        else if c == b',' && s[i + 1..].trim_start().starts_with(['}', ']']) { i += 1; continue }
        let n = s[i..].chars().next().map_or(1, char::len_utf8);
        r.push_str(&s[i..i + n]);
        i += n;
    }
    r
}
pub fn ler_jsonc(s: &str) -> Vec<(String, Map<String, Value>)> {
    let v: Value = serde_json::from_str(&sem_comentarios(s)).unwrap_or(Value::Null);
    let v = if v["items"].is_object() { &v["items"] } else { &v };
    v.as_object().into_iter().flatten().filter_map(|(k, x)| Some((k.clone(), x.as_object()?.clone()))).collect()
}
fn arquivos() -> [PathBuf; 2] {
    let base = std::env::var_os("SIMBA_PATH").map(PathBuf::from).unwrap_or("/usr/share/simba".into());
    [base.join("default/simba/simba-menu.jsonc"), dados::config().join("simba/extensions/simba-menu.jsonc")]
}
/// Junta as fontes (a do usuário por cima, campo a campo) e monta os itens.
pub fn montar(fontes: &[Vec<(String, Map<String, Value>)>]) -> Vec<Item> {
    let mut l: Vec<(String, Map<String, Value>)> = vec![];
    for f in fontes { for (id, m) in f {
        match l.iter_mut().find(|x| x.0 == *id) { Some(x) => x.1.extend(m.clone()), None => l.push((id.clone(), m.clone())) }
    } }
    if !l.iter().any(|x| x.0 == "root") { l.insert(0, ("root".into(), Map::new())) }
    l.into_iter().enumerate().map(|(ordem, (id, m))| {
        let s = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let pai = match m.get("parent").and_then(Value::as_str) { Some(p) => p.into(), None if id == "root" => String::new(), None => id.rsplit_once('.').map_or("root".into(), |p| p.0.into()) };
        let apelidos = match m.get("aliases") { Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().filter(|x| !x.is_empty()).map(String::from)).collect(), Some(Value::String(a)) if !a.is_empty() => vec![a.clone()], _ => vec![] };
        let tipo = if !s("action").is_empty() { Tipo::Acao } else if !s("target").is_empty() { Tipo::Link } else { Tipo::Menu };
        let rotulo = if s("label").is_empty() { if id == "root" { "Ir".into() } else { id.clone() } } else { s("label") };
        Item { pai, tipo, icone: s("icon"), rotulo, titulo: s("title"), alvo: s("target"), descricao: s("description"), acao: s("action"), provedor: s("provider"),
            apelidos, quando: s("when"), marcado: s("checked"), ordem, app: String::new(), de: String::new(), id }
    }).collect()
}

// ── condições (when / checked) ──────────────────────────────────────────────
/// Últimas respostas: (when, checked). O menu abre com elas e se corrige quando chegam as novas.
static GUARDAS: Mutex<Option<(HashMap<String, bool>, HashMap<String, bool>)>> = Mutex::new(None);
const LEITORES: [&str; 5] = ["simba-default-agent", "simba-default-browser", "simba-default-editor", "simba-default-terminal", "simba-dns"];
const AJUDANTES: &str = r#"declare -A __simba_pkgs=()
mapfile -t __simba_pkg_names < <({ pacman -Qq; LC_ALL=C pacman -Qi | awk '/^[A-Za-z]/ { provides = ($0 ~ /^Provides/); sub(/^[^:]*: /, "") } provides && $0 != "None" { n = split($0, p, " "); for (i = 1; i <= n; i++) { sub(/[<>=].*/, "", p[i]); print p[i] } }'; } 2>/dev/null)
for __simba_pkg in "${__simba_pkg_names[@]}"; do __simba_pkgs[$__simba_pkg]=1; done
__simba_pkg_has() { [[ -n ${__simba_pkgs[$1]-} ]] && return 0; [[ $1 == *[\<\>=]* ]] && { pacman -Q "$1" &>/dev/null; return; }; return 1; }
simba-pkg-present() { local p; for p in "$@"; do __simba_pkg_has "$p" || return 1; done; return 0; }
simba-pkg-missing() { local p; for p in "$@"; do __simba_pkg_has "$p" || return 0; done; return 1; }
simba-cmd-present() { local c; for c in "$@"; do command -v "$c" &>/dev/null || return 1; done; return 0; }
simba-cmd-missing() { local c; for c in "$@"; do command -v "$c" &>/dev/null || return 0; done; return 1; }
"#;
/// Um só bash para todas as condições; cada linha responde `id:w|c:0|1`.
pub fn script(itens: &[Item]) -> String {
    let mut g = String::new();
    let trocar = |e: &str| LEITORES.iter().enumerate().fold(e.to_string(), |e, (i, l)| e.replace(&format!("$({l})"), &format!("${{__simba_read_{i}}}")));
    for x in itens {
        for (k, e) in [("w", &x.quando), ("c", &x.marcado)] {
            if !e.is_empty() { g += &format!("if {{ {}; }} >/dev/null 2>&1; then echo {}:{k}:1; else echo {}:{k}:0; fi\n", trocar(e), x.id, x.id) }
        }
    }
    if g.is_empty() { return g }
    let mut p = AJUDANTES.to_string();
    for (i, l) in LEITORES.iter().enumerate() { if g.contains(&format!("${{__simba_read_{i}}}")) { p += &format!("__simba_read_{i}=$({l} 2>/dev/null) || :\n") } }
    p + &g
}
pub fn ler_guardas(saida: &str) -> (HashMap<String, bool>, HashMap<String, bool>) {
    let (mut w, mut c) = (HashMap::new(), HashMap::new());
    for l in saida.lines() {
        let Some((resto, v)) = l.trim().rsplit_once(':') else { continue };
        let Some((id, k)) = resto.rsplit_once(':') else { continue };
        match k { "w" => w.insert(id.into(), v == "1"), "c" => c.insert(id.into(), v == "1"), _ => None };
    }
    (w, c)
}
fn bash(script: &str) -> Option<String> {
    let o = std::process::Command::new("bash").args(["-lc", script]).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}

// ── provedores (fontes, perfis de energia) ──────────────────────────────────
fn provedor(nome: &str) -> Option<(&'static str, &'static str, &'static str)> {
    match nome {
        "fonts" => Some(("current=$(simba-font-current 2>/dev/null); simba-font-list 2>/dev/null | while read -r f; do [[ -z $f ]] && continue; printf '%s\\t%s\\t%s\\n' \"$f\" \"$f\" \"$current\"; done", "", "simba-font-set")),
        "power-profiles" => Some(("current=$(powerprofilesctl get 2>/dev/null); simba-powerprofiles-list 2>/dev/null | while read -r p; do [[ -z $p ]] && continue; printf '%s\\t%s\\t%s\\n' \"$p\" \"$p\" \"$current\"; done", "\u{F040B}", "simba-powerprofiles-set autodetect")),
        _ => None,
    }
}
fn aspas(s: &str) -> String { format!("'{}'", s.replace('\'', "'\\''")) }
fn slug(s: &str) -> String {
    let r: String = s.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let r = r.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if r.is_empty() { "item".into() } else { r }
}

// ── busca ───────────────────────────────────────────────────────────────────
fn palavras(s: &str) -> String { s.replace(['.', '_', '-'], " ") }
fn nome_busca(x: &Item) -> String {
    let folha = x.id.rsplit('.').next().unwrap_or(&x.id);
    format!("{} {} {}", x.rotulo, palavras(folha), x.apelidos.iter().map(|a| palavras(a)).collect::<Vec<_>>().join(" ")).to_lowercase()
}
fn palavra_em(t: &str, texto: &str) -> bool { texto.split_whitespace().any(|w| w == t) }
fn casa(x: &Item, q: &str) -> bool {
    let (n, d) = (nome_busca(x), x.descricao.to_lowercase());
    q.to_lowercase().split_whitespace().all(|t| n.contains(t) || palavra_em(t, &d))
}

impl Sistema {
    fn vazio(tx: Option<Sender<Msg>>) -> Sistema {
        Sistema { itens: vec![], indice: HashMap::new(), ativo: "root".into(), pilha: vec![], texto: String::new(), sel: 0, rolo: 0.0, ver: true, modo: Modo::Menu,
            prompt: String::new(), opcoes: vec![], largura: 300.0, altura: 0.0, pedido: None, linhas: vec![], carregados: vec![], topo: None, mouse: None, tx, cores: None }
    }
    /// Menu com os itens dos arquivos e os apps; `apps` vazio nos testes.
    pub fn menu(itens: Vec<Item>, apps: Option<&Apps>, tx: Option<Sender<Msg>>) -> Sistema {
        let mut s = Sistema::vazio(tx);
        s.itens = itens;
        if let Some(a) = apps {
            if s.itens.iter().any(|x| x.id == "apps") {
                for app in &a.lista {
                    let n = s.itens.len();
                    s.itens.push(Item { id: format!("apps.{}", app.id), pai: "apps".into(), tipo: Tipo::App, icone: app.icone.clone(), rotulo: app.nome.clone(), titulo: String::new(), alvo: String::new(),
                        descricao: String::new(), acao: String::new(), provedor: String::new(), apelidos: app.extra.split([';', ' ']).filter(|p| !p.is_empty()).map(String::from).collect(),
                        quando: String::new(), marcado: String::new(), ordem: n, app: app.id.clone(), de: String::new() });
                }
            }
        }
        s.reindexar();
        s
    }
    pub fn ler(apps: &Apps, tx: Sender<Msg>) -> Sistema {
        let f: Vec<_> = arquivos().iter().map(|p| ler_jsonc(&std::fs::read_to_string(p).unwrap_or_default())).collect();
        let s = Sistema::menu(montar(&f), Some(apps), Some(tx.clone()));
        let sc = script(&s.itens);
        if !sc.is_empty() {
            std::thread::spawn(move || if let Some(o) = bash(&sc) { *GUARDAS.lock().unwrap() = Some(ler_guardas(&o)); let _ = tx.send(Msg::Pedido("sistema-guardas".into())); });
        }
        s
    }
    /// Pedido de um script: escolher entre opções ou digitar um texto; a resposta vai para os arquivos dele.
    pub fn escolha(p: &Value) -> Sistema {
        let mut s = Sistema::vazio(None);
        let s_ = |k: &str| p[k].as_str().unwrap_or("").to_string();
        s.modo = if s_("mode") == "input" { Modo::Digitar } else { Modo::Escolher };
        s.prompt = if s_("prompt").is_empty() { t(if s.modo == Modo::Digitar { "Digite" } else { "Selecione" }) } else { s_("prompt") };
        s.opcoes = p["options"].as_array().into_iter().flatten().map(|v| v.as_str().map_or_else(|| v.to_string(), String::from)).collect();
        s.largura = p["width"].as_f64().unwrap_or(300.0).max(1.0) as f32;
        s.altura = p["maxHeight"].as_f64().unwrap_or(0.0).max(0.0) as f32;
        let (a, b) = (s_("selectionFile"), s_("doneFile"));
        if !b.is_empty() { s.pedido = Some((a.into(), b.into())) }
        s.refazer();
        s
    }
    fn reindexar(&mut self) { self.indice = self.itens.iter().enumerate().map(|(i, x)| (x.id.clone(), i)).collect() }
    pub fn item(&self, id: &str) -> Option<&Item> { self.indice.get(id).map(|&i| &self.itens[i]) }

    /// Nome ou apelido → id; um id que não existe volta como veio.
    pub fn rota(&self, r: &str) -> String {
        let r = r.to_lowercase().replace('_', "-");
        if r.is_empty() || r == "go" || r == "menu" { return "root".into() }
        if self.item(&r).is_some() { return r }
        self.itens.iter().find(|x| x.tipo != Tipo::App && x.apelidos.iter().any(|a| a.to_lowercase().replace('_', "-") == r)).map_or(r, |x| x.id.clone())
    }
    /// Abre num submenu; se a rota for uma ação, devolve-a para rodar sem abrir nada.
    pub fn ir(&mut self, rota: &str) -> Option<String> {
        let id = self.rota(rota);
        let x = self.item(&id).cloned();
        match x {
            Some(x) if x.tipo == Tipo::Acao => return Some(x.acao),
            Some(x) if x.tipo == Tipo::Link => self.entrar(&x.alvo.clone(), false),
            _ => self.entrar(&id, false),
        }
        None
    }
    fn guardas() -> (HashMap<String, bool>, HashMap<String, bool>) { GUARDAS.lock().unwrap().clone().unwrap_or_default() }
    fn visivel(&self, x: &Item, w: &HashMap<String, bool>, fundo: usize) -> bool {
        if !x.quando.is_empty() && w.get(&x.id) == Some(&false) { return false }
        if !matches!(x.tipo, Tipo::Menu | Tipo::Link) || !x.provedor.is_empty() { return true }
        if fundo >= 32 { return false }
        let alvo = if x.tipo == Tipo::Link { &x.alvo } else { &x.id };
        self.itens.iter().any(|f| f.pai == *alvo && self.visivel(f, w, fundo + 1))
    }
    fn caminho(&self, id: &str) -> String {
        let mut l = vec![];
        let mut c = self.item(id);
        while let Some(x) = c.filter(|x| x.id != "root" && l.len() < 32) { l.insert(0, x.rotulo.clone()); c = self.item(&x.pai) }
        l.join(" › ")
    }
    fn descende(&self, id: &str, de: &str) -> bool {
        if de == "root" { return id != "root" }
        let (mut c, mut n) = (self.item(id), 0);
        while let Some(x) = c.filter(|_| n < 32) { if x.pai == de { return true } c = self.item(&x.pai); n += 1 }
        false
    }
    fn fundo(&self, id: &str) -> usize { self.caminho(id).matches(" › ").count() }
    fn nota(&self, x: &Item, q: &str) -> i64 {
        let (q, r) = (q.to_lowercase(), x.rotulo.to_lowercase());
        let mut s = if r == q { if x.pai == "root" { 2 } else { 0 } }
            else if x.tipo == Tipo::App && r.split_whitespace().any(|w| w == q) { 0 }
            else if r.starts_with(&q) { 10 } else if r.contains(&q) { 30 } else if nome_busca(x).contains(&q) { 40 }
            else if q.split_whitespace().all(|t| palavra_em(t, &x.descricao.to_lowercase())) { 60 } else { 80 };
        if matches!(x.tipo, Tipo::Menu | Tipo::Link) { s -= 2 }
        if x.tipo == Tipo::App { s -= 5 }
        s * 1000 + self.fundo(&x.id) as i64 * 25 + x.ordem as i64
    }
    fn rotulo(&self, x: &Item, c: &HashMap<String, bool>) -> String { if !x.marcado.is_empty() && c.get(&x.id) == Some(&true) { format!("{} ✓", x.rotulo) } else { x.rotulo.clone() } }
    fn linha(&self, i: usize, detalhe: String, c: &HashMap<String, bool>) -> Linha {
        let x = &self.itens[i];
        Linha { i: Some(i), icone: x.icone.clone(), rotulo: self.rotulo(x, c), detalhe, tipo: x.tipo, divisor: false }
    }
    /// Recalcula as linhas visíveis (submenu atual, busca ou opções do script).
    pub fn refazer(&mut self) {
        let q = self.texto.trim().to_string();
        self.linhas = match self.modo {
            Modo::Digitar => vec![],
            Modo::Escolher => {
                let q = q.to_lowercase();
                self.opcoes.iter().filter_map(|o| {
                    let mut p: Vec<&str> = o.split('\t').collect();
                    let icone = if p.len() > 1 { p.remove(0).to_string() } else { String::new() };
                    let rotulo = p.first().copied().unwrap_or("").to_string();
                    let detalhe = p.get(1..).map(|d| d.join("\t")).unwrap_or_default();
                    (q.is_empty() || rotulo.to_lowercase().contains(&q) || detalhe.to_lowercase().contains(&q))
                        .then_some(Linha { i: None, icone, rotulo, detalhe, tipo: Tipo::Acao, divisor: false })
                }).collect()
            }
            Modo::Menu => {
                let (w, c) = Sistema::guardas();
                if self.item(&self.ativo).is_none() { self.ativo = "root".into() }
                let a = self.ativo.clone();
                if q.is_empty() {
                    let mut l: Vec<usize> = (0..self.itens.len()).filter(|&i| self.itens[i].pai == a && self.visivel(&self.itens[i], &w, 0)).collect();
                    if a == "apps" { l.sort_by_key(|&i| (self.itens[i].rotulo.to_lowercase(), self.itens[i].id.clone())) }
                    l.into_iter().map(|i| self.linha(i, self.itens[i].descricao.clone(), &c)).collect()
                } else {
                    let mut l: Vec<(bool, i64, String, usize)> = (0..self.itens.len()).filter(|&i| {
                        let x = &self.itens[i];
                        x.id != "root" && self.descende(&x.id, &a) && self.visivel(x, &w, 0) && casa(x, &q)
                    }).map(|i| (self.itens[i].pai != a, self.nota(&self.itens[i], &q), self.caminho(&self.itens[i].id), i)).collect();
                    l.sort();
                    let divide = l.first().is_some_and(|x| !x.0) && l.last().is_some_and(|x| x.0);
                    let mut r: Vec<Linha> = l.iter().map(|x| { let p = &self.itens[x.3].pai; self.linha(x.3, if p == "root" { String::new() } else { self.caminho(p) }, &c) }).collect();
                    if divide { if let Some(k) = l.iter().position(|x| x.0) { r[k].divisor = true } }
                    r
                }
            }
        };
        self.sel = self.sel.min(self.linhas.len().saturating_sub(1));
        self.ver = true;
    }
    fn entrar(&mut self, id: &str, guardar: bool) {
        let id = if self.item(id).is_some() { id.to_string() } else { "root".into() };
        if guardar && id != self.ativo { self.pilha.push(self.ativo.clone()) }
        self.ativo = id;
        (self.texto, self.sel, self.rolo) = (String::new(), 0, 0.0);
        self.refazer();
        let volatil = self.item(&self.ativo).is_some_and(|x| x.provedor == "fonts");
        if volatil { let a = self.ativo.clone(); self.carregados.retain(|x| *x != a) }
        self.carregar(&self.ativo.clone());
    }
    /// Roda o provedor do submenu (uma vez; fontes toda vez que entra).
    fn carregar(&mut self, id: &str) {
        let Some(x) = self.item(id) else { return };
        let Some((sc, _, _)) = provedor(&x.provedor) else { return };
        if self.carregados.iter().any(|c| c == id) { return }
        self.carregados.push(id.into());
        let (Some(tx), id) = (self.tx.clone(), id.to_string()) else { return };
        std::thread::spawn(move || { let o = bash(sc).unwrap_or_default(); let _ = tx.send(Msg::Pedido(format!("sistema-linhas\t{id}\t{o}"))); });
    }
    /// Linhas de um provedor: `rótulo<TAB>valor<TAB>atual`.
    pub fn juntar(&mut self, menu: &str, saida: &str) {
        let Some((_, icone, cmd)) = self.item(menu).and_then(|x| provedor(&x.provedor)) else { return };
        self.itens.retain(|x| x.de != menu);
        let mut vistos: Vec<String> = vec![];
        for l in saida.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let p: Vec<&str> = l.split('\t').collect();
            let rotulo = p[0];
            let valor = p.get(1).filter(|v| !v.is_empty()).copied().unwrap_or(rotulo);
            let atual = p.get(2).copied().unwrap_or("");
            if rotulo.is_empty() { continue }
            let mut id = format!("{menu}.{}", slug(valor));
            while vistos.contains(&id) { id.push('-') }
            vistos.push(id.clone());
            let n = self.itens.len();
            self.itens.push(Item { id, pai: menu.into(), tipo: Tipo::Acao, icone: if valor == atual { "✓".into() } else { icone.into() }, rotulo: rotulo.into(), titulo: String::new(), alvo: String::new(),
                descricao: String::new(), acao: format!("{cmd} {}", aspas(valor)), provedor: String::new(), apelidos: vec![], quando: String::new(), marcado: String::new(), ordem: n, app: String::new(), de: menu.into() });
        }
        self.reindexar();
        self.refazer();
    }
    pub fn novo_texto(&mut self) {
        (self.sel, self.rolo) = (0, 0.0);
        if self.modo == Modo::Menu && !self.texto.trim().is_empty() {
            let l: Vec<String> = self.itens.iter().filter(|x| !x.provedor.is_empty() && (self.ativo == "root" || x.id == self.ativo || self.descende(&x.id, &self.ativo))).map(|x| x.id.clone()).collect();
            for id in l { self.carregar(&id) }
        }
        self.refazer();
    }
    pub fn voltar(&mut self) -> bool {
        if self.modo != Modo::Menu || self.ativo == "root" { return false }
        let p = self.pilha.pop().unwrap_or_else(|| self.item(&self.ativo).map(|x| x.pai.clone()).filter(|p| !p.is_empty()).unwrap_or("root".into()));
        self.entrar(&p, false);
        true
    }
    pub fn andar(&mut self, n: i64) { self.sel = (self.sel as i64 + n).clamp(0, self.linhas.len().max(1) as i64 - 1) as usize; self.ver = true }
    /// Escolheu a linha `n` (ou Enter no modo de digitar).
    pub fn ativar(&mut self, n: usize) -> Fazer {
        match self.modo {
            Modo::Digitar => { let t = self.texto.clone(); self.concluir(Some(&t)); Fazer::Fechar }
            Modo::Escolher => {
                let Some(l) = self.linhas.get(n) else { return Fazer::Nada };
                let v = if l.detalhe.is_empty() { l.rotulo.clone() } else { format!("{}\t{}", l.rotulo, l.detalhe) };
                self.concluir(Some(&v));
                Fazer::Fechar
            }
            Modo::Menu => {
                let Some(x) = self.linhas.get(n).and_then(|l| l.i).map(|i| self.itens[i].clone()) else { return Fazer::Nada };
                match x.tipo {
                    Tipo::Menu => { self.entrar(&x.id, true); Fazer::Nada }
                    Tipo::Link => { self.entrar(&x.alvo, true); Fazer::Nada }
                    Tipo::App => Fazer::App(x.app),
                    Tipo::Acao => Fazer::Rodar(x.acao),
                }
            }
        }
    }
    /// Responde ao script que pediu (nada = cancelou). Fechar sem escolher também responde.
    fn concluir(&mut self, v: Option<&str>) {
        let Some((s, d)) = self.pedido.take() else { return };
        if let Some(v) = v { let _ = std::fs::write(s, format!("{v}\n")); }
        let _ = std::fs::write(d, "");
    }
    fn cabecalho(&self) -> String {
        match self.modo {
            Modo::Menu => self.item(&self.ativo).map_or("Ir".into(), |x| if x.titulo.is_empty() { x.rotulo.clone() } else { x.titulo.clone() }),
            _ => self.prompt.clone(),
        }
    }
    fn largura_cartao(&self) -> f32 {
        if self.modo != Modo::Menu { self.largura } else if self.ativo == "trigger.capture.screenrecord" || self.ativo == "style.font" { 520.0 } else { 300.0 }
    }
}
impl Drop for Sistema { fn drop(&mut self) { self.concluir(None) } }

// ── desenho ─────────────────────────────────────────────────────────────────
#[derive(Clone, Copy)]
pub struct Cores { fundo: Cor, texto: Cor, borda: Cor, veu: Cor, sel: Cor, sel_texto: Cor }
/// Seção [menu] do shell.toml, com as mesmas sobras do shell antigo.
pub fn cores(c: &crate::dados::Tema) -> Cores {
    let m = dados::toml_tema("shell.toml");
    let cor = |k: &str| m.get(&format!("menu.{k}")).and_then(|v| Cor::hex(v).or_else(|| m.get(v).and_then(|v| Cor::hex(v))));
    let a = |k: &str, p: f32| m.get(&format!("menu.{k}-alpha")).and_then(|v| v.parse().ok()).unwrap_or(p);
    Cores { fundo: cor("background").unwrap_or(c.fundo).alfa(a("background", 1.0)), texto: cor("text").unwrap_or(c.texto), borda: cor("border").unwrap_or(c.texto).alfa(a("border", 1.0)) ,
        veu: cor("scrim").unwrap_or(c.fundo).alfa(a("scrim", 0.5)), sel: cor("selected-background").unwrap_or(c.texto).alfa(a("selected-background", 0.08)), sel_texto: cor("selected-text").unwrap_or(c.acento) }
}
const MARGEM: f32 = 18.0;
const CAB: f32 = 34.0;
const ESPACO: f32 = 6.0;
const ENTRE: f32 = 3.0;
const DIVISOR: f32 = 17.0;
fn alto(l: &Linha, buscando: bool, escolha: bool) -> f32 { if !l.detalhe.is_empty() && (buscando || escolha) { 58.0 } else { 50.0 } }

pub fn desenhar(ui: &mut Ui, m: &mut Sistema, apps: &mut Apps, tela: (f32, f32)) {
    let k = *m.cores.get_or_insert_with(|| cores(ui.c));
    ui.t.caixa(ret(0.0, 0.0, tela.0, tela.1), 0.0, k.veu);
    let (buscando, escolha) = (!m.texto.trim().is_empty(), m.modo == Modo::Escolher);
    let alturas: Vec<f32> = m.linhas.iter().map(|l| alto(l, buscando, escolha) + if l.divisor { DIVISOR } else { 0.0 }).collect();
    let total = alturas.iter().sum::<f32>() + ENTRE * m.linhas.len().saturating_sub(1) as f32;
    let maximo = if escolha && m.altura > 0.0 { m.altura } else { tela.1 * 0.7 };
    let lista = if m.modo == Modo::Digitar { 0.0 } else if m.linhas.is_empty() { 150.0 } else { total.min(maximo) };
    let h = (MARGEM * 2.0 + CAB + if m.modo == Modo::Digitar { 0.0 } else { ESPACO + lista }).min(tela.1 - 10.0);
    let w = m.largura_cartao().min(tela.0 - 10.0);
    // o topo fica onde abriu: filtrar não faz o cartão pular
    let y = match m.topo { Some(y) if y + h <= tela.1 - 5.0 => y, _ => { let y = ((tela.1 - h) / 2.0).max(5.0).round(); m.topo = Some(y); y } };
    let r = ret(((tela.0 - w) / 2.0).round(), y, w.round(), h.round());
    ui.zona(ret(0.0, 0.0, tela.0, tela.1), Acao::Fechar);
    ui.t.caixa(r, 10.0, k.fundo);
    ui.t.borda(r, 10.0, k.borda);
    ui.zona(r, Acao::Nada);
    // cabeçalho: o que foi digitado, ou o nome do submenu
    let c = ret(r.x + MARGEM, r.y + MARGEM, r.w - 2.0 * MARGEM, CAB);
    let mut cx = c.x;
    if m.modo == Modo::Menu && m.ativo != "root" && !buscando {
        let v = ret(c.x - 6.0, c.y + 3.0, 28.0, 28.0);
        if ui.zona(v, Acao::FecharSub) { ui.t.caixa(v, 6.0, k.sel) }
        ui.t.texto("‹", 20.0, false, k.texto.alfa(0.6), v, Al::Meio);
        cx += 26.0;
    }
    let ct = ret(cx, c.y, c.dir() - cx, c.h);
    let x = if m.texto.is_empty() { ui.t.texto(&format!("{}…", m.cabecalho()), 16.0, false, k.texto.alfa(0.58), ct, Al::Esq); 0.0 } else { ui.t.texto(&m.texto, 16.0, false, k.texto, ct, Al::Esq) };
    if m.modo == Modo::Digitar || !m.texto.is_empty() { ui.t.caixa(ret(ct.x + x + 1.0, c.y + 8.0, 1.0, 18.0), 0.0, k.texto) }
    if m.modo == Modo::Digitar { return }
    let q = ret(c.x, c.baixo() + ESPACO, c.w, lista);
    if m.linhas.is_empty() {
        ui.t.simbolo('\u{F0209}', 30.0, k.sel_texto.alfa(0.8), ret(q.x, q.y + 30.0, q.w, 40.0));
        let s = if m.texto.is_empty() { t("Nada aqui ainda") } else { format!("{} “{}”", t("Nenhum resultado para"), m.texto) };
        ui.t.texto(&s, 14.0, false, k.texto.alfa(0.7), ret(q.x, q.y + 80.0, q.w, 24.0), Al::Meio);
        return;
    }
    // rolagem: a linha escolhida sempre à vista
    let topos: Vec<f32> = alturas.iter().scan(0.0, |a, h| { let t = *a; *a += h + ENTRE; Some(t) }).collect();
    if std::mem::take(&mut m.ver) { if let (Some(t), Some(a)) = (topos.get(m.sel), alturas.get(m.sel)) { m.rolo = m.rolo.min(*t).max(t + a - q.h) } }
    m.rolo = m.rolo.clamp(0.0, (total - q.h).max(0.0)).round();
    // o mouse só escolhe a linha quando se mexe (o teclado manda até lá)
    let mexeu = ui.mouse.is_some() && ui.mouse != m.mouse;
    m.mouse = ui.mouse;
    ui.t.corte = Some(q);
    for (n, l) in m.linhas.iter().enumerate() {
        let mut y = q.y - m.rolo + topos[n];
        if y > q.baixo() || y + alturas[n] < q.y { continue }
        if l.divisor { ui.t.caixa(ret(q.x + 4.0, y + DIVISOR / 2.0, q.w - 8.0, 1.0), 0.0, k.texto.alfa(0.2)); y += DIVISOR }
        let b = ret(q.x, y, q.w, alto(l, buscando, escolha));
        if ui.zona(b, Acao::Resultado(n)) && mexeu { m.sel = n }
        let cursor = n == m.sel;
        if cursor { ui.t.caixa(b, 8.0, k.sel) }
        let tc = if cursor { k.sel_texto } else { k.texto };
        let ic = ret(b.x + 8.0, b.y, 36.0, b.h);
        let tem_icone = !l.icone.is_empty() || l.tipo == Tipo::App;
        if l.tipo == Tipo::App {
            if let Some(p) = apps.icone(&l.icone).or_else(|| apps.icone("application-x-executable")) { ui.t.imagem(&p, ret(ic.x + 9.0, b.y + (b.h - 18.0) / 2.0, 18.0, 18.0), 1.0) }
        } else if let Some(g) = l.icone.chars().next() {
            if l.icone.chars().count() == 1 && g >= '\u{E000}' { ui.t.simbolo(g, 18.0, tc, ic) } else { ui.t.texto(&l.icone, 16.0, false, tc, ic, Al::Meio); }
        }
        let tx = if tem_icone { ic.dir() + 6.0 } else { b.x + 18.0 };
        let tw = b.dir() - 28.0 - tx;
        let detalhe = !l.detalhe.is_empty() && (buscando || escolha);
        if detalhe {
            ui.t.texto(&l.rotulo, 16.0, false, tc, ret(tx, b.y + 9.0, tw, 22.0), Al::Esq);
            ui.t.texto(&l.detalhe, 11.0, false, k.texto.alfa(0.52), ret(tx, b.y + 32.0, tw, 16.0), Al::Esq);
        } else { ui.t.texto(&l.rotulo, 16.0, false, tc, ret(tx, b.y, tw, b.h), Al::Esq); }
        if matches!(l.tipo, Tipo::Menu | Tipo::Link) { ui.t.texto("›", 16.0, false, tc.alfa(0.36), ret(b.dir() - 22.0, b.y, 14.0, b.h), Al::Meio); }
    }
    ui.t.corte = None;
    if total > q.h {
        let a = (q.h * q.h / total).max(24.0);
        ui.t.caixa(ret(r.dir() - 7.0, q.y + (q.h - a) * m.rolo / (total - q.h), 3.0, a), 1.5, k.texto.alfa(0.3));
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    fn exemplo() -> Sistema {
        let a = ler_jsonc(r#"{
          // comentário
          "apps": {"icon":"A","label":"Aplicativos","aliases":["app"],"provider":"apps"},
          "system": {"icon":"S","label":"Sistema","aliases":["power-menu"]},
          "system.lock": {"label":"Bloquear","action":"simba-system-lock"},
          "system.suspend": {"label":"Suspender","when":"false","action":"systemctl suspend"},
          "style": {"label":"Estilo"},
          "style.font": {"label":"Fonte","provider":"fonts"},
          "vazio": {"label":"Vazio"},
          "vazio.x": {"label":"X","when":"false","action":"x"},
          "atalho": {"label":"Atalho","target":"system"},
        }"#);
        let b = ler_jsonc(r#"{ "system.lock": {"label":"Trancar"}, "extra": {"label":"Extra","description":"tema telas som","action":"e"}, }"#);
        Sistema::menu(montar(&[a, b]), None, None)
    }
    #[test]
    fn jsonc_e_mistura() {
        let s = exemplo();
        let l = s.item("system.lock").unwrap();
        assert_eq!((l.rotulo.as_str(), l.acao.as_str(), l.pai.as_str(), l.tipo), ("Trancar", "simba-system-lock", "system", Tipo::Acao));
        assert_eq!(s.item("atalho").unwrap().tipo, Tipo::Link);
        assert_eq!(s.itens[0].id, "root");
        assert_eq!(sem_comentarios(r#"{"a":"x, }","b":[1,],}"#), r#"{"a":"x, }","b":[1]}"#);
    }
    #[test]
    fn rotas_e_condicoes() {
        let mut s = exemplo();
        assert_eq!(s.rota("power_menu"), "system");
        assert_eq!(s.rota(""), "root");
        assert_eq!(s.ir("system.lock").as_deref(), Some("simba-system-lock"));
        *GUARDAS.lock().unwrap() = Some(ler_guardas("system.suspend:w:0\nvazio.x:w:0\n"));
        s.ir("root");
        let r: Vec<_> = s.linhas.iter().map(|l| l.rotulo.as_str()).collect();
        // submenu sem nada visível some; provedor sempre aparece
        assert_eq!(r, ["Aplicativos", "Sistema", "Estilo", "Atalho", "Extra"]);
        s.ir("system");
        assert_eq!(s.linhas.len(), 1);
        assert!(s.voltar());
        assert_eq!(s.ativo, "root");
        *GUARDAS.lock().unwrap() = None;
        let sc = script(&s.itens);
        assert!(sc.contains("echo system.suspend:w:1") && sc.contains("simba-pkg-present()"));
    }
    #[test]
    fn busca() {
        let mut s = exemplo();
        s.texto = "trancar".into();
        s.novo_texto();
        assert_eq!(s.linhas.len(), 1);
        assert_eq!(s.linhas[0].detalhe, "Sistema");
        s.texto = "telas".into();
        s.novo_texto();
        assert_eq!(s.linhas[0].rotulo, "Extra");
        s.texto = "zzz".into();
        s.novo_texto();
        assert!(s.linhas.is_empty());
    }
    #[test]
    fn provedor_vira_linhas() {
        let mut s = exemplo();
        s.ir("style.font");
        s.juntar("style.font", "Fira Code\tFira Code\tInter\nInter\tInter\tInter\n");
        assert_eq!(s.linhas.len(), 2);
        assert_eq!(s.item("style.font.inter").unwrap().icone, "✓");
        assert_eq!(s.item("style.font.fira-code").unwrap().acao, "simba-font-set 'Fira Code'");
        s.juntar("style.font", "Inter\tInter\t\n");
        assert_eq!(s.linhas.len(), 1);
    }
    #[test]
    fn escolha_responde_aos_arquivos() {
        let d = std::env::temp_dir().join(format!("simba-escolha-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (a, b) = (d.join("sel"), d.join("fim"));
        let p = serde_json::json!({"mode":"select","prompt":"Formato","options":["jpg","\u{F0000}\tpng\tsem perda"],"selectionFile":a,"doneFile":b});
        let mut s = Sistema::escolha(&p);
        s.texto = "perda".into();
        s.novo_texto();
        assert_eq!(s.linhas.len(), 1);
        assert!(matches!(s.ativar(0), Fazer::Fechar));
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "png\tsem perda\n");
        assert!(b.exists());
        // fechar sem escolher também libera o script
        std::fs::remove_file(&b).unwrap();
        std::fs::write(&a, "").unwrap();
        drop(Sistema::escolha(&p));
        assert!(b.exists() && std::fs::read_to_string(&a).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(d);
    }
}
