//! Menu Iniciar (estilo clássico do Windows 11): fixados, recentes, todos e pesquisa.

use crate::{apps::{simples, App, Apps}, dados::{self, t, Lado}, estilos::{self, Estilo}, tela::*, ui::*};
use serde_json::{json, Value};
use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub struct Achado { pub titulo: String, pub sub: String, pub icone: String, pub glifo: char, pub acao: Acao, pub pontos: f32 }

pub struct Iniciar {
    pub texto: String, pub sel: usize, pub pagina: Pagina, pub rolo: f32, pub linha: usize,
    pub energia: bool, pub pedir: Option<&'static str>, pub contexto: Option<(String, f32, f32)>,
    pub achados: Vec<Achado>, pub fora: Vec<Achado>, pub altura_lista: f32,
    /// app escolhido pelas setas, e se a lista deve rolar até ele
    pub foco: Option<usize>, pub seguir: bool, pub remover: Option<String>,
    /// arrastando um fixado: qual, a ordem provisória e onde está cada bloco (com o lugar na lista)
    pub arrasto: Option<String>, pub ordem: Option<Vec<String>>, pub blocos: Vec<(Ret, usize)>,
    /// estilos novos: o que as setas alcançam, o que está aberto e onde ficam os botões que abrem menus
    pub focos: Vec<(Ret, String)>, pub area: Ret, pub divisa: f32, pub tudo_fix: bool, pub tudo_rec: bool, pub cat: Option<usize>,
    pub conta: bool, pub conta_em: Ret, pub energia_em: Ret, pub vidro: Vidro,
}
/// O que está atrás do menu, desfocado (material acrílico).
#[derive(Default)]
pub enum Vidro { #[default] Nao, Esperando(u64), Pronto(tiny_skia::Pixmap) }
impl Iniciar {
    pub fn novo() -> Iniciar {
        Iniciar { texto: String::new(), sel: 0, pagina: Pagina::Inicio, rolo: 0.0, linha: 0, energia: false, pedir: None, contexto: None, achados: vec![], fora: vec![], altura_lista: 0.0, foco: None, seguir: false, remover: None,
            arrasto: None, ordem: None, blocos: vec![], focos: vec![], area: Ret::default(), divisa: f32::MAX, tudo_fix: false, tudo_rec: false, cat: None, conta: false, conta_em: Ret::default(), energia_em: Ret::default(), vidro: Vidro::Nao }
    }
    pub fn sub(&self) -> bool { self.energia || self.pedir.is_some() || self.contexto.is_some() || self.remover.is_some() || self.conta }
    /// Setas na página: anda pelos fixados (6 por linha) ou pela lista de todos.
    pub fn andar(&mut self, d: i64, total: usize) {
        if total == 0 { return }
        let n = self.foco.map_or(0, |f| (f as i64 + d).clamp(0, total as i64 - 1)) as usize;
        (self.foco, self.seguir) = (Some(n), true);
        if self.pagina == Pagina::Inicio { let l = n / 6; if l < self.linha { self.linha = l } if l > self.linha + 2 { self.linha = l - 2 } }
    }
    pub fn fechar_sub(&mut self) { self.energia = false; self.pedir = None; self.contexto = None; self.remover = None; self.conta = false }
    /// Fixados na ordem que se vê (a provisória, enquanto arrasta).
    pub fn lista(&self, pref: &Value, a: &Apps) -> Vec<String> { self.ordem.clone().unwrap_or_else(|| fixados(pref, a)) }
    /// O bloco arrastado passou por cima de outro: toma o lugar dele.
    pub fn arrastar(&mut self, id: &str, p: (f32, f32), pref: &Value, a: &Apps) {
        let mut l = self.lista(pref, a);
        if let (Some(n), Some(de)) = (self.blocos.iter().find(|b| b.0.tem(p)).map(|b| b.1), l.iter().position(|x| x == id)) { if n < l.len() && n != de { let x = l.remove(de); l.insert(n, x) } }
        (self.arrasto, self.ordem) = (Some(id.into()), Some(l));
    }
    /// Registra algo que as setas alcançam; diz se é o escolhido.
    pub fn focavel(&mut self, r: Ret, id: &str) -> bool { self.focos.push((r, id.into())); self.foco == Some(self.focos.len() - 1) }
    /// Setas nos estilos novos: vai para o vizinho mais perto naquela direção e rola até ele.
    pub fn ir(&mut self, dx: f32, dy: f32) {
        let meio = |r: &Ret| (r.x + r.w / 2.0, r.y + r.h / 2.0);
        let Some((r0, _)) = self.foco.and_then(|f| self.focos.get(f)) else { if !self.focos.is_empty() { self.foco = Some(0) } return };
        let (x0, y0) = meio(r0);
        let n = self.focos.iter().enumerate().filter_map(|(i, (r, _))| { let (x, y) = meio(r); let (a, l) = if dx != 0.0 { ((x - x0) * dx, (y - y0).abs()) } else { ((y - y0) * dy, (x - x0).abs()) }; (a > 1.0).then_some((i, a + l * 3.0)) }).min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((n, _)) = n else { return };
        self.foco = Some(n);
        let r = self.focos[n].0;
        if r.x >= self.divisa { return }
        if r.y < self.area.y { self.rolo -= self.area.y - r.y + 8.0 } else if r.baixo() > self.area.baixo() { self.rolo += r.baixo() - self.area.baixo() + 8.0 }
    }
    pub fn nome(&self, g: &Guardado) -> String { if g.nome.is_empty() { std::env::var("USER").unwrap_or_default() } else { g.nome.clone() } }
    /// Com outras pessoas no computador, o nome abre a troca; sem elas, a página da conta.
    pub fn acao_da_conta(&self, g: &Guardado) -> Acao { if g.outros.is_empty() { Acao::Cmd(vec!["configuracoes".into(), "contas".into()]) } else { Acao::Ini("conta") } }
}
/// O que vem dos ajudantes e fica guardado entre aberturas.
#[derive(Default)]
pub struct Guardado { pub recentes: Vec<Value>, pub uso: Value, pub nome: String, pub barra: Vec<String>, /// (login, nome) das outras pessoas deste computador
    pub outros: Vec<(String, String)> }

const PADRAO: [&str; 14] = ["brave-browser", "com.simba.Explorador", "simba-loja", "com.simba.Configuracoes", "ai.storyteller.wordcraft", "ai.storyteller.gridcraft", "ai.storyteller.deckcraft",
    "com.simba.Draco", "foot", "WhatsApp", "spotify", "steam", "localsend", "org.gnome.TextEditor"];
pub fn fixados(p: &Value, a: &Apps) -> Vec<String> {
    let l: Vec<String> = p["fixados"].as_array().map(|l| l.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or(PADRAO.map(String::from).to_vec());
    l.into_iter().filter(|i| a.app(i).is_some()).collect()
}
/// Grava só a lista de fixados, sem tocar no resto das preferências.
pub fn gravar_fixados(l: &[String]) { gravar("fixados", json!(l)) }
pub fn gravar(k: &str, x: Value) {
    let p = dados::config().join("configuracoes/preferencias.json");
    let mut v = dados::json(&p);
    // arquivo existente que não deu para ler: melhor não mexer do que apagar as preferências
    if v.is_null() { if p.exists() { return } v = json!({}) }
    if !v["iniciar"].is_object() { v["iniciar"] = json!({}) }
    v["iniciar"][k] = x;
    let _ = std::fs::create_dir_all(p.parent().unwrap());
    let novo = p.with_extension("json.simba-barra");
    if std::fs::write(&novo, serde_json::to_string_pretty(&v).unwrap()).is_ok() { let _ = std::fs::rename(novo, p); }
}

// ── pesquisa ────────────────────────────────────────────────────────────────
fn tabela(i: usize) -> &'static Vec<Value> {
    static T: OnceLock<[Vec<Value>; 2]> = OnceLock::new();
    &T.get_or_init(|| [include_str!("../dados/equivalentes.json"), include_str!("../dados/configuracoes.json")].map(|s| serde_json::from_str(s).unwrap()))[i]
}
fn junto(s: &str) -> String { s.chars().filter(|c| !" -_.".contains(*c)).collect() }
/// "excel" → apps que fazem o mesmo papel, com a pontuação.
fn equivalentes(q: &str) -> Vec<(&'static str, Vec<&'static str>, f32)> {
    let c = junto(q);
    if c.len() < 2 { return vec![] }
    tabela(0).iter().filter_map(|l| {
        let p = l[1].as_array()?.iter().filter_map(|x| x.as_str()).map(junto).map(|x| if x == c { 95.0 } else if x.starts_with(&c) && c.len() >= x.len().min(3) { 85.0 } else { 0.0 }).fold(0.0, f32::max);
        (p > 0.0).then(|| (l[0].as_str().unwrap_or(""), l[2].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect(), p))
    }).collect()
}
pub fn procurar(texto: &str, a: &Apps, g: &Guardado, fora: &[Achado]) -> Vec<Achado> {
    let bruto = texto.trim();
    let q = simples(bruto);
    if q.is_empty() { return vec![] }
    let uso = |id: &str| g.uso[id]["n"].as_f64().unwrap_or(0.0) as f32 * 0.5;
    let de_app = |x: &App, sub: String, p: f32| Achado { titulo: x.nome.clone(), sub, icone: x.icone.clone(), glifo: ' ', acao: Acao::App(x.id.clone()), pontos: p + uso(&x.id) };
    let mut v: Vec<Achado> = a.lista.iter().filter_map(|x| {
        let n = simples(&x.nome);
        let p = if n.starts_with(&q) { 100.0 } else if n.contains(&format!(" {q}")) { 80.0 } else if n.contains(&q) { 60.0 } else if x.extra.contains(&q) { 12.0 } else { return None };
        Some(de_app(x, t("Aplicativo"), p))
    }).collect();
    for (de, ids, p) in equivalentes(&q) {
        let Some(x) = ids.iter().find_map(|i| a.app(i)) else { continue };
        let n = de_app(x, t("Alternativa para ") + &t(de), p);
        match v.iter_mut().find(|y| y.acao == n.acao) { Some(y) => if n.pontos > y.pontos { *y = n }, None => v.push(n) }
    }
    let termos: Vec<&str> = q.split_whitespace().collect();
    let mut cfg: Vec<Achado> = tabela(1).iter().filter_map(|i| {
        let s = |k: usize| i[k].as_str().unwrap_or("");
        let (tit, desc) = (t(s(2)), t(s(3)));
        let (n, chaves) = (simples(&format!("{tit} {}", s(2))), simples(&format!("{} {}", t(s(4)), s(4))));
        let tudo = format!("{n} {} {chaves}", simples(&desc));
        let mut p = 20.0;
        for k in &termos { p += if n.starts_with(k) { 6.0 } else if n.contains(k) { 4.0 } else if chaves.contains(k) { 2.0 } else if tudo.contains(k) { 1.0 } else { return None } }
        Some(Achado { titulo: tit, sub: t("Configurações › ") + &desc, icone: String::new(), glifo: '\u{F0493}', acao: Acao::Cmd(vec!["configuracoes".into(), s(0).into(), s(1).into()]), pontos: p })
    }).collect();
    cfg.sort_by(|a, b| b.pontos.total_cmp(&a.pontos));
    v.extend(cfg.into_iter().take(6));
    v.extend(g.recentes.iter().filter(|r| simples(r["nome"].as_str().unwrap_or("")).contains(&q)).map(|r| arquivo(r, 15.0)));
    let tem_app = v.iter().any(|x| matches!(x.acao, Acao::App(_)) && x.pontos >= 60.0);
    for f in fora {
        // já instalado, ou arquivo que também está nos recentes
        if v.iter().any(|x| x.acao == f.acao || (f.pontos == 40.0 && simples(&x.titulo) == simples(&f.titulo))) { continue }
        v.push(Achado { pontos: if f.pontos == 40.0 && tem_app { 9.0 } else { f.pontos }, ..f.clone() });
    }
    v.sort_by(|a, b| b.pontos.total_cmp(&a.pontos));
    v.truncate(13);
    if bruto.chars().count() >= 3 {
        const PEDIDOS: [&str; 27] = ["o que", "oque", "como", "qual", "quais", "quanto", "quantos", "quando", "onde", "quem", "por que", "porque", "me", "abra", "abre", "crie", "cria", "escreva", "pesquise", "procure", "toque", "coloque", "mande", "lembre", "traduza", "resuma", "explique"];
        let pergunta = bruto.ends_with('?') || termos.len() >= 4 || PEDIDOS.iter().any(|p| q.strip_prefix(p).is_some_and(|r| r.starts_with(' ')));
        let d = Achado { titulo: format!("{}{bruto}”", t("Perguntar ao Draco: “")), sub: t("Assistente de IA · responde e faz por você"), icone: "com.simba.Draco".into(), glifo: ' ', acao: Acao::Cmd(vec!["draco".into(), "perguntar".into(), bruto.into()]), pontos: 0.0 };
        if pergunta { v.insert(0, d) } else { v.push(d) }
    }
    v
}
fn arquivo(r: &Value, p: f32) -> Achado {
    let s = |k: &str| r[k].as_str().unwrap_or("").to_string();
    Achado { titulo: s("nome"), sub: s("pasta"), icone: s("icone"), glifo: if r["pastaSim"] == true { '\u{F024B}' } else { '\u{F0214}' }, acao: abrir(&s("caminho")), pontos: p }
}
pub fn abrir(caminho: &str) -> Acao { Acao::Cmd(["simba-app", "--", "xdg-open", caminho].map(String::from).to_vec()) }
/// Loja e arquivos do disco: lento, roda fora do desenho.
pub fn procurar_fora(q: &str) -> Vec<Achado> {
    let r = |m: &str| -> Vec<Value> { serde_json::from_str(&dados::saida(&["/usr/share/simba-apps/configuracoes/iniciar", m, q])).unwrap_or_default() };
    let mut v: Vec<Achado> = r("arquivos").iter().map(|x| arquivo(x, 11.0)).collect();
    v.extend(r("loja").iter().map(|x| {
        let s = |k: &str| x[k].as_str().unwrap_or("").to_string();
        let resumo = if s("resumo").is_empty() { String::new() } else { format!(" · {}", s("resumo")) };
        Achado { titulo: s("nome"), sub: t("Instalar pela Loja") + &resumo, icone: Some(s("icone")).filter(|i| !i.is_empty()).unwrap_or("simba-loja".into()), glifo: ' ', acao: Acao::Cmd(vec!["simba-loja".into(), format!("appstream://{}", s("id"))]), pontos: 40.0 }
    }));
    v
}

// ── energia ─────────────────────────────────────────────────────────────────
pub fn energia(k: &str) -> (String, String, Vec<String>, bool) {
    let c = |l: &[&str]| l.iter().map(|s| s.to_string()).collect();
    match k {
        "bloquear" => (String::new(), String::new(), c(&["simba-system-lock"]), false),
        "suspender" => (String::new(), String::new(), c(&["systemctl", "suspend"]), false),
        "sair" => (t("Sair da sessão?"), t("Todos os aplicativos abertos serão fechados. Salve seus arquivos antes de continuar."), c(&["simba-system-logout"]), true),
        "reiniciar" => (t("Reiniciar o computador?"), t("Todos os aplicativos abertos serão fechados e o computador será reiniciado."), c(&["simba-system-reboot"]), true),
        _ => (t("Desligar o computador?"), t("Todos os aplicativos abertos serão fechados e o computador será desligado."), c(&["simba-system-shutdown"]), true),
    }
}
pub fn desinstalar(id: &str) -> Vec<String> { vec!["/usr/share/simba-apps/configuracoes/iniciar".into(), "desinstalar".into(), id.into()] }
const ENERGIA: [(&str, &str, char); 5] = [("bloquear", "Bloquear", '\u{F033E}'), ("suspender", "Suspender", '\u{F04B2}'), ("sair", "Sair", '\u{F0343}'), ("reiniciar", "Reiniciar", '\u{F0709}'), ("desligar", "Desligar", '\u{F0425}')];

/// (login, nome) de quem mais usa este computador.
pub fn outros() -> Vec<(String, String)> {
    let l: Vec<Value> = serde_json::from_str(&dados::saida(&["simba-usuarios", "listar"])).unwrap_or_default();
    l.iter().filter(|u| u["atual"] != true).filter_map(|u| { let l = u["login"].as_str()?; Some((l.into(), u["nome"].as_str().filter(|n| !n.is_empty()).unwrap_or(l).into())) }).collect()
}
/// Vai para a sessão da outra pessoa. O script sai com 3 quando esta sessão não pode ficar aberta (login automático no VT 1).
pub fn trocar(login: &str) -> Vec<String> {
    let aviso = t("Reinicie o computador uma vez para poder trocar de usuário sem fechar esta sessão.");
    ["sh", "-c", "simba-usuarios trocar \"$1\"; [ $? = 3 ] && notify-send \"$2\" \"$3\"", "sh", login, &t("Trocar de usuário"), &aviso].map(String::from).to_vec()
}
/// Desfoque do acrílico em pontos (0 a 40) e quanto a foto é reduzida antes.
pub fn desfoque(p: &Value) -> f32 { p["intensidade"].as_f64().unwrap_or(70.0).clamp(0.0, 100.0) as f32 * 0.4 }
pub fn reducao(p: &Value) -> f32 { match desfoque(p) { d if d < 1.0 => 1.0, d if d < 8.0 => 2.0, d if d < 20.0 => 4.0, _ => 8.0 } }

fn quando(iso: &str) -> String {
    // "2026-12-21T03:14:14Z" (UTC) → minutos atrás
    let n: Vec<i64> = iso.split(|c: char| !c.is_ascii_digit()).filter_map(|x| x.parse().ok()).collect();
    if n.len() < 5 { return String::new() }
    let mut d: libc::tm = dados::agora();
    (d.tm_year, d.tm_mon, d.tm_mday, d.tm_hour, d.tm_min, d.tm_sec) = (n[0] as i32 - 1900, n[1] as i32 - 1, n[2] as i32, n[3] as i32, n[4] as i32, 0);
    // Seguro: timegm só mexe no tm local
    ha(unsafe { libc::timegm(&mut d) })
}
/// Segundos desde 1970 → "Há 5 min", "Ontem"…
pub fn ha(s: i64) -> String {
    let ha = t("Há ");
    // Seguro: só lê o relógio
    let agora = unsafe { libc::time(std::ptr::null_mut()) };
    let mut d = dados::agora();
    match (agora - s) / 60 {
        m if m < 1 => t("Agora mesmo"), m if m < 60 => format!("{ha}{m} min"), m if m < 1440 => format!("{ha}{} h", m / 60),
        m if m < 2880 => t("Ontem"), m if m < 10080 => format!("{ha}{} {}", m / 1440, t("dias")),
        _ => { unsafe { libc::localtime_r(&s, &mut d); } dados::formatar(&t("d 'de' MMM"), &d) }
    }
}

// ── desenho ─────────────────────────────────────────────────────────────────
pub fn cartao(tela: (f32, f32), lado: Lado, pref: &Value) -> Ret {
    let est = Estilo::de(pref);
    if est == Estilo::Cheia { return ret(0.0, 0.0, tela.0, tela.1) }
    let (w, h) = est.tamanho();
    let (w, h) = (w.min(tela.0 - 24.0), h.min(tela.1 - 24.0));
    ret(if pref["centro"] == true { ((tela.0 - w) / 2.0).round() } else if lado == Lado::Dir { tela.0 - w - 12.0 } else { 12.0 }, if lado == Lado::Baixo { tela.1 - h - 12.0 } else { 12.0 }, w, h)
}
pub fn cantos(pref: &Value) -> f32 { if Estilo::de(pref) == Estilo::Cheia { 0.0 } else { pref["cantos"].as_f64().unwrap_or(10.0) as f32 } }
/// Fundo do menu: cor do tema ou do destaque, sólido, transparente ou sobre o vidro.
fn fundo(ui: &mut Ui, m: &Iniciar, pref: &Value, r: Ret) {
    let c = ui.c;
    let cheia = Estilo::de(pref) == Estilo::Cheia;
    let cor = if pref["tom"] == "destaque" { c.cartao().mistura(c.acento, if c.escuro() { 0.22 } else { 0.14 }) } else { c.cartao() };
    let alfa = if pref["material"] == "solido" { if cheia { 0.97 } else { 1.0 } } else { (1.0 - pref["transparencia"].as_f64().unwrap_or(28.0) as f32 / 100.0).max(0.12) };
    if let Vidro::Pronto(p) = &m.vidro { ui.t.colado(p, r, 1.0) }
    if cheia { ui.t.caixa(r, 0.0, cor.alfa(alfa)); ui.zona(r, Acao::Fechar); return }
    ui.cartao_de(r, cantos(pref), cor.alfa(alfa), pref["borda"] != false);
}
pub fn avatar(ui: &mut Ui, nome: &str, av: Ret) {
    if ui.t.redonda(&dados::casa().join(".face").to_string_lossy(), av) { return }
    let c = ui.c;
    ui.t.caixa(av, av.w / 2.0, c.realce());
    ui.t.texto(&nome.chars().next().unwrap_or('?').to_uppercase().to_string(), 14.0, true, c.sobre_realce(), av, Al::Meio);
}
pub fn busca(ui: &mut Ui, m: &Iniciar, b: Ret, dica: &str) {
    let c = ui.c;
    let q = b.h / 2.0;
    ui.t.caixa(b, q, if c.escuro() { c.fundo.alfa(0.55) } else { Cor(255, 255, 255, 230) });
    ui.t.borda(b, q, c.realce().alfa(0.7));
    ui.t.caixa(ret(b.x + 20.0, b.baixo() - 2.0, b.w - 40.0, 2.0), 1.0, c.realce());
    ui.zona(b, Acao::Nada);
    ui.t.simbolo('\u{F0349}', 17.0, c.texto2(), ret(b.x + 14.0, b.y, 18.0, b.h));
    let k = ret(b.x + 42.0, b.y, b.w - 58.0, b.h);
    let x = if m.texto.is_empty() { ui.texto(dica, 14.0, c.texto3(), k); 0.0 }
        else {
            // texto longo: mostra o fim, onde se está digitando
            let mut s = m.texto.as_str();
            while ui.t.letras.largura(s, 14.0, false) > k.w - 4.0 { s = &s[s.chars().next().unwrap().len_utf8()..] }
            ui.texto(s, 14.0, c.texto, k)
        };
    ui.t.caixa(ret(k.x + x + 1.0, b.y + q - 9.0, 1.0, 18.0), 0.0, c.texto);
}
pub fn cabecalho(ui: &mut Ui, r: Ret, titulo: &str, botao: &str, volta: bool, a: Acao) {
    let c = ui.c;
    ui.t.texto(titulo, 14.0, true, c.texto, r, Al::Esq);
    if botao.is_empty() { return }
    let w = ui.t.letras.largura(botao, 12.0, false) + 34.0;
    let k = ret(r.dir() - w, r.y + 3.0, w, 26.0);
    ui.t.caixa(k, 4.0, c.texto.alfa(0.07));
    ui.toque(k, 4.0, a);
    let (g, tx) = if volta { (ret(k.x + 4.0, k.y, 16.0, k.h), k.x + 22.0) } else { (ret(k.dir() - 22.0, k.y, 16.0, k.h), k.x + 10.0) };
    ui.t.simbolo(if volta { '\u{F0141}' } else { '\u{F0142}' }, 14.0, c.texto, g);
    ui.texto(botao, 12.0, c.texto, ret(tx, k.y, w, k.h));
}
/// Lado do ícone nas linhas de lista.
pub const ICONE_LINHA: f32 = 26.0;
pub fn linha(ui: &mut Ui, r: Ret, arq: Option<String>, glifo: char, titulo: &str, sub: &str, sel: bool, a: Acao) {
    let c = ui.c;
    if sel { ui.t.caixa(r, 6.0, c.texto.alfa(0.09)); ui.t.caixa(ret(r.x, r.y + r.h / 2.0 - 8.0, 3.0, 16.0), 1.5, c.realce()) }
    ui.toque(r, 6.0, a);
    let i = ret(r.x + 12.0, r.y + (r.h - ICONE_LINHA) / 2.0, ICONE_LINHA, ICONE_LINHA);
    match arq { Some(q) => ui.t.imagem(&q, i, 1.0), None => ui.t.simbolo(glifo, 20.0, c.texto2(), i) }
    let k = ret(r.x + 50.0, r.y, r.w - 60.0, r.h);
    if sub.is_empty() { ui.texto(titulo, 13.0, c.texto, k); return }
    let m = r.h / 2.0;
    ui.texto(titulo, 13.0, c.texto, ret(k.x, r.y + m - 18.0, k.w, 18.0));
    ui.texto(sub, 11.0, c.texto3(), ret(k.x, r.y + m, k.w, 17.0));
}

pub fn desenhar(ui: &mut Ui, m: &mut Iniciar, a: &mut Apps, g: &Guardado, pref: &Value, tela: (f32, f32), lado: Lado) {
    let r = cartao(tela, lado, pref);
    let mouse = ui.mouse;
    if m.sub() || m.arrasto.is_some() { ui.mouse = None }
    (m.blocos, m.focos) = (vec![], vec![]);
    fundo(ui, m, pref, r);
    match Estilo::de(pref) {
        Estilo::Compacto => estilos::compacto(ui, m, a, g, pref, r),
        Estilo::Cheia => estilos::cheia(ui, m, a, g, pref, r),
        e => {
            busca(ui, m, ret(r.x + 32.0, r.y + 28.0, r.w - 64.0, 40.0), &t("Pesquisar aplicativos, configurações e arquivos"));
            let q = ret(r.x + 32.0, r.y + 88.0, r.w - 64.0, r.h - 88.0 - 64.0 - 8.0);
            if !m.texto.trim().is_empty() { resultados(ui, m, a, q) }
            else if e == Estilo::Moderno { estilos::moderno(ui, m, a, g, pref, q) }
            else { match m.pagina { Pagina::Inicio => inicio(ui, m, a, g, pref, q), Pagina::Todos => todos(ui, m, a, q), Pagina::Recentes => recentes(ui, m, a, g, q) } }
            rodape(ui, m, g, r);
        }
    }
    // o bloco na mão acompanha o mouse
    if let (Some(id), Some(p)) = (&m.arrasto, mouse) {
        let l = Estilo::de(pref).fixados().1;
        let ic = a.app(id).map(|x| x.icone.clone()).unwrap_or_default();
        if let Some(q) = a.icone(&ic) { ui.t.imagem(&q, ret(p.0 - l / 2.0, p.1 - l / 2.0, l, l), 0.9) }
    }
    if m.sub() {
        ui.mouse = mouse;
        ui.zonas.push((ret(0.0, 0.0, tela.0, tela.1), Acao::FecharSub));
        por_cima(ui, m, a, g, pref, r, tela);
    }
}
fn rodape(ui: &mut Ui, m: &mut Iniciar, g: &Guardado, r: Ret) {
    let c = ui.c;
    let f = ret(r.x + 1.0, r.baixo() - 64.0, r.w - 2.0, 63.0);
    ui.t.caixa(ret(f.x, f.y, f.w, 1.0), 0.0, c.linha());
    let nome = m.nome(g);
    m.conta_em = ret(r.x + 40.0, f.y + 10.0, ui.t.letras.largura(&nome, 13.0, false) + 66.0, 44.0);
    ui.toque(m.conta_em, 6.0, m.acao_da_conta(g));
    let av = ret(r.x + 50.0, f.y + 16.0, 32.0, 32.0);
    avatar(ui, &nome, av);
    ui.texto(&nome, 13.0, c.texto, ret(av.dir() + 12.0, f.y, 240.0, 64.0));
    let casa = dados::casa().to_string_lossy().into_owned();
    for (i, (g, ac)) in [('\u{F024B}', abrir(&casa)), ('\u{F0493}', Acao::Cmd(vec!["configuracoes".into(), "inicio".into()])), ('\u{F0425}', Acao::Energia)].into_iter().enumerate() {
        let k = ret(r.dir() - 36.0 - 128.0 + i as f32 * 44.0, f.y + 12.0, 40.0, 40.0);
        ui.toque(k, 6.0, ac);
        ui.t.simbolo(g, 18.0, c.texto, k);
        m.energia_em = k;
    }
}
fn inicio(ui: &mut Ui, m: &mut Iniciar, a: &mut Apps, g: &Guardado, pref: &Value, q: Ret) {
    let c = ui.c;
    cabecalho(ui, ret(q.x, q.y, q.w, 32.0), &t("Fixado"), &t("Todos"), false, Acao::Pagina(Pagina::Todos));
    let f = m.lista(pref, a);
    let linhas = f.len().div_ceil(6);
    m.linha = m.linha.min(linhas.saturating_sub(3));
    let (lw, y0) = ((q.w / 6.0).floor(), q.y + 38.0);
    for (n, id) in f.iter().skip(m.linha * 6).take(18).enumerate() {
        let k = ret(q.x + (n % 6) as f32 * lw, y0 + (n / 6) as f32 * 88.0, lw, 88.0);
        let n = m.linha * 6 + n;
        estilos::bloco(ui, m, a, id, Some(n), k, 32.0, 2, m.foco == Some(n));
    }
    if linhas > 3 {
        let (h, n) = (264.0, linhas as f32);
        ui.t.caixa(ret(q.dir() + 8.0, y0 + h * m.linha as f32 / n, 3.0, h * 3.0 / n), 1.5, c.texto3());
    }
    if pref["recentes"] == false { return }
    let y = y0 + 264.0 + 18.0;
    cabecalho(ui, ret(q.x, y, q.w, 32.0), &t("Recomendado"), &if g.recentes.len() > 6 { t("Mais") } else { String::new() }, false, Acao::Pagina(Pagina::Recentes));
    if g.recentes.is_empty() { ui.t.texto(&t("Os arquivos que você abrir vão aparecer aqui."), 11.0, false, c.texto3(), ret(q.x, y + 48.0, q.w, 24.0), Al::Meio); }
    for (n, x) in g.recentes.iter().take(6).enumerate() {
        let k = ret(q.x + (n % 2) as f32 * (q.w / 2.0 + 4.0), y + 38.0 + (n / 2) as f32 * 50.0, q.w / 2.0 - 4.0, 48.0);
        if k.baixo() > q.baixo() + 8.0 { break }
        recente(ui, a, x, k, false);
    }
}
pub fn recente(ui: &mut Ui, a: &mut Apps, x: &Value, k: Ret, pasta: bool) {
    let s = |c: &str| x[c].as_str().unwrap_or("");
    let ic = a.tem_icone(s("icone")).then(|| a.icone(s("icone"))).flatten();
    let sub = if pasta { format!("{} · {}", quando(s("quando")), s("pasta")) } else { quando(s("quando")) };
    linha(ui, k, ic, '\u{F0214}', s("nome"), &sub, false, abrir(s("caminho")));
}
/// Lista rolável: ajusta o rolo e corta o desenho na área.
pub fn rolar(ui: &mut Ui, m: &mut Iniciar, total: f32, q: Ret) -> f32 {
    m.altura_lista = (total - q.h).max(0.0);
    m.rolo = m.rolo.clamp(0.0, m.altura_lista);
    if m.altura_lista > 0.0 { let h = (q.h * q.h / total).max(24.0); ui.t.caixa(ret(q.dir() + 8.0, q.y + (q.h - h) * m.rolo / m.altura_lista, 3.0, h), 1.5, ui.c.texto3()) }
    (ui.t.corte, m.area) = (Some(q), q);
    q.y - m.rolo
}
/// (id, nome, ícone, letra quando muda) de todos os aplicativos, por nome.
pub fn letras(a: &Apps) -> Vec<(String, String, String, Option<char>)> {
    let letra = |s: &str| simples(s).chars().next().filter(|c| c.is_ascii_alphabetic()).map_or('#', |c| c.to_ascii_uppercase());
    a.lista.iter().scan(' ', |u, x| { let c = letra(&x.nome); let n = (c != *u).then_some(c); *u = c; Some((x.id.clone(), x.nome.clone(), x.icone.clone(), n)) }).collect()
}
fn todos(ui: &mut Ui, m: &mut Iniciar, a: &mut Apps, q: Ret) {
    cabecalho(ui, ret(q.x, q.y, q.w, 32.0), &t("Todos"), &t("Voltar"), true, Acao::Pagina(Pagina::Inicio));
    let q = ret(q.x, q.y + 38.0, q.w, q.h - 38.0);
    let l = letras(a);
    let total: f32 = l.iter().map(|x| if x.3.is_some() { 72.0 } else { 42.0 }).sum();
    if let (true, Some(f)) = (std::mem::take(&mut m.seguir), m.foco) {
        let y: f32 = l.iter().take(f + 1).map(|x| if x.3.is_some() { 72.0 } else { 42.0 }).sum();
        m.rolo = m.rolo.clamp((y - q.h).max(0.0), (y - 72.0).max(0.0).max((y - q.h).max(0.0)));
    }
    let mut y = rolar(ui, m, total, q);
    for (i, (id, nome, ic, n)) in l.into_iter().enumerate() {
        if let Some(n) = n {
            if y + 30.0 > q.y && y < q.baixo() { ui.t.texto(&n.to_string(), 12.0, true, ui.c.texto2(), ret(q.x + 14.0, y + 6.0, 40.0, 24.0), Al::Esq); }
            y += 30.0;
        }
        // só o que aparece é desenhado (e só esses ícones são carregados)
        if y + 42.0 > q.y && y < q.baixo() { let ic = a.icone(&ic); linha(ui, ret(q.x, y, q.w, 40.0), ic, ' ', &nome, "", m.foco == Some(i), Acao::App(id)) }
        y += 42.0;
    }
    ui.t.corte = None;
}
fn recentes(ui: &mut Ui, m: &mut Iniciar, a: &mut Apps, g: &Guardado, q: Ret) {
    cabecalho(ui, ret(q.x, q.y, q.w, 32.0), &t("Recomendado"), &t("Voltar"), true, Acao::Pagina(Pagina::Inicio));
    let q = ret(q.x, q.y + 38.0, q.w, q.h - 38.0);
    let y = rolar(ui, m, g.recentes.len() as f32 * 50.0, q);
    for (n, x) in g.recentes.iter().enumerate() { recente(ui, a, x, ret(q.x, y + n as f32 * 50.0, q.w, 48.0), true) }
    ui.t.corte = None;
}
pub fn resultados(ui: &mut Ui, m: &mut Iniciar, a: &mut Apps, q: Ret) {
    let c = ui.c;
    if m.achados.is_empty() { ui.t.texto(&format!("{}{}”", t("Nenhum resultado para “"), m.texto), 13.0, false, c.texto3(), q, Al::Meio); return }
    m.sel = m.sel.min(m.achados.len() - 1);
    ui.texto(&t("Melhor correspondência"), 11.0, c.texto2(), ret(q.x, q.y, q.w, 22.0));
    let e = ret(q.x, q.y + 26.0, (q.w * 0.52).floor(), q.h - 26.0);
    // a seleção do teclado sempre fica visível
    let (alto, s) = (50.0, m.sel as f32 * 50.0);
    if m.rolo > s { m.rolo = s }
    if m.rolo < s + alto - e.h { m.rolo = s + alto - e.h }
    let y = rolar(ui, m, m.achados.len() as f32 * alto, e);
    for (n, x) in m.achados.iter().enumerate() {
        let ic = if x.icone.is_empty() || (x.glifo != ' ' && !a.tem_icone(&x.icone)) { None } else { a.icone(&x.icone) };
        linha(ui, ret(e.x, y + n as f32 * alto, e.w, 48.0), ic, x.glifo, &x.titulo, &x.sub, n == m.sel, Acao::Resultado(n));
    }
    ui.t.corte = None;
    let x = &m.achados[m.sel];
    let d = ret(e.dir() + 16.0, e.y, q.w - e.w - 16.0, e.h);
    ui.t.caixa(d, 8.0, c.texto.alfa(0.04));
    ui.t.borda(d, 8.0, c.linha());
    let i = ret(d.x + d.w / 2.0 - 32.0, d.y + 36.0, 64.0, 64.0);
    match (!x.icone.is_empty()).then(|| a.icone(&x.icone)).flatten() { Some(p) => ui.t.imagem(&p, i, 1.0), None => ui.t.simbolo(x.glifo, 48.0, c.texto2(), i) }
    let mut y = i.baixo() + 14.0;
    for l in ui.t.letras.quebrar(&x.titulo, 17.0, d.w - 24.0, 2) { ui.t.texto(&l, 17.0, false, c.texto, ret(d.x + 12.0, y, d.w - 24.0, 24.0), Al::Meio); y += 24.0 }
    for l in ui.t.letras.quebrar(&x.sub, 11.0, d.w - 24.0, 3) { ui.t.texto(&l, 11.0, false, c.texto3(), ret(d.x + 12.0, y + 4.0, d.w - 24.0, 16.0), Al::Meio); y += 16.0 }
    ui.t.caixa(ret(d.x + 16.0, y + 16.0, d.w - 32.0, 1.0), 0.0, c.linha());
    let k = ret(d.x + 16.0, y + 28.0, d.w - 32.0, 36.0);
    ui.toque(k, 6.0, Acao::Resultado(m.sel));
    ui.t.simbolo('\u{F03CC}', 15.0, c.realce(), ret(k.x + 10.0, k.y, 18.0, 36.0));
    ui.texto(&t("Abrir"), 13.0, c.texto, ret(k.x + 38.0, k.y, k.w - 40.0, 36.0));
}
fn por_cima(ui: &mut Ui, m: &Iniciar, a: &Apps, g: &Guardado, pref: &Value, r: Ret, tela: (f32, f32)) {
    use crate::paineis::{desenhar_menu, Item, Menu};
    let c = ui.c;
    if m.energia {
        let l = Menu { titulo: String::new(), itens: ENERGIA.iter().map(|(k, n, g)| Item::novo(t(n), *g, Acao::Pedir(k))).collect() };
        let b = m.energia_em;
        // acima do botão; no trilho do compacto, ao lado dele
        desenhar_menu(ui, &l, |w, h| if b.x - r.x < 60.0 { ret(b.dir() + 10.0, b.baixo() - h, w, h) } else { ret(b.dir() - w, b.y - 6.0 - h, w, h) });
    } else if m.conta {
        let mut v = vec![Item::novo(t("Configurações da conta"), '\u{F0493}', Acao::Cmd(vec!["configuracoes".into(), "contas".into()])), Item::linha()];
        v.extend(g.outros.iter().map(|(l, n)| Item::novo(format!("{}{n}", t("Trocar para ")), '\u{F0004}', Acao::Trocar(l.clone()))));
        let b = m.conta_em;
        desenhar_menu(ui, &Menu { titulo: String::new(), itens: v }, |w, h| if b.x - r.x < 20.0 { ret(b.dir() + 10.0, b.baixo() - h, w, h) } else { ret(b.x.min(tela.0 - w - 8.0), b.y - 6.0 - h, w, h) });
    } else if let Some((id, x, y)) = &m.contexto {
        let (ini, bar) = (fixados(pref, a).contains(id), g.barra.contains(id));
        let mut v = vec![Item::novo(t("Abrir"), '\u{F03CC}', Acao::App(id.clone())), Item::linha()];
        if ini { v.push(Item::novo(t("Mover para a frente"), '\u{F0793}', Acao::Frente(id.clone()))) }
        v.push(Item::novo(t(if ini { "Desafixar do Iniciar" } else { "Fixar no Iniciar" }), if ini { '\u{F0404}' } else { '\u{F0403}' }, Acao::FixarInicio(id.clone(), !ini)));
        v.push(Item::novo(t(if bar { "Desafixar da barra de tarefas" } else { "Fixar na barra de tarefas" }), if bar { '\u{F0404}' } else { '\u{F0403}' }, Acao::FixarBarra(id.clone(), !bar)));
        v.push(Item::linha());
        v.push(Item::novo(t("Desinstalar"), '\u{F01B4}', Acao::Remover(id.clone())));
        let nome = a.app(id).map(|x| x.nome.clone()).unwrap_or_default();
        desenhar_menu(ui, &Menu { titulo: nome, itens: v }, |w, h| ret(x.min(tela.0 - w - 8.0), y.min(tela.1 - h - 8.0), w, h));
    } else if m.pedir.is_some() || m.remover.is_some() {
        let (tit, desc, cmd, nome) = match (&m.remover, m.pedir) {
            (Some(id), _) => (format!("{} {}?", t("Desinstalar"), a.app(id).map(|x| x.nome.as_str()).unwrap_or(id)), t("O aplicativo será removido do computador."), desinstalar(id), t("Desinstalar")),
            (_, k) => { let k = k.unwrap_or(""); let (x, y, z, _) = energia(k); (x, y, z, t(ENERGIA.iter().find(|e| e.0 == k).map_or("", |e| e.1))) }
        };
        ui.t.caixa(r, 10.0, Cor(0, 0, 0, 255).alfa(0.45));
        let d = ret(r.x + (r.w - 420.0) / 2.0, r.y + (r.h - 190.0) / 2.0, 420.0, 190.0);
        ui.cartao(d, 10.0);
        ui.t.texto(&tit, 16.0, true, c.texto, ret(d.x + 24.0, d.y + 20.0, 372.0, 26.0), Al::Esq);
        for (i, l) in ui.t.letras.quebrar(&desc, 12.0, 372.0, 3).iter().enumerate() { ui.texto(l, 12.0, c.texto2(), ret(d.x + 24.0, d.y + 54.0 + i as f32 * 18.0, 372.0, 18.0)); }
        for (i, (s, ac)) in [(t("Cancelar"), Acao::FecharSub), (nome, Acao::Cmd(cmd))].into_iter().enumerate() {
            let b = ret(d.x + 24.0 + i as f32 * 190.0, d.baixo() - 56.0, 182.0, 36.0);
            ui.t.caixa(b, 6.0, if i == 1 { c.realce() } else { c.texto.alfa(0.08) });
            ui.toque(b, 6.0, ac);
            ui.t.texto(&s, 13.0, i == 1, if i == 1 { c.sobre_realce() } else { c.texto }, b, Al::Meio);
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn pesquisa() {
        let a = Apps::ler("pt_BR");
        let g = Guardado::default();
        // página de Configurações pelo sinônimo, sem acento
        let v = procurar("wallpaper", &a, &g, &[]);
        assert!(v.iter().any(|x| matches!(&x.acao, Acao::Cmd(c) if c[1] == "personalizacao")), "{v:?}");
        // pergunta vai para o Draco primeiro; palavra solta deixa o Draco por último
        assert!(procurar("como abrir um arquivo", &a, &g, &[])[0].titulo.contains("como abrir"));
        assert!(procurar("wallpaper", &a, &g, &[]).last().unwrap().sub.contains("IA") || !dados::portugues());
        assert_eq!(equivalentes("excel")[0].0, "Microsoft Excel");
        assert!(procurar("   ", &a, &g, &[]).is_empty());
    }
}
