//! Restauração do sistema: pontos do snapper (config root) pelo auxiliar `bin/restauracao`;
//! o que pede administrador passa por `simba-sistema`. Restaurar de verdade é do limine-snapper-sync.
use super::*;
use serde_json::Value;
use std::time::Instant;

const BIN: &str = "/usr/share/simba-apps/configuracoes/restauracao";
const ALERTA_OCTOGONO: char = '\u{F0029}';

pub fn nova() -> Box<dyn Pagina> {
    Box::new(Restauracao { s: None, ler: rodar(&[BIN, "estado"]), lido: Instant::now(), criar: Tarefa::vazia(), acao: Tarefa::vazia(), reiniciar: Tarefa::vazia(),
        apagar_confirma: None, reiniciar_confirma: None, fabrica_confirma: None })
}
struct Restauracao {
    s: Option<Value>, ler: Tarefa<(i32, String)>, lido: Instant,
    criar: Tarefa<(i32, String)>, acao: Tarefa<(i32, String)>, reiniciar: Tarefa<(i32, String)>,
    apagar_confirma: Option<(i64, Instant)>, reiniciar_confirma: Option<Instant>, fabrica_confirma: Option<Instant>,
}

/// "2026-12-20 10:31:00" → "domingo, 20 de dezembro às 10:31"
fn data(s: &str) -> String {
    let n: Vec<i32> = s.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).filter_map(|x| x.parse().ok()).collect();
    if n.len() < 5 { return s.into() }
    // Seguro: mktime só lê e normaliza o tm que recebe
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        (tm.tm_year, tm.tm_mon, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_isdst) = (n[0] - 1900, n[1] - 1, n[2], n[3], n[4], -1);
        libc::mktime(&mut tm);
        tm
    };
    format!("{}{}{}", crate::dados::formatar(&t("dddd, d 'de' MMMM"), &tm), t(" às "), crate::dados::formatar("HH:mm", &tm))
}
fn vencido(i: &Option<Instant>) -> bool { i.is_some_and(|i| i.elapsed().as_secs() >= 5) }

impl Restauracao {
    fn atualizar(&mut self) { if !self.ler.rodando() { self.ler = rodar(&[BIN, "estado"]); self.lido = Instant::now() } }
    fn admin(&mut self, args: &[&str]) {
        let mut v = vec!["simba-sistema"];
        v.extend_from_slice(args);
        self.acao = rodar(&v);
    }
}

impl Pagina for Restauracao {
    fn subtitulo(&self) -> String { t("Pontos de restauração guardam o sistema e os aplicativos como estavam. Se algo parar de funcionar depois de uma atualização ou instalação, volte para um deles. Seus arquivos pessoais não são afetados.") }
    fn desenhar(&mut self, k: &mut Kit) {
        let c = k.c;
        // estado: a cada 10 s e depois de cada ação
        if let Some((_, o)) = self.ler.pronta().map(|x| x.clone()) {
            if let Ok(v) = serde_json::from_str::<Value>(&o) { self.s = Some(v) }
            self.ler = Tarefa::vazia();
        }
        if self.lido.elapsed().as_secs() >= 10 { self.atualizar() }
        k.atualizar_em(10_000);
        if let Some((code, _)) = self.criar.pronta().map(|x| x.clone()) {
            self.criar = Tarefa::vazia();
            self.atualizar();
            k.confirmar(&if code == 0 { t("Ponto de restauração criado") } else { t("Não foi possível criar o ponto") }, BACKUP_RESTORE);
        }
        if self.acao.pronta().is_some() { self.acao = Tarefa::vazia(); self.atualizar() }
        if let Some((code, _)) = self.reiniciar.pronta().map(|x| x.clone()) {
            self.reiniciar = Tarefa::vazia();
            self.atualizar();
            if code == 0 { soltar(&["systemctl", "reboot"]) }
        }
        // confirmações se desarmam em 5 s
        if self.apagar_confirma.is_some_and(|(_, i)| i.elapsed().as_secs() >= 5) { self.apagar_confirma = None }
        if vencido(&self.reiniciar_confirma) { self.reiniciar_confirma = None }
        if vencido(&self.fabrica_confirma) { self.fabrica_confirma = None }
        if self.apagar_confirma.is_some() || self.reiniciar_confirma.is_some() || self.fabrica_confirma.is_some() { k.atualizar_em(500) }

        let s = self.s.clone().unwrap_or(Value::Null);
        let permitido = s["permitido"].as_bool().unwrap_or(false);
        let menu_proxima = s["menuProxima"].as_bool().unwrap_or(false);
        let pontos = s["pontos"].as_array().cloned().unwrap_or_default();

        if self.s.is_some() && !permitido {
            k.aviso(ALERT, &t("Os pontos de restauração ainda não foram liberados para este usuário. Rode o instalador do Simba OS (usuario-comum.sh) uma vez."), c.aviso);
        }

        k.cartao("criar", |k| {
            let criando = self.criar.rodando();
            let rotulo = t("Criar ponto");
            let w = k.largura(&rotulo, T_CORPO, true) + 32.0;
            let a = k.linha_area(PLUS_CIRCLE, &t("Criar um ponto de restauração agora"), &t("Bom antes de instalar algo novo ou mexer em configurações do sistema"), w);
            if k.botao_se(ret_meio(a, w, 32.0), &rotulo, '\0', Tipo::Primario, permitido, criando) {
                self.criar = rodar(&[BIN, "criar"]);
            }
            if let Resposta::Ligou(x) = k.linha(CLOCK_OUTLINE, &t("Criar pontos automaticamente"), &t("Um por dia (guarda os 5 últimos dias e 2 semanas) · antes de cada atualização sempre é criado um · pede a senha"),
                Controle::Interruptor(s["automatico"].as_bool().unwrap_or(false))) {
                self.admin(&["pontos-automaticos", if x { "liga" } else { "desliga" }]);
            }
        });

        k.secao_desc(&t("Voltar para um ponto"), "");
        k.paragrafo(&t("Como funciona: o computador reinicia e mostra o menu de inicialização. Abra “Snapshots”, escolha a data e, quando o sistema abrir, clique em “Restaurar agora” na notificação."), T_LEGENDA + 1.0, c.texto3);
        k.espaco(6.0);
        k.cartao("restaurar", |k| {
            let (titulo, desc) = if menu_proxima { (t("O menu vai aparecer na próxima inicialização"), t("Já está tudo pronto: reinicie quando quiser")) }
                else { (t("Reiniciar e escolher um ponto"), t("Pede a senha de administrador · salve o que estiver aberto antes")) };
            let confirma = self.reiniciar_confirma.is_some();
            let rotulo = if confirma { t("Reiniciar agora?") } else { t("Reiniciar e escolher") };
            let cancelar = t("Cancelar");
            let wb = k.largura(&rotulo, T_CORPO, true) + 30.0;
            let wc = if menu_proxima { k.largura(&cancelar, T_CORPO, true) + 30.0 + 8.0 } else { 0.0 };
            let area = k.linha_area(BACKUP_RESTORE, &titulo, &desc, wb + wc);
            let y = area.y + (area.h - 32.0) / 2.0;
            if menu_proxima && k.botao_em(ret(area.x, y, wc - 8.0, 32.0), &cancelar, '\0', Tipo::Fantasma) { self.admin(&["menu-volta"]) }
            if k.botao_em(ret(area.dir() - wb, y, wb, 32.0), &rotulo, '\0', if confirma { Tipo::Perigo } else { Tipo::Normal }) {
                if !confirma { self.reiniciar_confirma = Some(Instant::now()) } else {
                    self.reiniciar_confirma = None;
                    self.reiniciar = rodar(&["simba-sistema", "menu-restauracao"]);
                }
            }
        });

        k.secao(&t("Restaurar de fábrica"));
        k.paragrafo(&t("Restaura o computador ao estado original de fábrica sem precisar de pendrive."), T_LEGENDA + 1.0, c.texto3);
        k.espaco(6.0);
        k.cartao("fabrica", |k| {
            let confirma = self.fabrica_confirma.is_some();
            let rotulo = if confirma { t("Restaurar agora?") } else { t("Restaurar…") };
            if k.linha(ALERTA_OCTOGONO, &t("Restaurar para os padrões de fábrica"), &t("Restaura o sistema e configurações originais do Simba OS sem precisar de pendrive · abre o assistente seguro"),
                Controle::Botao(&rotulo, if confirma { Tipo::Perigo } else { Tipo::Normal })) == Resposta::Clicou {
                if !confirma { self.fabrica_confirma = Some(Instant::now()) } else {
                    self.fabrica_confirma = None;
                    soltar(&["simba-launch-floating-terminal-with-presentation", "simba-restaurar-fabrica"]);
                }
            }
        });

        k.secao(&t("Pontos guardados"));
        if permitido && pontos.is_empty() { k.paragrafo(&t("Nenhum ponto ainda — crie o primeiro acima."), T_LEGENDA + 1.0, c.texto3); k.espaco(6.0) }
        if !pontos.is_empty() {
            k.cartao("pontos", |k| {
                for p in &pontos {
                    let n = p["numero"].as_i64().unwrap_or(-1);
                    let g = if p["tipo"].as_str() == Some("timeline") { CLOCK_OUTLINE } else { HISTORY };
                    let desc = format!("{} · nº {n}", p["descricao"].as_str().unwrap_or(""));
                    let confirma = self.apagar_confirma.is_some_and(|(x, _)| x == n);
                    let rotulo = if confirma { t("Apagar?") } else { t("Apagar") };
                    if k.linha(g, &data(p["data"].as_str().unwrap_or("")), &desc, Controle::Botao(&rotulo, if confirma { Tipo::Perigo } else { Tipo::Fantasma })) == Resposta::Clicou {
                        if !confirma { self.apagar_confirma = Some((n, Instant::now())) } else {
                            self.apagar_confirma = None;
                            self.acao = rodar(&[BIN, "apagar", &n.to_string()]);
                        }
                    }
                }
            });
        }
    }
}
