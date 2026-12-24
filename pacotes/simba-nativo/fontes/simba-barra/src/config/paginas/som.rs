//! Som: saídas, microfones e volume por aplicativo. Lê o PipeWire com `pw-dump`
//! e muda com `wpctl`. Os medidores de pico
//! são do `pico.rs` e só existem enquanto a página aparece.
use super::*;
use serde_json::Value;
use crate::config::pico::Pico;
use std::{collections::HashMap, time::Instant};

pub fn nova() -> Box<dyn Pagina> {
    Box::new(Som { pw: Tarefa::nova(ler), lido: Instant::now(), local: Vec::new(), som_volume: !aviso_off().exists(), feito: Tarefa::vazia(), picos: HashMap::new(), picos_em: None })
}
struct Som {
    pw: Tarefa<Estado>, lido: Instant,
    /// volumes mexidos agora (id, valor, quando) — valem até o PipeWire confirmar
    local: Vec<(u64, f32, Instant)>,
    som_volume: bool, feito: Tarefa<(i32, String)>,
    /// medidor de cada nó, pelo `object.serial`; e quando foram conferidos
    picos: HashMap<u64, Pico>, picos_em: Option<Instant>,
}
fn aviso_off() -> std::path::PathBuf { crate::dados::config().join("simba/sem-som-volume") }

#[derive(Clone, Default)]
struct No { id: u64, serie: u64, nome: String, nick: String, descricao: String, app: String, midia: String, volume: f32, mudo: bool }
#[derive(Clone, Default)]
struct Estado { saidas: Vec<No>, entradas: Vec<No>, apps: Vec<No>, saida: String, entrada: String }

fn ler() -> Estado {
    let v: Value = serde_json::from_str(&crate::dados::saida(&["pw-dump"])).unwrap_or_default();
    let mut e = Estado::default();
    for o in v.as_array().into_iter().flatten() {
        match o["type"].as_str() {
            Some("PipeWire:Interface:Metadata") if o["props"]["metadata.name"] == "default" => for m in o["metadata"].as_array().into_iter().flatten() {
                let n = m["value"]["name"].as_str().unwrap_or("").to_string();
                match m["key"].as_str() { Some("default.audio.sink") => e.saida = n, Some("default.audio.source") => e.entrada = n, _ => {} }
            },
            Some("PipeWire:Interface:Node") => {
                let p = &o["info"]["props"];
                let s = |k: &str| p[k].as_str().unwrap_or("").to_string();
                let pr = &o["info"]["params"]["Props"][0];
                let vol = pr["channelVolumes"].as_array().and_then(|a| a.first()).and_then(Value::as_f64).unwrap_or(0.0).cbrt() as f32;
                let no = No { id: o["id"].as_u64().unwrap_or(0), serie: p["object.serial"].as_u64().unwrap_or(0), nome: s("node.name"), nick: s("node.nick"), descricao: s("node.description"), app: s("application.name"), midia: s("media.name"), volume: vol, mudo: pr["mute"].as_bool().unwrap_or(false) };
                match p["media.class"].as_str() {
                    Some("Audio/Sink") => e.saidas.push(no),
                    Some("Audio/Source") if !no.nome.contains(".monitor") => e.entradas.push(no),
                    Some("Stream/Output/Audio") => e.apps.push(no),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    e
}
fn nome(n: Option<&No>) -> String {
    let Some(n) = n else { return "—".into() };
    [&n.nick, &n.descricao, &n.nome].into_iter().find(|s| !s.is_empty()).cloned().unwrap_or_default()
}
fn glifo(n: &No, saida: bool) -> char {
    let s = format!("{} {}", n.descricao, n.nome).to_lowercase();
    if s.contains("hdmi") || s.contains("displayport") { TELEVISION }
    else if s.contains("headphone") || s.contains("headset") || s.contains("fone") { HEADPHONES }
    else if s.contains("bluez") || s.contains("bluetooth") { HEADPHONES_BLUETOOTH }
    else if !saida { MICROPHONE } else { SPEAKER }
}

impl Som {
    fn volume(&self, n: &No) -> f32 { self.local.iter().find(|x| x.0 == n.id).map_or(n.volume * 100.0, |x| x.1).round() }
    fn mover(&mut self, id: u64, v: f32) {
        self.local.retain(|x| x.0 != id);
        self.local.push((id, v, Instant::now()));
        soltar(&["wpctl", "set-volume", &id.to_string(), &format!("{:.2}", v / 100.0)]);
    }
    /// Um medidor para a saída, um para o microfone e um por aplicativo tocando; os que sobraram morrem.
    fn medir(&mut self, saida: Option<&No>, entrada: Option<&No>, apps: &[No]) {
        if self.picos_em.is_some_and(|q| q.elapsed().as_millis() < 1000) { return }
        self.picos_em = Some(Instant::now());
        let quero: Vec<(u64, bool)> = saida.map(|n| (n.serie, true)).into_iter().chain(entrada.map(|n| (n.serie, false))).chain(apps.iter().map(|n| (n.serie, false))).filter(|x| x.0 != 0).collect();
        self.picos.retain(|s, p| quero.iter().any(|q| q.0 == *s) && !p.acabou());
        for (s, sai) in quero { if !self.picos.contains_key(&s) { if let Some(p) = Pico::novo(s, sai) { self.picos.insert(s, p); } } }
    }
    fn medidor(&self, k: &mut Kit, r: Ret, no: Option<&No>) {
        let (trilho, cheio) = (k.c.superficie_max, k.c.realce);
        let nivel = no.and_then(|n| self.picos.get(&n.serie)).map_or_else(Default::default, |p| p.nivel.clone());
        k.vivo(ret(r.x.round(), r.y.round(), r.w.round(), r.h), Mexe::Nivel(nivel, trilho, cheio));
    }
    /// Linha com botão de mudo e deslizante (Volume, Volume do microfone, apps); devolve se clicou no mudo.
    fn linha_volume(&mut self, k: &mut Kit, id: &str, g: char, titulo: &str, desc: &str, no: Option<&No>, largura: f32) -> bool {
        let a = k.linha_area(g, titulo, desc, largura + 42.0);
        let mudo = no.is_some_and(|n| n.mudo);
        let gm = if mudo { if g == MICROPHONE || g == MICROPHONE_OFF { MICROPHONE_OFF } else { VOLUME_OFF } } else if g == MICROPHONE || g == MICROPHONE_OFF { MICROPHONE } else { VOLUME_HIGH };
        let clicou = k.botao_em(ret(a.x, a.y + (a.h - 32.0) / 2.0, 36.0, 32.0), "", gm, Tipo::Fantasma);
        let valor = no.map_or(0.0, |n| self.volume(n));
        let r = ret(a.x + 42.0, a.y + (a.h - 28.0) / 2.0, largura, 28.0);
        match k.deslizante_em(id, r, valor, 0.0, 100.0, 1.0, "%") {
            Resposta::Moveu(v) => if let Some(n) = no { self.mover(n.id, v) },
            Resposta::Soltou(v) => if let Some(n) = no {
                self.mover(n.id, v);
                if id == "volume" && self.som_volume { soltar(&["simba-som-volume"]) }
            },
            _ => {}
        }
        clicou && no.is_some()
    }
    /// Um dispositivo da lista (Dispositivo): bolinha de rádio, ícone, nome e "Em uso".
    fn dispositivo(&mut self, k: &mut Kit, n: &No, padrao: bool, saida: bool) {
        let c = k.c;
        let r = k.reservar(52.0);
        let r = ret(r.x + 8.0, r.y, r.w - 16.0, r.h);
        let em = k.sobre(r);
        if k.visivel(r) {
            if padrao { k.t.caixa(r, c.raio, c.superficie_alta); k.t.borda(r, c.raio, c.linha_forte) } else if em { k.t.caixa(r, c.raio, c.hover) }
            let b = ret(r.x + 12.0, r.y + 17.0, 18.0, 18.0);
            let rb = if c.raio > 0.0 { 9.0 } else { 2.0 };
            k.t.caixa(b, rb, if padrao { c.realce } else { c.texto3 });
            k.t.caixa(b.dentro(2.0), rb - 2.0, if padrao { c.superficie_alta } else { c.superficie });
            if padrao { k.t.caixa(b.dentro(5.0), if c.raio > 0.0 { 4.0 } else { 0.0 }, c.realce) }
            k.t.simbolo(glifo(n, saida), 18.0, if padrao { c.texto } else { c.texto2 }, ret(r.x + 42.0, r.y, 22.0, r.h));
            let uso = t("Em uso");
            let wu = if padrao { k.largura(&uso, T_LEGENDA + 1.0, false) + 12.0 } else { 0.0 };
            let tw = r.w - 76.0 - wu - 12.0;
            k.texto(&nome(Some(n)), T_CORPO, padrao, c.texto, ret(r.x + 76.0, r.y + 8.0, tw, 19.0), Al::Esq);
            k.texto(&n.nome, T_LEGENDA, false, c.texto3, ret(r.x + 76.0, r.y + 27.0, tw, 16.0), Al::Esq);
            if padrao { k.texto(&uso, T_LEGENDA + 1.0, false, c.texto3, ret(r.dir() - wu - 4.0, r.y, wu, r.h), Al::Dir); }
        }
        if !padrao && k.clicou(r) {
            let (id, nm, nn) = (n.id.to_string(), n.nome.clone(), nome(Some(n)));
            k.confirmar(&format!("{}{nn}", if saida { t("Saída: ") } else { t("Microfone: ") }), if saida { SPEAKER } else { MICROPHONE });
            std::thread::spawn(move || {
                let cmd = if saida { "simba-audio-output-set-default" } else { "simba-audio-input-set-default" };
                let ok = std::process::Command::new(cmd).args([&id, &nm]).status().is_ok_and(|s| s.success());
                if !ok { let _ = std::process::Command::new("wpctl").args(["set-default", &id]).status(); }
                acordar();
            });
            self.lido = Instant::now() - std::time::Duration::from_secs(5);
        }
    }
}

impl Pagina for Som {
    fn pausar(&mut self) { self.picos.clear(); self.picos_em = None }
    fn subtitulo(&self) -> String { t("Saídas, microfones e o volume de cada aplicativo (PipeWire).") }
    fn desenhar(&mut self, k: &mut Kit) {
        let c = k.c;
        let arrastando = k.m.arrasto.is_some();
        if !arrastando && !self.pw.rodando() && self.lido.elapsed().as_millis() >= 1500 { self.pw = Tarefa::nova(ler); self.lido = Instant::now() }
        k.atualizar_em(1500);
        self.local.retain(|x| x.2.elapsed().as_millis() < 2500);
        if self.feito.pronta().is_some() { self.feito = Tarefa::vazia(); k.confirmar(&t("Áudio reiniciado"), RESTART) }
        // o valor antigo segue na tela enquanto o novo é lido
        let e = { let _ = self.pw.pronta(); self.pw.valor.clone().unwrap_or_default() };
        let saida = e.saidas.iter().find(|n| n.nome == e.saida).cloned();
        let entrada = e.entradas.iter().find(|n| n.nome == e.entrada).cloned();
        if self.pw.valor.is_some() { self.medir(saida.as_ref(), entrada.as_ref(), &e.apps) }
        let disp = |n: usize| format!("{n}{}", if n == 1 { t(" disponível") } else { t(" disponíveis") });

        // ── saída ──
        k.secao(&t("Saída"));
        k.cartao("saida", |k| {
            let g = if saida.as_ref().is_some_and(|n| n.mudo) { VOLUME_OFF } else { VOLUME_HIGH };
            if self.linha_volume(k, "volume", g, &t("Volume"), &nome(saida.as_ref()), saida.as_ref(), 260.0) {
                if let Some(n) = &saida { soltar(&["wpctl", "set-mute", &n.id.to_string(), "toggle"]); self.lido = Instant::now() - std::time::Duration::from_secs(5) }
            }
            let r = k.reservar(18.0);
            self.medidor(k, ret(r.x + 64.0, r.y + 7.0, r.w - 80.0, 4.0), saida.as_ref());
            k.linha(SPEAKER, &t("Dispositivo de saída"), &disp(e.saidas.len()), Controle::Nada);
            for n in &e.saidas { let p = saida.as_ref().is_some_and(|s| s.id == n.id); self.dispositivo(k, n, p, true) }
            k.espaco(8.0);
        });

        // ── entrada ──
        k.secao(&t("Entrada"));
        k.cartao("entrada", |k| {
            let g = if entrada.as_ref().is_some_and(|n| n.mudo) { MICROPHONE_OFF } else { MICROPHONE };
            if self.linha_volume(k, "volumeMic", g, &t("Volume do microfone"), &nome(entrada.as_ref()), entrada.as_ref(), 260.0) {
                soltar(&["simba-audio-input-mute"]);
                self.lido = Instant::now() - std::time::Duration::from_secs(5);
            }
            let r = k.reservar(18.0);
            let fale = t("Fale para testar");
            let w = k.largura(&fale, T_LEGENDA, false) + 6.0;
            k.texto(&fale, T_LEGENDA, false, c.texto3, ret(r.x + 64.0, r.y, w, 18.0), Al::Esq);
            self.medidor(k, ret(r.x + 64.0 + w, r.y + 7.0, r.w - 80.0 - w, 4.0), entrada.as_ref());
            k.linha(MICROPHONE_SETTINGS, &t("Microfone"), &disp(e.entradas.len()), Controle::Nada);
            for n in &e.entradas { let p = entrada.as_ref().is_some_and(|s| s.id == n.id); self.dispositivo(k, n, p, false) }
            k.espaco(8.0);
        });

        // ── apps ──
        k.secao(&t("Volume por aplicativo"));
        if e.apps.is_empty() { k.paragrafo(&t("Nenhum aplicativo tocando som agora."), T_LEGENDA + 1.0, c.texto3); k.espaco(6.0) } else {
            k.cartao("apps", |k| for n in &e.apps {
                let titulo = if n.app.is_empty() { nome(Some(n)) } else { n.app.clone() };
                let g = if n.mudo { VOLUME_OFF } else { VOLUME_HIGH };
                if self.linha_volume(k, &format!("app{}", n.id), g, &titulo, &n.midia, Some(n), 220.0) {
                    soltar(&["wpctl", "set-mute", &n.id.to_string(), "toggle"]);
                    self.lido = Instant::now() - std::time::Duration::from_secs(5);
                }
                let r = k.reservar(14.0);
                self.medidor(k, ret(r.x + 64.0, r.y + 2.0, r.w - 80.0, 4.0), Some(n));
            });
        }

        // "plim" ao mudar o volume
        k.cartao("somVolume", |k| {
            if let Resposta::Ligou(x) = k.linha(VOLUME_HIGH, &t("Som ao mudar o volume"), &t("Toca um aviso curto já no volume novo, para você ouvir como ficou"), Controle::Interruptor(self.som_volume)) {
                self.som_volume = x;
                let p = aviso_off();
                if x { let _ = std::fs::remove_file(&p); soltar(&["simba-som-volume"]) } else { let _ = std::fs::create_dir_all(p.parent().unwrap()); let _ = std::fs::write(&p, ""); }
            }
        });

        k.secao(&t("Problemas"));
        k.cartao("problemas", |k| {
            if k.linha(RESTART, &t("Reiniciar o áudio"), &t("Quando o som some ou um fone não aparece"), Controle::Botao(&t("Reiniciar"), Tipo::Normal)) == Resposta::Clicou && !self.feito.rodando() {
                self.feito = rodar(&["simba-restart-audio"]);
            }
        });
    }
}
