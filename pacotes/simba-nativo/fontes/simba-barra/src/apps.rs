//! Aplicativos instalados (.desktop), qual janela é de quem, e onde está cada ícone.

use std::{collections::{HashMap, HashSet}, path::{Path, PathBuf}, process::Command};

#[derive(Clone, Default, Debug)]
pub struct App { pub id: String, pub nome: String, pub icone: String, pub exec: String, pub classe: String, pub extra: String, pub cats: Vec<String> }

pub struct Apps {
    pub lista: Vec<App>,
    indice: HashMap<String, String>,
    pastas_icones: Vec<PathBuf>,
    icones: HashMap<String, Option<String>>,
}

fn casa() -> String { std::env::var("HOME").unwrap_or_default() }
pub fn pastas_dados() -> Vec<PathBuf> {
    let mut v = vec![std::env::var("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(casa()).join(".local/share"))];
    let d = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    v.extend(d.split(':').filter(|s| !s.is_empty()).map(PathBuf::from));
    for p in ["/usr/share", "/var/lib/flatpak/exports/share"] { if !v.iter().any(|x| x == Path::new(p)) { v.push(p.into()) } }
    v
}
/// minúsculas e sem acento, para procurar
pub fn simples(s: &str) -> String {
    s.to_lowercase().chars().map(|c| match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a', 'é' | 'è' | 'ê' | 'ë' => 'e', 'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o', 'ú' | 'ù' | 'û' | 'ü' => 'u', 'ç' => 'c', 'ñ' => 'n', o => o,
    }).collect()
}

/// Lê um .desktop; None se for para esconder.
pub fn ler_atalho(id: &str, texto: &str, idioma: &str) -> Option<App> {
    let mut m: HashMap<&str, &str> = HashMap::new();
    let mut dentro = false;
    for l in texto.lines() {
        let l = l.trim();
        if l.starts_with('[') { if dentro { break } dentro = l == "[Desktop Entry]"; continue }
        if !dentro || l.starts_with('#') { continue }
        if let Some((k, v)) = l.split_once('=') { m.entry(k.trim()).or_insert(v.trim()); }
    }
    let sim = |k: &str| m.get(k).is_some_and(|v| v.eq_ignore_ascii_case("true"));
    if sim("NoDisplay") || sim("Hidden") || m.get("Type").is_some_and(|t| *t != "Application") { return None }
    let mesa = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or("Simba".into());
    let tem = |k: &str| m.get(k).map(|v| v.split(';').any(|d| mesa.split(':').any(|x| x == d)));
    if tem("OnlyShowIn") == Some(false) || tem("NotShowIn") == Some(true) { return None }
    if let Some(t) = m.get("TryExec") {
        let ok = if t.starts_with('/') { Path::new(t).exists() } else { std::env::var("PATH").unwrap_or_default().split(':').any(|p| Path::new(p).join(t).exists()) };
        if !ok { return None }
    }
    let curto = idioma.split('_').next().unwrap_or("");
    let loc = |k: &str| m.get(format!("{k}[{idioma}]").as_str()).or_else(|| m.get(format!("{k}[{curto}]").as_str())).or_else(|| m.get(k)).map(|s| s.to_string()).unwrap_or_default();
    let nome = loc("Name");
    if nome.is_empty() { return None }
    let extra = simples(&[loc("GenericName"), loc("Comment"), loc("Keywords").replace(';', " "), id.into()].join(" "));
    let v = |k: &str| m.get(k).map(|s| s.to_string()).unwrap_or_default();
    Some(App { id: id.into(), nome, icone: v("Icon"), exec: v("Exec"), classe: v("StartupWMClass"), extra, cats: v("Categories").split(';').filter(|x| !x.is_empty()).map(String::from).collect() })
}
fn varrer(base: &Path, pre: &str, vistos: &mut HashSet<String>, idioma: &str, saida: &mut Vec<App>) {
    for e in std::fs::read_dir(base).into_iter().flatten().flatten() {
        let (p, n) = (e.path(), e.file_name().to_string_lossy().into_owned());
        if p.is_dir() { varrer(&p, &format!("{pre}{n}-"), vistos, idioma, saida); continue }
        let Some(id) = n.strip_suffix(".desktop") else { continue };
        let id = format!("{pre}{id}");
        // o da pasta pessoal vence o do sistema, mesmo quando serve só para esconder
        if !vistos.insert(id.clone()) { continue }
        if let Some(a) = std::fs::read(&p).ok().and_then(|t| ler_atalho(&id, &String::from_utf8_lossy(&t), idioma)) { saida.push(a) }
    }
}

impl Apps {
    pub fn ler(idioma: &str) -> Apps {
        let (mut lista, mut vistos) = (vec![], HashSet::new());
        for d in pastas_dados() { varrer(&d.join("applications"), "", &mut vistos, idioma, &mut lista) }
        lista.sort_by_cached_key(|a| simples(&a.nome));
        let mut a = Apps { indice: indexar(&lista), lista, pastas_icones: vec![], icones: HashMap::new() };
        a.achar_pastas();
        a
    }
    pub fn app(&self, id: &str) -> Option<&App> { self.lista.iter().find(|a| a.id == id) }

    /// Classe da janela → id do aplicativo ("" se nenhum).
    pub fn da_classe(&self, classe: &str) -> String {
        let c = classe.to_lowercase();
        if let Some(i) = self.indice.get(&c) { return i.clone() }
        // web app: simba-web-<site>__-Default
        let web = ["simba-web-", "brave-", "chrome-", "chromium-"].iter().find_map(|p| c.strip_prefix(p)).and_then(|r| r.strip_suffix("-default"));
        if let Some(site) = web {
            let s = site.split('_').next().unwrap_or(site).trim_start_matches("www.");
            if let Some(i) = self.indice.get(&format!("web:{s}")) { return i.clone() }
        }
        self.indice.get(c.rsplit('.').next().unwrap_or("")).cloned().unwrap_or_default()
    }

    fn achar_pastas(&mut self) {
        let s = Command::new("/usr/share/simba-apps/configuracoes/icones").arg("cadeia").output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        let mut bases: Vec<PathBuf> = s.lines().map(PathBuf::from).filter(|p| p.is_dir()).collect();
        for d in pastas_dados() { let h = d.join("icons/hicolor"); if h.is_dir() && !bases.contains(&h) { bases.push(h) } }
        let mut v = vec![];
        for b in bases {
            let mut l: Vec<(i32, PathBuf)> = vec![];
            for a in std::fs::read_dir(&b).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
                for c in std::fs::read_dir(&a).into_iter().flatten().flatten().map(|e| e.path()) {
                    // tanto "48x48/apps" quanto "apps/48"
                    let r = c.strip_prefix(&b).unwrap().to_string_lossy().to_lowercase();
                    if !["apps", "mimetypes", "places", "devices", "status", "categories"].iter().any(|k| r.split('/').any(|x| x == *k)) || r.contains("symbolic") || !c.is_dir() { continue }
                    let n = if r.contains("scalable") { 10_000 } else { r.split(|c: char| !c.is_ascii_digit()).find_map(|x| x.parse::<i32>().ok()).unwrap_or(0) * if r.contains("@2") { 2 } else { 1 } };
                    l.push((-n, c));
                }
            }
            l.sort();
            v.extend(l.into_iter().map(|x| x.1));
        }
        v.push("/usr/share/pixmaps".into());
        self.pastas_icones = v;
    }
    pub fn icone(&mut self, nome: &str) -> Option<String> {
        if nome.starts_with('/') { return Some(nome.into()) }
        if nome.is_empty() { return self.padrao() }
        if let Some(r) = self.icones.get(nome) { return r.clone().or_else(|| self.padrao()) }
        let base = nome.strip_suffix(".png").or(nome.strip_suffix(".svg")).unwrap_or(nome);
        let achar = |n: &str| self.pastas_icones.iter().find_map(|p| ["svg", "png"].iter().map(|e| p.join(format!("{n}.{e}"))).find(|p| p.is_file()));
        let r = achar(base).or_else(|| achar(&base.to_lowercase())).map(|p| p.to_string_lossy().into_owned());
        self.icones.insert(nome.into(), r.clone());
        r.or_else(|| self.padrao())
    }
    pub fn tem_icone(&mut self, nome: &str) -> bool { let p = self.padrao(); let r = self.icone(nome); r.is_some() && r != p }
    fn padrao(&mut self) -> Option<String> {
        const P: &str = "application-x-executable";
        if !self.icones.contains_key(P) { self.icones.insert(P.into(), None); let r = self.pastas_icones.iter().find_map(|p| ["svg", "png"].iter().map(|e| p.join(format!("{P}.{e}"))).find(|p| p.is_file())); self.icones.insert(P.into(), r.map(|p| p.to_string_lossy().into_owned())); }
        self.icones[P].clone()
    }
}

/// O id e o StartupWMClass mandam; o binário do Exec só vale se nenhum atalho tiver aquele nome.
fn indexar(l: &[App]) -> HashMap<String, String> {
    let (mut forte, mut fraco, mut dona): (HashMap<String, String>, HashMap<String, String>, HashMap<String, String>) = Default::default();
    for a in l {
        let cl = a.classe.to_lowercase();
        if !cl.is_empty() { dona.entry(cl).or_insert(a.id.clone()); }
        forte.entry(a.id.to_lowercase()).or_insert(a.id.clone());
        if let Some(r) = a.exec.split_once("simba-launch-webapp").map(|x| x.1.trim_start().trim_start_matches(['"', '\''])) {
            let site = r.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.");
            let site = site.split(['/', ' ', '"', '\'']).next().unwrap_or("").to_lowercase();
            if !site.is_empty() { forte.entry(format!("web:{site}")).or_insert(a.id.clone()); }
            continue;
        }
        let mut p = a.exec.split_whitespace().skip_while(|x| *x == "env" || (x.contains('=') && !x.starts_with('/')));
        let bin = p.next().unwrap_or("").rsplit('/').next().unwrap_or("").to_lowercase();
        // atalho que só abre um link do app (steam://…) não é o app
        if bin.is_empty() || p.next().is_some_and(|x| x.contains("://")) || ["env", "xdg-terminal-exec", "simba-app", "gtk-launch", "flatpak"].contains(&bin.as_str()) { continue }
        fraco.entry(bin).or_insert(a.id.clone());
    }
    for (k, v) in fraco { forte.entry(k).or_insert(v); }
    forte.extend(dona);
    forte
}

#[cfg(test)]
mod testes {
    use super::*;
    fn app(id: &str, exec: &str, classe: &str) -> App { App { id: id.into(), nome: id.into(), exec: exec.into(), classe: classe.into(), ..Default::default() } }
    #[test]
    fn janela_acha_o_app_certo() {
        let lista = vec![app("jogo", "steam steam://rungameid/1", ""), app("steam", "/usr/bin/steam %U", ""), app("WhatsApp", "simba-launch-webapp https://web.whatsapp.com/", ""),
            app("brave-browser", "env A=1 brave %U", ""), app("loja", "simba-loja", "io.bazaar"), app("simba-web", "simba-web %U", "simba-web")];
        let a = Apps { indice: indexar(&lista), lista, pastas_icones: vec![], icones: HashMap::new() };
        for (c, id) in [("steam", "steam"), ("brave-web.whatsapp.com__-Default", "WhatsApp"), ("Brave", "brave-browser"), ("simba-web-web.whatsapp.com__-Default", "WhatsApp"), ("simba-web", "simba-web"), ("io.Bazaar", "loja"), ("org.x.steam", "steam"), ("nada", "")] { assert_eq!(a.da_classe(c), id, "{c}") }
    }
    #[test]
    fn atalho_traduzido_e_escondido() {
        let t = "[Desktop Entry]\nType=Application\nName=Files\nName[pt_BR]=Arquivos\nExec=x\n[Desktop Action n]\nName=Outro\n";
        assert_eq!(ler_atalho("f", t, "pt_BR").unwrap().nome, "Arquivos");
        assert_eq!(ler_atalho("f", t, "en_US").unwrap().nome, "Files");
        assert!(ler_atalho("f", &t.replace("Exec=x", "NoDisplay=true"), "pt_BR").is_none());
        assert_eq!(simples("Configurações"), "configuracoes");
    }
    /// Compara com o buscador das Configurações: `cargo test icones -- --ignored --nocapture`
    #[test] #[ignore]
    fn icones_iguais_aos_das_configuracoes() {
        let mut a = Apps::ler("pt_BR");
        let n: Vec<String> = a.lista.iter().map(|x| x.icone.clone()).filter(|i| !i.is_empty() && !i.starts_with('/')).chain(["application-pdf", "image-png", "application-zip", "text-plain", "inode-directory"].map(String::from)).collect();
        let o = Command::new("/usr/share/simba-apps/configuracoes/iniciar").arg("icones").args(&n).output().unwrap();
        let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
        let mut dif = 0;
        for i in &n { let (x, y) = (if a.tem_icone(i) { a.icone(i) } else { None }, v[i].as_str().map(String::from)); if x != y { dif += 1; println!("{i}: {x:?} != {y:?}") } }
        println!("{dif} de {} diferentes", n.len());
    }
}
