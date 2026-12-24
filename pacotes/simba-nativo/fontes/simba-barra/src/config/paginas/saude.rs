//! Saúde do sistema: disco, limpeza, memória dos apps, serviços com falha e o tempo de inicialização.
//! Dados: bin/saude (sem senha); ações de administrador: simba-sistema.
use super::*;
use serde_json::Value;
use std::time::{Duration, Instant};

const BIN: &str = "/usr/share/simba-apps/configuracoes/saude";

pub fn nova() -> Box<dyn Pagina> { Box::new(Saude { s: Value::Null, ler: Tarefa::nova(ler), ultimo: Instant::now(), ocupado: String::new(), acao: Tarefa::vazia(), msgs: (String::new(), String::new()) }) }
struct Saude { s: Value, ler: Tarefa<Value>, ultimo: Instant, ocupado: String, acao: Tarefa<(i32, String)>, msgs: (String, String) }
fn ler() -> Value { serde_json::from_str(&crate::dados::saida(&[BIN, "estado"])).unwrap_or(Value::Null) }

fn bytes(b: Option<f64>) -> String {
    let Some(mut b) = b else { return "—".into() };
    let u = ["B", "KB", "MB", "GB", "TB"];
    let mut i = 0;
    while b >= 1024.0 && i < u.len() - 1 { b /= 1024.0; i += 1 }
    (if i >= 3 { format!("{b:.1}") } else { format!("{}", b.round()) }).replace('.', ",") + " " + u[i]
}
fn seg(x: Option<f64>) -> String { x.map_or("—".into(), |x| format!("{x:.1}").replace('.', ",") + " s") }
fn tempo_ligado(s: f64) -> String {
    let s = s as u64;
    let (d, h, m) = (s / 86400, s % 86400 / 3600, s % 3600 / 60);
    if d > 0 { t("%1 d %2 h").replace("%1", &d.to_string()).replace("%2", &h.to_string()) } else { t("%1 h %2 min").replace("%1", &h.to_string()).replace("%2", &m.to_string()) }
}
fn lb(k: &Kit, s: &str) -> f32 { k.largura(s, T_CORPO, true) + 32.0 }
/// Barra de uso: verde até 75%, amarela até 90%, vermelha acima.
fn barra(k: &mut Kit, pct: f32) {
    let c = k.c;
    let r = k.reservar(6.0);
    let r = ret(r.x + 64.0, r.y, r.w - 78.0, 6.0);
    if !k.visivel(r) { return }
    k.t.caixa(r, 3.0, c.superficie_alta);
    k.t.caixa(ret(r.x, r.y, r.w * (pct / 100.0).clamp(0.01, 1.0), 6.0), 3.0, if pct >= 90.0 { c.perigo } else if pct >= 75.0 { c.aviso } else { c.realce });
    k.espaco(12.0);
}

impl Saude {
    /// Linha com um botão de ação (que fica "ocupado" enquanto roda).
    #[allow(clippy::too_many_arguments)]
    fn linha_acao(&mut self, k: &mut Kit, g: char, titulo: &str, desc: &str, rotulo: &str, tipo: Tipo, ativo: bool, nome: &str, argv: &[&str], ok: &str, falha: &str) {
        let oc = self.ocupado == nome;
        let w = lb(k, rotulo);
        let a = k.linha_area(g, titulo, desc, w);
        if k.botao_se(ret(a.x, a.y + (a.h - 32.0) / 2.0, w, 32.0), rotulo, '\0', tipo, oc || ativo && self.ocupado.is_empty(), oc) {
            self.ocupado = nome.into();
            self.msgs = (ok.into(), falha.into());
            self.acao = rodar(argv);
        }
    }
}

impl Pagina for Saude {
    fn subtitulo(&self) -> String { t("Como o computador está agora e o que dá para melhorar com um clique.") }
    fn desenhar(&mut self, k: &mut Kit) {
        let c = k.c;
        if let Some(v) = self.ler.pronta() { if v.is_object() { self.s = v.clone() } self.ler = Tarefa::vazia(); self.ultimo = Instant::now() }
        if let Some((code, _)) = self.acao.pronta().cloned() {
            self.acao = Tarefa::vazia();
            self.ocupado.clear();
            if code == 0 { k.confirmar(&self.msgs.0, CHECK_CIRCLE) } else { k.confirmar(&self.msgs.1, ALERT) }
            self.ultimo = Instant::now() - Duration::from_secs(60);
        }
        if !self.ler.rodando() && self.ultimo.elapsed() >= Duration::from_secs(15) { self.ler = Tarefa::nova(ler) }
        k.atualizar_em(1000);
        let s = self.s.clone();
        let tem = s.is_object();
        let n = |v: &Value| v.as_f64();
        let servicos: Vec<Value> = s["servicos"].as_array().cloned().unwrap_or_default();

        if tem && !servicos.is_empty() {
            k.aviso(ALERT, &t(if servicos.len() == 1 { "Um serviço do sistema falhou. Veja abaixo em “Serviços”." } else { "Alguns serviços do sistema falharam. Veja abaixo em “Serviços”." }), c.aviso);
        }

        // ── resumo ──
        k.cartao("resumo", |k| {
            let titulo = if tem { t("Ligado há %1").replace("%1", &tempo_ligado(n(&s["ligado"]).unwrap_or(0.0))) } else { t("Lendo…") };
            let mut p = vec![];
            if let Some(x) = n(&s["temperatura"]).filter(|x| *x > 0.0) { p.push(t("Processador a %1 °C").replace("%1", &x.to_string())) }
            let atu = n(&s["atualizacoes"]).unwrap_or(0.0);
            p.push(if atu > 0.0 { t("%1 atualizações disponíveis").replace("%1", &atu.to_string()) } else { t("Sistema em dia") });
            let desc = if tem { p.join(" · ") } else { String::new() };
            if tem && atu > 0.0 {
                if k.linha(SPEEDOMETER, &titulo, &desc, Controle::Botao(&t("Atualizar tudo"), Tipo::Primario)) == Resposta::Clicou { soltar(&["simba-atualizar", "aplicar"]) }
            } else { k.linha_area(SPEEDOMETER, &titulo, &desc, 0.0); }
        });

        // ── disco ──
        k.secao(&t("Armazenamento"));
        let discos: Vec<Value> = s["disco"].as_array().cloned().unwrap_or_default();
        k.cartao("disco", |k| for d in &discos {
            let pct = format!("{}%", n(&d["pct"]).unwrap_or(0.0));
            let w = k.largura(&pct, T_CORPO, false) + 6.0;
            let a = k.linha_area(HARDDISK, d["nome"].as_str().unwrap_or(""), &t("%1 livres de %2").replace("%1", &bytes(n(&d["livre"]))).replace("%2", &bytes(n(&d["total"]))), w);
            k.texto(&pct, T_CORPO, false, c.texto, a, Al::Dir);
            k.espaco(-6.0);
            barra(k, n(&d["pct"]).unwrap_or(0.0) as f32);
        });

        // ── limpeza ──
        k.secao_desc(&t("Liberar espaço"), &t("Seguro: nada disso apaga seus documentos."));
        let l = &s["limpeza"];
        k.cartao("limpeza", |k| {
            let d = |x: String| if tem { x } else { String::new() };
            self.linha_acao(k, ZIP_BOX, &t("Cópias de pacotes baixados"), &d(t("%1 · guarda só a versão instalada de cada programa (para voltar atrás, use a Restauração)").replace("%1", &bytes(n(&l["cachePacotes"])))),
                &t("Limpar"), Tipo::Normal, true, "cache", &["simba-sistema", "limpar-cache"], &t("Cópias antigas apagadas"), &t("Não foi possível limpar"));
            self.linha_acao(k, FILE_DOCUMENT_OUTLINE, &t("Registros do sistema"), &d(t("%1 · guarda os registros das últimas semanas (até 200 MB)").replace("%1", &bytes(n(&l["registros"])))),
                &t("Reduzir"), Tipo::Normal, n(&l["registros"]).unwrap_or(0.0) > 220.0 * 1048576.0, "registros", &["simba-sistema", "limpar-registros"], &t("Registros reduzidos"), &t("Não foi possível reduzir"));
            let lix = n(&l["lixeira"]).unwrap_or(0.0);
            self.linha_acao(k, DELETE_OUTLINE, &t("Lixeira"), &d(if lix > 0.0 { bytes(Some(lix)) } else { t("Vazia") }),
                &t("Esvaziar"), Tipo::Perigo, lix > 0.0, "lixeira", &[BIN, "esvaziar-lixeira"], &t("Lixeira esvaziada"), &t("Não foi possível esvaziar"));
            self.linha_acao(k, IMAGE_MULTIPLE, &t("Miniaturas de imagens e vídeos"), &d(t("%1 · são refeitas quando você abrir a pasta de novo").replace("%1", &bytes(n(&l["miniaturas"])))),
                &t("Limpar"), Tipo::Normal, n(&l["miniaturas"]).unwrap_or(0.0) > 1048576.0, "miniaturas", &[BIN, "limpar-miniaturas"], &t("Miniaturas apagadas"), &t("Não foi possível limpar"));
            if k.linha(BACKUP_RESTORE, &t("Pontos de restauração"), &d(t("%1 guardados · cada um ocupa só o que mudou desde o anterior").replace("%1", &n(&l["pontos"]).unwrap_or(0.0).to_string())), Controle::Seta) == Resposta::Clicou {
                super::inicio::ir("restauracao");
            }
        });

        // ── memória ──
        let m = &s["memoria"];
        k.secao_desc(&t("Memória"), &if tem { t("%1 em uso de %2 · %3 livres").replace("%1", &bytes(n(&m["usada"]))).replace("%2", &bytes(n(&m["total"]))).replace("%3", &bytes(n(&m["disponivel"]))) } else { String::new() });
        let apps: Vec<Value> = s["apps"].as_array().cloned().unwrap_or_default();
        k.cartao("memoria", |k| {
            let swap = n(&m["swapUsada"]).unwrap_or(0.0);
            let desc = if swap > 0.0 { t("%1 guardados na memória de troca (zram)").replace("%1", &bytes(Some(swap))) } else { t("Sem uso da memória de troca") };
            if k.linha(MEMORY, &t("Uso da memória"), &desc, Controle::Botao(&t("Gerenciador de Tarefas"), Tipo::Fantasma)) == Resposta::Clicou { soltar(&["gerenciador-tarefas"]) }
            k.espaco(-6.0);
            barra(k, n(&m["pct"]).unwrap_or(0.0) as f32);
            for a in &apps {
                let procs = n(&a["processos"]).unwrap_or(1.0);
                let mem = bytes(n(&a["memoria"]));
                let w = k.largura(&mem, T_CORPO, false) + 6.0;
                let r = k.linha_area(APPLICATION, a["nome"].as_str().unwrap_or(""), &if procs > 1.0 { t("%1 processos").replace("%1", &procs.to_string()) } else { String::new() }, w);
                k.texto(&mem, T_CORPO, false, c.texto, r, Al::Dir);
            }
        });

        // ── serviços ──
        k.secao(&t("Serviços"));
        k.cartao("servicos", |k| {
            if tem && servicos.is_empty() { k.linha_area(CHECK_CIRCLE, &t("Todos os serviços funcionando"), &t("Nenhum serviço do sistema ou da sua sessão falhou"), 0.0); }
            for sv in &servicos {
                let unit = sv["unit"].as_str().unwrap_or("").to_string();
                let usuario = sv["escopo"].as_str() == Some("usuario");
                let titulo = sv["descricao"].as_str().filter(|x| !x.is_empty()).unwrap_or(&unit).to_string();
                let (l1, l2) = (t("Ver detalhes"), t("Reiniciar"));
                let (w1, w2) = (lb(k, &l1), lb(k, &l2).max(lb(k, &t("Aguarde…"))));
                let a = k.linha_area(ALERT, &titulo, &format!("{unit} · {}", t(if usuario { "da sua sessão" } else { "do sistema" })), w1 + w2 + 8.0);
                let y = a.y + (a.h - 32.0) / 2.0;
                if k.botao_em(ret(a.x, y, w1, 32.0), &l1, '\0', Tipo::Fantasma) {
                    soltar(&["simba-launch-floating-terminal-with-presentation", &format!("journalctl {}-u {unit} -n 60 --no-pager; read -rp '(Enter fecha)'", if usuario { "--user " } else { "" })]);
                }
                let oc = self.ocupado == unit;
                if k.botao_se(ret(a.x + w1 + 8.0, y, w2, 32.0), &l2, '\0', Tipo::Normal, oc || self.ocupado.is_empty(), oc) {
                    self.ocupado = unit.clone();
                    self.msgs = (t("Serviço reiniciado"), t("O serviço falhou de novo: veja os detalhes"));
                    self.acao = if usuario { rodar(&[BIN, "reiniciar-usuario", &unit]) } else { rodar(&["simba-sistema", "reiniciar-servico", &unit]) };
                }
            }
        });

        // ── inicialização ──
        let b = &s["boot"];
        k.secao_desc(&t("Inicialização"), &if tem { t("O último boot levou %1 do botão de ligar até a área de trabalho (sem contar a senha do disco).").replace("%1", &seg(n(&b["total"]))) } else { String::new() });
        k.cartao("boot", |k| {
            let partes = [
                (t("Firmware do computador"), "firmware", t("Antes do Simba: depende da placa-mãe")), (t("Carregador de inicialização"), "carregador", t("Lê o sistema do disco")),
                (t("Kernel"), "kernel", String::new()), (t("Preparação (initramfs)"), "initrd", t("Destrava o disco e monta o sistema")), (t("Serviços e área de trabalho"), "sistema", String::new()),
            ];
            for (nome, chave, desc) in partes.iter() {
                let Some(v) = n(&b["partes"][*chave]) else { continue };
                let txt = seg(Some(v));
                let w = k.largura(&txt, T_CORPO, false) + 6.0;
                let a = k.linha_area(TIMER, nome, desc, w);
                k.texto(&txt, T_CORPO, false, c.texto, a, Al::Dir);
            }
            let lentos: Vec<String> = b["lentos"].as_array().into_iter().flatten().map(|x| format!("{} ({})", x["unit"].as_str().unwrap_or("").replace(".service", ""), seg(n(&x["tempo"])))).collect();
            if !lentos.is_empty() { k.linha_area(SPEEDOMETER_SLOW, &t("Serviços mais lentos para iniciar"), &lentos.join(" · "), 0.0); }
        });
    }
}
