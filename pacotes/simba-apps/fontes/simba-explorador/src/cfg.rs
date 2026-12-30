//! Configuração, uma só para todas as janelas: ~/.config/explorador/editorial.json.
//! Na 1ª vez aproveita o que já havia no config.json do Explorador anterior.
use crate::util::HOME;
use gtk::glib;
use serde_json::{Map, Value, json};
use std::{cell::RefCell, fs, path::PathBuf};

fn arquivo() -> PathBuf {
    HOME.join(".config/explorador/editorial.json")
}

thread_local! {
    static C: RefCell<Map<String, Value>> = RefCell::new(ler());
    static PENDENTE: RefCell<Option<glib::SourceId>> = const { RefCell::new(None) };
}

fn json_de(p: PathBuf) -> Option<Map<String, Value>> {
    serde_json::from_str(&fs::read_to_string(p).ok()?).ok()
}

fn ler() -> Map<String, Value> {
    let Value::Object(mut m) = json!({
        "fixados": crate::util::pastas().iter().map(|p| p.caminho.clone()).collect::<Vec<_>>(),
        "favoritos": [], "visao": "detalhes", "ordem": "nome", "desc": false, "ocultos": false, "extensoes": true,
        "painel": "", "lateral": 230, "abrirEm": "inicio", "cliqueUnico": false, "visaoPorPasta": {},
        "pcExpandido": true, "remotoExpandido": true, "aparencia": "sistema", "capa": "grande", "capas": {}, "cartoes": true, "pastasDoTema": false
    }) else { unreachable!() };
    if let Some(c) = json_de(arquivo()) {
        m.extend(c);
    } else if let Some(c) = json_de(HOME.join(".config/explorador/config.json")) {
        for k in ["fixados", "favoritos", "ocultos", "extensoes", "abrirEm", "cliqueUnico", "pcExpandido", "remotoExpandido", "painel"] {
            if let Some(v) = c.get(k) {
                m.insert(k.into(), v.clone());
            }
        }
    }
    m
}

pub fn v(k: &str) -> Value {
    C.with_borrow(|c| c.get(k).cloned().unwrap_or(Value::Null))
}
pub fn s(k: &str) -> String {
    v(k).as_str().unwrap_or("").into()
}
pub fn b(k: &str) -> bool {
    v(k).as_bool().unwrap_or(false)
}
pub fn lista(k: &str) -> Vec<String> {
    v(k).as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(Into::into)).collect()).unwrap_or_default()
}
pub fn por(k: &str, chave: &str) -> Value {
    C.with_borrow(|c| c.get(k).and_then(|m| m.get(chave)).cloned().unwrap_or(Value::Null))
}

pub fn por_grava(k: &str, chave: &str, v: Option<Value>) {
    C.with_borrow_mut(|c| {
        if let Some(m) = c.entry(k).or_insert_with(|| json!({})).as_object_mut() {
            match v {
                Some(v) => {
                    m.shift_remove(chave);
                    m.insert(chave.into(), v);
                }
                None => {
                    m.shift_remove(chave);
                }
            }
            while m.len() > 400 {
                let k = m.keys().next().cloned().unwrap();
                m.shift_remove(&k);
            }
        }
    });
    adiar();
}

pub fn grava(k: &str, v: impl Into<Value>) {
    let v = v.into();
    if C.with_borrow_mut(|c| c.insert(k.into(), v.clone())) != Some(v) {
        adiar();
    }
}

fn adiar() {
    PENDENTE.with_borrow_mut(|p| {
        if p.is_none() {
            *p = Some(glib::timeout_add_local_once(std::time::Duration::from_millis(400), || {
                PENDENTE.with_borrow_mut(|p| p.take());
                escrever();
            }));
        }
    });
}

/// Grava já o que estiver pendente (janela fechando).
pub fn descarregar() {
    if let Some(id) = PENDENTE.with_borrow_mut(|p| p.take()) {
        id.remove();
        escrever();
    }
}

fn escrever() {
    let a = arquivo();
    let _ = fs::create_dir_all(a.parent().unwrap());
    let tmp = a.with_extension("tmp");
    let txt = C.with_borrow(|c| serde_json::to_string_pretty(c).unwrap_or_default());
    if fs::write(&tmp, txt).is_ok() {
        let _ = fs::rename(tmp, a);
    }
}
