//! Lê a configuração em Lua (a mesma do compositor: simba.*, o.*) e guarda o resultado.

use mlua::{Function, Lua, LuaSerdeExt, Table, Value as LV, Variadic};
use regex::Regex;
use serde_json::{json, Value};
use smithay::input::keyboard::{keysyms, xkb, Keysym, ModifiersState};
use std::{cell::RefCell, path::PathBuf, rc::Rc};

#[derive(Debug, Clone)]
pub struct Acao {
    pub nome: String,
    pub args: Vec<Value>,
}
impl Acao {
    pub fn texto(&self, i: usize) -> Option<&str> {
        self.args.get(i)?.as_str()
    }
    /// Campo da tabela passada como primeiro argumento.
    pub fn campo(&self, nome: &str) -> Option<&Value> {
        self.args.first()?.get(nome).filter(|v| !v.is_null())
    }
}

#[derive(Default)]
struct Troca {
    acoes: Vec<Acao>,
    timers: Vec<(i64, u64, bool)>,
    retrato: Value,
    mudou: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Gatilho {
    Tecla(Keysym),
    Codigo(u32),
    Botao(u32),
    /// true = para cima
    Roda(bool),
    Interruptor(bool),
}

#[derive(Debug, Clone)]
pub struct Atalho {
    pub indice: usize,
    pub mods: u8,
    pub gatilho: Gatilho,
    pub soltar: bool,
    pub bloqueado: bool,
    pub repete: bool,
    pub deixa_passar: bool,
    pub descricao: String,
    pub tecla: String,
}

pub const SHIFT: u8 = 1;
pub const CTRL: u8 = 4;
pub const ALT: u8 = 8;
pub const SUPER: u8 = 64;

pub fn mods_de(m: &ModifiersState) -> u8 {
    (m.shift as u8) * SHIFT | (m.ctrl as u8) * CTRL | (m.alt as u8) * ALT | (m.logo as u8) * SUPER
}

/// "SUPER + SHIFT + R" → modificadores e gatilho.
pub fn ler_teclas(texto: &str) -> Option<(u8, Gatilho)> {
    let partes: Vec<&str> = texto.split('+').map(str::trim).filter(|p| !p.is_empty()).collect();
    let (ultima, antes) = partes.split_last()?;
    let mut mods = 0;
    for m in antes {
        mods |= match m.to_ascii_uppercase().as_str() {
            "SUPER" | "MOD4" | "WIN" | "LOGO" => SUPER,
            "SHIFT" => SHIFT,
            "CTRL" | "CONTROL" => CTRL,
            "ALT" | "MOD1" => ALT,
            _ => return None,
        };
    }
    let b = ultima.to_ascii_lowercase();
    let gatilho = if let Some(n) = b.strip_prefix("code:") {
        Gatilho::Codigo(n.parse().ok()?)
    } else if let Some(n) = b.strip_prefix("mouse:") {
        Gatilho::Botao(n.parse().ok()?)
    } else if b == "mouse_up" || b == "mouse_down" {
        Gatilho::Roda(b == "mouse_up")
    } else if let Some(r) = b.strip_prefix("switch:") {
        Gatilho::Interruptor(r.starts_with("on"))
    } else {
        let s = xkb::keysym_from_name(ultima, xkb::KEYSYM_CASE_INSENSITIVE);
        // sem diferença entre maiúscula e minúscula: guarda sempre a versão minúscula
        let s = if s.raw() == keysyms::KEY_NoSymbol { return None } else { minuscula(s) };
        Gatilho::Tecla(s)
    };
    Some((mods, gatilho))
}

pub fn minuscula(s: Keysym) -> Keysym {
    match s.key_char() {
        Some(c) if c.is_uppercase() => Keysym::from_char(c.to_lowercase().next().unwrap_or(c)),
        _ => s,
    }
}

#[derive(Debug, Clone, Default)]
pub struct Regra {
    classe: Option<Regex>,
    titulo: Option<Regex>,
    etiqueta: Option<String>,
    xwayland: Option<bool>,
    flutua: Option<bool>,
    impossivel: bool,
    pub efeitos: Value,
}

/// O que as regras decidiram para uma janela.
#[derive(Debug, Clone, Default)]
pub struct Decisao {
    pub etiquetas: Vec<String>,
    pub flutua: Option<bool>,
    pub centro: bool,
    pub tamanho: Option<(i32, i32)>,
    /// Regra `move`: contas de x e y, com monitor_w/h e window_w/h.
    pub lugar: Option<(String, String)>,
    pub sem_foco_inicial: bool,
    pub opacidade: (f32, f32),
    pub area: Option<String>,
    pub fixa: bool,
    pub sem_foco: bool,
    pub sem_captura: bool,
    pub sem_desfoque: bool,
    pub estilo_anim: Option<String>,
    pub tela_cheia: bool,
    /// Barra de título imposta por regra; None segue o que o app negociou.
    pub barra: Option<bool>,
}

/// `simba.gesture`: quantos dedos, para onde, e se troca de área de trabalho (senão roda a ação do Lua).
#[derive(Clone, Debug)]
pub struct Gesto { pub dedos: u32, pub direcao: String, pub area: bool, pub indice: usize }

pub struct Config {
    lua: Lua,
    troca: Rc<RefCell<Troca>>,
    pub arquivo: PathBuf,
    pub atalhos: Vec<Atalho>,
    pub regras: Vec<Regra>,
    pub camadas: Vec<(Regex, Value)>,
    pub monitores: Vec<Value>,
    pub aparelhos: Vec<Value>,
    pub gestos: Vec<Gesto>,
    pub ambiente: Vec<(String, String)>,
    pub geral: Value,
    pub erros: Vec<String>,
    pub folhas: std::collections::HashMap<String, crate::animacao::Folha>,
}

/// Configurações › Janelas › Botões de janela: {"mostrar": [regex], "ocultar": [regex]}.
fn barra_pedida(lista: &str, classe: &str) -> Option<bool> {
    let v: Value = serde_json::from_str(lista).ok()?;
    [("mostrar", true), ("ocultar", false)].into_iter().find_map(|(k, r)| {
        let casa = |x: &Value| x.as_str().and_then(|x| Regex::new(x).ok()).is_some_and(|x| x.is_match(classe));
        v.get(k)?.as_array()?.iter().any(casa).then_some(r)
    })
}

fn inteira(s: &str) -> Option<Regex> {
    Regex::new(&format!("^(?:{s})$")).ok()
}

impl Config {
    pub fn nova(arquivo: PathBuf) -> Self {
        let mut c = Config {
            lua: Lua::new(),
            troca: Rc::default(),
            arquivo,
            atalhos: vec![],
            regras: vec![],
            camadas: vec![],
            monitores: vec![],
            aparelhos: vec![],
            gestos: vec![],
            ambiente: vec![],
            geral: json!({}),
            erros: vec![],
            folhas: Default::default(),
        };
        c.recarregar();
        c
    }

    pub fn recarregar(&mut self) {
        self.erros.clear();
        // configuração pede para ser lida do zero: um Lua novo a cada recarga
        let retrato = std::mem::take(&mut self.troca.borrow_mut().retrato);
        self.lua = Lua::new();
        self.troca = Rc::new(RefCell::new(Troca { retrato, ..Default::default() }));
        if let Err(e) = self.preparar() {
            self.erros.push(format!("prelude: {e}"));
        }
        match std::fs::read_to_string(&self.arquivo) {
            Ok(t) => {
                if let Err(e) = self.lua.load(t).set_name(format!("@{}", self.arquivo.display())).exec() {
                    self.erros.push(e.to_string());
                }
            }
            Err(e) => self.erros.push(format!("{}: {e}", self.arquivo.display())),
        }
        self.troca.borrow_mut().mudou = true;
        self.colher();
    }

    fn preparar(&self) -> mlua::Result<()> {
        let (g, lua) = (self.lua.globals(), &self.lua);
        let t = self.troca.clone();
        g.set("__acao", lua.create_function(move |lua, (nome, args): (String, Variadic<LV>)| {
            let args = args.into_iter().map(|v| lua.from_value(v).unwrap_or(Value::Null)).collect();
            t.borrow_mut().acoes.push(Acao { nome, args });
            Ok(())
        })?)?;
        let t = self.troca.clone();
        g.set("__timer", lua.create_function(move |_, (id, ms, rep): (i64, f64, bool)| {
            t.borrow_mut().timers.push((id, ms.max(1.0) as u64, rep));
            Ok(())
        })?)?;
        let t = self.troca.clone();
        g.set("__mudou", lua.create_function(move |_, ()| {
            t.borrow_mut().mudou = true;
            Ok(())
        })?)?;
        let t = self.troca.clone();
        g.set("__retrato", lua.create_function(move |lua, nome: String| {
            let t = t.borrow();
            lua.to_value(t.retrato.get(&nome).unwrap_or(&json!([])))
        })?)?;
        lua.load(include_str!("prelude.lua")).set_name("=prelude").exec()
    }

    /// Passa para Rust o que o Lua registrou (atalhos, regras, opções).
    fn colher(&mut self) {
        if !std::mem::take(&mut self.troca.borrow_mut().mudou) {
            return;
        }
        if let Err(e) = self.colher_tudo() {
            self.erros.push(e.to_string());
        }
    }

    fn colher_tudo(&mut self) -> mlua::Result<()> {
        let g = self.lua.globals();
        self.geral = self.lua.from_value(g.get("__cfg")?)?;
        self.monitores = g.get::<Table>("__monitores")?.sequence_values::<LV>()
            .filter_map(|v| self.lua.from_value(v.ok()?).ok()).collect();
        self.aparelhos = g.get::<Table>("__aparelhos")?.sequence_values::<LV>()
            .filter_map(|v| self.lua.from_value(v.ok()?).ok()).collect();
        self.gestos = g.get::<Table>("__gestos")?.sequence_values::<Table>().enumerate().filter_map(|(i, t)| {
            let t = t.ok()?;
            Some(Gesto { dedos: t.get(1).or(t.get("fingers")).ok()?, direcao: t.get("direction").ok()?, area: t.get::<LV>("action").ok()?.as_string().is_some_and(|s| s == "workspace"), indice: i + 1 })
        }).collect();
        self.ambiente = g.get::<Table>("__env")?.sequence_values::<Table>()
            .filter_map(|t| { let t = t.ok()?; Some((t.get(1).ok()?, t.get(2).ok()?)) }).collect();
        self.folhas = crate::animacao::ler_folhas(&self.lua.from_value(g.get("__curvas")?)?, &self.lua.from_value(g.get("__animacoes")?)?);
        self.atalhos.clear();
        for (i, b) in g.get::<Table>("__binds")?.sequence_values::<Table>().enumerate() {
            let b = b?;
            let teclas: String = b.get("teclas")?;
            let Some((mods, gatilho)) = ler_teclas(&teclas) else {
                self.erros.push(format!("atalho não reconhecido: {teclas}"));
                continue;
            };
            let o: Table = b.get("o")?;
            let liga = |n: &str| o.get::<Option<bool>>(n).ok().flatten().unwrap_or(false);
            self.atalhos.push(Atalho {
                indice: i + 1,
                mods,
                gatilho,
                soltar: liga("release"),
                bloqueado: liga("locked"),
                repete: liga("repeating"),
                deixa_passar: liga("non_consuming"),
                descricao: o.get::<Option<String>>("description").ok().flatten().unwrap_or_default(),
                tecla: teclas.rsplit('+').next().unwrap_or("").trim().to_string(),
            });
        }
        self.regras.clear();
        for r in g.get::<Table>("__regras")?.sequence_values::<LV>() {
            let v: Value = self.lua.from_value(r?)?;
            let m = v.get("match").cloned().unwrap_or(Value::Null);
            let mut r = Regra { efeitos: v, ..Default::default() };
            for (k, x) in m.as_object().into_iter().flatten() {
                match (k.as_str(), x) {
                    ("class", Value::String(s)) => { r.classe = inteira(s); r.impossivel |= r.classe.is_none() }
                    ("title", Value::String(s)) => { r.titulo = inteira(s); r.impossivel |= r.titulo.is_none() }
                    ("tag", Value::String(s)) => r.etiqueta = Some(s.clone()),
                    ("xwayland", Value::Bool(b)) => r.xwayland = Some(*b),
                    ("float", Value::Bool(b)) => r.flutua = Some(*b),
                    ("fullscreen" | "pin", Value::Bool(false)) => {}
                    // condição que ainda não sabemos avaliar: melhor não aplicar do que aplicar em tudo
                    _ => r.impossivel = true,
                }
            }
            self.regras.push(r);
        }
        self.camadas = g.get::<Table>("__camadas")?.sequence_values::<LV>()
            .filter_map(|v| {
                let v: Value = self.lua.from_value(v.ok()?).ok()?;
                Some((inteira(v["match"]["namespace"].as_str()?)?, v))
            }).collect();
        for e in g.get::<Table>("__erros")?.sequence_values::<String>() {
            self.erros.push(e?);
        }
        g.set("__erros", self.lua.create_table()?)?;
        Ok(())
    }

    pub fn opcao(&self, nome: &str) -> Option<&Value> {
        nome.split([':', '.']).try_fold(&self.geral, |v, p| v.get(p))
    }
    pub fn numero(&self, nome: &str, padrao: f64) -> f64 {
        self.opcao(nome).and_then(Value::as_f64).unwrap_or(padrao)
    }
    pub fn texto(&self, nome: &str) -> &str {
        self.opcao(nome).and_then(Value::as_str).unwrap_or("")
    }
    pub fn ligado(&self, nome: &str, padrao: bool) -> bool {
        self.opcao(nome).and_then(Value::as_bool).unwrap_or(padrao)
    }

    pub fn retratar(&self, retrato: Value) {
        self.troca.borrow_mut().retrato = retrato;
    }

    /// Roda algo no Lua e devolve as ações pedidas.
    fn rodar(&mut self, f: impl FnOnce(&Lua) -> mlua::Result<()>) -> Result<(), String> {
        let r = f(&self.lua).map_err(|e| e.to_string());
        self.colher();
        r
    }
    pub fn avaliar(&mut self, codigo: &str) -> Result<(), String> {
        self.rodar(|l| l.load(codigo).set_name("=eval").exec())
    }
    pub fn despachar(&mut self, expr: &str) -> Result<(), String> {
        self.avaliar(&format!("simba.dispatch({expr}\n)"))
    }
    pub fn disparar_atalho(&mut self, indice: usize) -> Result<(), String> {
        self.rodar(|l| l.globals().get::<Function>("__disparar")?.call(indice))
    }
    pub fn disparar_gesto(&mut self, indice: usize) -> Result<(), String> {
        self.rodar(|l| l.globals().get::<Function>("__gesto")?.call(indice))
    }
    pub fn disparar_timer(&mut self, id: i64) -> bool {
        let mut segue = false;
        let r = self.rodar(|l| {
            segue = l.globals().get::<Function>("__disparar_timer")?.call(id)?;
            Ok(())
        });
        if let Err(e) = r { self.erros.push(e) }
        segue
    }
    pub fn evento(&mut self, nome: &str) {
        let _ = self.rodar(|l| l.globals().get::<Function>("__evento")?.call(Variadic::from_iter([nome])));
    }
    pub fn tomar_acoes(&self) -> Vec<Acao> {
        std::mem::take(&mut self.troca.borrow_mut().acoes)
    }
    pub fn tomar_timers(&self) -> Vec<(i64, u64, bool)> {
        std::mem::take(&mut self.troca.borrow_mut().timers)
    }

    /// Aplica as regras de janela na ordem em que foram escritas (a última vence).
    pub fn decidir(&self, classe: &str, titulo: &str, xwayland: bool) -> Decisao {
        let mut d = Decisao { opacidade: (1.0, 1.0), ..Default::default() };
        // relido a cada janela nova: a mudança em Configurações vale na hora
        let lista = std::env::var("HOME").ok().and_then(|h| std::fs::read_to_string(h + "/.config/botoes-janela/config.json").ok());
        d.barra = lista.and_then(|l| barra_pedida(&l, classe));
        for r in &self.regras {
            let casa = !r.impossivel
                && r.classe.as_ref().is_none_or(|x| x.is_match(classe))
                && r.titulo.as_ref().is_none_or(|x| x.is_match(titulo))
                && r.xwayland.is_none_or(|x| x == xwayland)
                && r.flutua.is_none_or(|x| d.flutua.unwrap_or(false) == x)
                && r.etiqueta.as_ref().is_none_or(|t| d.etiquetas.contains(t));
            if !casa { continue }
            for (k, v) in r.efeitos.as_object().into_iter().flatten() {
                match (k.as_str(), v) {
                    ("tag", Value::String(t)) => mudar_etiqueta(&mut d.etiquetas, t),
                    ("float", Value::Bool(b)) => d.flutua = Some(*b),
                    ("tile", Value::Bool(b)) => d.flutua = Some(!b),
                    ("center", Value::Bool(b)) => d.centro = *b,
                    ("pin", Value::Bool(b)) => d.fixa = *b,
                    ("no_focus", Value::Bool(b)) => d.sem_foco = *b,
                    ("no_initial_focus", Value::Bool(b)) => d.sem_foco_inicial = *b,
                    ("move", Value::Array(a)) => if let [x, y] = &a[..] {
                        let t = |v: &Value| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string());
                        d.lugar = Some((t(x), t(y)));
                    }
                    ("no_blur", Value::Bool(b)) => d.sem_desfoque = *b,
                    ("no_screen_share", Value::Bool(b)) => d.sem_captura = *b,
                    ("animation", Value::String(t)) => d.estilo_anim = Some(t.clone()),
                    ("no_anim", Value::Bool(true)) => d.estilo_anim = Some("none".into()),
                    ("decorate", Value::Bool(false)) => d.barra = Some(false),
                    ("fullscreen", Value::Bool(b)) => d.tela_cheia = *b,
                    ("size", Value::Array(a)) => {
                        if let [Some(w), Some(h)] = [a.first(), a.get(1)].map(|v| v.and_then(Value::as_f64)) {
                            d.tamanho = Some((w as i32, h as i32));
                        }
                    }
                    ("opacity", v) => {
                        let t = v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string());
                        let n: Vec<f32> = t.split_whitespace().filter_map(|p| p.parse().ok()).collect();
                        if let Some(a) = n.first() { d.opacidade = (*a, *n.get(1).unwrap_or(a)) }
                    }
                    ("workspace", v) => {
                        d.area = v.as_str().map(|s| s.split(' ').next().unwrap_or(s).to_string()).or_else(|| Some(v.to_string()))
                    }
                    _ => {}
                }
            }
        }
        d
    }
}

pub fn mudar_etiqueta(lista: &mut Vec<String>, t: &str) {
    if let Some(n) = t.strip_prefix('-') {
        lista.retain(|e| e != n);
    } else {
        let n = t.strip_prefix('+').unwrap_or(t);
        if !lista.iter().any(|e| e == n) { lista.push(n.to_string()) }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    fn com(texto: &str) -> Config {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!("simba-cfg-{}-{}.lua", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::write(&p, texto).unwrap();
        let c = Config::nova(p.clone());
        let _ = std::fs::remove_file(p);
        c
    }

    #[test]
    fn atalhos_e_unbind() {
        let mut c = com(r#"simba.bind("SUPER + SPACE", simba.dsp.exec_cmd("a"), {})
            simba.bind("SUPER+W", function() simba.dispatch(janelas.lado(nil, "esquerda")) end, { locked = true })
            simba.unbind("super + space")"#);
        assert_eq!(c.erros, Vec::<String>::new());
        assert_eq!(c.atalhos.len(), 1);
        assert_eq!((c.atalhos[0].mods, c.atalhos[0].bloqueado), (SUPER, true));
        c.disparar_atalho(1).unwrap();
        let a = c.tomar_acoes();
        assert_eq!(a[0].nome, "janelas.lado");
    }
    #[test]
    fn argumento_nulo_nao_desloca_os_outros() {
        let mut c = com("");
        c.despachar(r#"janelas.lado(nil, "direita")"#).unwrap();
        let a = c.tomar_acoes();
        assert_eq!(a[0].texto(1), Some("direita"));
    }
    #[test]
    fn teclas() {
        assert_eq!(ler_teclas("SUPER + code:10"), Some((SUPER, Gatilho::Codigo(10))));
        assert_eq!(ler_teclas("CTRL + SHIFT + ESCAPE"), Some((CTRL | SHIFT, Gatilho::Tecla(Keysym::Escape))));
        assert_eq!(ler_teclas("SUPER + W"), Some((SUPER, Gatilho::Tecla(Keysym::w))));
        assert_eq!(ler_teclas("mouse_up"), Some((0, Gatilho::Roda(true))));
        assert_eq!(ler_teclas("FOO + W"), None);
    }
    #[test]
    fn regras_em_ordem_com_etiquetas() {
        let c = com(r#"simba.window_rule({ match = { class = ".*" }, tag = "+padrao" })
            simba.window_rule({ match = { class = "calc" }, float = true, size = { 900, 620 }, tag = "-padrao" })
            simba.window_rule({ match = { tag = "padrao" }, opacity = "0.98 0.9" })"#);
        let a = c.decidir("outro", "", false);
        assert_eq!((a.opacidade, a.flutua), ((0.98, 0.9), None));
        let b = c.decidir("calc", "", false);
        assert_eq!((b.opacidade, b.flutua, b.tamanho), ((1.0, 1.0), Some(true), Some((900, 620))));
        // a classe tem de casar inteira
        assert_eq!(c.decidir("calculadora", "", false).flutua, None);
    }
    #[test]
    fn opcoes_mescladas() {
        let mut c = com("simba.config({ input = { kb_layout = 'br', touchpad = { a = 1 } } }) simba.config({ input = { touchpad = { b = 2 } } })");
        assert_eq!((c.texto("input:kb_layout"), c.numero("input.touchpad.a", 0.0), c.numero("input.touchpad.b", 0.0)), ("br", 1.0, 2.0));
        c.avaliar("simba.config({ general = { gaps_in = 7 } })").unwrap();
        assert_eq!(c.numero("general:gaps_in", 0.0), 7.0);
        assert!(c.avaliar("isto nao e lua").is_err());
    }
    #[test]
    fn lista_de_botoes_de_janela() {
        let l = r#"{"mostrar": ["^imv$"], "ocultar": ["^com\\.simba\\.Configuracoes$"]}"#;
        assert_eq!([barra_pedida(l, "imv"), barra_pedida(l, "com.simba.Configuracoes"), barra_pedida(l, "foot"), barra_pedida("lixo", "imv")], [Some(true), Some(false), None, None]);
    }
    /// A configuração real desta máquina tem de carregar sem erro nenhum.
    #[test]
    fn configuracao_do_usuario() {
        let p = PathBuf::from(std::env::var("HOME").unwrap()).join(".config/compositor/compositor.lua");
        if !p.exists() { return }
        let c = Config::nova(p);
        assert_eq!(c.erros, Vec::<String>::new());
        assert!(c.atalhos.len() > 100, "só {} atalhos", c.atalhos.len());
        assert_eq!(c.decidir("com.simba.BoasVindas", "", false).tamanho, Some((900, 620)));
    }
}
