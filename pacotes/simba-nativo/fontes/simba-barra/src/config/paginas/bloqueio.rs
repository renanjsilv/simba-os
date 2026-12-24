//! Bloqueio e inatividade: tempos em shell.json (idle.screensaver / idle.lock) pelo bin/inatividade.
use super::*;

const AJUDANTE: &str = "/usr/share/simba-apps/configuracoes/ajudante";
const INATIVIDADE: &str = "/usr/share/simba-apps/configuracoes/inatividade";

pub fn nova() -> Box<dyn Pagina> {
    Box::new(Bloqueio { estado: Tarefa::nova(ler), salvar: Tarefa::vazia(), acao: Tarefa::vazia(), protecao: -1, bloqueio: -1, acordado: false, desligada: false })
}
struct Bloqueio { estado: Tarefa<Estado>, salvar: Tarefa<(i32, String, String)>, acao: Tarefa<()>, protecao: i64, bloqueio: i64, acordado: bool, desligada: bool }
struct Estado { protecao: Option<i64>, bloqueio: Option<i64>, acordado: Option<bool>, desligada: bool }

/// (código, saída, erro)
fn executar(cmd: &[&str]) -> (i32, String, String) {
    std::process::Command::new(cmd[0]).args(&cmd[1..]).stdin(std::process::Stdio::null()).output()
        .map(|o| (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned()))
        .unwrap_or((-1, String::new(), String::new()))
}
fn ler() -> Estado {
    let v: serde_json::Value = serde_json::from_str(&executar(&[AJUDANTE, "shell"]).1).unwrap_or_default();
    let n = |x: &serde_json::Value, p: i64| x.as_f64().map_or(p, |f| f as i64);
    let (protecao, bloqueio) = if v.is_object() { (Some(n(&v["idle"]["screensaver"], 150)), Some(n(&v["idle"]["lock"], 300))) } else { (None, None) };
    let i: serde_json::Value = serde_json::from_str(&executar(&["simba-toggle-idle", "status"]).1).unwrap_or_default();
    let acordado = i.is_object().then(|| i["enabled"].as_bool().unwrap_or(false));
    Estado { protecao, bloqueio, acordado, desligada: executar(&["simba-toggle-enabled", "screensaver-off"]).0 == 0 }
}

const TEMPOS: &[(i64, &str)] = &[(0, "Nunca"), (60, "1 minuto"), (120, "2 minutos"), (180, "3 minutos"), (300, "5 minutos"), (600, "10 minutos"),
    (900, "15 minutos"), (1200, "20 minutos"), (1800, "30 minutos"), (2700, "45 minutos"), (3600, "1 hora"), (7200, "2 horas")];
fn opcoes_com(atual: i64) -> Vec<(i64, String)> {
    let mut o: Vec<(i64, String)> = TEMPOS.iter().map(|(v, r)| (*v, t(r))).collect();
    if atual > 0 && !o.iter().any(|x| x.0 == atual) {
        o.push((atual, format!("{}{}", if atual % 60 == 0 { format!("{} min", atual / 60) } else { format!("{atual} s") }, t(" (personalizado)"))));
        o.sort_by_key(|x| x.0);
    }
    o
}
fn texto(s: i64) -> String {
    if s <= 0 { return t("nunca") }
    if s < 60 { return format!("{s} s") }
    if s < 3600 { return format!("{} min", (s as f64 / 60.0).round()) }
    let h = if s % 3600 != 0 { format!("{:.1}", s as f64 / 3600.0) } else { format!("{}", s / 3600) };
    format!("{} h", if crate::dados::portugues() { h.replace('.', ",") } else { h })
}

impl Bloqueio {
    fn carregar(&mut self) { self.estado = Tarefa::nova(ler) }
    fn salvar(&mut self, p: i64, b: i64) {
        let (p, b) = (p.to_string(), b.to_string());
        self.salvar = Tarefa::nova(move || executar(&[INATIVIDADE, &p, &b]));
    }
    fn rodar_e_recarregar(&mut self, cmd: &'static [&'static str]) { self.acao = Tarefa::nova(move || { executar(cmd); }) }
}

impl Pagina for Bloqueio {
    fn subtitulo(&self) -> String { t("Quando a proteção de tela entra e quando o computador pede a senha. Os tempos contam a partir do momento em que você para de usar o computador.") }
    fn desenhar(&mut self, k: &mut Kit) {
        let c = k.c;
        if let Some(e) = self.estado.pronta() {
            if let Some(p) = e.protecao.take() { self.protecao = p }
            if let Some(b) = e.bloqueio.take() { self.bloqueio = b }
            if let Some(a) = e.acordado.take() { self.acordado = a }
            self.desligada = e.desligada;
        }
        if let Some((codigo, _, erro)) = self.salvar.pronta().cloned() {
            self.salvar = Tarefa::vazia();
            self.carregar();
            if codigo == 0 { k.confirmar(&t("Tempos de inatividade salvos"), TIMER) } else { let e = erro.trim().to_string(); k.confirmar(&if e.is_empty() { t("Falhou") } else { e }, ALERT) }
        }
        if self.acao.pronta().is_some() { self.acao = Tarefa::vazia(); self.carregar() }

        // ── linha do tempo: uma trilha por evento ──
        let r = k.reservar(36.0 + 20.0 + 2.0 * 14.0 + 2.0 * 22.0);
        if k.visivel(r) {
            k.t.caixa(r, c.raio_grande, c.superficie);
            k.t.borda(r, c.raio_grande, c.linha);
            let x = r.x + 20.0;
            let w = r.w - 40.0;
            let mut y = r.y + 18.0;
            k.texto(&t("Depois que você para de usar o computador"), T_LEGENDA + 1.0, false, c.texto2, ret(x, y, w, 20.0), Al::Esq);
            if self.acordado { k.texto(&t("Manter acordado ligado: nada disso acontece"), T_LEGENDA + 1.0, false, c.aviso, ret(x, y, w, 20.0), Al::Dir); }
            y += 20.0 + 14.0;
            let maximo = (600.max(self.protecao).max(self.bloqueio)) as f32 * 1.1;
            for (tempo, rotulo, g) in [(self.protecao, t("Proteção de tela"), MONITOR_SCREENSHOT), (self.bloqueio, t("Bloqueio com senha"), LOCK)] {
                let nunca = tempo <= 0;
                let cor = if nunca { c.texto3 } else { c.texto };
                k.glifo(g, 16.0, cor, ret(x, y, 18.0, 22.0));
                k.texto(&rotulo, T_CORPO, false, cor, ret(x + 30.0, y, 150.0, 22.0), Al::Esq);
                let tr = ret(x + 30.0 + 150.0 + 12.0, y + 9.0, w - 30.0 - 150.0 - 12.0 - 64.0 - 12.0, 4.0);
                k.t.caixa(tr, 2.0, c.superficie_max);
                if !nunca && tempo > 0 {
                    let lw = (tr.w * (tempo as f32 / maximo).min(1.0)).max(10.0);
                    k.t.caixa(ret(tr.x, tr.y, lw, 4.0), 2.0, c.realce);
                    k.t.caixa(ret(tr.x + lw - 10.0, tr.y - 3.0, 10.0, 10.0), if c.raio > 0.0 { 5.0 } else { 1.0 }, c.realce);
                }
                let s = if tempo < 0 { String::new() } else { texto(tempo) };
                k.texto(&s, T_CORPO, false, c.texto2, ret(x + w - 64.0, y, 64.0, 22.0), Al::Dir);
                y += 22.0 + 14.0;
            }
        }
        k.espaco(8.0);

        k.secao(&t("Tempos"));
        let (p, b) = (self.protecao, self.bloqueio);
        let mut salvar = None;
        let acordado = self.acordado;
        let mut mudar = None;
        k.cartao("tempos", |k| {
            let o = opcoes_com(p);
            let rot: Vec<String> = o.iter().map(|x| x.1.clone()).collect();
            let i = o.iter().position(|x| x.0 == p).unwrap_or(usize::MAX);
            let desc = if p == 0 { t("Desativada") } else { format!("{}{}{}", t("A animação do Simba aparece depois de "), texto(p), t(" parado")) };
            if let Resposta::Escolheu(n) = k.linha(MONITOR_SCREENSHOT, &t("Proteção de tela após"), &desc, Controle::Selecao(&rot, i)) { salvar = Some((o[n].0, b)) }
            let o = opcoes_com(b);
            let rot: Vec<String> = o.iter().map(|x| x.1.clone()).collect();
            let i = o.iter().position(|x| x.0 == b).unwrap_or(usize::MAX);
            let desc = if b == 0 { t("Nunca bloqueia sozinho") } else { format!("{}{}{}", t("Pede a senha depois de "), texto(b), t(" parado")) };
            if let Resposta::Escolheu(n) = k.linha(LOCK_CLOCK, &t("Bloquear após"), &desc, Controle::Selecao(&rot, i)) { salvar = Some((p, o[n].0)) }
            if let Resposta::Ligou(v) = k.linha(COFFEE, &t("Manter acordado"), &t("Ignora os tempos acima até você desligar (ex.: apresentação, download longo)"), Controle::Interruptor(acordado)) { mudar = Some(v) }
        });
        if let Some((p, b)) = salvar { self.salvar(p, b) }
        if let Some(v) = mudar {
            self.acordado = v;
            self.rodar_e_recarregar(if v { &["simba-toggle-idle", "stay-awake"] } else { &["simba-toggle-idle", "allow-idle"] });
        }

        k.secao(&t("Proteção de tela"));
        let desligada = self.desligada;
        let mut alternar = false;
        k.cartao("protecao", |k| {
            if let Resposta::Ligou(_) = k.linha(MONITOR_SCREENSHOT, &t("Permitir a proteção de tela"), &t("Desligada, a tela só bloqueia (sem a animação)"), Controle::Interruptor(!desligada)) { alternar = true }
            if k.linha(PLAY, &t("Ver a proteção de tela agora"), &t("Mexa o mouse ou aperte uma tecla para sair"), Controle::Botao(&t("Iniciar"), Tipo::Normal)) == Resposta::Clicou {
                soltar(&["bash", "-c", "sleep 0.4; simba-launch-screensaver force"]);
            }
            let (ed, im) = (t("Editar"), t("Imagem…"));
            let (we, wi) = (k.largura(&ed, T_CORPO, true) + 32.0, k.largura(&im, T_CORPO, true) + 32.0);
            let a = k.linha_area(FORMAT_TEXT, &t("Texto da proteção de tela"), &t("O letreiro em arte ASCII"), we + wi + 36.0 + 16.0);
            let y = a.y + (a.h - 32.0) / 2.0;
            if k.botao_em(ret(a.x, y, we, 32.0), &ed, '\0', Tipo::Normal) { soltar(&["simba-branding-screensaver", "text"]) }
            if k.botao_em(ret(a.x + we + 8.0, y, wi, 32.0), &im, '\0', Tipo::Normal) { soltar(&["simba-branding-screensaver", "image"]) }
            if k.botao_em(ret(a.dir() - 36.0, y, 36.0, 32.0), "", BACKUP_RESTORE, Tipo::Fantasma) { soltar(&["simba-branding-screensaver", "reset"]) }
        });
        if alternar { self.desligada = !desligada; self.rodar_e_recarregar(&["simba-toggle-screensaver"]) }

        k.secao(&t("Tela de bloqueio"));
        k.cartao("bloqueio", |k| {
            let bl = t("Bloquear");
            let wb = k.largura(&bl, T_CORPO, true) + 56.0;
            let a = k.linha_area(LOCK, &t("Bloquear agora"), &t("Também com Super+Ctrl+L ou pelo menu do sistema"), wb);
            if k.botao_em(ret(a.x, a.y + (a.h - 32.0) / 2.0, wb, 32.0), &bl, LOCK, Tipo::Primario) { soltar(&["bash", "-c", "sleep 0.3; simba-system-lock"]) }
            if k.linha(EYE_OUTLINE, &t("Ver como fica a tela de bloqueio"), &t("Usa o papel de parede desfocado e as cores do tema. Clique para fechar a prévia."), Controle::Botao(&t("Visualizar"), Tipo::Normal)) == Resposta::Clicou {
                soltar(&["bash", "-c", "simba-shell lock preview >/dev/null; sleep 8; simba-shell lock hidePreview >/dev/null"]);
            }
        });
    }
}
