//! `simba-barra shell <alvo> <função> …`: atende os pedidos dos scripts (`simba-shell`).
//! Sai com 9 quando o pedido não existe aqui; o `simba-shell` da sessão nova decide o que fazer.

use crate::{avisos, cortina, dados, imagens, lembretes, luz, midia, projetar, sobreposta};
use std::{io::Write, os::unix::net::UnixStream, path::PathBuf};

pub const NAO_TEM: i32 = 9;

fn runtime() -> PathBuf { PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or("/tmp".into())) }
fn barra(p: &str) -> i32 { UnixStream::connect(runtime().join("simba-barra.sock")).and_then(|mut s| s.write_all(p.as_bytes())).map_or(1, |_| 0) }
/// Abre outra parte deste programa e volta logo, como os painéis antigos.
fn soltar(a: &[&str]) -> i32 {
    let Ok(eu) = std::env::current_exe() else { return 1 };
    let eu = eu.to_string_lossy().into_owned();
    let mut c = vec![eu.as_str()];
    c.extend(a);
    dados::soltar(&c);
    0
}
fn ok() -> i32 { println!("ok"); 0 }

/// Painéis que os atalhos e as Configurações abrem: (id antigo, o que abre aqui).
fn painel(id: &str) -> Option<&'static [&'static str]> {
    Some(match id {
        "simba.audio" | "simba.power" | "simba.media" => &["central"],
        "simba.network" => &["wifi"],
        "simba.bluetooth" => &["bluetooth"],
        "simba.clock" => &["calendario"],
        "simba.clipboard" => &["colar"],
        "simba.emojis" => &["emojis"],
        _ => return None,
    })
}
fn abrir(verbo: &str, id: &str, carga: &str) -> i32 {
    if let Some(p) = painel(id) { return if verbo == "hide" { barra("fechar") } else { barra(&p.join(" ")) } }
    match id {
        "simba.menu" => barra(&format!("sistema-menu {} {}", if verbo == "hide" { "fechar" } else { verbo }, if carga.is_empty() || carga == "{}" { r#"{"menu":"root"}"# } else { carga })),
        "simba.reminders" => if verbo == "hide" { lembretes::rodar("hide") } else { soltar(&["lembrete", verbo]) },
        "simba.image-picker" => if verbo == "hide" { sobreposta::mandar("imagens", "fechar"); 0 } else { !imagens::abrir_com(&serde_json::from_str(carga).unwrap_or_default()) as i32 },
        "simba.osd" => osd(carga),
        "simba.monitor" => { dados::soltar(&["configuracoes", "tela"]); 0 }
        _ => NAO_TEM,
    }
}
/// Super+Ctrl+número: conta os painéis daquele lado da barra, da esquerda para a direita.
fn contado(lado: &str, n: &str) -> i32 {
    let v = dados::json(dados::config().join("simba/shell.json"));
    let l = v["bar"]["layout"][lado].as_array().cloned().unwrap_or_default();
    let ids = l.iter().filter_map(|m| m["id"].as_str().or(m.as_str())).filter(|i| *i == "central" || painel(i).is_some());
    match n.parse::<usize>().ok().and_then(|n| ids.clone().nth(n.checked_sub(1)?)) { Some("central") => barra("central"), Some(i) => abrir("toggle", i, ""), None => 0 }
}
fn osd(carga: &str) -> i32 {
    // uma linha só: é assim que a barra separa os pedidos
    let v: serde_json::Value = serde_json::from_str(carga).unwrap_or_default();
    UnixStream::connect(runtime().join("simba-osd.sock")).and_then(|mut s| writeln!(s, "{v}")).map_or(1, |_| 0)
}

pub fn rodar(a: &[String]) -> i32 {
    let a: Vec<String> = if a.first().is_some_and(|x| x == "-q") { a[1..].to_vec() } else { a.to_vec() };
    let g = |i: usize| a.get(i).map(String::as_str).unwrap_or("");
    match (g(0), g(1)) {
        ("shell", "ping") | ("notifications", "ping") => ok(),
        // tema, módulos e barra oculta: a barra vigia os arquivos sozinha
        ("shell", "applyTheme" | "reloadConfig") | ("simba.indicators" | "simba.clock" | "simba.system-update", "refresh") | ("simba.system-update", "clear") | ("simba.bar", "syncHidden") => ok(),
        ("shell", v @ ("toggle" | "summon" | "hide")) => abrir(v, g(2), g(3)),
        ("shell", "togglePanelAt") => contado(g(2), g(3)),
        (id, "open" | "toggle" | "openPanel") if painel(id).is_some() => abrir("toggle", id, ""),
        ("background", "congelarTema") => if cortina::congelar(g(2)) { 0 } else { 1 },
        ("background", "revelarTema") => { sobreposta::mandar("cortina", "revelar"); 0 }
        // o papel de parede é um atalho de arquivo que a área de trabalho vigia e troca com a mesma transição
        ("background", "set" | "setInstant" | "refresh" | "transition" | "themeTransition") => ok(),
        ("image-selector", "open") => if imagens::abrir_com(&imagens::pedido_antigo(&a[2..])) { ok() } else { 1 },
        ("image-selector", "preload") => ok(),
        ("image-selector", "cancel") => { if !sobreposta::mandar("imagens", &format!("cancelar {}", g(2))) && !g(2).is_empty() { let _ = std::fs::write(g(2), ""); } ok() }
        ("nightlight", f) => luz::pedido(f),
        ("media", f) => midia::pedido(f),
        ("osd", "show") => osd(g(2)),
        ("osd", "close") => osd(r#"{"duration":1,"message":" "}"#),
        ("notifications", "isDnd") => { println!("{}", if avisos::silencio() { "on" } else { "off" }); 0 }
        ("notifications", "setDnd") => { if (g(2) == "on" || g(2) == "true") != avisos::silencio() { barra("silencio"); } println!("{}", if g(2) == "off" || g(2) == "false" { "off" } else { "on" }); 0 }
        ("notifications", "toggleDnd") => { let novo = !avisos::silencio(); let r = barra("silencio"); println!("{}", if novo { "on" } else { "off" }); r }
        ("notifications", "clear") => { avisos::limpar_tudo(); barra("avisos-fechar") }
        ("notifications", "dismiss") => barra(&format!("aviso-tirar {}", g(2))),
        ("notifications", "dismissOne") => barra("aviso-fechar"),
        ("notifications", "dismissAll") => barra("avisos-fechar"),
        ("notifications", "invokeLast") => barra("aviso-abrir"),
        ("notifications", "showHistory") => barra("calendario"),
        // Configurações, projetar e área de trabalho
        ("configuracoes", "projetar") => soltar(&["projetar"]),
        ("configuracoes", "projetarFechar") => projetar::rodar(&["fechar".into()]),
        ("configuracoes", "identificar") => soltar(&["identificar"]),
        ("configuracoes", "areaRoda") => soltar(&["area-roda", g(2)]),
        ("configuracoes", "areaZoom") => soltar(&["area-zoom", g(2)]),
        (_, "mostrarArea") => { crate::compositor::pedir("dispatch janelas.mostrar_area()"); 0 }
        ("configuracoes", "menu") => soltar(&["area-menu"]),
        ("configuracoes", "atualizar" | "tema" | "estado") => ok(),
        _ => NAO_TEM,
    }
}
