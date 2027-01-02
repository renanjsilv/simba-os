//! O que abre a partir da barra: menus, ícones ocultos, central e calendário.

use crate::{bandeja::{Icone, Opcao}, dados::{self, t, Lado}, tela::*, ui::*};
use serde_json::Value;

pub struct Item { pub rotulo: String, pub glifo: char, pub acao: Acao, pub ativo: bool }
impl Item {
    pub fn novo(rotulo: impl Into<String>, glifo: char, acao: Acao) -> Item { Item { rotulo: rotulo.into(), glifo, acao, ativo: true } }
    pub fn linha() -> Item { Item { rotulo: String::new(), glifo: '-', acao: Acao::Nada, ativo: false } }
    fn alto(&self) -> f32 { if self.rotulo.is_empty() { 9.0 } else { 32.0 } }
}
pub struct Menu { pub titulo: String, pub itens: Vec<Item> }

pub fn da_bandeja(i: usize, titulo: &str, l: &[Opcao]) -> Menu {
    Menu { titulo: titulo.into(), itens: l.iter().map(|o| {
        if o.separa || o.rotulo.is_empty() { return Item::linha() }
        let acao = if o.filhos.is_empty() { Acao::Opcao(i, o.id) } else { Acao::Sub(i, o.rotulo.clone(), o.filhos.clone()) };
        let glifo = if !o.filhos.is_empty() { '\u{F0142}' } else if o.marcado == Some(true) { '\u{F012C}' } else { ' ' };
        Item { rotulo: o.rotulo.clone(), glifo, acao, ativo: o.ativo }
    }).collect() }
}

/// Ponta da barra onde ficam relógio e central.
pub const FIM: f32 = 1e6;
/// Onde o cartão fica: centrado em `x` (`y`, na barra de lado), encostado na barra.
pub fn lugar(tela: (f32, f32), lado: Lado, x: f32, w: f32, h: f32) -> Ret {
    let h = h.min(tela.1 - 16.0);
    let ao_longo = |t: f32, l: f32| (x - l / 2.0).clamp(8.0, (t - l - 8.0).max(8.0));
    match lado {
        Lado::Baixo => ret(ao_longo(tela.0, w), tela.1 - h - 8.0, w, h), Lado::Cima => ret(ao_longo(tela.0, w), 8.0, w, h),
        Lado::Esq => ret(8.0, ao_longo(tela.1, h), w, h), Lado::Dir => ret(tela.0 - w - 8.0, ao_longo(tela.1, h), w, h),
    }
}

pub fn desenhar_menu(ui: &mut Ui, m: &Menu, r0: impl Fn(f32, f32) -> Ret) {
    let l = ui.t.letras;
    let w = m.itens.iter().map(|i| l.largura(&i.rotulo, 13.0, false) + 64.0).fold(220.0, f32::max).min(340.0);
    let h = m.itens.iter().map(Item::alto).sum::<f32>() + 12.0 + if m.titulo.is_empty() { 0.0 } else { 26.0 };
    let r = r0(w, h);
    ui.cartao(r, 10.0);
    let c = ui.c;
    let mut y = r.y + 6.0;
    if !m.titulo.is_empty() { ui.texto(&m.titulo, 11.0, c.texto3(), ret(r.x + 14.0, y, w - 28.0, 24.0)); y += 26.0 }
    for i in &m.itens {
        let k = ret(r.x + 6.0, y, w - 12.0, i.alto());
        y += k.h;
        if y > r.baixo() { break }
        if i.rotulo.is_empty() { ui.t.caixa(ret(k.x + 6.0, k.y + 4.0, k.w - 12.0, 1.0), 0.0, c.linha()); continue }
        if i.ativo { ui.toque(k, 6.0, i.acao.clone()); }
        let cor = if i.ativo { c.texto } else { c.texto3() };
        ui.t.simbolo(i.glifo, 15.0, cor.alfa(0.8 * cor.3 as f32 / 255.0), ret(k.x + 8.0, k.y, 18.0, k.h));
        ui.texto(&i.rotulo, 13.0, cor, ret(k.x + 36.0, k.y, k.w - 44.0, k.h));
    }
}

pub fn desenhar_icone(t: &mut Tela, i: &Icone, arq: Option<&str>, r: Ret, cor: Cor) {
    match (arq, &i.imagem) {
        // os de uma cor só acompanham o texto: brancos no arquivo, sumiam no tema claro
        (Some(a), _) if a.contains("-symbolic.") => t.imagem_de(a, r, cor),
        (Some(a), _) => t.imagem(a, r, 1.0),
        (_, Some(p)) if i.uma_cor => t.pixels_de(p, r, cor),
        (_, Some(p)) => t.pixels(p, r),
        _ => {}
    }
}

/// Grade dos ícones guardados na setinha.
pub fn desenhar_ocultos(ui: &mut Ui, l: &[(usize, &Icone, Option<String>)], itens: &[(&'static str, char)], tela: (f32, f32), lado: Lado, x: f32) {
    let n = l.len() + itens.len();
    let col = n.clamp(1, 5);
    let lin = n.div_ceil(col).max(1);
    let r = lugar(tela, lado, x, col as f32 * 42.0 + 12.0, lin as f32 * 42.0 + 12.0);
    ui.cartao(r, 10.0);
    for (n, (i, ic, arq)) in l.iter().enumerate() {
        let k = ret(r.x + 6.0 + (n % col) as f32 * 42.0, r.y + 6.0 + (n / col) as f32 * 42.0, 42.0, 42.0);
        ui.toque(k.dentro(1.0), 6.0, Acao::Icone(*i));
        let cor = ui.c.texto;
        desenhar_icone(ui.t, ic, arq.as_deref(), k.dentro(12.0), cor);
    }
    for (n, (id, g)) in itens.iter().enumerate() {
        let n = n + l.len();
        let k = ret(r.x + 6.0 + (n % col) as f32 * 42.0, r.y + 6.0 + (n / col) as f32 * 42.0, 42.0, 42.0);
        ui.toque(k.dentro(1.0), 6.0, Acao::Item(id));
        ui.t.simbolo(*g, 18.0, ui.c.texto, k);
    }
    if n == 0 { ui.t.simbolo('\u{F01D8}', 18.0, ui.c.texto3(), r) }
}

pub fn g_volume(v: &Value) -> char {
    match v["volume"].as_i64().unwrap_or(0) { _ if v["mudo"] == true => '\u{F075F}', 0 => '\u{F075F}', 1..=33 => '\u{F057F}', 34..=66 => '\u{F0580}', _ => '\u{F057E}' }
}
pub fn g_wifi(v: &Value) -> char {
    if v["wifi"] == false { '\u{F092D}' } else if v["ssid"].as_str().is_some_and(|s| !s.is_empty()) { '\u{F0928}' } else { '\u{F092F}' }
}
pub fn g_bateria(v: &Value) -> char {
    let Some(p) = v["bateria"].as_f64() else { return '\u{F06A5}' };
    let i = (p / 10.0).round().clamp(0.0, 10.0) as usize;
    if v["carregando"] == true { ['\u{F089F}', '\u{F089C}', '\u{F0086}', '\u{F0087}', '\u{F0088}', '\u{F089D}', '\u{F0089}', '\u{F089E}', '\u{F008A}', '\u{F008B}', '\u{F0085}'][i] }
    else { ['\u{F008E}', '\u{F007A}', '\u{F007B}', '\u{F007C}', '\u{F007D}', '\u{F007E}', '\u{F007F}', '\u{F0080}', '\u{F0081}', '\u{F0082}', '\u{F0079}'][i] }
}

/// O que a pessoa está fazendo na central.
pub struct Central { pub folha: Folha, pub rolo: f32, pub aberta: String, pub senha: String, pub tentando: String, pub aviso: Option<(String, String, bool)> }
impl Central { pub fn nova(folha: Folha) -> Central { Central { folha, rolo: 0.0, aberta: String::new(), senha: String::new(), tentando: String::new(), aviso: None } } }
const LC: f32 = 360.0;

pub fn desenhar_central(ui: &mut Ui, e: &mut Central, v: &Value, tela: (f32, f32), lado: Lado) {
    if e.folha != Folha::Geral { return folha(ui, e, v, tela, lado) }
    let c = ui.c;
    let (toca, liga) = (v["midia"].is_object(), v["chamada"]["ativa"] == true);
    let r = lugar(tela, lado, FIM, LC, 348.0 + if toca { 84.0 } else { 0.0 } + if liga { 64.0 } else { 0.0 });
    ui.cartao(r, 12.0);
    let mut topo = r.y;
    let bloco = |ui: &mut Ui, h: f32, topo: &mut f32| { let k = ret(r.x + 16.0, *topo + 16.0, LC - 32.0, h - 12.0); ui.t.caixa(k, 8.0, c.texto.alfa(0.05)); *topo += h; k };
    let botao = |ui: &mut Ui, k: Ret, g: char, cheio: bool, a: Acao| {
        if cheio { ui.t.caixa(k, k.w / 2.0, c.realce()) }
        ui.toque(k, k.w / 2.0, a);
        ui.t.simbolo(g, k.w * 0.5, if cheio { c.sobre_realce() } else { c.texto }, k);
    };
    if liga {
        let k = bloco(ui, 64.0, &mut topo);
        let q = &v["chamada"];
        let mudo = q["mudo"] == true;
        ui.t.simbolo('\u{F0567}', 20.0, c.realce(), ret(k.x + 10.0, k.y, 28.0, k.h));
        ui.t.texto(&t("Chamada em andamento"), 12.0, true, c.texto, ret(k.x + 46.0, k.y + 8.0, 180.0, 18.0), Al::Esq);
        let p = q["plataforma"].as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or(t("No navegador"));
        ui.texto(&(p + &t(if mudo { " · mudo" } else { " · microfone ligado" })), 10.0, c.texto2(), ret(k.x + 46.0, k.y + 27.0, 180.0, 16.0));
        botao(ui, ret(k.dir() - 82.0, k.y + 9.0, 34.0, 34.0), if mudo { '\u{F036D}' } else { '\u{F036C}' }, mudo, Acao::Ligar("chamada-mudo"));
        botao(ui, ret(k.dir() - 42.0, k.y + 9.0, 34.0, 34.0), '\u{F03CC}', false, Acao::Cmd(vec!["simba-central".into(), "chamada-abrir".into()]));
    }
    if toca {
        let k = bloco(ui, 84.0, &mut topo);
        let m = &v["midia"];
        let s = |x: &str| m[x].as_str().unwrap_or("").to_string();
        let capa = ret(k.x + 8.0, k.y + 8.0, 56.0, 56.0);
        ui.t.caixa(capa, 6.0, c.texto.alfa(0.08));
        if s("capa").is_empty() { ui.t.simbolo('\u{F075A}', 24.0, c.texto2(), capa) } else { ui.t.imagem(&s("capa"), capa, 1.0) }
        let w = k.w - 72.0 - 106.0;
        ui.t.texto(&s("titulo"), 12.0, true, c.texto, ret(k.x + 74.0, k.y + 9.0, w, 18.0), Al::Esq);
        ui.texto(&s("artista"), 10.0, c.texto2(), ret(k.x + 74.0, k.y + 28.0, w, 16.0));
        ui.texto(&s("app"), 9.0, c.texto3(), ret(k.x + 74.0, k.y + 45.0, w, 14.0));
        for (i, (g, a)) in [('\u{F04AE}', "Previous"), (if m["toca"] == true { '\u{F03E4}' } else { '\u{F040A}' }, "PlayPause"), ('\u{F04AD}', "Next")].into_iter().enumerate() {
            botao(ui, ret(k.dir() - 104.0 + i as f32 * 33.0, k.y + 21.0, 30.0, 30.0), g, i == 1, Acao::Midia(s("nome"), a));
        }
    }
    let ssid = v["ssid"].as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or("Wi-Fi".into());
    let botoes = [
        ("wifi", '\u{F0928}', ssid, "wifi"), ("bluetooth", '\u{F00AF}', "Bluetooth".into(), "bluetooth"), ("naoperturbe", '\u{F009B}', t("Não perturbe"), "naoperturbe"),
        ("escuro", '\u{F0594}', t("Modo escuro"), "claro"), ("luznoturna", '\u{F1A4C}', t("Luz noturna"), "luznoturna"), ("economia", '\u{F032A}', t("Economia"), "economia"),
    ];
    let lb = (LC - 32.0 - 16.0) / 3.0;
    for (i, (k, g, nome, campo)) in botoes.into_iter().enumerate() {
        let b = ret(r.x + 16.0 + (i % 3) as f32 * (lb + 8.0), topo + 16.0 + (i / 3) as f32 * 84.0, lb, 48.0);
        let ligado = (v[campo] == true) != (k == "escuro");
        let em = ui.zona(b, Acao::Ligar(k));
        let tinta = if ligado { c.sobre_realce() } else { c.texto };
        ui.t.caixa(b, 8.0, if ligado { c.realce().alfa(if em { 0.88 } else { 1.0 }) } else { c.texto.alfa(if em { 0.14 } else { 0.08 }) });
        let mut meio = b;
        if let Some(f) = [("wifi", Folha::Wifi), ("bluetooth", Folha::Bt)].iter().find(|x| x.0 == k).map(|x| x.1) {
            let s = ret(b.dir() - 32.0, b.y, 32.0, b.h);
            meio.w -= 32.0;
            if ui.zona(s, Acao::Pag(f)) { ui.t.caixa(s.dentro(4.0), 6.0, tinta.alfa(0.16)) }
            ui.t.caixa(ret(s.x, s.y + 12.0, 1.0, s.h - 24.0), 0.0, tinta.alfa(0.25));
            ui.t.simbolo('\u{F0142}', 17.0, tinta, s);
        }
        ui.t.simbolo(g, 19.0, tinta, meio);
        ui.t.texto(&nome, 11.0, false, c.texto2(), ret(b.x, b.baixo() + 4.0, lb, 20.0), Al::Meio);
    }
    for (i, (k, g, a)) in [("volume", g_volume(v), Acao::Volume), ("brilho", '\u{F00E0}', Acao::Brilho)].into_iter().enumerate() {
        let y = topo + 192.0 + i as f32 * 46.0;
        if i == 0 {
            ui.toque(ret(r.x + 12.0, y + 5.0, 34.0, 34.0), 6.0, Acao::Mudo);
            let s = ret(r.dir() - 40.0, y + 7.0, 28.0, 30.0);
            ui.toque(s, 6.0, Acao::Pag(Folha::Som));
            ui.t.simbolo('\u{F0142}', 17.0, c.texto2(), s);
        }
        ui.t.simbolo(g, 19.0, c.texto, ret(r.x + 12.0, y + 5.0, 34.0, 34.0));
        let p = (v[k].as_f64().unwrap_or(0.0) as f32 / 100.0).clamp(0.0, 1.0);
        let tr = ret(r.x + 60.0, y + 20.0, LC - 142.0, 4.0);
        ui.zona(ret(tr.x - FOLGA, y, tr.w + 2.0 * FOLGA, 44.0), a);
        ui.t.caixa(tr, 2.0, c.texto.alfa(0.25));
        ui.t.caixa(ret(tr.x, tr.y, tr.w * p, tr.h), 2.0, c.realce());
        ui.t.caixa(ret(tr.x + tr.w * p - 8.0, tr.y - 6.0, 16.0, 16.0), 8.0, c.realce());
        ui.t.texto(&format!("{:.0}", p * 100.0), 12.0, false, c.texto2(), ret(tr.dir() + 8.0, y, 32.0, 44.0), Al::Dir);
    }
    let y = r.baixo() - 52.0;
    ui.t.caixa(ret(r.x + 1.0, y, LC - 2.0, 1.0), 0.0, c.linha());
    if let Some(b) = v["bateria"].as_i64() {
        ui.t.simbolo(g_bateria(v), 17.0, c.texto, ret(r.x + 14.0, y, 24.0, 52.0));
        ui.texto(&format!("{b}%{}", if v["carregando"] == true { t(" · carregando") } else { String::new() }), 12.0, c.texto2(), ret(r.x + 44.0, y, 200.0, 52.0));
    }
    let k = ret(r.dir() - 52.0, y + 8.0, 36.0, 36.0);
    ui.toque(k, 6.0, Acao::Cmd(vec!["configuracoes".into(), "inicio".into()]));
    ui.t.simbolo('\u{F0493}', 17.0, c.texto, k);
}
const FOLGA: f32 = 8.0;
/// Posição do mouse → 0 a 100, pela área tocável do controle.
pub fn valor(x: f32, zona: Ret) -> i64 { (((x - zona.x - FOLGA) / (zona.w - 2.0 * FOLGA)).clamp(0.0, 1.0) * 100.0).round() as i64 }

/// Página de redes, de aparelhos Bluetooth ou de saída e entrada de som.
fn folha(ui: &mut Ui, e: &mut Central, v: &Value, tela: (f32, f32), lado: Lado) {
    let c = ui.c;
    let r = lugar(tela, lado, FIM, LC, 460.0);
    ui.cartao(r, 12.0);
    let k = ret(r.x + 10.0, r.y + 10.0, 34.0, 34.0);
    ui.toque(k, 6.0, Acao::Pag(Folha::Geral));
    ui.t.simbolo('\u{F0141}', 20.0, c.texto, k);
    let (tit, chave, pag) = match e.folha { Folha::Wifi => ("Wi-Fi", "wifi", "rede"), Folha::Bt => ("Bluetooth", "bluetooth", "bluetooth"), _ => ("Som", "", "som") };
    ui.t.texto(&t(tit), 14.0, true, c.texto, ret(r.x + 52.0, r.y + 10.0, 180.0, 34.0), Al::Esq);
    let ligado = chave.is_empty() || v[chave] == true;
    if !chave.is_empty() {
        let k = ret(r.dir() - 60.0, r.y + 16.0, 44.0, 22.0);
        ui.zona(k, Acao::Ligar(chave));
        ui.t.caixa(k, 11.0, if ligado { c.realce() } else { c.texto.alfa(0.22) });
        ui.t.caixa(ret(if ligado { k.dir() - 19.0 } else { k.x + 3.0 }, k.y + 3.0, 16.0, 16.0), 8.0, if ligado { c.sobre_realce() } else { c.texto });
    }
    let q = ret(r.x + 10.0, r.y + 52.0, LC - 20.0, r.h - 104.0);
    let mut l: Vec<(char, String, String, bool, Acao)> = vec![];
    let s = |x: &Value, k: &str| x[k].as_str().unwrap_or("").to_string();
    let lista = |k: &str| v[k].as_array().cloned().unwrap_or_default();
    match e.folha {
        Folha::Wifi if ligado => for x in lista("redes") {
            let (n, usa, salva, senha) = (s(&x, "nome"), x["usa"] == true, x["salva"] == true, x["senha"] == true);
            let sub = match &e.aviso { _ if e.tentando == n => t("Conectando…"), Some((a, m, _)) if *a == n => m.clone(), _ => t(if usa { "Conectada" } else if salva { "Salva" } else if senha { "Protegida" } else { "Aberta" }) };
            let g = match x["sinal"].as_i64().unwrap_or(0) { 75.. => '\u{F0928}', 50.. => '\u{F0925}', 25.. => '\u{F0922}', _ => '\u{F091F}' };
            l.push((g, n.clone(), sub, usa, Acao::Rede { nome: n, salva, usa, senha }));
        },
        Folha::Bt if ligado => for x in lista("aparelhos") { let usa = x["usa"] == true; l.push(('\u{F00AF}', s(&x, "nome"), t(if e.tentando == s(&x, "mac") { "Conectando…" } else if usa { "Conectado" } else { "Pareado" }), usa, Acao::Aparelho(s(&x, "mac"), usa))) },
        Folha::Som => for (campo, acao, tipo) in [("saidas_audio", "saida-audio", "Saída de som"), ("entradas_audio", "entrada-audio", "Entrada de som (Microfone)")] {
            l.push((' ', t(tipo), String::new(), false, Acao::Nada));
            for x in lista(campo) {
                let g = match (x["tipo"].as_str().unwrap_or(""), acao) { ("bluetooth", _) => '\u{F0970}', ("headphones" | "headset", _) => '\u{F02CB}', ("hdmi", _) => '\u{F0A24}', (_, "saida-audio") => '\u{F04C3}', _ => '\u{F036C}' };
                let n = s(&x, "nome");
                let d = Some(s(&x, "descricao")).filter(|d| !d.is_empty()).unwrap_or(n.clone());
                let id = x["id"].as_i64().map(|i| i.to_string()).unwrap_or(s(&x, "id"));
                l.push((g, d, String::new(), x["padrao"] == true, Acao::Som(acao, id, n)));
            }
        },
        _ => {}
    }
    if l.is_empty() {
        let m = match (e.folha, ligado) { (Folha::Wifi, false) => "O Wi-Fi está desligado.", (Folha::Wifi, _) => "Procurando redes…", (_, false) => "O Bluetooth está desligado.", _ => "Nenhum aparelho pareado." };
        ui.t.texto(&t(m), 12.0, false, c.texto3(), q, Al::Meio);
    }
    let alto = |x: &(char, String, String, bool, Acao)| match &x.4 { Acao::Nada => 30.0, Acao::Rede { nome, .. } if *nome == e.aberta => 92.0, Acao::Rede { .. } | Acao::Aparelho(..) => 48.0, _ => 40.0 };
    let total: f32 = l.iter().map(alto).sum();
    e.rolo = e.rolo.clamp(0.0, (total - q.h).max(0.0));
    let mut y = q.y - e.rolo;
    ui.t.corte = Some(q);
    for x in &l {
        let h = alto(x);
        let k = ret(q.x, y, q.w, h - 2.0);
        y += h;
        if k.baixo() < q.y || k.y > q.baixo() { continue }
        let (g, n, sub, usa, a) = x;
        if *a == Acao::Nada { ui.texto(n, 11.0, c.texto3(), ret(k.x + 10.0, k.y, k.w, k.h)); continue }
        if *usa { ui.t.caixa(k, 6.0, c.realce().alfa(0.16)) }
        let linha = ret(k.x, k.y, k.w, h.min(48.0) - 2.0);
        ui.toque(linha, 6.0, a.clone());
        ui.t.simbolo(*g, 18.0, c.texto, ret(linha.x + 10.0, linha.y, 24.0, linha.h));
        let w = linha.w - 90.0;
        if sub.is_empty() { ui.texto(n, 12.0, c.texto, ret(linha.x + 44.0, linha.y, w, linha.h)); }
        else {
            ui.t.texto(n, 12.0, *usa, c.texto, ret(linha.x + 44.0, linha.y + 5.0, w, 18.0), Al::Esq);
            let ruim = e.aviso.as_ref().is_some_and(|a| a.0 == *n && a.2);
            ui.texto(sub, 10.0, if ruim { c.aviso.mistura(c.texto, 0.25) } else { c.texto3() }, ret(linha.x + 44.0, linha.y + 24.0, w + 30.0, 16.0));
        }
        if let Acao::Rede { nome, senha: true, .. } = a { if *nome != e.aberta { ui.t.simbolo('\u{F033E}', 13.0, c.texto3(), ret(linha.dir() - 30.0, linha.y, 20.0, linha.h)) } }
        if matches!(a, Acao::Som(..)) && *usa { ui.t.simbolo('\u{F012C}', 15.0, c.texto, ret(linha.dir() - 30.0, linha.y, 20.0, linha.h)) }
        if let Acao::Rede { nome, usa, .. } = a { if *nome == e.aberta {
            let b = ret(k.x + 10.0, k.y + 48.0, k.w - 118.0, 34.0);
            let k2 = ret(k.dir() - 100.0, b.y, 92.0, 34.0);
            if !usa {
                ui.t.caixa(b, 6.0, c.fundo.alfa(0.6));
                ui.t.borda(b, 6.0, c.realce().alfa(0.6));
                let m: String = "•".repeat(e.senha.chars().count().min(26));
                let w = ui.texto(&m, 13.0, c.texto, ret(b.x + 10.0, b.y, b.w - 20.0, b.h));
                if m.is_empty() { ui.texto(&t("Senha da rede"), 12.0, c.texto3(), ret(b.x + 14.0, b.y, b.w - 20.0, b.h)); }
                ui.t.caixa(ret(b.x + 11.0 + w, b.y + 9.0, 1.0, 16.0), 0.0, c.texto);
            }
            ui.t.caixa(k2, 6.0, if *usa { c.texto.alfa(0.1) } else { c.realce() });
            ui.toque(k2, 6.0, if *usa { Acao::Desligar(nome.clone()) } else { Acao::Conectar(nome.clone()) });
            ui.t.texto(&t(if *usa { "Desconectar" } else { "Conectar" }), 12.0, false, if *usa { c.texto } else { c.sobre_realce() }, k2, Al::Meio);
        } }
    }
    ui.t.corte = None;
    let y = r.baixo() - 48.0;
    ui.t.caixa(ret(r.x + 1.0, y, LC - 2.0, 1.0), 0.0, c.linha());
    let k = ret(r.x + 10.0, y + 7.0, LC - 20.0, 34.0);
    ui.toque(k, 6.0, Acao::Cmd(vec!["configuracoes".into(), pag.into()]));
    ui.texto(&t("Mais configurações"), 12.0, c.texto2(), ret(k.x + 12.0, k.y, 260.0, k.h));
}

/// Notificações anteriores, em cima do calendário.
pub fn desenhar_historico(ui: &mut Ui, l: &[Value], silencio: bool, rolo: &mut f32, apps: &mut crate::apps::Apps, tela: (f32, f32), lado: Lado) {
    let c = ui.c;
    let cal = lugar(tela, lado, FIM, 316.0, 366.0);
    let max = tela.1 - cal.h - 24.0;
    let h = if l.is_empty() { 88.0 } else { (l.len() as f32 * 66.0 + 54.0).min(max) };
    if h > max { return }
    let r = ret(cal.x, if lado != Lado::Cima { cal.y - h - 8.0 } else { cal.baixo() + 8.0 }, cal.w, h);
    ui.cartao(r, 12.0);
    ui.t.texto(&t("Notificações"), 13.0, true, c.texto, ret(r.x + 16.0, r.y + 10.0, 150.0, 28.0), Al::Esq);
    let k = ret(r.dir() - 40.0, r.y + 10.0, 28.0, 28.0);
    if silencio { ui.t.caixa(k, 6.0, c.realce()) }
    ui.toque(k, 6.0, Acao::Silencio);
    ui.t.simbolo(if silencio { '\u{F009B}' } else { '\u{F009A}' }, 14.0, if silencio { c.sobre_realce() } else { c.texto }, k);
    if l.is_empty() { ui.t.texto(&t("Nenhuma notificação"), 11.0, false, c.texto3(), ret(r.x, r.y + 42.0, r.w, 32.0), Al::Meio); return }
    let s = t("Limpar tudo");
    let w = ui.t.letras.largura(&s, 11.0, false) + 18.0;
    let b = ret(k.x - w - 6.0, r.y + 12.0, w, 24.0);
    ui.t.caixa(b, 5.0, c.texto.alfa(0.07));
    ui.toque(b, 5.0, Acao::LimparHist);
    ui.t.texto(&s, 11.0, false, c.texto, b, Al::Meio);
    let q = ret(r.x + 8.0, r.y + 46.0, r.w - 16.0, r.h - 54.0);
    *rolo = rolo.clamp(0.0, (l.len() as f32 * 66.0 - q.h).max(0.0));
    ui.t.corte = Some(q);
    for (i, a) in l.iter().enumerate() {
        let k = ret(q.x, q.y + i as f32 * 66.0 - *rolo, q.w, 62.0);
        if k.baixo() < q.y || k.y > q.baixo() { continue }
        let s = |x: &str| a[x].as_str().unwrap_or("");
        ui.t.caixa(k, 8.0, c.texto.alfa(0.05));
        let em = ui.toque(k, 8.0, Acao::Hist(i));
        let tem = crate::avisos::arte(ui, apps, s("image"), s("appIcon"), s("glyph"), ret(k.x + 10.0, k.y + 10.0, 24.0, 24.0));
        let x = k.x + if tem { 44.0 } else { 12.0 };
        let w = k.dir() - x - 12.0;
        ui.t.texto(&crate::avisos::limpar(s("summary")), 11.0, true, c.texto, ret(x, k.y + 7.0, w - 62.0, 16.0), Al::Esq);
        for (j, l) in ui.t.letras.quebrar(&crate::avisos::limpar(s("body")), 10.0, w, 2).iter().enumerate() { ui.texto(l, 10.0, c.texto2(), ret(x, k.y + 25.0 + j as f32 * 14.0, w, 14.0)); }
        if em { let f = ret(k.dir() - 24.0, k.y + 5.0, 19.0, 19.0); ui.toque(f, 5.0, Acao::TirarHist(i)); ui.t.simbolo('\u{F0156}', 11.0, c.texto, f) }
        else { ui.t.texto(&crate::iniciar::ha(a["timestamp"].as_i64().unwrap_or(0) / 1000), 9.0, false, c.texto3(), ret(k.dir() - 72.0, k.y + 7.0, 62.0, 16.0), Al::Dir); }
    }
    ui.t.corte = None;
}

pub const PREVIA: (f32, f32) = (220.0, 156.0);
pub fn tamanho_previa(n: usize, tela: f32) -> (f32, f32) { ((n.max(1) as f32 * (PREVIA.0 + 6.0) + 10.0).min(tela - 12.0), PREVIA.1 + 16.0) }
/// Miniaturas das janelas de um app.
pub fn desenhar_previa(ui: &mut Ui, l: &[crate::compositor::Janela], fotos: &std::collections::HashMap<String, tiny_skia::Pixmap>, ativa: &str, tam: (f32, f32)) {
    let c = ui.c;
    ui.cartao(ret(0.0, 0.0, tam.0, tam.1), 10.0);
    let w = ((tam.0 - 10.0) / l.len().max(1) as f32 - 6.0).min(PREVIA.0);
    for (i, j) in l.iter().enumerate() {
        let k = ret(8.0 + i as f32 * (w + 6.0), 8.0, w, PREVIA.1);
        if j.endereco == ativa && !j.minimizada() { ui.t.caixa(k, 8.0, c.texto.alfa(0.06)) }
        let em = ui.toque(k, 8.0, Acao::Focar(j.clone()));
        ui.texto(&j.titulo, 11.0, c.texto, ret(k.x + 8.0, k.y + 4.0, w - 36.0, 22.0));
        match fotos.get(&j.endereco) {
            Some(p) => ui.t.colado(p, ret(k.x, k.y + 28.0, w, 122.0), if j.minimizada() { 0.75 } else { 1.0 }),
            None => { ui.t.simbolo('\u{F05AF}', 34.0, c.texto3(), ret(k.x, k.y + 28.0, w, 122.0)) }
        }
        if em {
            let f = ret(k.dir() - 25.0, k.y + 3.0, 22.0, 20.0);
            if ui.zona(f, Acao::FecharJanela(j.clone())) { ui.t.caixa(f, 5.0, Cor(196, 43, 28, 255)) }
            ui.t.simbolo('\u{F0156}', 12.0, c.texto, f);
        }
    }
}

pub fn dias_no_mes(ano: i32, mes: i32) -> i32 {
    match mes { 1 if ano % 4 == 0 && (ano % 100 != 0 || ano % 400 == 0) => 29, 1 => 28, 3 | 5 | 8 | 10 => 30, _ => 31 }
}
/// Dia da semana (0 = domingo) do dia 1, por Sakamoto.
pub fn comeca_em(ano: i32, mes: i32) -> i32 {
    let a = if mes < 2 { ano - 1 } else { ano };
    (a + a / 4 - a / 100 + a / 400 + [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4][mes as usize] + 1) % 7
}
pub fn desenhar_calendario(ui: &mut Ui, passo: i32, tela: (f32, f32), lado: Lado) {
    let c = ui.c;
    let d = dados::agora();
    let r = lugar(tela, lado, FIM, 316.0, 366.0);
    ui.cartao(r, 12.0);
    ui.t.texto(&dados::formatar("HH:mm:ss", &d)[..5], 26.0, false, c.texto, ret(r.x + 18.0, r.y + 12.0, 280.0, 34.0), Al::Esq);
    let f = if dados::portugues() { "dddd, d 'de' MMMM" } else { "dddd, MMMM d" };
    ui.texto(&dados::formatar(f, &d), 12.0, c.texto2(), ret(r.x + 18.0, r.y + 46.0, 280.0, 20.0));
    ui.t.caixa(ret(r.x + 1.0, r.y + 76.0, r.w - 2.0, 1.0), 0.0, c.linha());
    let m = d.tm_year * 12 + d.tm_mon + passo;
    let (ano, mes) = (1900 + m.div_euclid(12), m.rem_euclid(12));
    ui.t.texto(&format!("{} {ano}", dados::mes_nome(mes as usize)), 13.0, true, c.texto, ret(r.x + 18.0, r.y + 86.0, 200.0, 30.0), Al::Esq);
    for (i, (g, p)) in [('\u{F0141}', -1), ('\u{F0142}', 1)].into_iter().enumerate() {
        let k = ret(r.dir() - 80.0 + i as f32 * 34.0, r.y + 86.0, 30.0, 30.0);
        ui.toque(k, 6.0, Acao::Mes(p));
        ui.t.simbolo(g, 18.0, c.texto, k);
    }
    for i in 0..7 {
        let n: String = dados::dia_nome(i).chars().take(3).collect();
        ui.t.texto(&n, 10.0, false, c.texto3(), ret(r.x + 18.0 + i as f32 * 40.0, r.y + 120.0, 40.0, 22.0), Al::Meio);
    }
    let ini = comeca_em(ano, mes);
    for dia in 1..=dias_no_mes(ano, mes) {
        let n = dia + ini - 1;
        let k = ret(r.x + 18.0 + (n % 7) as f32 * 40.0, r.y + 144.0 + (n / 7) as f32 * 35.0, 40.0, 35.0);
        let hoje = passo == 0 && dia == d.tm_mday;
        if hoje { ui.t.caixa(ret(k.x + 5.0, k.y + 2.5, 30.0, 30.0), 15.0, c.realce()) }
        ui.t.texto(&dia.to_string(), 12.0, hoje, if hoje { c.sobre_realce() } else { c.texto }, k, Al::Meio);
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn calendario() {
        assert_eq!((comeca_em(2026, 11), dias_no_mes(2026, 11)), (2, 31));   // 1º/12/2026: terça
        assert_eq!((comeca_em(2028, 1), dias_no_mes(2028, 1)), (2, 29));     // 1º/2/2028: terça
        assert_eq!(comeca_em(2027, 0), 5);
    }
    #[test]
    fn cartao_nunca_sai_da_tela() {
        for x in [0.0, 700.0, 1366.0] { let r = lugar((1366.0, 736.0), Lado::Baixo, x, 300.0, 900.0); assert!(r.x >= 8.0 && r.dir() <= 1358.0 && r.y >= 8.0 && r.baixo() <= 728.0) }
    }
}
