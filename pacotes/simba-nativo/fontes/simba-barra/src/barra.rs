//! O que a barra mostra: módulos da esquerda e da direita, como no shell.json.

use crate::{apps::Apps, bandeja::Icone, dados::{self, t, Config, Lado}, compositor::{Janela, Mundo}, iniciar::Guardado, paineis, tela::*, ui::*};
use serde_json::Value;

#[derive(Clone, PartialEq, Debug)]
pub struct Grupo { pub id: String, pub fixado: bool, pub janelas: Vec<Janela> }

pub struct Modelo {
    pub cfg: Config, pub apps: Apps, pub letras: &'static Letras, pub imagens: Imagens,
    pub mundo: Mundo, pub icones: Vec<Icone>, pub central: Value, pub atualizacoes: i64, pub guardado: Guardado,
    /// estado dos itens do Simba (itens.rs), cor do texto na barra transparente, espaço para os apps
    pub extras: std::collections::HashMap<&'static str, Value>, pub cor_vidro: Option<Cor>, pub livre: f32, pub revela: bool, pub zona_revela: Ret,
    /// prévias e animações dependem do compositor e das preferências
    pub miniaturas: bool, pub anima: bool,
    /// Apps que a pessoa mandou abrir e ainda não mostraram janela.
    pub abrindo: Vec<Abrindo>,
    /// ordem dos abertos não fixados (só nesta sessão) e o arraste em andamento
    pub ordem: Vec<String>, pub arrasto: Option<(usize, f32)>,
}
pub struct Abrindo { pub id: String, desde: std::time::Instant, janelas: usize, limite: f32 }

impl Modelo {
    pub fn opcoes(&self, id: &str) -> Value {
        self.cfg.esquerda.iter().chain(&self.cfg.centro).chain(&self.cfg.direita).find(|m| m["id"] == id).cloned().unwrap_or(Value::Null)
    }
    pub fn fixados(&self) -> Vec<String> {
        self.opcoes("tarefas")["fixados"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect()
    }
    pub fn grupos(&self, tela: &str) -> Vec<Grupo> {
        let o = self.opcoes("tarefas");
        let so = o["soEstaTela"] == true;
        let mon = self.mundo.monitores.iter().find(|m| m.1 == tela).map(|m| m.0);
        let mut l: Vec<Grupo> = self.fixados().into_iter().map(|id| Grupo { id, fixado: true, janelas: vec![] }).collect();
        let n = l.len();
        for j in &self.mundo.janelas {
            if j.area.starts_with("special:") && !j.minimizada() { continue }
            if so && mon.is_some_and(|m| m != j.monitor) && !j.minimizada() { continue }
            let mut id = self.apps.da_classe(&j.classe);
            if id.is_empty() { id = format!("classe:{}", j.classe) }
            match l.iter_mut().find(|g| g.id == id) { Some(g) => g.janelas.push(j.clone()), None => if o["abertos"] != false { l.push(Grupo { id, fixado: false, janelas: vec![j.clone()] }) } }
        }
        if o["abertos"] != false { for a in &self.abrindo { if !l.iter().any(|g| g.id == a.id) { l.push(Grupo { id: a.id.clone(), fixado: false, janelas: vec![] }) } } }
        for g in &mut l { g.janelas.sort_by_key(|j| j.recente) }
        l[n..].sort_by_key(|g| self.ordem.iter().position(|x| *x == g.id).unwrap_or(usize::MAX));
        l
    }
    /// Há quanto tempo o app está abrindo (o ícone dele pulsa na barra).
    pub fn abrindo_ha(&self, id: &str) -> Option<f32> { self.abrindo.iter().find(|a| a.id == id).map(|a| a.desde.elapsed().as_secs_f32()) }
    /// Anota que o app foi mandado abrir.
    pub fn comecou(&mut self, id: &str) {
        self.abrindo.retain(|a| a.id != id);
        let tinha = self.mundo.janelas.iter().any(|j| self.apps.da_classe(&j.classe) == id);
        self.abrindo.push(Abrindo { id: id.into(), desde: std::time::Instant::now(), janelas: self.mundo.janelas.len(), limite: if tinha { 2.0 } else { 12.0 } });
    }
    /// Esquece os que já mostraram janela (ou demoraram demais). Diz se algum saiu.
    pub fn abriram(&mut self) -> bool {
        let (n, tot) = (self.abrindo.len(), self.mundo.janelas.len());
        for a in &mut self.abrindo { a.janelas = a.janelas.min(tot) }   // fechou outra janela enquanto isso
        self.abrindo.retain(|a| tot <= a.janelas && a.desde.elapsed().as_secs_f32() < a.limite);
        self.abrindo.len() != n
    }
    pub fn nome(&self, g: &Grupo) -> String {
        self.apps.app(&g.id).map(|a| a.nome.clone()).or(g.janelas.first().map(|j| j.classe.clone())).unwrap_or(g.id.clone())
    }
    /// Símbolo de uma cor só (estilo "ícones do tema").
    fn glifo(&self, g: &Grupo) -> char {
        let a = self.apps.app(&g.id);
        let cats: Vec<&str> = a.map(|a| a.cats.iter().map(String::as_str).collect()).unwrap_or_default();
        crate::config::paginas::barra::glifo_app(&g.id, g.janelas.first().map_or("", |j| &j.classe), a.map_or("", |a| &a.nome), &cats)
    }
    fn icone(&mut self, g: &Grupo) -> Option<String> {
        let app = self.apps.app(&g.id).map(|a| a.icone.clone());
        let mut n = app.clone().filter(|i| !i.is_empty()).unwrap_or(g.janelas.first().map(|j| j.classe.clone()).unwrap_or_default());
        // janelas de terminal do próprio Simba não têm atalho
        if app.is_none() && n == "org.simba.agent" && self.apps.tem_icone("simba-agente") { n = "simba-agente".into() }
        if app.is_none() && n.starts_with("org.simba.") && !self.apps.tem_icone(&n) { n = "foot".into() }
        self.apps.icone(&n)
    }
    pub fn icone_da_bandeja(&mut self, i: &Icone) -> Option<String> {
        if i.icone.is_empty() { return None }
        if i.icone.starts_with('/') { return Some(i.icone.clone()) }
        if !i.pasta.is_empty() { for e in ["svg", "png"] { let p = format!("{}/{}.{e}", i.pasta, i.icone); if std::path::Path::new(&p).exists() { return Some(p) } } }
        if i.imagem.is_some() && !self.apps.tem_icone(&i.icone) { return None }
        self.apps.icone(&i.icone)
    }
    fn oculto(&self, i: &Icone, apps: &Value) -> bool {
        let id = i.id.to_lowercase();
        apps.as_array().into_iter().flatten().filter_map(|v| v.as_str()).any(|a| a.to_lowercase() == id)
    }
    /// Índices dos ícones: (à vista, guardados na setinha).
    pub fn bandeja(&self) -> (Vec<usize>, Vec<usize>) {
        let o = self.opcoes("bandeja");
        (0..self.icones.len()).filter(|i| !self.icones[*i].passivo).partition(|i| !self.oculto(&self.icones[*i], &o["apps"]))
    }
    pub fn areas(&self, o: &Value, tela: &str) -> (Vec<i64>, i64) {
        let atual = self.mundo.area_do_monitor(tela).parse().unwrap_or(0);
        let min = if o["estilo"] == "ocupadas" { 0 } else { o["quantidade"].as_i64().unwrap_or(5) };
        (((1..=10).filter(|n| *n <= min || *n == atual || self.ocupada(*n))).collect(), atual)
    }
    fn ocupada(&self, n: i64) -> bool { let n = n.to_string(); self.mundo.janelas.iter().any(|j| j.area == n) }
    fn hora(&self, o: &Value) -> String { dados::formatar(o["format"].as_str().unwrap_or("HH:mm"), &dados::agora()) }
    pub fn segundos(&self) -> bool { self.opcoes("simba.clock")[if self.cfg.lado.vertical() { "verticalFormat" } else { "format" }].as_str().is_some_and(|f| f.contains('s')) }
    pub fn celula(&self) -> f32 {
        let a = self.cfg.altura;
        let t = self.opcoes("tarefas")["tamanho"].as_f64().unwrap_or(18.0) as f32;
        (a * t / 26.0).round().min(a - 4.0).max(14.0) + 16.0
    }
    /// Comprimento de cada app; com o nome ao lado, encolhe quando a barra enche.
    pub fn celulas(&self, g: &[Grupo]) -> Vec<f32> {
        let cel = self.celula();
        let mut l: Vec<f32> = if self.rotulos() { g.iter().map(|x| (cel + 8.0 + self.letras.largura(&self.rotulo(x), 11.0, false)).ceil().min(170.0)).collect() } else { vec![cel; g.len()] };
        let (soma, cabe) = (l.iter().sum::<f32>() + 2.0 * l.len() as f32 + 4.0, self.livre);
        if cabe > 0.0 && soma > cabe {
            let max = ((cabe - 4.0) / l.len() as f32 - 2.0).floor();
            for x in &mut l { *x = x.min(max.max(cel * 0.6)) }
        }
        l
    }
    fn rotulos(&self) -> bool { self.opcoes("tarefas")["rotulos"] == true && !self.cfg.lado.vertical() }
    fn rotulo(&self, g: &Grupo) -> String { g.janelas.first().map(|j| j.titulo.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| self.nome(g)) }
    fn linhas_do_relogio(&self, o: &Value) -> Vec<String> {
        dados::formatar(o["verticalFormat"].as_str().unwrap_or("HH\n—\nmm"), &dados::agora()).lines().map(String::from).collect()
    }
    /// Itens do Simba guardados na setinha que têm o que mostrar.
    pub fn guardados(&self) -> Vec<(&'static str, char)> {
        self.opcoes("bandeja")["ocultos"].as_array().into_iter().flatten().filter_map(|x| crate::itens::conhecido(x["id"].as_str().or(x.as_str())?)).filter_map(|id| Some((id, self.glifo_do_item(id)?))).collect()
    }
    pub fn texto_da_barra(&self) -> Cor { self.cor_vidro.unwrap_or(self.cfg.tema.barra_texto) }
    /// Quanto o módulo ocupa ao longo da barra (0 = não aparece).
    fn comprimento(&self, o: &Value, tela: &str) -> f32 {
        let (a, v) = (self.cfg.altura, self.cfg.lado.vertical());
        match o["id"].as_str().unwrap_or("") {
            "botaoiniciar" => a + if v { 6.0 } else { 10.0 },
            "simba.menu" => 28.0,
            "tarefas" => { let g = self.grupos(tela); self.celulas(&g).iter().sum::<f32>() + g.len() as f32 * 2.0 + 4.0 }
            "areas" | "simba.workspaces" => self.areas(o, tela).0.len() as f32 * if numeros(o) { 20.0 } else { 24.0 } + if numeros(o) { 8.0 } else { 22.0 },
            "bandeja" => self.bandeja().0.len() as f32 * 28.0 + 26.0,
            "simba.tray" => self.icones.iter().filter(|i| !i.passivo).count() as f32 * 28.0,
            "atualizacoes" | "simba.system-update" => if self.atualizacoes > 0 { a + 4.0 } else { 0.0 },
            "central" => self.glifos().len() as f32 * 24.0 + 10.0,
            "simba.clock" if v => self.linhas_do_relogio(o).len() as f32 * 14.0 + 12.0,
            "simba.clock" => self.letras.largura(&self.hora(o), 11.0, false) + 20.0,
            "simba.spacer" => o["size"].as_f64().unwrap_or(12.0) as f32,
            "simba.active-window" => match self.janela_ativa() { Some(j) if !v => self.letras.largura(&j.titulo, 12.0, false).min(o["maxWidth"].as_f64().unwrap_or(280.0) as f32).ceil() + 16.0, _ => 0.0 },
            "simba.indicators" => (self.indicadores(o).len() as f32 * 24.0).max(10.0),
            id => {
                if crate::itens::conhecido(id).is_none() || self.glifo_do_item(id).is_none() { return 0.0 }
                let s = self.texto_do_item(id);
                if id == "simba.media" && !s.is_empty() { 34.0 + self.letras.largura(&s, 11.0, false).min(180.0).ceil() } else { 28.0 }
            }
        }
    }
    pub fn janela_ativa(&self) -> Option<&Janela> { self.mundo.janelas.iter().find(|j| j.endereco == self.mundo.ativa && !j.minimizada() && !j.titulo.is_empty()) }
    fn glifos(&self) -> Vec<char> {
        let v = &self.central;
        let mut l = vec![paineis::g_wifi(v), paineis::g_volume(v)];
        if v["bateria"].is_number() { l.push(paineis::g_bateria(v)) }
        l
    }
}
fn numeros(o: &Value) -> bool { o["id"] == "simba.workspaces" || o["estilo"] == "numeros" }

/// Pedaço da barra que vai de `p` a `p + l`, qualquer que seja o lado dela.
fn faixa(v: bool, a: f32, p: f32, l: f32) -> Ret { if v { ret(0.0, p, a, l) } else { ret(p, 0.0, l, a) } }

pub fn desenhar(ui: &mut Ui, m: &mut Modelo, w: f32, h: f32, tela: &str) {
    let (a, v) = (m.cfg.altura, m.cfg.lado.vertical());
    let total = if v { h } else { w };
    ui.t.caixa(ret(0.0, 0.0, w, h), 0.0, m.cfg.tema.barra);
    // com o mouse na região dos indicadores, os desligados também aparecem
    let perto = ui.mouse.is_some_and(|p| m.zona_revela.tem(p));
    m.revela = perto;
    let (e, c, d) = (m.cfg.esquerda.clone(), m.cfg.centro.clone(), m.cfg.direita.clone());
    // o que sobra para os apps depois dos outros itens
    m.livre = 0.0;
    let outros: f32 = e.iter().chain(&c).chain(&d).filter(|o| o["id"] != "tarefas").map(|o| m.comprimento(o, tela)).sum();
    m.livre = (total - outros - 12.0).max(60.0);
    let soma = |m: &Modelo, l: &[Value]| l.iter().map(|o| m.comprimento(o, tela)).sum::<f32>();
    let (se, sc, sd) = (soma(m, &e) + 4.0, soma(m, &c), soma(m, &d));
    // no centro, o relógio (âncora) fica no meio exato; o resto se arruma em volta
    let antes = c.iter().position(|o| o["id"] == m.cfg.ancora.as_str()).map(|i| soma(m, &c[..i]) + m.comprimento(&c[i], tela) / 2.0).unwrap_or(sc / 2.0);
    let meio = (total / 2.0 - antes).min(total - sd - sc).max(se).round();
    let mut revela = Ret::default();
    for (l, ini, tam) in [(&e, 4.0, se), (&c, meio, sc), (&d, total - sd, sd)] {
        if l.iter().any(|o| o["id"] == "simba.indicators") { revela = faixa(v, a, ini - 24.0, tam + 48.0); ui.zona(revela, Acao::Revela); }
        let mut p = ini;
        for o in l { let q = m.comprimento(o, tela); modulo(ui, m, o, faixa(v, a, p, q), tela); p += q }
    }
    m.zona_revela = revela;
    // a pontinha do fim da barra mostra a área de trabalho, como no Windows
    let k = faixa(v, a, total - 8.0, 8.0);
    if ui.zona(k, Acao::Id("mostrar-area")) { let c = m.texto_da_barra().alfa(0.55); ui.t.caixa(if v { ret(5.0, total - 4.0, a - 10.0, 1.0) } else { ret(total - 4.0, 5.0, 1.0, a - 10.0) }, 0.0, c) }
}
fn modulo(ui: &mut Ui, m: &mut Modelo, o: &Value, r: Ret, tela: &str) {
    if r.w <= 0.0 || r.h <= 0.0 { return }
    let fg = m.texto_da_barra();
    let (a, v) = (m.cfg.altura, m.cfg.lado.vertical());
    let ini = if v { r.y } else { r.x };
    let fatia = |p: f32, l: f32| faixa(v, a, p, l);
    let acende = |ui: &mut Ui, k: Ret, raio: f32, a: Acao| { if ui.zona(k, a) { let c = fg.alfa(if ui.apertado { 0.16 } else { 0.09 }); ui.t.caixa(k.dentro(3.0), raio, c) } };
    match o["id"].as_str().unwrap_or("") {
        "botaoiniciar" => {
            acende(ui, r, 6.0, Acao::Iniciar);
            if ini <= 4.0 { ui.zona(fatia(0.0, ini), Acao::Iniciar); }   // o canto da tela também vale
            let l = (a * 0.74).round();
            ui.t.imagem("/usr/share/simba-apps/marca-pixel/retrato-144.png", ret(r.x + ((r.w - l) / 2.0).round(), r.y + ((r.h - l) / 2.0).round(), l, l), 1.0);
        }
        "simba.menu" => { acende(ui, r, 6.0, Acao::Item("simba.menu")); ui.t.simbolo('\u{F035C}', (a * 0.5).round(), fg, r) }
        "tarefas" => {
            let g = m.grupos(tela);
            let cel = m.celulas(&g);
            let rotulos = m.rotulos();
            let mono = o["estiloIcones"].as_str() != Some("coloridos");
            let (alvo, de, dx) = match m.arrasto { Some((de, dx)) if de < g.len() => (alvo(&g, de, dx, &cel), de, dx), _ => (0, usize::MAX, 0.0) };
            let pos: Vec<f32> = cel.iter().scan(ini + 3.0, |p, l| { let q = *p; *p += l + 2.0; Some(q) }).collect();
            // o arrastado por último, para ficar por cima
            let mut ordem: Vec<usize> = (0..g.len()).collect();
            ordem.sort_by_key(|i| *i == de);
            for i in ordem {
                let passo = if de == usize::MAX { 0.0 } else { cel[de] + 2.0 };
                let desl = if de == usize::MAX { 0.0 } else if i == de { dx } else if de < i && i <= alvo { -passo } else if alvo <= i && i < de { passo } else { 0.0 };
                let k = fatia(pos[i] + desl, cel[i]);
                let it = &g[i];
                let foco = it.janelas.iter().any(|j| j.endereco == m.mundo.ativa && !j.minimizada());
                let em = ui.zona(fatia(pos[i] + desl - 1.0, cel[i] + 2.0), Acao::Tarefa(i));
                if foco || em || i == de { ui.t.caixa(if v { ret(3.0, k.y + 2.0, a - 6.0, k.h - 4.0) } else { ret(k.x + 2.0, 3.0, k.w - 4.0, a - 6.0) }, 7.0, fg.alfa(if foco { 0.12 } else { 0.08 })) }
                let l = (m.celula() - 16.0).min(cel[i] - 6.0);
                let ic = if rotulos { ret(k.x + 8.0, ((a - l) / 2.0).round(), l, l) } else { ret(k.x + ((k.w - l) / 2.0).round(), k.y + ((k.h - l) / 2.0).round(), l, l) };
                // abrindo: o ícone dá pulinhos e um risco corre embaixo até a janela aparecer
                let abre = m.abrindo_ha(&it.id);
                let salto = match abre { Some(t) if m.anima => ((t * std::f32::consts::PI / 0.55).sin().abs() * 4.0) * (m.cfg.lado == Lado::Baixo || m.cfg.lado == Lado::Cima) as u8 as f32, _ => 0.0 };
                let ic = ret(ic.x, ic.y - salto, ic.w, ic.h);
                let aceso = if abre.is_some() || foco || em { 1.0 } else if !it.janelas.is_empty() { 0.88 } else { 0.62 };
                if mono { let c = if foco { m.cfg.tema.acento } else { fg.alfa(aceso) }; ui.t.simbolo(m.glifo(it), l, c, ic) }
                else if let Some(p) = m.icone(it) { ui.t.imagem(&p, ic, 1.0) }
                if rotulos && k.w > l + 24.0 { ui.t.texto(&m.rotulo(it), 11.0, false, fg.alfa(if foco { 1.0 } else { 0.8 }), ret(ic.dir() + 7.0, 0.0, k.dir() - ic.dir() - 13.0, a), Al::Esq); }
                if let Some(t) = abre {
                    let (w, s) = (8.0, if m.anima { (t * std::f32::consts::PI / 0.55).sin() * 7.0 } else { 0.0 });
                    let c = m.cfg.tema.acento;
                    ui.t.caixa(match m.cfg.lado {
                        Lado::Baixo => ret(k.x + (k.w - w) / 2.0 + s, 0.0, w, 2.0), Lado::Cima => ret(k.x + (k.w - w) / 2.0 + s, a - 2.0, w, 2.0),
                        Lado::Esq => ret(a - 2.0, k.y + (k.h - w) / 2.0 + s, 2.0, w), Lado::Dir => ret(0.0, k.y + (k.h - w) / 2.0 + s, 2.0, w),
                    }, 1.0, c);
                } else if !it.janelas.is_empty() {
                    let (w, c) = if foco { (14.0, m.cfg.tema.acento) } else { (6.0, fg.alfa(0.55)) };
                    // o risco fica do lado de dentro da tela… menos em cima, onde fica embaixo do ícone
                    let q = match m.cfg.lado {
                        Lado::Baixo => ret(k.x + (k.w - w) / 2.0, 0.0, w, 2.0), Lado::Cima => ret(k.x + (k.w - w) / 2.0, a - 2.0, w, 2.0),
                        Lado::Esq => ret(a - 2.0, k.y + (k.h - w) / 2.0, 2.0, w), Lado::Dir => ret(0.0, k.y + (k.h - w) / 2.0, 2.0, w),
                    };
                    ui.t.caixa(q, 1.0, c);
                }
            }
        }
        "areas" | "simba.workspaces" => {
            let (l, atual) = m.areas(o, tela);
            let (num, pontos) = (numeros(o), !numeros(o) && o["estilo"] != "ocupadas");
            let mut p = ini + if num { 4.0 } else { 6.0 };
            for n in l {
                let w = if num { 20.0 } else if pontos && n != atual { 16.0 } else { 26.0 };
                let k = fatia(p, w);
                let em = ui.zona(k, Acao::Area(n));
                p += w;
                let foco = n == atual;
                if num {
                    let c = fg.alfa(if foco || m.ocupada(n) || em { 1.0 } else { 0.5 });
                    if foco { ui.t.simbolo('\u{F14FB}', 12.0, c, k) } else { ui.t.texto(&(n % 10).to_string(), 12.0, false, c, k, Al::Meio); }
                } else if pontos {
                    let lw = if foco { 18.0 } else { 6.0 };
                    let c = if foco { m.cfg.tema.acento } else { fg.alfa(if m.ocupada(n) { 0.85 } else if em { 0.55 } else { 0.28 }) };
                    let (dw, dh) = if v { (6.0, lw) } else { (lw, 6.0) };
                    ui.t.caixa(ret(k.x + (k.w - dw) / 2.0, k.y + (k.h - dh) / 2.0, dw, dh), 3.0, c);
                } else {
                    if foco || em { ui.t.caixa(k.dentro(3.0), 6.0, fg.alfa(0.12)) }
                    ui.t.texto(&(n % 10).to_string(), 12.0, foco, if foco { m.cfg.tema.acento } else { fg.alfa(0.7) }, k, Al::Meio);
                }
            }
        }
        id @ ("bandeja" | "simba.tray") => {
            let mut p = ini;
            let vis = if id == "bandeja" {
                let k = fatia(p, 26.0);
                acende(ui, k, 6.0, Acao::Seta);
                ui.t.simbolo(match m.cfg.lado { Lado::Baixo => '\u{F0143}', Lado::Cima => '\u{F0140}', Lado::Esq => '\u{F0142}', Lado::Dir => '\u{F0141}' }, 14.0, fg, k);
                p += 26.0;
                m.bandeja().0
            } else { (0..m.icones.len()).filter(|i| !m.icones[*i].passivo).collect() };
            for i in vis {
                let k = fatia(p, 28.0);
                acende(ui, k, 6.0, Acao::Icone(i));
                let ic = m.icones[i].clone();
                let arq = m.icone_da_bandeja(&ic);
                paineis::desenhar_icone(ui.t, &ic, arq.as_deref(), ret(k.x + ((k.w - 16.0) / 2.0).round(), k.y + ((k.h - 16.0) / 2.0).round(), 16.0, 16.0), fg);
                p += 28.0;
            }
        }
        "atualizacoes" | "simba.system-update" => {
            acende(ui, r, 6.0, Acao::Atualizar);
            ui.t.simbolo('\u{F06B0}', (a * 0.55).round(), m.cfg.tema.acento, r);
            let s = if m.atualizacoes > 99 { "99+".into() } else { m.atualizacoes.to_string() };
            let w = (ui.t.letras.largura(&s, 9.0, true) + 6.0).max(13.0);
            let k = ret(r.dir() - w - if v { 0.0 } else { 2.0 }, r.y + 2.0, w, 13.0);
            ui.t.caixa(k, 6.5, m.cfg.tema.aviso);
            ui.t.texto(&s, 9.0, true, Cor(255, 255, 255, 255), k, Al::Meio);
        }
        "central" => {
            acende(ui, r, 6.0, Acao::Central);
            for (i, g) in m.glifos().into_iter().enumerate() {
                let apagado = i == 0 && m.central["conectando"] == true;
                ui.t.simbolo(g, (a * 0.5).round(), fg.alfa(if apagado { 0.45 } else { 1.0 }), fatia(ini + 5.0 + i as f32 * 24.0, 24.0));
            }
        }
        "simba.clock" => {
            acende(ui, r, 6.0, Acao::Relogio);
            if v { for (i, s) in m.linhas_do_relogio(o).iter().enumerate() { ui.t.texto(s, 11.0, false, fg, fatia(ini + 6.0 + i as f32 * 14.0, 14.0), Al::Meio); } }
            else { let s = m.hora(o); ui.t.texto(&s, 11.0, false, fg, r, Al::Meio); }
        }
        "simba.active-window" => {
            acende(ui, r, 6.0, Acao::Item("simba.active-window"));
            let s = m.janela_ativa().map(|j| j.titulo.clone()).unwrap_or_default();
            ui.t.texto(&s, 12.0, false, fg.alfa(0.85), ret(r.x + 8.0, r.y, r.w - 16.0, r.h), Al::Esq);
        }
        "simba.indicators" => for (i, (id, g, ativo)) in m.indicadores(o).into_iter().enumerate() {
            let k = fatia(ini + i as f32 * 24.0, 24.0);
            acende(ui, k, 6.0, Acao::Ind(id));
            ui.t.simbolo(g, (a * 0.46).round(), if ativo { m.cfg.tema.realce_em(fg) } else { fg.alfa(0.45) }, k);
        },
        id => if let (Some(id), Some(g)) = (crate::itens::conhecido(id), m.glifo_do_item(id)) {
            acende(ui, r, 6.0, Acao::Item(id));
            let s = m.texto_do_item(id);
            let c = fg.alfa(if m.item_apagado(id) { 0.45 } else { 1.0 });
            if id == "simba.keyboard-layout" { ui.t.texto(&s, 11.0, false, fg, r, Al::Meio); return }
            if s.is_empty() { ui.t.simbolo(g, (a * 0.5).round(), c, r); return }
            ui.t.simbolo(g, (a * 0.46).round(), c, ret(r.x + 4.0, r.y, 20.0, r.h));
            ui.t.texto(&s, 11.0, false, c, ret(r.x + 27.0, r.y, r.w - 32.0, r.h), Al::Esq);
        }
    }
}

/// Para onde vai o ícone arrastado: fixado fica entre os fixados; sem atalho, só entre os abertos.
pub fn alvo(g: &[Grupo], de: usize, dx: f32, cel: &[f32]) -> usize {
    let fix = g.iter().filter(|x| x.fixado).count();
    let ini = |i: usize| cel[..i].iter().sum::<f32>() + 2.0 * i as f32;
    // troca de lugar quando a beirada passa do meio do vizinho
    let n = if dx > 0.0 { (de + 1..g.len()).take_while(|i| ini(de) + cel[de] + dx > ini(*i) + cel[*i] / 2.0).last() } else { (0..de).rev().take_while(|i| ini(de) + dx < ini(*i) + cel[*i] / 2.0).last() }.unwrap_or(de);
    if g[de].fixado { n.min(fix - 1) } else if g[de].id.starts_with("classe:") { n.max(fix) } else { n }
}

pub fn dica(m: &Modelo, a: &Acao, tela: &str) -> String {
    match a {
        Acao::Iniciar => t("Iniciar"),
        Acao::Tarefa(i) => m.grupos(tela).get(*i).map(|g| if g.janelas.len() == 1 { g.janelas[0].titulo.clone() } else { m.nome(g) }).unwrap_or_default(),
        Acao::Icone(i) => m.icones.get(*i).map(|i| if i.id == crate::nuvem::ICONE { t("Sincronização") } else { i.titulo.clone() }).unwrap_or_default(),
        Acao::Id("mostrar-area") => t("Mostrar área de trabalho"),
        Acao::Seta => t(if m.bandeja().1.is_empty() && m.guardados().is_empty() { "Ícones ocultos: arraste ícones para cá" } else { "Ícones ocultos" }),
        Acao::Atualizar => format!("{} {}", m.atualizacoes, t(if m.atualizacoes == 1 { "atualização disponível" } else { "atualizações disponíveis" })),
        Acao::Relogio => dados::formatar(m.opcoes("simba.clock")["formatAlt"].as_str().unwrap_or("dddd, d 'de' MMMM 'de' yyyy"), &dados::agora()),
        Acao::Area(n) => format!("{}{n}", t("Área de trabalho ")),
        Acao::Item("simba.active-window") => m.janela_ativa().map(|j| j.titulo.clone()).unwrap_or_default(),
        Acao::Item(id) => m.dica_do_item(id),
        Acao::Ind(i) => m.dica_do_indicador(i),
        Acao::Central => {
            let v = &m.central;
            let mut l = vec![v["ssid"].as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or(t("Sem Wi-Fi")), format!("{} {}%", t("Volume"), v["volume"].as_i64().unwrap_or(0))];
            if let Some(b) = v["bateria"].as_i64() { l.push(format!("{} {b}%", t("Bateria"))) }
            l.join(" · ")
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn arrastar_respeita_os_fixados() {
        let g: Vec<Grupo> = [("a", true), ("b", true), ("c", false), ("classe:d", false)].map(|(i, f)| Grupo { id: i.into(), fixado: f, janelas: vec![] }).to_vec();
        let c = [38.0; 4];
        assert_eq!(alvo(&g, 0, 500.0, &c), 1);    // fixado não sai dos fixados
        assert_eq!(alvo(&g, 2, -80.0, &c), 0);    // aberto pode ir para o meio dos fixados
        assert_eq!(alvo(&g, 3, -500.0, &c), 2);   // sem atalho não dá para fixar
        assert_eq!(alvo(&g, 1, 5.0, &c), 1);
    }
}
