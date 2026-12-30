//! Traduções: o português é a chave; os catálogos são os mesmos dos outros componentes do Simba OS.
use std::{collections::HashMap, sync::LazyLock};

fn lingua() -> String {
    let l = ["SIMBA_IDIOMA", "LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|v| std::env::var(v).ok().filter(|x| !x.is_empty()));
    let l = l.unwrap_or_else(|| "pt_BR".into());
    let l = l.split(['.', '@']).next().unwrap_or("").to_string();
    if l == "C" || l == "POSIX" { "en".into() } else { l }
}

static MAPA: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let l = lingua();
    let mut m = HashMap::new();
    if l.is_empty() || l.starts_with("pt") {
        return m;
    }
    let mut juntar = |s: &str| m.extend(serde_json::from_str::<HashMap<String, String>>(s).unwrap_or_default());
    let curta = l.split('_').next().unwrap_or("");
    if curta == "en" {
        juntar(include_str!("../dados/en.json"));
    }
    for n in [curta, &l] {
        juntar(&std::fs::read_to_string(format!("/usr/share/simba-apps/idiomas/{n}.json")).unwrap_or_default());
    }
    m
});

pub static DECIMAL: LazyLock<&str> = LazyLock::new(|| if lingua().starts_with("pt") { "," } else { "." });

pub fn t(s: &str) -> String {
    if MAPA.is_empty() {
        return s.into();
    }
    if let Some(v) = MAPA.get(s) {
        return v.clone();
    }
    let meio = s.trim();
    MAPA.get(meio).map(|v| s.replacen(meio, v, 1)).unwrap_or_else(|| s.into())
}

pub fn com(s: &str, args: &[&dyn std::fmt::Display]) -> String {
    let mut r = t(s);
    for (n, a) in args.iter().enumerate() {
        r = r.replace(&format!("%{}", n + 1), &a.to_string());
    }
    r
}

/// tf!("%1 de %2", a, b)
#[macro_export]
macro_rules! tf {
    ($s:expr $(, $a:expr)+ $(,)?) => { $crate::idioma::com($s, &[$(&$a),+]) };
}

/// Função com referência fraca: `fr!(j, _, x => corpo)`. Nada de ciclo widget → sinal → widget.
#[macro_export]
macro_rules! fr {
    ($j:ident, => $b:expr) => {{
        let fraco = std::rc::Rc::downgrade(&$j);
        move || if let Some($j) = fraco.upgrade() { let _ = $b; }
    }};
    ($j:ident, $($p:tt $(: $t:ty)?),+ => $b:expr) => {{
        let fraco = std::rc::Rc::downgrade(&$j);
        move |$($p $(: $t)?),*| if let Some($j) = fraco.upgrade() { let _ = $b; }
    }};
}
