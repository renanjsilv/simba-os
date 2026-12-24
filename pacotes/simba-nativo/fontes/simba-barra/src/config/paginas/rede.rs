//! Rede e internet: Wi-Fi pelo `nmcli`, firewall,
//! DNS e as propriedades de uma rede salva pelo `simba-rede` (como no Windows 11).
use super::*;
use serde_json::Value;
use std::time::{Duration, Instant};

pub fn nova() -> Box<dyn Pagina> {
    let mut r = Rede {
        estado: Tarefa::vazia(), lido: Instant::now() - Duration::from_secs(60), firewall: Tarefa::vazia(), dns: Tarefa::vazia(), acao: Tarefa::vazia(),
        senha_para: String::new(), senha: String::new(), tentando: String::new(), conexao: Tarefa::vazia(), aviso: None,
        props: String::new(), pi: None, info: Tarefa::vazia(), mudar: Tarefa::vazia(), edit_ip: false, edit_dns: false, ip_manual: false, dns_manual: false,
        c_ip: String::new(), c_mascara: String::new(), c_gw: String::new(), c_dns1: String::new(), c_dns2: String::new(),
        senha_vista: String::new(), ver_senha: Tarefa::vazia(), esquecer_confirma: false, esquecer: Tarefa::vazia(), copiar: Tarefa::vazia(),
    };
    r.carregar();
    Box::new(r)
}

type Saida = (i32, String, String);
/// Roda com entrada opcional e devolve (código, saída, erro).
fn executar(cmd: Vec<String>, entrada: Option<String>) -> Tarefa<Saida> {
    Tarefa::nova(move || {
        use std::{io::Write, process::{Command, Stdio}};
        let Ok(mut f) = Command::new(&cmd[0]).args(&cmd[1..]).stdin(if entrada.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() else { return (-1, String::new(), String::new()) };
        if let (Some(e), Some(mut i)) = (entrada, f.stdin.take()) { let _ = i.write_all(e.as_bytes()); }
        f.wait_with_output().map(|o| (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())).unwrap_or((-1, String::new(), String::new()))
    })
}
fn v(a: &[&str]) -> Vec<String> { a.iter().map(|s| s.to_string()).collect() }
/// Campos do `nmcli -t` (":" escapado como "\:").
fn campos(l: &str) -> Vec<String> {
    let (mut r, mut cur, mut esc) = (vec![], String::new(), false);
    for ch in l.chars() {
        if esc { cur.push(ch); esc = false } else if ch == '\\' { esc = true } else if ch == ':' { r.push(std::mem::take(&mut cur)) } else { cur.push(ch) }
    }
    r.push(cur);
    r
}

#[derive(Clone, Default)]
struct Disp { dispositivo: String, tipo: String, estado: String, conexao: String, ip: String }
#[derive(Clone, Default)]
struct Wifi { nome: String, sinal: i64, protegida: bool, conectada: bool, salva: bool }
#[derive(Clone, Default)]
struct Estado { hw: bool, ligado: bool, tem_wifi: bool, detalhes: Vec<Disp>, redes: Vec<Wifi>, salvas: Vec<String> }

fn ler() -> Estado {
    let sai = |a: &[&str]| crate::dados::saida(a);
    let g = sai(&["nmcli", "-t", "-f", "WIFI-HW,WIFI", "general"]);
    let g = campos(g.lines().next().unwrap_or(""));
    let mut e = Estado { hw: g.first().is_none_or(|x| x != "disabled" && x != "missing"), ligado: g.get(1).is_none_or(|x| x != "disabled"), ..Default::default() };
    let ips: Vec<(String, String)> = sai(&["ip", "-4", "-o", "addr", "show", "scope", "global"]).lines().filter_map(|l| { let p: Vec<&str> = l.split_whitespace().collect(); Some((p.get(1)?.to_string(), p.get(3)?.to_string())) }).collect();
    for l in sai(&["nmcli", "-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "device"]).lines() {
        let c = campos(l);
        if c.len() < 4 || ["loopback", "bridge", "tun", "wifi-p2p"].contains(&c[1].as_str()) { continue }
        if c[1] == "wifi" { e.tem_wifi = true }
        e.detalhes.push(Disp { ip: ips.iter().find(|x| x.0 == c[0]).map(|x| x.1.clone()).unwrap_or_default(), dispositivo: c[0].clone(), tipo: c[1].clone(), estado: c[2].clone(), conexao: c[3..].join(":") });
    }
    for l in sai(&["nmcli", "-t", "-f", "NAME,TYPE", "connection", "show"]).lines() {
        let c = campos(l);
        if c.len() >= 2 && c[c.len() - 1] == "802-11-wireless" { e.salvas.push(c[..c.len() - 1].join(":")) }
    }
    if e.ligado {
        let mut vistas: Vec<Wifi> = vec![];
        for l in sai(&["nmcli", "-t", "-f", "IN-USE,SIGNAL,SECURITY,SSID", "device", "wifi", "list"]).lines() {
            let c = campos(l);
            if c.len() < 4 { continue }
            let w = Wifi { nome: c[3..].join(":"), sinal: c[1].parse().unwrap_or(0), protegida: !c[2].trim().is_empty() && c[2] != "--", conectada: c[0].trim() == "*", salva: false };
            if let Some(x) = vistas.iter_mut().find(|x| x.nome == w.nome && !w.nome.is_empty()) { x.conectada |= w.conectada; x.sinal = x.sinal.max(w.sinal) } else { vistas.push(w) }
        }
        for w in &mut vistas { w.salva = e.salvas.contains(&w.nome) }
        vistas.sort_by_key(|w| (!w.conectada, !w.salva, -w.sinal));
        e.redes = vistas;
        if !e.redes.is_empty() { e.tem_wifi = true }
    }
    e
}
fn barras(s: i64) -> char { if s >= 75 { WIFI_STRENGTH4 } else if s >= 50 { WIFI_STRENGTH3 } else if s >= 25 { WIFI_STRENGTH2 } else { WIFI_STRENGTH1 } }

struct Rede {
    estado: Tarefa<Estado>, lido: Instant, firewall: Tarefa<(i32, String)>, dns: Tarefa<(i32, String)>, acao: Tarefa<Saida>,
    senha_para: String, senha: String,
    /// rede que esta página mandou conectar e o resultado
    tentando: String, conexao: Tarefa<(String, Result<bool, String>)>,
    /// (rede, texto, é erro, quando)
    aviso: Option<(String, String, bool, Instant)>,
    // propriedades
    props: String, pi: Option<Value>, info: Tarefa<Saida>, mudar: Tarefa<(Saida, String)>,
    edit_ip: bool, edit_dns: bool, ip_manual: bool, dns_manual: bool,
    c_ip: String, c_mascara: String, c_gw: String, c_dns1: String, c_dns2: String,
    senha_vista: String, ver_senha: Tarefa<Saida>, esquecer_confirma: bool, esquecer: Tarefa<Saida>, copiar: Tarefa<Saida>,
}

impl Rede {
    fn carregar(&mut self) {
        if !self.estado.rodando() { self.estado = Tarefa::nova(ler) }
        self.dns = rodar(&["simba-dns"]);
        self.firewall = rodar(&["grep", "-q", "^ENABLED=yes", "/etc/ufw/ufw.conf"]);
        self.lido = Instant::now();
    }
    fn conectar(&mut self, rede: &str, senha: Option<String>) {
        self.tentando = rede.into();
        self.aviso = Some((rede.into(), t("Conectando…"), false, Instant::now()));
        let nome = rede.to_string();
        self.conexao = Tarefa::nova(move || {
            use std::{io::Write, process::{Command, Stdio}};
            let mut a = vec!["--wait", "45"];
            if senha.is_some() { a.push("--ask") }
            a.extend(["device", "wifi", "connect", &nome]);
            let r = Command::new("nmcli").args(&a).stdin(if senha.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().and_then(|mut f| {
                if let (Some(s), Some(mut i)) = (&senha, f.stdin.take()) { let _ = writeln!(i, "{s}"); }
                f.wait_with_output()
            });
            let Ok(o) = r else { return (nome, Err(t("Não foi possível conectar. Tente de novo."))) };
            if !o.status.success() {
                let err = String::from_utf8_lossy(&o.stderr).to_lowercase() + &String::from_utf8_lossy(&o.stdout).to_lowercase();
                let msg = if err.contains("secrets were required") || err.contains("no secrets") || err.contains("password") || err.contains("802-1x") { t("Senha incorreta. Confira (maiúsculas contam) e tente de novo.") }
                    else if err.contains("timeout") || err.contains("timed out") { t("A rede não respondeu em 45 segundos. A senha pode estar certa, mas o roteador não liberou a conexão (não entregou endereço). Tente de novo, chegue mais perto ou reinicie o roteador.") }
                    else if err.contains("no network with ssid") || err.contains("not found") { t("A rede saiu do alcance. Chegue mais perto do roteador e tente de novo.") }
                    else { t("Não foi possível conectar. Tente de novo.") };
                return (nome, Err(msg));
            }
            // conectou: o roteador entregou um endereço IPv4?
            for _ in 0..12 {
                if Command::new("bash").args(["-c", "ip -4 -o addr show scope global | grep -q inet"]).status().is_ok_and(|s| s.success()) { return (nome, Ok(true)) }
                std::thread::sleep(Duration::from_secs(1));
            }
            (nome, Ok(false))
        });
    }
    fn abrir_props(&mut self, ssid: &str) {
        self.props = ssid.into();
        (self.pi, self.edit_ip, self.edit_dns, self.esquecer_confirma) = (None, false, false, false);
        self.senha_vista.clear();
        self.ler_props();
    }
    fn ler_props(&mut self) { if !self.props.is_empty() { self.info = executar(v(&["simba-rede", "info", &self.props]), None) } }
    fn mudar(&mut self, args: &[&str], reconectar: bool, msg: &str) {
        let mut cmd = vec!["simba-rede".to_string()];
        cmd.extend(args.iter().map(|s| s.to_string()));
        let (ativa, ssid, msg) = (reconectar && self.pi.as_ref().is_some_and(|p| p["ativa"].as_bool().unwrap_or(false)), self.props.clone(), msg.to_string());
        self.mudar = Tarefa::nova(move || {
            let o = std::process::Command::new(&cmd[0]).args(&cmd[1..]).stdin(std::process::Stdio::null()).output();
            let r = o.map(|o| (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())).unwrap_or((-1, String::new(), String::new()));
            if r.0 == 0 && ativa { let _ = std::process::Command::new("simba-rede").args(["aplicar", &ssid]).stdin(std::process::Stdio::null()).output(); }
            (r, msg)
        });
    }

    fn lista_redes(&mut self, k: &mut Kit, e: &Estado) {
        let c = k.c;
        let mut acao: Option<(String, u8)> = None; // 0 conectar, 1 desconectar, 2 senha, 3 propriedades, 4 entrar
        for (i, w) in e.redes.iter().take(12).enumerate() {
            if i > 0 { k.divisoria() }
            let r = k.reservar(54.0);
            let r = ret(r.x + 12.0, r.y, r.w - 24.0, r.h);
            k.glifo(barras(w.sinal), 18.0, if w.conectada { c.realce } else { c.texto }, ret(r.x, r.y, 22.0, r.h));
            let rotulo = if w.conectada { t("Desconectar") } else { t("Conectar") };
            let ocupado = self.tentando == w.nome && self.conexao.rodando();
            let wb = k.largura(&rotulo, T_CORPO, true) + 28.0;
            let bx = r.dir() - wb;
            let mut x = bx;
            if w.salva || w.conectada { x -= 40.0; if k.botao_em(ret(x, r.y + 11.0, 34.0, 32.0), "", COG, Tipo::Fantasma) { acao = Some((w.nome.clone(), 3)) } }
            if w.protegida { x -= 22.0; k.glifo(LOCK, 13.0, c.texto3, ret(x, r.y, 16.0, r.h)) }
            let tw = x - (r.x + 36.0) - 8.0;
            let nome = if w.nome.is_empty() { t("(rede oculta)") } else { w.nome.clone() };
            k.texto(&nome, T_CORPO, w.conectada, c.texto, ret(r.x + 36.0, r.y + 9.0, tw, 19.0), Al::Esq);
            let d = format!("{}{}", if w.conectada { t("Conectada · ") } else if w.salva { t("Salva · ") } else { String::new() }, if w.protegida { t("Protegida") } else { t("Aberta") });
            k.texto(&d, T_LEGENDA + 1.0, false, c.texto3, ret(r.x + 36.0, r.y + 28.0, tw, 16.0), Al::Esq);
            if k.botao_se(ret(bx, r.y + 11.0, wb, 32.0), &rotulo, '\0', if w.conectada { Tipo::Normal } else { Tipo::Primario }, true, ocupado) {
                acao = Some((w.nome.clone(), if w.conectada { 1 } else if w.salva || !w.protegida { 0 } else { 2 }));
            }
            if self.senha_para == w.nome {
                let l = k.reservar(52.0);
                let ok = t("Entrar");
                let wo = k.largura(&ok, T_CORPO, true) + 28.0;
                let campo = ret(l.x + 48.0, l.y + 4.0, l.w - 48.0 - 16.0 - wo - 8.0, 36.0);
                if k.m.foco.is_none() && self.senha.is_empty() { k.m.foco = Some("senha-wifi".into()) }
                let enter = k.campo("senha-wifi", campo, &mut self.senha, &format!("{}{}”", t("Senha de “"), w.nome), true);
                if k.botao_em(ret(campo.dir() + 8.0, l.y + 6.0, wo, 32.0), &ok, '\0', Tipo::Primario) || enter { acao = Some((w.nome.clone(), 4)) }
            }
            if let Some((n, s, erro, _)) = self.aviso.clone().filter(|a| a.0 == w.nome) {
                let ls = k.quebrar(&s, T_LEGENDA + 1.0, k.w - 64.0);
                for x in ls { let r = k.reservar(17.0); k.texto(&x, T_LEGENDA + 1.0, false, if erro { c.perigo } else { c.texto3 }, ret(r.x + 48.0, r.y, r.w - 64.0, r.h), Al::Esq); }
                k.espaco(10.0);
                let _ = n;
            }
        }
        match acao {
            Some((n, 0)) => self.conectar(&n, None),
            Some((n, 1)) => { self.acao = executar(v(&["nmcli", "connection", "down", "id", &n]), None); if self.aviso.as_ref().is_some_and(|a| a.0 == n) { self.aviso = None } }
            Some((n, 2)) => { self.senha_para = if self.senha_para == n { String::new() } else { n }; self.senha.clear(); k.m.foco = None }
            Some((n, 3)) => self.abrir_props(&n),
            Some((n, 4)) => { let s = std::mem::take(&mut self.senha); self.senha_para.clear(); k.m.foco = None; self.conectar(&n, Some(s)) }
            _ => {}
        }
    }

    fn pagina_props(&mut self, k: &mut Kit) {
        let c = k.c;
        let voltar = t("Voltar às redes");
        let wv = k.largura(&voltar, T_CORPO, true) + 56.0;
        let r = k.reservar(36.0);
        if k.botao_em(ret(r.x, r.y + 2.0, wv, 32.0), &voltar, ARROW_LEFT, Tipo::Fantasma) { self.props.clear(); self.carregar(); return }
        k.texto(&self.props.clone(), T_TITULO, true, c.texto, ret(r.x + wv + 12.0, r.y, r.w - wv - 12.0, r.h), Al::Esq);
        k.paragrafo(&t("Propriedades da rede Wi-Fi"), T_CORPO, c.texto3);
        k.espaco(8.0);
        let Some(pi) = self.pi.clone() else { k.paragrafo(&t("Carregando…"), T_CORPO, c.texto3); return };
        let ssid = self.props.clone();
        k.cartao("props", |k| {
            if let Resposta::Ligou(x) = k.linha(WIFI, &t("Conectar automaticamente quando estiver no alcance"), "", Controle::Interruptor(pi["automatico"].as_bool().unwrap_or(false))) { self.mudar(&["automatico", &ssid, if x { "sim" } else { "nao" }], false, "") }
            if let Resposta::Ligou(x) = k.linha(WIFI, &t("Conexão limitada"), &t("Para planos com limite de dados: atualizações e sincronizações esperam"), Controle::Interruptor(pi["limitada"].as_str() == Some("sim"))) { self.mudar(&["limitada", &ssid, if x { "sim" } else { "auto" }], false, "") }
            if let Resposta::Ligou(x) = k.linha(WIFI, &t("Endereço de hardware aleatório"), &t("Usa um endereço MAC próprio para esta rede, que dificulta rastrear o computador (reconecta)"), Controle::Interruptor(pi["mac_aleatorio"].as_bool().unwrap_or(false))) { self.mudar(&["mac", &ssid, if x { "aleatorio" } else { "fixo" }], true, &t("Endereço de hardware alterado")) }
            if let Resposta::Ligou(x) = k.linha(WIFI, &t("IPv6"), &t("Desligue só se esta rede tiver problemas com IPv6 (reconecta)"), Controle::Interruptor(pi["ipv6"].as_bool().unwrap_or(false))) { self.mudar(&["ipv6", &ssid, if x { "sim" } else { "nao" }], true, "") }
        });

        let s = |v: &Value| v.as_str().unwrap_or("").to_string();
        let agora = pi["agora"].clone();
        let lista = |v: &Value| v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>()).unwrap_or_default();
        let dns = lista(&pi["dns"]);
        k.secao(&t("Configurações de IP"));
        k.cartao("ip", |k| {
            let ipm = pi["ip_manual"].as_bool().unwrap_or(false);
            let desc = if ipm { format!("{}{} · {}{}", t("Manual · "), s(&pi["ip"]), s(&pi["mascara"]), if s(&pi["gateway"]).is_empty() { String::new() } else { format!(" · {}", s(&pi["gateway"])) }) } else { t("Automático (DHCP)") };
            if k.linha(WIFI, &t("Atribuição de IP"), &desc, Controle::Botao(&if self.edit_ip { t("Fechar") } else { t("Editar") }, Tipo::Normal)) == Resposta::Clicou {
                self.edit_ip = !self.edit_ip;
                self.ip_manual = ipm;
                let ou = |a: String, b: String| if a.is_empty() { b } else { a };
                self.c_ip = ou(s(&pi["ip"]), s(&agora["ipv4"]));
                self.c_mascara = ou(ou(s(&pi["mascara"]), s(&agora["mascara"])), "255.255.255.0".into());
                self.c_gw = ou(s(&pi["gateway"]), s(&agora["gateway"]));
            }
            if self.edit_ip {
                let (x0, w0) = (k.x, k.w);
                (k.x, k.w) = (x0 + 56.0, w0 - 72.0);
                let o = [t("Automático (DHCP)"), t("Manual")];
                let refs: Vec<&str> = o.iter().map(String::as_str).collect();
                let ws = k.largura_segmentado(&refs);
                let r = k.reservar(40.0);
                if let Some(n) = k.segmentado_em(ret(r.x, r.y + 2.0, ws, 34.0), &refs, self.ip_manual as usize) { self.ip_manual = n == 1 }
                if self.ip_manual {
                    for (i, (rot, dica)) in [(t("Endereço IP"), "192.168.0.50"), (t("Máscara de sub-rede"), "255.255.255.0"), (t("Gateway"), "192.168.0.1")].iter().enumerate() {
                        let r = k.reservar(42.0);
                        k.texto(rot, T_CORPO, false, c.texto2, ret(r.x, r.y, 170.0, 36.0), Al::Esq);
                        let campo = match i { 0 => &mut self.c_ip, 1 => &mut self.c_mascara, _ => &mut self.c_gw };
                        k.campo(&format!("ip{i}"), ret(r.x + 182.0, r.y, 220.0, 36.0), campo, dica, false);
                    }
                }
                k.paragrafo(&if self.ip_manual { t("Use um endereço livre da sua rede; um IP repetido derruba a internet deste ou de outro aparelho.") } else { t("O roteador escolhe o endereço sozinho (recomendado).") }, T_LEGENDA, c.texto3);
                let r = k.reservar(40.0);
                let (sv, cn) = (t("Salvar"), t("Cancelar"));
                let w1 = k.largura(&sv, T_CORPO, true) + 28.0;
                let w2 = k.largura(&cn, T_CORPO, true) + 28.0;
                if k.botao_em(ret(r.x, r.y + 4.0, w1, 32.0), &sv, '\0', Tipo::Primario) {
                    self.edit_ip = false;
                    if self.ip_manual { let (a, b, g) = (self.c_ip.clone(), self.c_mascara.clone(), self.c_gw.clone()); self.mudar(&["ip", &ssid, "manual", &a, &b, &g], true, &t("IP manual salvo")) }
                    else { self.mudar(&["ip", &ssid, "auto"], true, &t("IP automático")) }
                }
                if k.botao_em(ret(r.x + w1 + 8.0, r.y + 4.0, w2, 32.0), &cn, '\0', Tipo::Normal) { self.edit_ip = false }
                k.espaco(10.0);
                (k.x, k.w) = (x0, w0);
            }
            let dnsm = pi["dns_manual"].as_bool().unwrap_or(false);
            let desc = if dnsm && !dns.is_empty() { format!("{}{}", t("Manual · "), dns.join(", ")) } else { t("Automático (do roteador)") };
            if k.linha(WIFI, &t("Servidores DNS"), &desc, Controle::Botao(&if self.edit_dns { t("Fechar") } else { t("Editar") }, Tipo::Normal)) == Resposta::Clicou {
                self.edit_dns = !self.edit_dns;
                self.dns_manual = dnsm;
                self.c_dns1 = dns.first().cloned().unwrap_or_default();
                self.c_dns2 = dns.get(1).cloned().unwrap_or_default();
            }
            if self.edit_dns {
                let (x0, w0) = (k.x, k.w);
                (k.x, k.w) = (x0 + 56.0, w0 - 72.0);
                let o = [t("Automático"), t("Manual")];
                let refs: Vec<&str> = o.iter().map(String::as_str).collect();
                let ws = k.largura_segmentado(&refs);
                let r = k.reservar(40.0);
                if let Some(n) = k.segmentado_em(ret(r.x, r.y + 2.0, ws, 34.0), &refs, self.dns_manual as usize) { self.dns_manual = n == 1 }
                if self.dns_manual {
                    for (i, (rot, dica)) in [(t("DNS preferencial"), "1.1.1.1"), (t("DNS alternativo"), "8.8.8.8")].iter().enumerate() {
                        let r = k.reservar(42.0);
                        k.texto(rot, T_CORPO, false, c.texto2, ret(r.x, r.y, 170.0, 36.0), Al::Esq);
                        let campo = if i == 0 { &mut self.c_dns1 } else { &mut self.c_dns2 };
                        k.campo(&format!("dns{i}"), ret(r.x + 182.0, r.y, 220.0, 36.0), campo, dica, false);
                    }
                    let r = k.reservar(38.0);
                    let rot = t("Preencher:");
                    let wr = k.largura(&rot, T_LEGENDA, false) + 8.0;
                    k.texto(&rot, T_LEGENDA, false, c.texto3, ret(r.x, r.y, wr, 36.0), Al::Esq);
                    let mut x = r.x + wr;
                    for (n, a, b) in [("Cloudflare", "1.1.1.1", "1.0.0.1"), ("Google", "8.8.8.8", "8.8.4.4"), ("Quad9", "9.9.9.9", "149.112.112.112")] {
                        let w = k.largura(n, T_CORPO, true) + 24.0;
                        if k.botao_em(ret(x, r.y + 3.0, w, 30.0), n, '\0', Tipo::Fantasma) { self.c_dns1 = a.into(); self.c_dns2 = b.into() }
                        x += w + 6.0;
                    }
                }
                let r = k.reservar(40.0);
                let (sv, cn) = (t("Salvar"), t("Cancelar"));
                let w1 = k.largura(&sv, T_CORPO, true) + 28.0;
                let w2 = k.largura(&cn, T_CORPO, true) + 28.0;
                if k.botao_em(ret(r.x, r.y + 4.0, w1, 32.0), &sv, '\0', Tipo::Primario) {
                    self.edit_dns = false;
                    if self.dns_manual { let (a, b) = (self.c_dns1.clone(), self.c_dns2.clone()); self.mudar(&["dns", &ssid, "manual", &a, &b], true, &t("DNS salvo")) }
                    else { self.mudar(&["dns", &ssid, "auto"], true, &t("DNS automático")) }
                }
                if k.botao_em(ret(r.x + w1 + 8.0, r.y + 4.0, w2, 32.0), &cn, '\0', Tipo::Normal) { self.edit_dns = false }
                k.espaco(10.0);
                (k.x, k.w) = (x0, w0);
            }
        });

        k.secao(&t("Detalhes"));
        let mut l: Vec<(String, String)> = vec![(t("Nome da rede (SSID)"), s(&pi["ssid"])), (t("Segurança"), s(&pi["seguranca"]))];
        if !pi["ativa"].as_bool().unwrap_or(false) { l.push((t("Situação"), t("Não conectada agora"))) }
        let a = |x: &str| s(&agora[x]);
        if !a("protocolo").is_empty() { l.push((t("Protocolo"), a("protocolo"))) }
        if !a("banda").is_empty() { l.push((t("Banda de rede"), format!("{}{}", a("banda"), if a("canal").is_empty() && agora["canal"].as_i64().is_none() { String::new() } else { format!("{}{}", t(" · canal "), agora["canal"].as_i64().map_or(a("canal"), |n| n.to_string())) }))) }
        for (rot, ch) in [(t("Velocidade"), "velocidade"), (t("Sinal"), "sinal"), (t("Endereço IPv4"), "ipv4"), (t("Máscara de sub-rede"), "mascara"), (t("Gateway"), "gateway")] {
            let val = agora[ch].as_str().map(String::from).or_else(|| agora[ch].as_i64().map(|n| n.to_string())).unwrap_or_default();
            if !val.is_empty() { l.push((rot, val)) }
        }
        let v6 = lista(&agora["ipv6"]);
        if !v6.is_empty() { l.push((t("Endereço IPv6"), v6.join("\n"))) }
        let d = lista(&agora["dns"]);
        if !d.is_empty() { l.push((t("Servidores DNS"), d.join("\n"))) }
        if !a("mac").is_empty() { l.push((t("Endereço físico (MAC)"), a("mac"))) }
        k.cartao("detalhes", |k| {
            for (rot, val) in &l {
                let n = val.lines().count().max(1) as f32;
                let r = k.reservar((20.0 * n + 24.0).max(48.0));
                k.texto(rot, T_CORPO + 1.0, false, c.texto, ret(r.x + 16.0, r.y, r.w * 0.4, r.h), Al::Esq);
                for (i, x) in val.lines().enumerate() { k.texto(x, T_CORPO, false, c.texto2, ret(r.x + r.w * 0.4, r.y + (r.h - 20.0 * n) / 2.0 + i as f32 * 20.0, r.w * 0.6 - 16.0, 20.0), Al::Dir); }
            }
            let rot = if self.senha_vista.is_empty() { t("Mostrar") } else { t("Ocultar") };
            let w = k.largura(&rot, T_CORPO, true) + 54.0;
            let ar = k.linha_area('\0', &t("Senha da rede"), &self.senha_vista.clone(), w);
            if k.botao_em(ret_meio(ar, w, 32.0), &rot, EYE, Tipo::Normal) {
                if self.senha_vista.is_empty() { self.ver_senha = executar(v(&["simba-rede", "senha", &ssid]), None) } else { self.senha_vista.clear() }
            }
            if k.linha('\0', &t("Copiar os detalhes"), "", Controle::Botao(&t("Copiar"), Tipo::Normal)) == Resposta::Clicou {
                let txt: Vec<String> = [s(&pi["ssid"]), s(&pi["seguranca"]), a("protocolo"), a("banda"), a("ipv4"), a("mascara"), a("gateway"), d.join(" "), a("mac")].into_iter().filter(|x| !x.is_empty()).collect();
                self.copiar = executar(v(&["wl-copy"]), Some(txt.join("\n")));
            }
        });
        k.cartao("esquecer", |k| {
            if k.linha(DELETE_OUTLINE, &t("Esquecer esta rede"), &t("Apaga a senha e as configurações salvas. Para voltar, conecte de novo com a senha."),
                Controle::Botao(&if self.esquecer_confirma { t("Esquecer agora?") } else { t("Esquecer") }, Tipo::Perigo)) == Resposta::Clicou {
                if !self.esquecer_confirma { self.esquecer_confirma = true } else { self.esquecer = executar(v(&["simba-rede", "esquecer", &ssid]), None) }
            }
        });
    }
}

impl Pagina for Rede {
    fn subtitulo(&self) -> String { t("Wi-Fi, conexões e DNS (NetworkManager).") }
    fn desenhar(&mut self, k: &mut Kit) {
        let c = k.c;
        // ── respostas que chegaram ──
        if self.lido.elapsed().as_secs() >= 5 { self.carregar() }
        k.atualizar_em(5000);
        if self.acao.pronta().is_some() { self.acao = Tarefa::vazia(); self.carregar() }
        if let Some((nome, r)) = self.conexao.pronta().cloned() {
            self.conexao = Tarefa::vazia();
            self.tentando.clear();
            self.aviso = Some(match r {
                Ok(true) => (nome, t("Conectado"), false, Instant::now()),
                Ok(false) => (nome, t("Conectado, mas o roteador não entregou um endereço (IPv4): sem internet. Desconecte e conecte de novo; se repetir, reinicie o roteador."), true, Instant::now()),
                Err(m) => (nome, m, true, Instant::now()),
            });
            self.carregar();
        }
        if self.aviso.as_ref().is_some_and(|a| !a.2 && a.1 == t("Conectado") && a.3.elapsed().as_secs() >= 4) { self.aviso = None }
        if self.aviso.is_some() { k.atualizar_em(1000) }
        if let Some((code, o, err)) = self.info.pronta().cloned() {
            self.info = Tarefa::vazia();
            if code != 0 { let m = if err.trim().is_empty() { o.trim().to_string() } else { err.trim().to_string() }; k.confirmar(&if m.is_empty() { t("Rede não encontrada") } else { m }, ALERT); self.props.clear() }
            else { self.pi = serde_json::from_str(&o).ok() }
        }
        if let Some(((code, o, err), msg)) = self.mudar.pronta().cloned() {
            self.mudar = Tarefa::vazia();
            if code != 0 { let m = if err.trim().is_empty() { o.trim().to_string() } else { err.trim().to_string() }; k.confirmar(&if m.is_empty() { t("Não foi possível salvar") } else { m }, ALERT) }
            else if !msg.is_empty() { k.confirmar(&msg, CHECK_CIRCLE) }
            self.ler_props();
            self.carregar();
        }
        if let Some((code, o, _)) = self.ver_senha.pronta().cloned() { self.ver_senha = Tarefa::vazia(); self.senha_vista = if code == 0 && !o.trim().is_empty() { o.trim().into() } else { t("(sem senha salva)") } }
        if self.copiar.pronta().is_some() { self.copiar = Tarefa::vazia(); k.confirmar(&t("Detalhes copiados"), CHECK_CIRCLE) }
        if let Some((code, o, err)) = self.esquecer.pronta().cloned() {
            self.esquecer = Tarefa::vazia();
            self.esquecer_confirma = false;
            if code != 0 { k.confirmar(format!("{}{}", err.trim(), o.trim()).trim(), ALERT) } else { k.confirmar(&format!("{}{}", t("Rede esquecida: "), self.props), CHECK_CIRCLE); self.props.clear(); self.carregar() }
        }
        if !self.props.is_empty() { return self.pagina_props(k) }

        let _ = self.estado.pronta();
        let e = self.estado.valor.clone().unwrap_or(Estado { hw: true, ligado: true, ..Default::default() });
        let firewall = { let _ = self.firewall.pronta(); self.firewall.valor.as_ref().is_none_or(|x| x.0 == 0) };
        let dns = { let _ = self.dns.pronta(); self.dns.valor.as_ref().map(|x| x.1.trim().to_string()).unwrap_or_default() };

        k.cartao("wifi", |k| {
            let desc = if !e.hw { t("Bloqueado pelo botão/tecla do aparelho") } else if e.ligado { t("Ligado") } else { t("Desligado") };
            if let Resposta::Ligou(x) = k.linha(if e.ligado { WIFI } else { WIFI_OFF }, &t("Wi-Fi"), &desc, Controle::InterruptorSe(e.ligado, e.hw)) {
                if e.hw { self.acao = executar(v(&["nmcli", "radio", "wifi", if x { "on" } else { "off" }]), None) }
            }
            for d in &e.detalhes {
                let g = match d.tipo.as_str() { "wifi" => WIFI, "ethernet" => ETHERNET, _ => LAN };
                let tipo = match d.tipo.as_str() { "wifi" => t("Wi-Fi"), "ethernet" => t("Cabo (Ethernet)"), x => x.to_string() };
                let est = if d.estado.starts_with("connected") { format!("{}{}", t("Conectado a "), d.conexao) } else if d.estado == "unavailable" { t("Sem cabo / indisponível") } else if d.estado == "disconnected" { t("Desconectado") } else { d.estado.clone() };
                k.linha(g, &format!("{tipo} · {}", d.dispositivo), &format!("{est}{}", if d.ip.is_empty() { String::new() } else { format!(" · {}", d.ip) }), Controle::Nada);
            }
        });

        if e.ligado && e.tem_wifi {
            k.secao(&t("Redes Wi-Fi"));
            if e.redes.is_empty() { k.paragrafo(&t("Procurando…"), T_LEGENDA + 1.0, c.texto3); k.espaco(6.0) } else { k.cartao("redes", |k| self.lista_redes(k, &e)) }
        }

        k.secao(&t("Segurança"));
        k.cartao("seguranca", |k| {
            let desc = if firewall { t("Ligado · bloqueia conexões que chegam da rede (recomendado)") } else { t("Desligado · outros aparelhos da rede podem tentar se conectar a este computador") };
            if let Resposta::Ligou(x) = k.linha(if firewall { SHIELD_CHECK } else { SHIELD_OFF }, &t("Firewall"), &desc, Controle::Interruptor(firewall)) {
                self.acao = executar(v(&["simba-sistema", "firewall", if x { "liga" } else { "desliga" }]), None);
                k.confirmar(&if x { t("Firewall ligado") } else { t("Firewall desligado") }, SHIELD);
            }
        });

        k.secao(&t("Mais"));
        k.cartao("mais", |k| {
            let valores = ["DHCP", "Cloudflare", "Google", "Custom"];
            let rotulos = vec![t("Automático (DHCP)"), t("Cloudflare (1.1.1.1)"), t("Google (8.8.8.8)"), t("Personalizado…")];
            let i = valores.iter().position(|x| *x == dns).unwrap_or(usize::MAX);
            if let Resposta::Escolheu(n) = k.linha(DNS, &t("Servidor DNS"), &t("Pede a senha de administrador"), Controle::Selecao(&rotulos, i)) {
                if valores[n] == "Custom" { soltar(&["simba-launch-floating-terminal-with-presentation", "simba-dns Custom"]) }
                else { self.acao = executar(v(&["simba-dns", valores[n]]), None); k.confirmar(&format!("{}{}", t("DNS: "), valores[n]), DNS) }
            }
            if k.linha(QRCODE, &t("Compartilhar o Wi-Fi por QR Code"), &t("Aponte a câmera do celular para entrar na rede"), Controle::Botao(&t("Mostrar"), Tipo::Normal)) == Resposta::Clicou { soltar(&["simba-shell", "shell", "summon", "simba.wifiqr", "{}"]) }
            if k.linha(SPEEDOMETER, &t("Teste de velocidade"), "", Controle::Botao(&t("Testar"), Tipo::Normal)) == Resposta::Clicou { soltar(&["simba-shell", "shell", "summon", "simba.speedtest", "{}"]) }
            if k.linha(DOCK_TOP, &t("Painel de rede da barra"), "", Controle::Botao(&t("Abrir"), Tipo::Normal)) == Resposta::Clicou { soltar(&["simba-shell", "simba.network", "open"]) }
        });

        if !e.salvas.is_empty() {
            k.secao(&t("Redes salvas"));
            let mut abrir = None;
            k.cartao("salvas", |k| for s in &e.salvas {
                if k.linha(WIFI, s, &t("Propriedades, IP, DNS ou esquecer"), Controle::Botao(&t("Propriedades"), Tipo::Normal)) == Resposta::Clicou { abrir = Some(s.clone()) }
            });
            if let Some(s) = abrir { self.abrir_props(&s) }
        }
    }
}
