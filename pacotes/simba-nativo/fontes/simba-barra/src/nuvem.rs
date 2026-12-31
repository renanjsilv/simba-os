//! Painel da sincronização com o Google Drive: abre no clique do ícone da nuvem (`simba-sync-tray`).

use crate::{dados::{self, t, Lado}, paineis::lugar, tela::*, ui::*};
use serde_json::Value;
use std::{sync::{atomic::{AtomicBool, Ordering}, Arc}, time::Duration};

pub const ICONE: &str = "simba-sync-tray";
const L: f32 = 340.0;
const LINHA: f32 = 44.0;

pub struct Nuvem { pub v: Value, pub x: f32, pub rolo: f32, aberto: Arc<AtomicBool> }
impl Drop for Nuvem { fn drop(&mut self) { self.aberto.store(false, Ordering::Relaxed) } }
impl Nuvem {
    /// Abre com o que já se sabia (`v`) e passa a perguntar ao `conta` enquanto estiver aberto.
    pub fn nova(v: Value, x: f32, avisar: impl Fn(Value) -> bool + Send + 'static) -> Nuvem {
        let aberto = Arc::new(AtomicBool::new(true));
        let a = aberto.clone();
        std::thread::spawn(move || {
            // a primeira resposta é a rápida; a completa pode consultar o Google
            let mut c: &[&str] = &["conta", "status", "--rapido"];
            while a.load(Ordering::Relaxed) {
                let v: Value = serde_json::from_str(&dados::saida(c)).unwrap_or_default();
                let (nada, roda, rapida) = (v.is_null(), rodando(&v), c.len() == 3);
                if !nada && a.load(Ordering::Relaxed) && !avisar(v) { return }
                c = &["conta", "status"];
                let espera = if rapida { 0 } else if roda { 10 } else { 30 };
                for _ in 0..espera { if !a.load(Ordering::Relaxed) { return } std::thread::sleep(Duration::from_millis(100)) }
            }
        });
        Nuvem { v, x, rolo: 0.0, aberto }
    }
    /// A resposta rápida não traz os arquivos recentes: ficam os que já estavam na tela.
    pub fn receber(&mut self, mut n: Value) {
        if n["recentes"].as_array().is_none_or(|l| l.is_empty()) && !self.v["recentes"].is_null() { n["recentes"] = self.v["recentes"].take() }
        self.v = n;
    }
}
fn sim(v: &Value, k: &str) -> bool { match &v[k] { Value::Bool(b) => *b, Value::Null => false, Value::String(s) => !s.is_empty(), _ => true } }
fn rodando(v: &Value) -> bool { sim(v, "rodando") || sim(v, "sincronizando") }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Estado { Lendo, Fora, Decidir, Pausado, Rodando, Cheio, Erro, EmDia }
/// Mesma ordem de prioridade do ícone (simba-residente/src/sync.rs).
pub fn estado(v: &Value) -> Estado {
    if v.is_null() { Estado::Lendo } else if !sim(v, "conectado") { Estado::Fora } else if sim(v, "conflito") || sim(v, "precisa_decidir") { Estado::Decidir }
    else if sim(v, "pausado") { Estado::Pausado } else if rodando(v) { Estado::Rodando } else if sim(v, "drive_cheio") { Estado::Cheio }
    else if v["resultado"] == "erro" { Estado::Erro } else { Estado::EmDia }
}
pub fn tamanho(b: f64) -> String {
    let (n, u) = if b >= 1e12 { (b / 1024f64.powi(4), "TB") } else if b >= 1e9 { (b / 1024f64.powi(3), "GB") } else if b >= 1e6 { (b / 1024f64.powi(2), "MB") } else { ((b / 1024.0).ceil(), "KB") };
    let s = if n >= 100.0 || u == "KB" || (n - n.round()).abs() < 0.05 { format!("{n:.0}") } else { format!("{n:.1}") };
    format!("{} {u}", if dados::portugues() { s.replace('.', ",") } else { s })
}
/// Comando de cada botão que deixa o painel aberto.
pub fn comando(q: &str) -> &'static [&'static str] {
    match q { "pausar" => &["conta", "pausar", "24"], "retomar" => &["conta", "retomar"], _ => &["conta", "sincronizar"] }
}

pub fn desenhar(ui: &mut Ui, n: &mut Nuvem, tela: (f32, f32), lado: Lado) {
    let c = ui.c;
    let v = &n.v;
    let e = estado(v);
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let cmd = |l: &[&str]| Acao::Cmd(l.iter().map(|s| s.to_string()).collect());
    let ou = |a: String, b: &str| if a.is_empty() { t(b) } else { a };
    // as mensagens do `conta` começam em minúscula
    let frase = |s: String| { let mut l = s.chars(); l.next().map_or(String::new(), |c| c.to_uppercase().chain(l).collect()) };
    let (g, nome, detalhe) = match e {
        Estado::Lendo => ('\u{F0163}', t("Verificando…"), String::new()),
        Estado::Fora => ('\u{F0164}', t("Não conectado"), t("Conecte sua conta para sincronizar arquivos")),
        Estado::Decidir => ('\u{F0028}', t("Precisa de você"), ou(s("erro"), "Há uma decisão a tomar")),
        Estado::Pausado => ('\u{F03E4}', t("Pausado"), t("Sincronização pausada · clique em Retomar para voltar")),
        Estado::Rodando => ('\u{F04E6}', t("Sincronizando…"), ou(s("progresso"), "Enviando e recebendo alterações…")),
        Estado::Cheio => ('\u{F0028}', t("Google Drive cheio"), s("erro")),
        Estado::Erro => ('\u{F0028}', t("A sincronização parou"), ou(s("erro"), "Sem conexão com o Drive")),
        Estado::EmDia => ('\u{F0160}', t("Tudo em dia"), t("Arquivos sincronizados e protegidos")),
    };
    let ruim = matches!(e, Estado::Decidir | Estado::Cheio | Estado::Erro);
    let ligado = !matches!(e, Estado::Lendo | Estado::Fora);
    let detalhe = frase(detalhe);
    let linhas = if detalhe.is_empty() { vec![] } else { ui.t.letras.quebrar(&detalhe, 11.0, L - 32.0 - 60.0, 4) };
    let envio = &v["envio"];
    let barra = e == Estado::Rodando && envio["ativo"] == true && envio["total_bytes"].as_f64().unwrap_or(0.0) > 0.0;
    let (total, livre) = (v["cota_total"].as_f64().unwrap_or(0.0), v["cota_livre"].as_f64().unwrap_or(0.0));
    let cota = ligado && total > 0.0;
    let vazio = vec![];
    let recentes = v["recentes"].as_array().unwrap_or(&vazio);

    let h_estado = 40.0 + linhas.len() as f32 * 16.0 + if barra { 14.0 } else { 0.0 };
    let h_fixo = 64.0 + h_estado + 12.0 + if cota { 46.0 } else { 0.0 } + if ligado { 96.0 } else { 52.0 };
    let h_lista = if !ligado { 0.0 } else { 30.0 + if recentes.is_empty() { 40.0 } else { (recentes.len() as f32).min(5.0) * LINHA } };
    let r = lugar(tela, lado, n.x, L, h_fixo + h_lista);
    ui.cartao(r, 12.0);

    // conta
    let k = ret(r.x + 16.0, r.y + 14.0, 36.0, 36.0);
    if !ui.t.redonda(&s("foto"), k) {
        ui.t.caixa(k, 18.0, c.texto.alfa(0.1));
        let i = ou(s("nome"), "").chars().next().or(s("email").chars().next());
        match i { Some(i) => { ui.t.texto(&i.to_uppercase().to_string(), 15.0, true, c.texto, k, Al::Meio); } None => ui.t.simbolo('\u{F0163}', 18.0, c.texto2(), k) }
    }
    ui.t.texto(&t("Sincronização"), 14.0, true, c.texto, ret(r.x + 62.0, r.y + 13.0, L - 120.0, 20.0), Al::Esq);
    ui.texto(&ou(s("email"), "Google Drive"), 11.0, c.texto2(), ret(r.x + 62.0, r.y + 33.0, L - 120.0, 17.0));
    let k = ret(r.dir() - 46.0, r.y + 16.0, 32.0, 32.0);
    ui.toque(k, 6.0, cmd(&["configuracoes", "contas"]));
    ui.t.simbolo('\u{F0493}', 17.0, c.texto2(), k);

    // estado
    let mut y = r.y + 64.0;
    let k = ret(r.x + 16.0, y, L - 32.0, h_estado);
    ui.t.caixa(k, 8.0, if ruim { c.aviso.alfa(0.12) } else { c.texto.alfa(0.05) });
    ui.t.simbolo(g, 22.0, if ruim { c.aviso } else { c.texto }, ret(k.x + 10.0, k.y + 9.0, 28.0, 24.0));
    ui.t.texto(&nome, 13.0, true, c.texto, ret(k.x + 48.0, k.y + 10.0, k.w - 60.0, 20.0), Al::Esq);
    for (i, l) in linhas.iter().enumerate() { ui.texto(l, 11.0, c.texto2(), ret(k.x + 48.0, k.y + 30.0 + i as f32 * 16.0, k.w - 56.0, 16.0)); }
    if barra {
        let p = (envio["pct"].as_f64().unwrap_or(0.0) as f32 / 100.0).clamp(0.0, 1.0);
        let b = ret(k.x + 48.0, k.baixo() - 14.0, k.w - 62.0, 4.0);
        ui.t.caixa(b, 2.0, c.texto.alfa(0.16));
        ui.t.caixa(ret(b.x, b.y, (b.w * p).max(4.0), b.h), 2.0, c.realce());
    }
    y += h_estado + 12.0;

    // espaço no Google (o `livre` já desconta Gmail e Fotos)
    if cota {
        let usado = ((total - livre) / total).clamp(0.0, 1.0) as f32;
        ui.texto(&t("Espaço no Google"), 11.0, c.texto2(), ret(r.x + 18.0, y, 130.0, 18.0));
        let m = format!("{} {} {}", tamanho(livre), t("livres de"), tamanho(total));
        ui.t.texto(&m, 11.0, false, c.texto, ret(r.x + 130.0, y, L - 148.0, 18.0), Al::Dir);
        let b = ret(r.x + 18.0, y + 23.0, L - 36.0, 4.0);
        ui.t.caixa(b, 2.0, c.texto.alfa(0.14));
        ui.t.caixa(ret(b.x, b.y, (b.w * usado).max(4.0), b.h), 2.0, if usado > 0.95 { c.aviso } else { c.realce() });
        y += 46.0;
    }

    // arquivos
    let pe = r.baixo() - if ligado { 96.0 } else { 52.0 };
    if ligado {
        ui.t.texto(&t(if envio["ativo"] == true { "Sincronizando agora" } else { "Arquivos recentes" }), 12.0, true, c.texto, ret(r.x + 18.0, y, 180.0, 22.0), Al::Esq);
        if envio["ativo"] == true && envio["total_arquivos"].as_i64().unwrap_or(0) > 0 {
            ui.t.texto(&format!("{}/{}", envio["arquivos"].as_i64().unwrap_or(0), envio["total_arquivos"]), 11.0, false, c.texto3(), ret(r.dir() - 118.0, y, 100.0, 22.0), Al::Dir);
        }
        let q = ret(r.x + 10.0, y + 26.0, L - 20.0, (pe - y - 30.0).max(0.0));
        if recentes.is_empty() { ui.t.texto(&t("Nenhum arquivo recente"), 11.0, false, c.texto3(), q, Al::Meio); }
        n.rolo = n.rolo.clamp(0.0, (recentes.len() as f32 * LINHA - q.h).max(0.0));
        let antes = ui.t.corte.replace(q);
        for (i, a) in recentes.iter().enumerate() {
            let k = ret(q.x, q.y + i as f32 * LINHA - n.rolo, q.w, LINHA - 2.0);
            if k.baixo() < q.y { continue }
            if k.y > q.baixo() { break }
            let s = |x: &str| a[x].as_str().unwrap_or("");
            let vai = a["status"] == "sincronizando";
            if !s("caminho").is_empty() { ui.toque(k, 6.0, cmd(&["simba-app", "--", "xdg-open", s("caminho")])); }
            let g = if vai { if a["direcao"] == "recebendo" { '\u{F0162}' } else { '\u{F0167}' } } else if s("caminho").is_empty() { '\u{F0493}' } else { '\u{F0214}' };
            ui.t.simbolo(g, 18.0, c.texto2(), ret(k.x + 8.0, k.y, 24.0, k.h));
            ui.texto(s("nome"), 12.0, c.texto, ret(k.x + 42.0, k.y + 4.0, k.w - 52.0, 18.0));
            let m = [s("pasta"), s("estado")].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
            ui.texto(&m, 10.0, c.texto3(), ret(k.x + 42.0, k.y + 22.0, k.w - 52.0, 15.0));
        }
        ui.t.corte = antes;
    }

    // botões
    ui.t.caixa(ret(r.x + 1.0, pe, L - 2.0, 1.0), 0.0, c.linha());
    let botao = |ui: &mut Ui, k: Ret, s: &str, cheio: bool, a: Acao| {
        ui.t.caixa(k, 6.0, if cheio { c.realce() } else { c.texto.alfa(0.07) });
        ui.toque(k, 6.0, a);
        ui.t.texto(&t(s), 12.0, false, if cheio { c.sobre_realce() } else { c.texto }, k, Al::Meio);
    };
    let (x, w) = (r.x + 16.0, L - 32.0);
    let m = (w - 8.0) / 2.0;
    if !ligado { return botao(ui, ret(x, pe + 9.0, w, 34.0), if e == Estado::Fora { "Conectar conta" } else { "Configurações" }, e == Estado::Fora, cmd(&["configuracoes", "contas"])) }
    let par = |i: f32| ret(x + i * (m + 8.0), pe + 10.0, m, 34.0);
    match e {
        Estado::Pausado => botao(ui, ret(x, pe + 10.0, w, 34.0), "Retomar", true, Acao::Nuvem("retomar")),
        Estado::Decidir => botao(ui, ret(x, pe + 10.0, w, 34.0), "Resolver", true, cmd(&["configuracoes", "contas"])),
        Estado::Rodando => botao(ui, ret(x, pe + 10.0, w, 34.0), "Pausar", false, Acao::Nuvem("pausar")),
        _ => { botao(ui, par(0.0), "Sincronizar agora", true, Acao::Nuvem("sincronizar")); botao(ui, par(1.0), "Pausar", false, Acao::Nuvem("pausar")) }
    }
    let baixo = |i: f32| ret(x + i * (m + 8.0), pe + 52.0, m, 34.0);
    botao(ui, baixo(0.0), "Abrir pasta", false, cmd(&["conta", "abrir-pasta"]));
    if e == Estado::Cheio { botao(ui, baixo(1.0), "Liberar espaço", false, cmd(&["xdg-open", "https://drive.google.com/drive/quota"])) }
    else { botao(ui, baixo(1.0), "Ver no Drive", false, cmd(&["xdg-open", "https://drive.google.com/drive/search?q=%22Simba%20Conta%22"])) }
}

#[cfg(test)]
mod testes {
    use super::*;
    use serde_json::json;
    #[test]
    fn estados() {
        assert_eq!(estado(&Value::Null), Estado::Lendo);
        assert_eq!(estado(&json!({"conectado": false, "resultado": "erro"})), Estado::Fora);
        assert_eq!(estado(&json!({"conectado": true, "resultado": "ok", "conflito": null})), Estado::EmDia);
        assert_eq!(estado(&json!({"conectado": true, "resultado": "erro", "rodando": true})), Estado::Rodando);
        assert_eq!(estado(&json!({"conectado": true, "resultado": "erro", "drive_cheio": true})), Estado::Cheio);
        assert_eq!(estado(&json!({"conectado": true, "resultado": "erro"})), Estado::Erro);
    }
}
