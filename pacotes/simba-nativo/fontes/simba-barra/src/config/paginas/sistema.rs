//! Sobre o sistema: o computador, atualizações, região e manutenção.
use super::*;
use serde_json::Value;
use std::{collections::HashSet, time::Instant};

const AJUDANTE: &str = "/usr/share/simba-apps/configuracoes/ajudante";

pub fn nova() -> Box<dyn Pagina> {
    Box::new(Sistema {
        s: Tarefa::nova(|| json_de(&[AJUDANTE, "sobre"])), fuso: rodar(&["timedatectl", "show", "-p", "Timezone", "--value"]),
        fundo: Tarefa::nova(|| foto_fundo(136, 82)),
        atu: Value::Null, atu_ler: Tarefa::nova(|| json_de(&["simba-atualizar", "estado"])), verificar: Tarefa::vazia(),
        teste: Tarefa::nova(canal_teste), teste_ativo: false, teste_mudar: Tarefa::vazia(), teste_pedido: false,
        nov: Value::Null, nov_mod: None, abertos: HashSet::new(), originais: HashSet::new(), ignorar: Tarefa::vazia(),
        limpeza_aberta: false, cats: vec![], analisar: Tarefa::vazia(), limpar: Tarefa::vazia(),
        confirmar_shell: None,
    })
}
struct Sistema {
    s: Tarefa<Value>, fuso: Tarefa<(i32, String)>, fundo: Tarefa<Option<tiny_skia::Pixmap>>,
    atu: Value, atu_ler: Tarefa<Value>, verificar: Tarefa<Value>,
    teste: Tarefa<bool>, teste_ativo: bool, teste_mudar: Tarefa<(i32, String)>, teste_pedido: bool,
    nov: Value, nov_mod: Option<std::time::SystemTime>, abertos: HashSet<String>, originais: HashSet<String>, ignorar: Tarefa<Value>,
    limpeza_aberta: bool, cats: Vec<Value>, analisar: Tarefa<Value>, limpar: Tarefa<Value>,
    confirmar_shell: Option<Instant>,
}

fn json_de(cmd: &[&str]) -> Value { serde_json::from_str(&crate::dados::saida(cmd)).unwrap_or(Value::Null) }
fn canal_teste() -> bool { std::fs::read_to_string("/etc/pacman.conf").is_ok_and(|s| s.lines().any(|l| l.starts_with("[simba-os-testing]"))) }
fn foto_fundo(w: u32, h: u32) -> Option<tiny_skia::Pixmap> {
    let p = crate::dados::estado().join("simba/current/background");
    crate::tela::foto(&std::fs::canonicalize(&p).unwrap_or(p).to_string_lossy(), w, h)
}
fn decimal(s: String) -> String { if crate::dados::portugues() { s.replace('.', ",") } else { s } }
fn gb(b: f64) -> String { decimal(format!("{:.*}", if b > 107374182400.0 { 0 } else { 1 }, b / 1073741824.0)) + " GB" }
fn duracao(sg: f64) -> String {
    let sg = sg as u64;
    let (d, h, m) = (sg / 86400, sg % 86400 / 3600, sg % 3600 / 60);
    format!("{}{}{m} min", if d > 0 { format!("{d}{}", if d == 1 { " dia, " } else { " dias, " }) } else { String::new() }, if h > 0 { format!("{h} h ") } else { String::new() })
}
fn texto_atualizacoes(v: &Value) -> String {
    if v.get("quando").is_none() { return t("Sistema, apps da Loja, Escritório (Craft) e firmware, num clique") }
    let n = |k: &str| v[k].as_i64().unwrap_or(0);
    if n("total") == 0 { return t("Tudo em dia · sistema, Loja e Escritório") }
    let mut p = vec![];
    if n("sistema") + n("aur") > 0 { p.push(format!("{}{}", n("sistema") + n("aur"), t(" do sistema"))) }
    if n("loja") > 0 { p.push(format!("{}{}", n("loja"), t(" da Loja"))) }
    if n("craft") > 0 { p.push(format!("{}{}", n("craft"), t(" do Escritório"))) }
    if n("firmware") > 0 { p.push(format!("{}{}", n("firmware"), t(" de firmware"))) }
    format!("{}{}{}", n("total"), t(if n("total") == 1 { " atualização: " } else { " atualizações: " }), p.join(" · "))
}
fn rotulo_origem(o: &str) -> String { match o { "sistema" => t("Arch"), "aur" => "AUR".into(), "loja" => t("Loja"), "craft" => t("Escritório"), "firmware" => t("Firmware"), x => x.into() } }
fn glifo_origem(o: &str) -> char { match o { "aur" => ZIP_BOX, "loja" => APPS, "craft" => FILE_DOCUMENT, "firmware" => CHIP, _ => UPDATE } }
fn versao(v: &str) -> String { match v.split_once(':') { Some((e, r)) if e.chars().all(|c| c.is_ascii_digit()) => r.into(), _ => v.into() } }
/// Trechos de uma linha de Markdown: (texto, endereço). `[texto](link)` e endereços soltos viram links.
fn trechos(l: &str) -> Vec<(String, Option<String>)> {
    let l = l.trim_start_matches('#').trim_start();
    let l = if let Some(x) = l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")) { format!("• {x}") } else { l.to_string() };
    let limpo = |s: &str| s.replace("**", "").replace('`', "");
    let web = |s: &str| s.starts_with("https://") || s.starts_with("http://");
    let mut v: Vec<(String, Option<String>)> = vec![];
    let mut resto = l.as_str();
    while !resto.is_empty() {
        let achou = |s: &str| [s.find('['), s.find("https://"), s.find("http://")].into_iter().flatten().min();
        let Some(i) = achou(resto) else { break };
        v.push((limpo(&resto[..i]), None));
        resto = &resto[i..];
        if resto.starts_with('[') {
            let fecha = resto.find("](").and_then(|a| resto[a..].find(')').map(|b| (a, a + b)));
            let Some((a, b)) = fecha else { v.push(("[".into(), None)); resto = &resto[1..]; continue };
            let u = resto[a + 2..b].split_whitespace().next().unwrap_or("").to_string();
            v.push((limpo(&resto[1..a]), web(&u).then_some(u)));
            resto = &resto[b + 1..];
        } else {
            let n = resto.find(|c: char| c.is_whitespace() || "<>)]\"".contains(c)).unwrap_or(resto.len());
            let u = resto[..n].trim_end_matches(['.', ',', ';', ':']);
            v.push((u.into(), Some(u.into())));
            resto = &resto[u.len()..];
        }
    }
    v.push((limpo(resto), None));
    v.retain(|x| !x.0.is_empty());
    v
}
/// As notas de uma versão, com os links clicáveis (abrem no navegador).
fn notas_com_links(k: &mut Kit, s: &str) {
    let c = k.c;
    let lh = (T_CORPO * 1.45).round();
    for l in s.lines() {
        // palavras com a posição de cada uma: (linha, x, largura, texto, link)
        let mut p: Vec<(usize, f32, f32, String, Option<String>)> = vec![];
        let (mut n, mut x) = (0, 0.0f32);
        for (texto, link) in trechos(l) {
            for w in texto.split_inclusive(' ') {
                let lw = k.largura(w.trim_end(), T_CORPO, false);
                if x > 0.0 && x + lw > k.w { n += 1; x = 0.0 }
                p.push((n, x, lw, w.to_string(), link.clone()));
                x += k.largura(w, T_CORPO, false);
            }
        }
        let r = k.reservar(lh * (n + 1) as f32);
        if !k.visivel(r) { continue }
        let onde = |q: &(usize, f32, f32, String, Option<String>)| ret(r.x + q.1, r.y + q.0 as f32 * lh, q.2, lh);
        // o mouse em qualquer palavra acende o link inteiro
        let aceso = p.iter().find(|q| q.4.is_some() && k.sobre(onde(q))).and_then(|q| q.4.clone());
        for q in &p {
            let a = onde(q);
            k.texto(&q.3, T_CORPO, false, if q.4.is_some() { c.realce } else { c.texto2 }, ret(a.x, a.y, a.w + 8.0, lh), Al::Esq);
            if q.4.is_some() && q.4 == aceso { k.t.caixa(ret(a.x, a.baixo() - 3.0, k.largura(&q.3, T_CORPO, false), 1.0), 0.0, c.realce) }
        }
        let clicado = p.iter().find(|q| q.4.is_some() && k.clicou(onde(q))).and_then(|q| q.4.clone());
        if let Some(u) = clicado { soltar(&["xdg-open", &u]) }
    }
}
fn lb(k: &Kit, s: &str) -> f32 { k.largura(s, T_CORPO, true) + 32.0 }
/// Botões lado a lado, alinhados à direita da área `a`; devolve o índice do clicado.
fn botoes(k: &mut Kit, a: Ret, bs: &[(String, Tipo, bool)]) -> Option<usize> { botoes_ocupado(k, a, bs, None) }
fn botoes_ocupado(k: &mut Kit, a: Ret, bs: &[(String, Tipo, bool)], ocupado: Option<usize>) -> Option<usize> {
    let mut x = a.dir();
    let mut res = None;
    for (i, (s, tp, on)) in bs.iter().enumerate().rev() {
        let w = lb(k, s);
        x -= w;
        if k.botao_se(ret(x, a.y + (a.h - 32.0) / 2.0, w, 32.0), s, '\0', *tp, *on || ocupado == Some(i), ocupado == Some(i)) { res = Some(i) }
        x -= 8.0;
    }
    res
}
fn largura_botoes(k: &Kit, bs: &[(String, Tipo, bool)]) -> f32 { bs.iter().map(|b| lb(k, &b.0) + 8.0).sum::<f32>() }

impl Sistema {
    fn ler_novidades(&mut self) {
        let p = crate::dados::casa().join(".cache/simba/novidades.json");
        let m = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
        if m != self.nov_mod { self.nov_mod = m; self.nov = crate::dados::json(&p) }
    }
}

impl Pagina for Sistema {
    fn subtitulo(&self) -> String { t("Sobre este computador, atualizações, idioma e hora.") }
    fn desenhar(&mut self, k: &mut Kit) {
        let c = k.c;
        let s = self.s.pronta().cloned().unwrap_or(Value::Null);
        let tem = s.is_object();
        let sv = |x: &str| s[x].as_str().unwrap_or("").to_string();
        let sn = |x: &str| s[x].as_f64().unwrap_or(0.0);
        // tarefas
        if let Some(v) = self.atu_ler.pronta() { if v.is_object() { self.atu = v.clone() } self.atu_ler = Tarefa::vazia() }
        if let Some(v) = self.verificar.pronta() { if v.is_object() { self.atu = v.clone() } self.verificar = Tarefa::vazia() }
        if let Some(v) = self.teste.pronta() { self.teste_ativo = *v; self.teste = Tarefa::vazia() }
        if let Some((code, _)) = self.teste_mudar.pronta().cloned() {
            self.teste_mudar = Tarefa::vazia();
            self.teste = Tarefa::nova(canal_teste);
            if code == 0 {
                let msg = t(if self.teste_pedido { "Programa de testes ligado. Procurando as versões em teste…" } else { "De volta ao canal estável." });
                soltar(&["simba-notification-send", "-g", "󰂖", &msg]);
                self.verificar = Tarefa::nova(|| json_de(&["simba-atualizar", "verificar"]));
            }
        }
        if self.ignorar.pronta().is_some() { self.ignorar = Tarefa::vazia(); soltar(&["/usr/bin/simba-novidades"]); self.atu_ler = Tarefa::nova(|| json_de(&["simba-atualizar", "estado"])) }
        if let Some(v) = self.analisar.pronta() { if let Some(a) = v.as_array() { self.cats = a.clone() } self.analisar = Tarefa::vazia() }
        if let Some(v) = self.limpar.pronta().cloned() {
            self.limpar = Tarefa::vazia();
            if v.is_object() {
                let erros: Vec<String> = v["erros"].as_array().into_iter().flatten().filter_map(|e| e.as_str().map(String::from)).collect();
                let msg = if erros.is_empty() { t("%1 liberados").replace("%1", &gb(v["liberado"].as_f64().unwrap_or(0.0))) } else { erros.join(" · ") };
                soltar(&["simba-notification-send", "-g", &BROOM.to_string(), &msg]);
            }
            self.analisar = Tarefa::nova(|| json_de(&["simba-limpar", "analisar"]));
        }
        if self.confirmar_shell.is_some_and(|i| i.elapsed().as_millis() > 4000) { self.confirmar_shell = None }
        self.ler_novidades();
        k.atualizar_em(1000);

        // ── herói ──
        k.ancora("sobre");
        let r = k.reservar(168.0);
        if k.visivel(r) {
            k.t.caixa(r, c.raio_grande, c.superficie);
            k.t.borda(r, c.raio_grande, c.linha);
            let d = r.dentro(24.0);
            let lap = ret(d.x, d.y + (d.h - 110.0) / 2.0, 170.0, 110.0);
            let tampa = ret(lap.x + 12.0, lap.y, 146.0, 92.0);
            k.t.caixa(tampa, c.raio + 2.0, c.superficie_max);
            k.t.borda(tampa, c.raio + 2.0, c.linha_forte);
            if let Some(Some(p)) = self.fundo.pronta() {
                let corte = k.t.corte;
                let dentro = tampa.dentro(5.0);
                k.t.corte = Some(corte.map_or(dentro, |x| x.cruza(&dentro)));
                k.t.colado(p, dentro, 1.0);
                k.t.corte = corte;
            }
            k.t.caixa(ret(lap.x, lap.y + 94.0, 170.0, 8.0), 4.0, c.texto3);
            let tx = lap.dir() + 24.0;
            let tw = d.dir() - tx;
            if tem {
                let nome = { let n = format!("{} {}", sv("fabricante"), sv("modelo")).trim().to_string(); if n.is_empty() { sv("host") } else { n } };
                let simba = { let v = sv("simba"); v.rsplit_once('-').filter(|(_, n)| n.chars().all(|c| c.is_ascii_digit())).map_or(v.clone(), |(a, _)| a.to_string()) };
                let linhas = [
                    (nome, T_TITULAO, true, c.texto, 36.0),
                    (t("Nome na rede: ") + &sv("host"), T_CORPO, false, c.texto2, 20.0),
                    (format!("{} {} · {}{}{}", sv("os"), simba, sv("sessao"), t(" · Linux "), sv("kernel")), T_LEGENDA + 1.0, false, c.texto3, 18.0),
                    (t("Ligado há ") + &duracao(sn("uptime")), T_LEGENDA + 1.0, false, c.texto3, 18.0),
                ];
                let total: f32 = linhas.iter().map(|l| l.4 + 3.0).sum();
                let mut y = d.y + (d.h - total) / 2.0;
                for (s, px, f, cor, h) in linhas { k.t.texto(&s, px, f, cor, ret(tx, y, tw, h), Al::Esq); y += h + 3.0 }
            }
        }
        k.espaco(14.0);

        // ── fichas ──
        let cols = if k.w > 720.0 { 4 } else { 2 };
        let cw = (k.w - 10.0 * (cols - 1) as f32) / cols as f32;
        let (x0, y0) = (k.x, k.y);
        let gpu: Vec<String> = s["gpu"].as_array().into_iter().flatten().filter_map(|g| g.as_str().map(String::from)).collect();
        let fichas: [(char, String, String, String, f32); 4] = [
            (CHIP, t("Processador"), sv("cpu"), if tem { format!("{}{}", sn("nucleos"), t(" núcleos")) } else { String::new() }, -1.0),
            (MEMORY, t("Memória"), if tem { gb(sn("memTotal")) } else { String::new() }, if tem { gb(sn("memTotal") - sn("memLivre")) + &t(" em uso") } else { String::new() }, if tem { 1.0 - sn("memLivre") as f32 / sn("memTotal").max(1.0) as f32 } else { -1.0 }),
            (HARDDISK, t("Disco"), if tem { gb(sn("discoTotal")) } else { String::new() }, if tem { gb(sn("discoLivre")) + " livres" } else { String::new() }, if tem { 1.0 - sn("discoLivre") as f32 / sn("discoTotal").max(1.0) as f32 } else { -1.0 }),
            (EXPANSION_CARD, t("Vídeo"), gpu.first().cloned().unwrap_or_default(), gpu.get(1).map(|g| format!("+ {g}")).unwrap_or_default(), -1.0),
        ];
        for (i, (g, rot, val, det, uso)) in fichas.iter().enumerate() {
            let r = ret(x0 + (i % cols) as f32 * (cw + 10.0), y0 + (i / cols) as f32 * 114.0, cw, 104.0);
            if !k.visivel(r) { continue }
            k.t.caixa(r, c.raio_grande, c.superficie);
            k.t.borda(r, c.raio_grande, c.linha);
            let d = r.dentro(14.0);
            k.t.simbolo(*g, 15.0, c.texto2, ret(d.x, d.y, 16.0, 18.0));
            k.t.texto(rot, T_LEGENDA + 1.0, false, c.texto2, ret(d.x + 24.0, d.y, d.w - 24.0, 18.0), Al::Esq);
            let mut fim = d.baixo();
            if *uso >= 0.0 {
                k.t.caixa(ret(d.x, fim - 4.0, d.w, 4.0), 2.0, c.superficie_max);
                k.t.caixa(ret(d.x, fim - 4.0, d.w * uso.clamp(0.0, 1.0), 4.0), 2.0, c.realce);
                fim -= 7.0;
            }
            if !det.is_empty() { k.t.texto(det, T_LEGENDA, false, c.texto3, ret(d.x, fim - 15.0, d.w, 15.0), Al::Esq); fim -= 18.0 }
            k.t.texto(val, T_CORPO, true, c.texto, ret(d.x, fim - 19.0, d.w, 19.0), Al::Esq);
        }
        k.y = y0 + 4usize.div_ceil(cols) as f32 * 114.0 - 10.0 + 6.0 + 8.0;

        k.cartao("ficha", |k| {
            if k.linha(INFORMATION_OUTLINE, &t("Ficha completa (fastfetch)"), "", Controle::Botao(&t("Abrir"), Tipo::Normal)) == Resposta::Clicou { soltar(&["simba-launch-about"]) }
        });

        // ── atualizações ──
        k.secao(&t("Atualizações"));
        k.cartao("atualizacoes", |k| {
            let verificando = self.verificar.rodando();
            let bs = [(t("Verificar"), Tipo::Normal, true), (t("Atualizar tudo"), Tipo::Primario, true)];
            let desc = if verificando { t("Procurando atualizações…") } else { texto_atualizacoes(&self.atu) };
            let w = largura_botoes(k, &bs);
            let a = k.linha_area(UPDATE, &t("Atualizar tudo"), &desc, w);
            match botoes_ocupado(k, a, &bs, verificando.then_some(0)) {
                Some(0) => self.verificar = Tarefa::nova(|| json_de(&["simba-atualizar", "verificar"])),
                Some(_) => soltar(&["simba-atualizar", "aplicar"]),
                None => {}
            }
            let mudando = self.teste_mudar.rodando();
            let desc = t(if mudando { "Trocando o canal de atualizações…" } else if self.teste_ativo { "Você recebe as novidades antes de todo mundo. Podem ter defeitos — avise se encontrar algum." } else { "Receba as novidades do Simba OS antes do lançamento para todos." });
            if let Resposta::Ligou(v) = k.linha(FLASK, &t("Programa de testes (versões beta)"), &desc, Controle::Interruptor(if mudando { self.teste_pedido } else { self.teste_ativo })) {
                if !mudando { self.teste_pedido = v; self.teste_mudar = rodar(&["pkexec", "/usr/bin/simba-canal", if v { "teste" } else { "estavel" }]) }
            }
        });

        // ── o que vai ser atualizado ──
        let itens: Vec<Value> = self.nov["itens"].as_array().cloned().unwrap_or_default();
        if !itens.is_empty() {
            k.secao_desc(&t("O que vai ser atualizado"), &t(if self.nov["githubLimitado"].as_bool().unwrap_or(false) { "O GitHub limitou as consultas agora; algumas notas aparecem só com o link." } else { "Clique num item para ver as novidades da versão." }));
            k.cartao("novidades", |k| for it in &itens {
                let s = |x: &str| it[x].as_str().unwrap_or("").to_string();
                let nome = s("nome");
                let ignorada = it["ignorada"].as_bool().unwrap_or(false);
                let desc = format!("{}{}{} · {}{}", if ignorada { t("Ignorada") + " · " } else { String::new() }, if s("de").is_empty() { String::new() } else { versao(&s("de")) + " → " },
                    versao(&s("para")), rotulo_origem(&s("origem")), if s("descricao").is_empty() { String::new() } else { format!(" · {}", s("descricao")) });
                if k.linha(glifo_origem(&s("origem")), &nome, &desc, Controle::Seta) == Resposta::Clicou {
                    if !self.abertos.remove(&nome) { self.abertos.insert(nome.clone()); }
                }
                if !self.abertos.contains(&nome) { continue }
                let original = self.originais.contains(&nome);
                let notas = if original && !s("original").is_empty() { s("original") } else { s("notas") };
                let (x0, w0) = (k.x, k.w);
                (k.x, k.w) = (x0 + 64.0, w0 - 76.0);
                if notas.is_empty() { k.paragrafo(&t("Sem notas."), T_CORPO, c.texto2) } else { notas_com_links(k, &notas) }
                let mut bs = vec![];
                if it["ignoravel"].as_bool().unwrap_or(false) { bs.push((t(if ignorada { "Voltar a atualizar" } else { "Ignorar esta versão" }), Tipo::Normal, !self.ignorar.rodando(), 0)) }
                if !s("original").is_empty() { bs.push((t(if original { "Ver em português" } else { "Ver original" }), Tipo::Normal, true, 1)) }
                if !s("link").is_empty() { bs.push((t("Abrir no navegador"), Tipo::Normal, true, 2)) }
                let simples: Vec<(String, Tipo, bool)> = bs.iter().map(|b| (b.0.clone(), b.1, b.2)).collect();
                let w = largura_botoes(k, &simples);
                let r = k.reservar(40.0);
                let fonte = format!("{}{}{}", t("Fonte: "), s("fonte"), if s("original").is_empty() { String::new() } else { t(if original { " · texto original" } else { " · traduzido automaticamente" }) });
                k.texto(&fonte, T_LEGENDA, false, c.texto3, ret(r.x, r.y, r.w - w - 8.0, r.h), Al::Esq);
                if let Some(i) = botoes(k, r, &simples) {
                    match bs[i].3 {
                        0 => {
                            let (n, p) = (nome.clone(), s("para"));
                            self.ignorar = Tarefa::nova(move || if ignorada { json_de(&["simba-atualizar", "designorar", &n]) } else { json_de(&["simba-atualizar", "ignorar", &n, &p]) });
                        }
                        1 => if !self.originais.remove(&nome) { self.originais.insert(nome.clone()); },
                        _ => soltar(&["xdg-open", &s("link")]),
                    }
                }
                k.espaco(4.0);
                (k.x, k.w) = (x0, w0);
            });
        }

        // ── região ──
        k.secao(&t("Região"));
        k.cartao("regiao", |k| {
            let idioma = sv("idioma");
            let pt = idioma.starts_with("pt_BR");
            let desc = if tem { format!("{}{}", if pt { t("Português (Brasil)") } else { idioma.clone() }, t(" · troca pela tradução simba-idioma (pede a senha, vale após entrar de novo)")) } else { String::new() };
            let ops = [t("Português (Brasil)"), t("English (US)")];
            if let Resposta::Escolheu(n) = k.linha(TRANSLATE, &t("Idioma do sistema"), &desc, Controle::Selecao(&ops, if tem && pt { 0 } else { 1 })) {
                soltar(&["simba-launch-floating-terminal-with-presentation", &format!("sudo simba-idioma {}", ["pt_BR", "en_US"][n])]);
            }
            let fuso = self.fuso.pronta().map(|x| x.1.trim().to_string()).unwrap_or_default();
            let agora = crate::dados::formatar("HH:mm", &crate::dados::agora());
            if k.linha(EARTH, &t("Fuso horário"), &format!("{fuso}{}{agora}", t(" · agora ")), Controle::Botao(&t("Mudar…"), Tipo::Normal)) == Resposta::Clicou { soltar(&["simba-menu-timezone"]) }
        });

        // ── manutenção ──
        k.secao(&t("Manutenção"));
        k.cartao("manutencao", |k| {
            let ocupado = self.analisar.rodando() || self.limpar.rodando();
            let total: f64 = self.cats.iter().filter(|x| x["pode"].as_bool().unwrap_or(false)).map(|x| x["bytes"].as_f64().unwrap_or(0.0)).sum();
            let desc = if ocupado { t("Calculando…") } else if !self.cats.is_empty() { t("%1 podem ser liberados · caches de apps, AUR e programação").replace("%1", &gb(total)) } else { t("Caches de apps, AUR e programação, lixeira e pacotes antigos") };
            let bs = [(t("Limpar caches"), Tipo::Primario, !ocupado)];
            let w = largura_botoes(k, &bs) + 24.0;
            let y_linha = k.y;
            let a = k.linha_area(BROOM, &t("Liberar espaço"), &desc, w);
            k.glifo(if self.limpeza_aberta { CHEVRON_UP } else { CHEVRON_DOWN }, 16.0, c.texto3, ret(a.dir() - 20.0, a.y, 20.0, a.h));
            let botao = botoes_ocupado(k, ret(a.x, a.y, a.w - 24.0, a.h), &bs, ocupado.then_some(0)).is_some();
            if botao { self.limpar = Tarefa::nova(|| json_de(&["simba-limpar", "limpar", "seguro"])) }
            else if k.clicou(ret(k.x, y_linha, k.w, a.h)) {
                self.limpeza_aberta = !self.limpeza_aberta;
                if self.limpeza_aberta && !self.analisar.rodando() { self.analisar = Tarefa::nova(|| json_de(&["simba-limpar", "analisar"])) }
            }
            if self.limpeza_aberta {
                let (x0, w0) = (k.x, k.w);
                (k.x, k.w) = (x0 + 64.0, w0 - 78.0);
                for cat in self.cats.clone() {
                    let s = |x: &str| cat[x].as_str().unwrap_or("").to_string();
                    let motivo = s("motivo");
                    let det = if motivo.is_empty() { s("detalhe") } else { motivo.clone() };
                    let tam = if cat["bytes"].as_f64().unwrap_or(0.0) > 0.0 { gb(cat["bytes"].as_f64().unwrap_or(0.0)) } else { "—".into() };
                    let rot = t("Limpar");
                    let wb = lb(k, &rot);
                    let wt = k.largura(&tam, T_CORPO, false) + 12.0;
                    let ld = k.quebrar(&det, T_LEGENDA, k.w - wb - wt - 12.0);
                    let h = (20.0 + ld.len() as f32 * 15.0 + 8.0).max(40.0);
                    let r = k.reservar(h);
                    k.texto(&s("nome"), T_CORPO, true, c.texto, ret(r.x, r.y + 4.0, r.w - wb - wt - 12.0, 19.0), Al::Esq);
                    for (i, l) in ld.iter().enumerate() { k.texto(l, T_LEGENDA, false, if motivo.is_empty() { c.texto3 } else { c.perigo }, ret(r.x, r.y + 23.0 + i as f32 * 15.0, r.w - wb - wt - 12.0, 15.0), Al::Esq); }
                    k.texto(&tam, T_CORPO, false, c.texto2, ret(r.dir() - wb - wt - 4.0, r.y, wt, h), Al::Dir);
                    let id = s("id");
                    if k.botao_se(ret(r.dir() - wb, r.y + (h - 30.0) / 2.0, wb, 30.0), &rot, '\0', Tipo::Normal, cat["pode"].as_bool().unwrap_or(false) && !ocupado, false) {
                        self.limpar = Tarefa::nova(move || json_de(&["simba-limpar", "limpar", &id]));
                    }
                }
                k.espaco(6.0);
                (k.x, k.w) = (x0, w0);
            }
            let conf = self.confirmar_shell.is_some();
            let rot = t(if conf { "Confirmar" } else { "Reiniciar" });
            if k.linha(RESTART, &t("Reiniciar a barra e as notificações"), &t(if conf { "Clique de novo para confirmar" } else { "Se a barra travar ou sumir (simba-shell)" }), Controle::Botao(&rot, if conf { Tipo::Perigo } else { Tipo::Normal })) == Resposta::Clicou {
                if conf { self.confirmar_shell = None; soltar(&["simba-restart-shell"]) } else { self.confirmar_shell = Some(Instant::now()) }
            }
            if k.linha(FOLDER_COG, &t("Pasta de configuração do compositor"), "~/.config/compositor", Controle::Botao(&t("Abrir"), Tipo::Normal)) == Resposta::Clicou {
                soltar(&["xdg-open", &crate::dados::config().join("compositor").to_string_lossy()]);
            }
        });

        // ── sobre o app ──
        k.secao(&t("Sobre o app Configurações"));
        k.cartao("sobre-app", |k| {
            if k.linha(COG, &t("Configurações"), &t("Feito em Rust, dentro da simba-barra, com as cores e a fonte do tema atual · preferências em ~/.config/configuracoes · Super+P e o clique direito na área de trabalho usam as mesmas preferências."), Controle::Botao(&t("Pasta"), Tipo::Normal)) == Resposta::Clicou {
                soltar(&["xdg-open", &crate::dados::config().join("configuracoes").to_string_lossy()]);
            }
        });
    }
}
