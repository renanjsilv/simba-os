//! Bluetooth. Tudo passa pelo bluetoothctl,
//! menos parear, que precisa conversar (PIN, conferir código): ver config/agente_bt.rs.
//! Enquanto a página está aberta e o adaptador ligado, um `bluetoothctl scan on` procura aparelhos por perto.
use super::*;
use crate::config::agente_bt::{Pareamento, Pedido};
use std::{process::{Child, Command, Stdio}, time::{Duration, Instant}};

pub fn nova() -> Box<dyn Pagina> {
    Box::new(Bluetooth { estado: Tarefa::nova(ler), quando: Instant::now(), ad: None, disps: vec![], busca: None, busca_quando: Instant::now() - Duration::from_secs(60), acoes: vec![], par: None, pin: String::new(), erro: String::new() })
}
struct Bluetooth { estado: Tarefa<Option<(Adaptador, Vec<Disp>)>>, quando: Instant, ad: Option<Adaptador>, disps: Vec<Disp>, busca: Option<Child>, busca_quando: Instant, acoes: Vec<(String, Tarefa<()>)>, par: Option<Pareamento>, pin: String, erro: String }
#[derive(Clone)]
struct Adaptador { ligado: bool, nome: String }
#[derive(Clone)]
struct Disp { mac: String, nome: String, icone: String, pareado: bool, conectado: bool, bateria: Option<u32> }

impl Drop for Bluetooth {
    fn drop(&mut self) { if let Some(mut c) = self.busca.take() { let _ = c.kill(); let _ = c.wait(); } }
}

fn saida(args: &[&str]) -> String {
    Command::new("bluetoothctl").args(args).env("LC_ALL", "C").stdin(Stdio::null()).stderr(Stdio::null()).output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}
fn campo<'a>(s: &'a str, k: &str) -> Option<&'a str> { s.lines().find_map(|l| l.trim().strip_prefix(k).map(str::trim)) }
fn lista(f: Option<&str>) -> Vec<(String, String)> {
    let mut a = vec!["devices"];
    a.extend(f);
    saida(&a).lines().filter_map(|l| { let mut p = l.trim().splitn(3, ' '); (p.next()? == "Device").then_some(())?; Some((p.next()?.to_string(), p.next().unwrap_or("").to_string())) }).collect()
}
fn ler() -> Option<(Adaptador, Vec<Disp>)> {
    let s = saida(&["show"]);
    if !s.contains("Controller") { return None }
    let ad = Adaptador { ligado: campo(&s, "Powered:") == Some("yes"), nome: campo(&s, "Alias:").or(campo(&s, "Name:")).unwrap_or("").to_string() };
    let (pareados, conectados) = (lista(Some("Paired")), lista(Some("Connected")));
    let mut v: Vec<Disp> = vec![];
    let mut novos = 0;
    for (mac, nome) in lista(None).into_iter().chain(pareados.iter().cloned()) {
        if v.iter().any(|d| d.mac == mac) { continue }
        let pareado = pareados.iter().any(|x| x.0 == mac);
        let sem_nome = nome.is_empty() || nome.replace('-', ":").eq_ignore_ascii_case(&mac);
        if !pareado { if sem_nome || novos >= 12 { continue } novos += 1 }
        let i = saida(&["info", &mac]);
        // "Battery Percentage: 0x64 (100)"
        let bateria = campo(&i, "Battery Percentage:").and_then(|b| b.rsplit('(').next()?.trim_end_matches(')').parse().ok());
        v.push(Disp { conectado: conectados.iter().any(|x| x.0 == mac), pareado, icone: campo(&i, "Icon:").unwrap_or("").to_string(), bateria, mac, nome });
    }
    v.sort_by(|a, b| b.conectado.cmp(&a.conectado).then(b.pareado.cmp(&a.pareado)).then(a.nome.to_lowercase().cmp(&b.nome.to_lowercase())));
    Some((ad, v))
}
fn glifo(d: &Disp) -> char {
    let i = d.icone.as_str();
    if ["headset", "headphone", "audio"].iter().any(|x| i.contains(x)) { HEADPHONES_BLUETOOTH }
    else if i.contains("mouse") { MOUSE } else if i.contains("keyboard") { KEYBOARD } else if i.contains("phone") { CELLPHONE }
    else if i.contains("speaker") { SPEAKER_WIRELESS } else if i.contains("gaming") || i.contains("joystick") { GAMEPAD_VARIANT } else { BLUETOOTH }
}

#[derive(Clone, Copy)]
enum Acao { Conectar, Desconectar, Esquecer }

struct Fila<'a> { acoes: &'a mut Vec<(String, Tarefa<()>)>, quando: &'a mut Instant, par: &'a mut Option<Pareamento>, pin: &'a mut String, erro: &'a mut String }
impl Fila<'_> {
    fn agir(&mut self, mac: &str, a: Acao) {
        let m = mac.to_string();
        self.acoes.push((mac.into(), Tarefa::nova(move || {
            let b = |x: &[&str]| { let _ = Command::new("timeout").arg("40").arg("bluetoothctl").args(x).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status(); };
            match a {
                Acao::Conectar => b(&["connect", &m]),
                Acao::Desconectar => b(&["disconnect", &m]),
                Acao::Esquecer => b(&["remove", &m]),
            }
        })));
        *self.quando = Instant::now() - Duration::from_secs(10);
    }
    fn ocupado(&self, mac: &str) -> bool { self.acoes.iter().any(|a| a.0 == mac) || self.par.as_ref().is_some_and(|p| p.mac == mac) }
    /// Uma linha de aparelho (Disp).
    fn linha(&mut self, k: &mut Kit, d: &Disp, primeiro: bool) {
        let c = k.c;
        let r = k.reservar(58.0);
        if !primeiro { k.t.caixa(ret(r.x + 16.0, r.y, r.w - 32.0, 1.0), 0.0, c.linha) }
        let q = ret(r.x + 16.0, r.y + 12.0, 34.0, 34.0);
        k.t.caixa(q, c.raio_pequeno + 1.0, if d.conectado { c.realce } else { c.superficie_alta });
        k.glifo(glifo(d), 17.0, if d.conectado { c.sobre_realce } else { c.texto }, q);
        let ocupado = self.ocupado(&d.mac);
        let rot = if d.conectado { t("Desconectar") } else if d.pareado { t("Conectar") } else { t("Parear") };
        let wb = k.largura(&rot, T_CORPO, true) + 24.0;
        let lixo = if d.pareado { 40.0 } else { 0.0 };
        let tw = r.w - 16.0 - 34.0 - 14.0 - wb - lixo - 30.0;
        let tx = q.dir() + 14.0;
        let nome0 = if d.nome.is_empty() { &d.mac } else { &d.nome };
        let nome = k.t.letras.cortar(nome0, T_CORPO, d.conectado, tw);
        k.texto(&nome, T_CORPO, d.conectado, c.texto, ret(tx, r.y + 10.0, tw, 20.0), Al::Esq);
        let est = if ocupado && !d.pareado { t("Pareando…") } else if d.conectado {
            format!("{}{}", t("Conectado"), d.bateria.map_or(String::new(), |b| format!("{}{b}%", t(" · bateria "))))
        } else if d.pareado { t("Pareado") } else { t("Disponível") };
        k.texto(&est, T_LEGENDA + 1.0, false, c.texto3, ret(tx, r.y + 30.0, tw, 16.0), Al::Esq);
        let mut x = r.dir() - 16.0 - lixo;
        if d.pareado && k.botao_em(ret(x + 4.0, r.y + 14.0, 32.0, 30.0), "", LIXEIRA, Tipo::Fantasma) && !ocupado { self.agir(&d.mac, Acao::Esquecer) }
        x -= wb;
        let b = ret(x, r.y + 14.0, wb, 30.0);
        // um pareamento por vez
        let hab = d.pareado || self.par.is_none() || ocupado;
        if k.botao_se(b, &rot, '\0', if d.conectado { Tipo::Normal } else { Tipo::Primario }, hab, ocupado) {
            if d.pareado || d.conectado { self.agir(&d.mac, if d.conectado { Acao::Desconectar } else { Acao::Conectar }) }
            else { self.pin.clear(); self.erro.clear(); *self.par = Some(Pareamento::novo(&d.mac, nome0)) }
        }
        if self.par.as_ref().is_some_and(|p| p.mac == d.mac) { self.conversa(k) }
    }
    /// O que o BlueZ está perguntando sobre o aparelho sendo pareado.
    fn conversa(&mut self, k: &mut Kit) {
        let Some(p) = self.par.as_ref() else { return };
        let c = k.c;
        let pedido = p.pedido();
        let (texto, codigo) = match &pedido {
            None => (t("Conversando com o aparelho…"), None),
            Some(Pedido::Digitar(true)) => (t("Digite o código de 6 números que aparece no aparelho."), None),
            Some(Pedido::Digitar(false)) => (t("Digite o PIN do aparelho. Se ele não mostra nenhum, costuma ser 0000 ou 1234."), None),
            Some(Pedido::Mostrar(s, n)) => (t("Digite este código no aparelho e aperte Enter nele."), Some((s.clone(), *n as usize))),
            Some(Pedido::Confirmar(s)) if s.is_empty() => (t("Permitir que este aparelho seja pareado?"), None),
            Some(Pedido::Confirmar(s)) => (t("O aparelho mostra este mesmo código?"), Some((s.clone(), 0))),
        };
        k.espaco(2.0);
        let r = k.reservar(20.0);
        let x = r.x + 64.0;
        k.texto(&texto, T_CORPO, false, c.texto2, ret(x, r.y, r.dir() - x - 16.0, 20.0), Al::Esq);
        if let Some((s, feitos)) = codigo {
            let r = k.reservar(48.0);
            for (i, d) in s.chars().enumerate() {
                let q = ret(x + i as f32 * 32.0, r.y + 8.0, 28.0, 36.0);
                if !k.visivel(q) { continue }
                k.t.caixa(q, c.raio_pequeno + 1.0, if i < feitos { c.realce } else { c.superficie_alta });
                k.texto(&d.to_string(), 18.0, true, if i < feitos { c.sobre_realce } else { c.texto }, q, Al::Meio);
            }
        }
        let r = k.reservar(48.0);
        let y = r.y + 8.0;
        let mut x = x;
        let mut resposta = None;
        if let Some(Pedido::Digitar(numeros)) = pedido {
            // o campo já nasce pronto para digitar
            if self.pin.is_empty() && k.m.foco.is_none() && k.e.soltou.is_none() { k.m.foco = Some("bt-pin".into()) }
            let enter = k.campo("bt-pin", ret(x, y, 150.0, 32.0), self.pin, &t(if numeros { "Código" } else { "PIN" }), false);
            if numeros { self.pin.retain(|c| c.is_ascii_digit()) }
            *self.pin = self.pin.chars().take(if numeros { 6 } else { 16 }).collect();
            x += 158.0;
            let rot = t("Parear");
            let w = k.largura(&rot, T_CORPO, true) + 32.0;
            let vale = !self.pin.is_empty();
            if (k.botao_se(ret(x, y, w, 32.0), &rot, '\0', Tipo::Primario, vale, false) || enter) && vale { resposta = Some(self.pin.clone()) }
            x += w + 8.0;
        } else if let Some(Pedido::Confirmar(s)) = &pedido {
            let rot = t(if s.is_empty() { "Permitir" } else { "É o mesmo" });
            let w = k.largura(&rot, T_CORPO, true) + 32.0;
            if k.botao_em(ret(x, y, w, 32.0), &rot, '\0', Tipo::Primario) { resposta = Some(String::new()) }
            x += w + 8.0;
        }
        let rot = t("Cancelar");
        let w = k.largura(&rot, T_CORPO, true) + 32.0;
        let cancelar = k.botao_em(ret(x, y, w, 32.0), &rot, '\0', Tipo::Normal);
        k.espaco(6.0);
        if let Some(r) = resposta { p.responder(r); self.pin.clear(); k.m.foco = None }
        if cancelar { p.cancelar(); self.pin.clear(); k.m.foco = None }
    }
}

impl Pagina for Bluetooth {
    fn subtitulo(&self) -> String { t("Fones, caixas, mouses e teclados sem fio.") }
    fn desenhar(&mut self, k: &mut Kit) {
        let c = k.c;
        if let Some(v) = self.estado.pronta().map(|x| x.take()) {
            match v { Some((a, d)) => { self.ad = Some(a); self.disps = d } None => { self.ad = None; self.disps.clear() } }
            self.estado = Tarefa::vazia();
            self.quando = Instant::now();
        }
        if let Some(f) = self.par.as_ref().and_then(Pareamento::fim) {
            let p = self.par.take();
            if let (Err(m), Some(p)) = (f, p) { self.erro = format!("{}: {m}", p.nome) }
            self.quando = Instant::now() - Duration::from_secs(10);
        }
        let antes = self.acoes.len();
        self.acoes.retain_mut(|a| a.1.pronta().is_none());
        if self.acoes.len() != antes { self.quando = Instant::now() - Duration::from_secs(10) }
        if !self.estado.rodando() && self.quando.elapsed() > Duration::from_secs(2) { self.estado = Tarefa::nova(ler) }
        k.atualizar_em(2000);
        // procurar aparelhos enquanto a página está aberta
        let ligado = self.ad.as_ref().is_some_and(|a| a.ligado);
        let viva = self.busca.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None)));
        if ligado && !viva && self.busca_quando.elapsed() > Duration::from_secs(5) {
            self.busca_quando = Instant::now();
            self.busca = Command::new("bluetoothctl").args(["--timeout", "30", "scan", "on"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok();
        } else if !ligado && viva { if let Some(mut c) = self.busca.take() { let _ = c.kill(); let _ = c.wait(); } }

        let ad = self.ad.clone();
        let mut ligar = None;
        k.cartao("bt", |k| {
            let desc = match &ad { None => t("Nenhum adaptador encontrado"), Some(a) if a.ligado => format!("{}{}”", t("Ligado · visível como “"), a.nome), _ => t("Desligado") };
            if let Resposta::Ligou(v) = k.linha(if ligado { BLUETOOTH } else { BLUETOOTH_OFF }, &t("Bluetooth"), &desc, Controle::InterruptorSe(ligado, ad.is_some())) { ligar = Some(v) }
        });
        if let Some(v) = ligar {
            if let Some(a) = &mut self.ad { a.ligado = v }
            self.acoes.push((String::new(), Tarefa::nova(move || { let _ = Command::new("bluetoothctl").args(["power", if v { "on" } else { "off" }]).stdin(Stdio::null()).output(); })));
        }

        if !self.erro.is_empty() { k.aviso(ALERT, &self.erro, c.perigo) }
        // o aparelho saiu da lista no meio da conversa: ela continua aqui em cima
        if self.par.as_ref().is_some_and(|p| !self.disps.iter().any(|d| d.mac == p.mac)) {
            let titulo = self.par.as_ref().map_or(String::new(), |p| p.nome.clone());
            k.secao(&titulo);
            let mut f = Fila { acoes: &mut self.acoes, quando: &mut self.quando, par: &mut self.par, pin: &mut self.pin, erro: &mut self.erro };
            k.cartao("conversa", |k| { k.espaco(10.0); f.conversa(k) });
        }

        let pareados: Vec<Disp> = self.disps.iter().filter(|d| d.pareado).cloned().collect();
        let novos: Vec<Disp> = self.disps.iter().filter(|d| !d.pareado).cloned().collect();
        if !pareados.is_empty() {
            k.secao(&t("Seus dispositivos"));
            let mut f = Fila { acoes: &mut self.acoes, quando: &mut self.quando, par: &mut self.par, pin: &mut self.pin, erro: &mut self.erro };
            k.cartao("pareados", |k| { for (i, d) in pareados.iter().enumerate() { f.linha(k, d, i == 0) } });
        }
        if ligado {
            k.secao_desc(&t("Por perto"), &if novos.is_empty() { t("Procurando aparelhos… deixe o seu em modo de pareamento.") } else { t("Coloque o aparelho em modo de pareamento e clique em Parear.") });
            if !novos.is_empty() {
                let mut f = Fila { acoes: &mut self.acoes, quando: &mut self.quando, par: &mut self.par, pin: &mut self.pin, erro: &mut self.erro };
                k.cartao("novos", |k| { for (i, d) in novos.iter().enumerate() { f.linha(k, d, i == 0) } });
            }
        }
        k.espaco(14.0);
        k.cartao("painel", |k| {
            if k.linha(DOCK_TOP, &t("Painel Bluetooth da barra"), "", Controle::Botao(&t("Abrir"), Tipo::Normal)) == Resposta::Clicou { soltar(&["simba-shell", "simba.bluetooth", "open"]) }
        });
    }
}
