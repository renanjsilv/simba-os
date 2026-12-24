//! Notificações: não perturbe, estilo dos avisos, tema da central e o histórico.
use super::*;
use serde_json::{json, Value};
use std::{collections::HashMap, time::{Duration, Instant}};

const AJUDANTE: &str = "/usr/share/simba-apps/configuracoes/ajudante";
const PREVIAS: &str = "/usr/share/simba-apps/notificacoes-estilos/";

pub fn nova() -> Box<dyn Pagina> {
    let v = crate::dados::json(arquivo());
    let s = |k: &str, p: &str| v[k].as_str().filter(|x| !x.is_empty()).unwrap_or(p).to_string();
    Box::new(Notificacoes {
        dnd: false, historico: vec![], estilo: s("estilo", "rpg"), tamanho: s("tamanho", "pequeno"), central: s("central", "escuro"),
        ler: Tarefa::nova(ler), ultimo: Instant::now(), acoes: vec![], fotos: HashMap::new(),
    })
}
struct Notificacoes {
    dnd: bool, historico: Vec<Value>, estilo: String, tamanho: String, central: String,
    ler: Tarefa<(bool, Vec<Value>)>, ultimo: Instant, acoes: Vec<(Tarefa<(i32, String)>, Option<String>)>,
    fotos: HashMap<(String, u32), Option<tiny_skia::Pixmap>>,
}
fn arquivo() -> std::path::PathBuf { crate::dados::config().join("simba/notificacoes.json") }
fn ler() -> (bool, Vec<Value>) {
    let dnd = crate::dados::saida(&["simba-shell", "notifications", "isDnd"]).trim() == "on";
    let h = serde_json::from_str::<Value>(&crate::dados::saida(&[AJUDANTE, "notificacoes"])).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
    (dnd, h)
}

const PIXEL: &[(&str, &str, &str)] = &[
    ("rpg", "Caixa de diálogo RPG", "Moldura dupla, como as falas de jogos antigos"),
    ("balao", "Balão do Simba", "O gatinho avisa num balão de fala"),
    ("janela", "Janela clássica", "Barra de título listrada com o nome do app"),
    ("conquista", "Conquista desbloqueada", "Escuro, com barrinha de tempo em blocos"),
    ("portatil", "Portátil cinza", "Tons de cinza e sombra pontilhada"),
    ("vidro-pixel", "Vidro pixelado", "Translúcido em pontilhado, cantos em degrau"),
];
const NORMAIS: &[(&str, &str, &str)] = &[
    ("vidro", "Vidro", "Translúcido com o fundo desfocado"),
    ("suave", "Cartão suave", "Sombra macia e barrinha de tempo"),
    ("windows", "Estilo Windows 11", "Cabeçalho com o nome do app"),
    ("escuro", "Escuro flutuante", "Escuro mesmo no tema claro"),
    ("pilula", "Pílula compacta", "Uma linha só, ocupa pouco espaço"),
    ("padrao", "Quadrado simples", "O visual antigo, com borda"),
];
const CENTRAL: &[(&str, &str, &str)] = &[
    ("escuro", "Windows 11 Dark Mica (Padrão)", "Modo escuro translúcido com brilho e azul elétrico"),
    ("fluent", "Windows 11 Fluent Fiel", "Vidro acrílico translúcido com cartões suaves"),
    ("pixel-rpg", "Simba Pixel Art Retrô", "Estrutura Win11 em pixel art com fonte Simba Pixel e gatinho"),
    ("minimal", "Simba Minimal Moderno", "Design limpo e monocromático sem transparências"),
];

/// "há 5 min", "agora", "21/12 14:30"
fn quando(ms: f64) -> String {
    let agora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    let d = agora - ms / 1000.0;
    if d < 60.0 { return "agora".into() }
    if d < 3600.0 { return format!("{}{} min", t("há "), (d / 60.0).round()) }
    if d < 86400.0 { return format!("{}{} h", t("há "), (d / 3600.0).round()) }
    // Seguro: localtime_r só escreve no tm que recebe
    let tm = unsafe { let s = (ms / 1000.0) as libc::time_t; let mut r: libc::tm = std::mem::zeroed(); libc::localtime_r(&s, &mut r); r };
    crate::dados::formatar("dd/MM HH:mm", &tm)
}
fn sem_tags(s: &str) -> String {
    let mut r = String::new();
    let mut dentro = false;
    for ch in s.chars() { match ch { '<' => dentro = true, '>' if dentro => dentro = false, _ if !dentro => r.push(ch), _ => {} } }
    r
}

impl Notificacoes {
    fn salvar(&self, testar: bool) {
        let p = arquivo();
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        let _ = std::fs::write(&p, format!("{}\n", json!({ "estilo": self.estilo, "tamanho": self.tamanho, "central": self.central })));
        if testar { soltar(&["notify-send", "-a", "Configurações", "-i", "preferences-desktop-notification", &t("Estilo das notificações"), &t("Assim ficam as notificações agora.")]) }
    }
    /// Prévia (PNG) encaixada em w×h, guardada por tamanho.
    fn previa(&mut self, k: &mut Kit, arq: &str, r: Ret) {
        let px = (r.w.max(r.h) * k.t.esc).round() as u32;
        let p = self.fotos.entry((arq.to_string(), px)).or_insert_with(|| crate::tela::carregar(arq, px));
        if let Some(p) = p { k.t.colado(p, r, 1.0) }
    }
    /// Grade de cartões com prévia; devolve o id clicado.
    fn grade(&mut self, k: &mut Kit, lista: &[(&str, &str, &str)], pasta: &str, proporcao: f32, atual: &str) -> Option<String> {
        let c = k.c;
        let cols = (((k.w + 12.0) / 252.0).floor() as usize).max(1);
        let cw = (k.w - 12.0 * (cols - 1) as f32) / cols as f32;
        let img_h = ((cw - 16.0) * proporcao).round();
        let mut escolhido = None;
        for linha in lista.chunks(cols) {
            let descs: Vec<Vec<String>> = linha.iter().map(|x| k.quebrar(&t(x.2), T_LEGENDA + 1.0, cw - 16.0)).collect();
            let h = 8.0 + img_h + 6.0 + 20.0 + 6.0 + descs.iter().map(|d| d.len()).max().unwrap_or(1) as f32 * 16.0 + 8.0;
            let y = k.y;
            for (i, (id, nome, _)) in linha.iter().enumerate() {
                let r = ret(k.x + i as f32 * (cw + 12.0), y, cw, h);
                if !k.visivel(r) { if k.clicou(r) { escolhido = Some(id.to_string()) } continue }
                let sel = *id == atual;
                let raio = c.raio + 2.0;
                k.t.caixa(r, raio, if sel { c.selecao } else if k.sobre(r) { c.hover } else { c.superficie });
                k.t.borda(r, raio, if sel { c.realce } else { c.linha });
                if sel { k.t.borda(r.dentro(1.0), raio - 1.0, c.realce) }
                self.previa(k, &format!("{PREVIAS}{pasta}{id}.png"), ret(r.x + 8.0, r.y + 8.0, cw - 16.0, img_h));
                let ty = r.y + 8.0 + img_h + 6.0;
                k.t.texto(&t(nome), T_CORPO, true, c.texto, ret(r.x + 8.0, ty, cw - 16.0 - if sel { 22.0 } else { 0.0 }, 20.0), Al::Esq);
                if sel { k.t.simbolo(CHECK_CIRCLE, 16.0, c.realce, ret(r.dir() - 28.0, ty, 20.0, 20.0)) }
                for (j, s) in descs[i].iter().enumerate() { k.t.texto(s, T_LEGENDA + 1.0, false, c.texto3, ret(r.x + 8.0, ty + 26.0 + j as f32 * 16.0, cw - 16.0, 16.0), Al::Esq); }
                if k.clicou(r) { escolhido = Some(id.to_string()) }
            }
            k.y = y + h + 12.0;
        }
        k.espaco(-4.0);
        escolhido
    }
}

impl Pagina for Notificacoes {
    fn subtitulo(&self) -> String { t("Os avisos que aparecem no canto da tela (servidor de notificações do Simba OS).") }
    fn desenhar(&mut self, k: &mut Kit) {
        let c = k.c;
        if let Some(v) = self.ler.pronta() { (self.dnd, self.historico) = v.clone(); self.ler = Tarefa::vazia(); self.ultimo = Instant::now() }
        let mut terminou = false;
        let mut avisos = vec![];
        self.acoes.retain_mut(|(a, msg)| if a.pronta().is_some() { terminou = true; if let Some(m) = msg.take() { avisos.push(m) } false } else { true });
        for m in avisos { k.confirmar(&m, BROOM) }
        if terminou { self.ultimo = Instant::now() - Duration::from_secs(10) }
        if !self.ler.rodando() && self.ultimo.elapsed() >= Duration::from_secs(4) { self.ler = Tarefa::nova(ler) }
        k.atualizar_em(1000);

        k.cartao("geral", |k| {
            let desc = t(if self.dnd { "Notificações silenciadas — elas continuam indo para o histórico" } else { "Notificações aparecem normalmente · Super+Ctrl+, alterna" });
            if let Resposta::Ligou(v) = k.linha(if self.dnd { BELL_OFF } else { BELL }, &t("Não perturbe"), &desc, Controle::Interruptor(self.dnd)) {
                self.dnd = v;
                let cmd = format!("simba-shell notifications setDnd {} >/dev/null; simba-shell -q simba.indicators refresh", if v { "on" } else { "off" });
                self.acoes.push((rodar(&["bash", "-c", &cmd]), None));
            }
            if k.linha(MESSAGE_TEXT, &t("Enviar uma notificação de teste"), "", Controle::Botao(&t("Enviar"), Tipo::Normal)) == Resposta::Clicou {
                let tema = std::fs::read_to_string(crate::dados::estado().join("simba/current/theme.name")).unwrap_or_default();
                soltar(&["simba-notification-send", "-g", "󰂚", "Configurações", &format!("{}{}.", t("Assim ficam as notificações com o tema "), tema.trim())]);
            }
        });

        // ── estilo ──
        k.secao_desc(&t("Estilo dos avisos"), &t("Como os avisos aparecem no canto inferior direito. Vale na hora."));
        for (titulo, lista) in [(t("Pixel art"), PIXEL), (t("Clássicos"), NORMAIS)] {
            k.espaco(4.0);
            let r = k.reservar(22.0);
            k.texto(&titulo, T_CORPO, true, c.texto2, r, Al::Esq);
            k.espaco(8.0);
            let atual = self.estilo.clone();
            if let Some(id) = self.grade(k, lista, "", 150.0 / 440.0, &atual) { self.estilo = id; self.salvar(true) }
            k.espaco(8.0);
        }
        k.espaco(6.0);
        k.cartao("tamanho", |k| {
            let valores = ["pequeno", "medio", "grande"];
            let nomes = [t("Pequeno"), t("Médio"), t("Grande")];
            let refs: Vec<&str> = nomes.iter().map(String::as_str).collect();
            let i = valores.iter().position(|v| *v == self.tamanho).unwrap_or(usize::MAX);
            if let Resposta::Escolheu(n) = k.linha(MESSAGE_TEXT, &t("Tamanho dos avisos"), &t("O Pequeno ocupa menos espaço na tela."), Controle::Segmentado(&refs, i)) {
                self.tamanho = valores[n].into();
                self.salvar(true);
            }
        });

        // ── tema da central ──
        k.secao_desc(&t("Tema da central de notificações"), &t("Visual da lista de notificações que abre ao clicar no relógio."));
        let atual = self.central.clone();
        if let Some(id) = self.grade(k, CENTRAL, "central/", 330.0 / 440.0, &atual) { self.central = id; self.salvar(false) }

        // ── recentes ──
        k.espaco(18.0);
        k.ancora("limparNotif");
        let r = k.reservar(42.0);
        k.texto(&t("Recentes"), T_SUBTITULO, true, c.texto, ret(r.x + 2.0, r.y, r.w, 24.0), Al::Esq);
        let det = format!("{}{}{}", t("As últimas "), self.historico.len(), t(" notificações (o sistema guarda até 10)."));
        let (l1, l2) = (t("Limpar"), t("Mostrar de novo"));
        let w1 = k.largura(&l1, T_CORPO, true) + 56.0;
        let w2 = k.largura(&l2, T_CORPO, true) + 56.0;
        k.texto(&det, T_LEGENDA + 1.0, false, c.texto3, ret(r.x + 2.0, r.y + 24.0, r.w - w1 - w2 - 20.0, 18.0), Al::Esq);
        if k.botao_em(ret(r.dir() - w1, r.y + 5.0, w1, 32.0), &l1, BROOM, Tipo::Normal) { self.acoes.push((rodar(&["simba-shell", "notifications", "clear"]), Some(t("Histórico limpo")))) }
        if k.botao_em(ret(r.dir() - w1 - 8.0 - w2, r.y + 5.0, w2, 32.0), &l2, HISTORY, Tipo::Normal) { soltar(&["simba-shell", "notifications", "showHistory"]) }
        k.espaco(8.0);
        if self.historico.is_empty() {
            let r = k.reservar(22.0);
            k.texto(&t("Nenhuma notificação recente."), T_CORPO, false, c.texto3, r, Al::Esq);
        } else {
            let hist = self.historico.clone();
            k.cartao("historico", |k| for n in &hist {
                let s = |x: &str| n[x].as_str().unwrap_or("").to_string();
                let g = s("glyph").chars().next().unwrap_or(BELL);
                let titulo = format!("{}{}", if s("app").is_empty() { String::new() } else { s("app") + " · " }, s("summary"));
                let quando = quando(n["timestamp"].as_f64().unwrap_or(0.0));
                let desc = sem_tags(&s("body"));
                let w = k.largura(&quando, T_LEGENDA + 1.0, false) + 6.0;
                let a = k.linha_area(g, &titulo, &desc, w);
                k.texto(&quando, T_LEGENDA + 1.0, false, c.texto3, a, Al::Dir);
            });
        }
    }
}
