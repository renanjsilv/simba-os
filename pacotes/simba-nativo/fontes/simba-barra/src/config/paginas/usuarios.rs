//! Contas › Usuários: outras pessoas nesta máquina (simba-usuarios).
//! Criar e apagar pedem a senha de administrador (pkexec).
use super::*;
use serde_json::Value;
use std::time::{Duration, Instant};

pub fn nova() -> Box<dyn Pagina> {
    Box::new(Usuarios {
        lista: vec![], ler: Tarefa::nova(ler), ultimo: Instant::now(), reiniciar: false,
        novo_aberto: false, criando: Tarefa::vazia(), erro_novo: String::new(), nome: String::new(), login: String::new(), senha: String::new(), senha2: String::new(),
        admin: false, login_editado: false, apagando: String::new(), apagar_arquivos: true, apagar: Tarefa::vazia(),
        foto_escolher: Tarefa::vazia(), foto: Tarefa::vazia(), versao_foto: 0,
    })
}
struct Usuarios {
    lista: Vec<Value>, ler: Tarefa<(Vec<Value>, bool)>, ultimo: Instant, reiniciar: bool,
    novo_aberto: bool, criando: Tarefa<(i32, String, String)>, erro_novo: String, nome: String, login: String, senha: String, senha2: String,
    admin: bool, login_editado: bool, apagando: String, apagar_arquivos: bool, apagar: Tarefa<(i32, String, String)>,
    foto_escolher: Tarefa<(i32, String)>, foto: Tarefa<(i32, String, String)>, versao_foto: u32,
}

fn ler() -> (Vec<Value>, bool) {
    let l = serde_json::from_str::<Value>(&crate::dados::saida(&["simba-usuarios", "listar"])).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
    let sessao = std::env::var("XDG_SESSION_ID").unwrap_or_default();
    let vt = if sessao.is_empty() { String::new() } else { crate::dados::saida(&["loginctl", "show-session", &sessao, "-p", "VTNr", "--value"]) };
    (l, vt.trim() == "1")
}
/// Roda com texto na entrada padrão: (código, saída, erros).
fn rodar_com(cmd: Vec<String>, entrada: String) -> Tarefa<(i32, String, String)> {
    Tarefa::nova(move || {
        use std::{io::Write, process::{Command, Stdio}};
        let Ok(mut p) = Command::new(&cmd[0]).args(&cmd[1..]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() else { return (-1, String::new(), String::new()) };
        if let Some(mut e) = p.stdin.take() { let _ = e.write_all(entrada.as_bytes()); }
        p.wait_with_output().map(|o| (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())).unwrap_or((-1, String::new(), String::new()))
    })
}
fn v(cmd: &[&str]) -> Vec<String> { cmd.iter().map(|s| s.to_string()).collect() }

/// "Ana Lima" → "ana"
fn sugerir_login(nome: &str) -> String {
    const DE: &str = "áàâãäåéèêëíìîïóòôõöúùûüçñýÿ";
    const PARA: &str = "aaaaaaeeeeiiiiooooouuuucnyy";
    let p = nome.split_whitespace().next().unwrap_or("").to_lowercase();
    let mut s: String = p.chars().map(|c| DE.chars().position(|d| d == c).and_then(|i| PARA.chars().nth(i)).unwrap_or(c))
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_' || *c == '-').collect();
    if s.starts_with(|c: char| c.is_ascii_digit() || c == '-') { s.insert(0, 'u') }
    s.chars().take(32).collect()
}
fn login_valido(l: &str) -> bool {
    let mut c = l.chars();
    c.next().is_some_and(|p| p.is_ascii_lowercase() || p == '_') && l.chars().count() <= 32 && c.all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || x == '_' || x == '-')
}

/// Botão com estado: desligado fica apagado e não responde.
fn largura_botao(k: &Kit, s: &str, g: char) -> f32 { k.largura(s, T_CORPO, true) + 32.0 + if g != '\0' { 24.0 } else { 0.0 } }

impl Usuarios {
    fn problema(&self) -> String {
        if self.nome.trim().is_empty() { return t("Digite o nome da pessoa.") }
        if !login_valido(&self.login) { return t("O nome de usuário usa só letras minúsculas sem acento, números, - e _.") }
        if self.lista.iter().any(|u| u["login"].as_str() == Some(&self.login)) { return t("Esse nome de usuário já existe.") }
        if self.senha.chars().count() < 4 { return t("A senha precisa ter pelo menos 4 caracteres.") }
        if self.senha != self.senha2 { return t("As senhas não são iguais.") }
        String::new()
    }
    fn limpar_novo(&mut self) { self.nome.clear(); self.login.clear(); self.senha.clear(); self.senha2.clear(); self.admin = false; self.login_editado = false; self.erro_novo.clear() }
    fn criar(&mut self) {
        if !self.problema().is_empty() || self.criando.rodando() { return }
        self.erro_novo.clear();
        self.criando = rodar_com(v(&["pkexec", "/usr/bin/simba-usuarios", "criar", &self.login, self.nome.trim(), if self.admin { "sim" } else { "nao" }]), format!("{}\n", self.senha));
    }
    /// Foto redonda de 36 px: a sua (~/.face) ou a que o simba-usuarios guardou para a tela de entrada.
    fn avatar(&self, k: &mut Kit, r: Ret, u: &Value) {
        let c = k.c;
        let nome = u["nome"].as_str().unwrap_or("");
        let ini: String = nome.chars().next().map(|x| x.to_uppercase().collect()).unwrap_or_default();
        let atual = u["atual"].as_bool().unwrap_or(false);
        let arq = if atual { crate::dados::casa().join(".face") } else { std::path::PathBuf::from(format!("/var/lib/simba/entrada/{}.foto", u["login"].as_str().unwrap_or(""))) };
        if arq.exists() && k.t.redonda(&arq.to_string_lossy(), r) { return }
        k.t.caixa(r, r.w / 2.0, if atual { c.superficie_max } else { c.realce });
        k.t.texto(&ini, T_CORPO, true, if atual { c.texto } else { c.sobre_realce }, r, Al::Meio);
    }
}

impl Pagina for Usuarios {
    fn subtitulo(&self) -> String { t("Cada pessoa tem a própria área de trabalho, arquivos e configurações. Com mais de uma conta, o computador pergunta quem vai entrar ao ligar e na tela de bloqueio.") }
    fn desenhar(&mut self, k: &mut Kit) {
        let c = k.c;
        // ── tarefas ──
        if let Some((l, r)) = self.ler.pronta().cloned() { self.lista = l; self.reiniciar = r; self.ler = Tarefa::vazia(); self.ultimo = Instant::now() }
        let mut reler = false;
        if let Some((code, _, err)) = self.criando.pronta().cloned() {
            self.criando = Tarefa::vazia();
            if code == 0 { let n = self.nome.trim().to_string(); self.limpar_novo(); self.novo_aberto = false; k.confirmar(&(t("Conta criada: ") + &n), ACCOUNT) }
            else if code != 126 && code != 127 { self.erro_novo = Some(err.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| t("Não foi possível criar a conta.")) }
            reler = true;
        }
        if let Some((code, _, err)) = self.apagar.pronta().cloned() {
            self.apagar = Tarefa::vazia();
            let nome = self.lista.iter().find(|u| u["login"].as_str() == Some(&self.apagando)).and_then(|u| u["nome"].as_str()).unwrap_or("").to_string();
            if code == 0 { self.apagando.clear(); k.confirmar(&(t("Conta apagada: ") + &nome), DELETE_OUTLINE) }
            else if code != 126 && code != 127 { k.confirmar(&(t("Não foi possível apagar: ") + &Some(err.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or(code.to_string())), ALERT) }
            reler = true;
        }
        if let Some((code, o)) = self.foto_escolher.pronta().cloned() {
            self.foto_escolher = Tarefa::vazia();
            let p = o.lines().next().unwrap_or("").trim().trim_start_matches("file://").replace("%20", " ");
            if code == 0 && !p.is_empty() { self.foto = rodar_com(v(&["simba-usuarios", "foto", &p]), String::new()) }
        }
        if let Some((code, _, err)) = self.foto.pronta().cloned() {
            self.foto = Tarefa::vazia();
            k.t.imagens.esquecer_de(&crate::dados::casa().join(".face").to_string_lossy());
            if code == 0 { self.versao_foto += 1; k.confirmar(&t("Foto da conta atualizada"), ACCOUNT) }
            else if !err.trim().is_empty() || code > 0 { k.confirmar(&Some(err.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| t("Não foi possível usar essa imagem")), ALERT) }
        }
        if reler { self.ultimo = Instant::now() - Duration::from_secs(60) }
        if !self.ler.rodando() && self.ultimo.elapsed() >= Duration::from_secs(8) { self.ler = Tarefa::nova(ler) }
        k.atualizar_em(1000);

        if self.lista.len() > 1 && self.reiniciar {
            k.aviso(ALERT, &t("Reinicie o computador uma vez para ativar a troca de usuário. Esta sessão entrou pelo login automático, que fica desligado a partir de agora."), c.aviso);
            let b = t("Reiniciar agora");
            if k.botao(&b, '\0', Tipo::Normal) { soltar(&["systemctl", "reboot"]) }
            k.espaco(6.0);
        }

        // ── contas ──
        k.secao(&t("Contas neste computador"));
        let lista = self.lista.clone();
        k.cartao("contas", |k| for u in &lista {
            let s = |x: &str| u[x].as_str().unwrap_or("").to_string();
            let atual = u["atual"].as_bool().unwrap_or(false);
            let login = s("login");
            let titulo = s("nome") + &if atual { t("  · você") } else { String::new() };
            let desc = format!("{} · {}{}", login, t(if u["admin"].as_bool().unwrap_or(false) { "Administrador" } else { "Usuário padrão" }),
                if !u["sessao"].as_str().unwrap_or("").is_empty() && !atual { t(" · com sessão aberta") } else { String::new() });
            let bts: Vec<(String, char, Tipo)> = if atual { vec![(t("Alterar foto"), '\0', Tipo::Normal), (t("Remover foto"), '\0', Tipo::Fantasma)] }
                else { vec![(t("Trocar para"), '\0', Tipo::Normal), (t("Apagar"), DELETE_OUTLINE, Tipo::Fantasma)] };
            let ws: Vec<f32> = bts.iter().map(|b| largura_botao(k, &b.0, b.1)).collect();
            let total = ws.iter().sum::<f32>() + 8.0 * ws.len() as f32 + 36.0;
            let a = k.linha_area(ACCOUNT, &titulo, &desc, total);
            self.avatar(k, ret(a.x, a.y + (a.h - 36.0) / 2.0, 36.0, 36.0), u);
            let mut x = a.x + 44.0;
            for (i, (texto, g, tipo)) in bts.iter().enumerate() {
                if k.botao_em(ret(x, a.y + (a.h - 32.0) / 2.0, ws[i], 32.0), texto, *g, *tipo) {
                    match (atual, i) {
                        (true, 0) => if !self.foto_escolher.rodando() { self.foto_escolher = rodar(&["simba-file-select", "--title", &t("Escolher foto da conta"), "--extensions", "png jpg jpeg webp bmp"]) },
                        (true, _) => self.foto = rodar_com(v(&["simba-usuarios", "foto", "--remover"]), String::new()),
                        (false, 0) => soltar(&["simba-usuarios", "trocar", &login]),
                        _ => { self.apagar_arquivos = true; self.apagando = login.clone() }
                    }
                }
                x += ws[i] + 8.0;
            }
            if self.apagando == login {
                let (x0, w0) = (k.x, k.w);
                (k.x, k.w) = (x0 + 12.0, w0 - 24.0);
                let txt = format!("{}{}", if !u["sessao"].as_str().unwrap_or("").is_empty() { t("A sessão aberta dessa pessoa será fechada. ") } else { String::new() },
                    t(if self.apagar_arquivos { "Todos os arquivos dela (Documentos, Imagens, Downloads…) serão apagados. Isso não pode ser desfeito." } else { "A conta some, mas a pasta pessoal fica em /home para você copiar o que quiser." }));
                k.aviso(ALERT, &txt, c.perigo);
                let r = k.reservar(36.0);
                if let Some(n) = k.interruptor(ret(r.x, r.y + 7.0, 44.0, 22.0), self.apagar_arquivos) { self.apagar_arquivos = n }
                let (l1, l2) = (t("Apagar conta"), t("Cancelar"));
                let (w1, w2) = (largura_botao(k, &l1, '\0'), largura_botao(k, &l2, '\0'));
                k.texto(&t("Apagar também os arquivos"), T_CORPO, false, c.texto, ret(r.x + 54.0, r.y, r.w - 54.0 - w1 - w2 - 20.0, 36.0), Al::Esq);
                let ocupado = self.apagar.rodando();
                if k.botao_se(ret(r.dir() - w1, r.y + 2.0, w1, 32.0), &l1, '\0', Tipo::Perigo, true, ocupado) {
                    let mut a = v(&["pkexec", "/usr/bin/simba-usuarios", "remover", &login]);
                    if !self.apagar_arquivos { a.push("--manter-arquivos".into()) }
                    self.apagar = rodar_com(a, String::new());
                }
                if k.botao_em(ret(r.dir() - w1 - 10.0 - w2, r.y + 2.0, w2, 32.0), &l2, '\0', Tipo::Normal) { self.apagando.clear() }
                k.espaco(12.0);
                (k.x, k.w) = (x0, w0);
            }
        });

        // ── outras pessoas ──
        k.secao(&t("Outras pessoas"));
        k.cartao("novo", |k| {
            let rotulo = t("Adicionar conta");
            let w = if self.novo_aberto { 0.0 } else { largura_botao(k, &rotulo, '\0') };
            let a = k.linha_area(PLUS_CIRCLE, &t("Adicionar outra pessoa"), &t("Cria uma conta com nome e senha · pede a senha de administrador"), w);
            if !self.novo_aberto && k.botao_em(ret(a.x, a.y + (a.h - 32.0) / 2.0, w, 32.0), &rotulo, '\0', Tipo::Primario) {
                self.limpar_novo();
                self.novo_aberto = true;
                k.m.foco = Some("u-nome".into());
            }
            if !self.novo_aberto { return }
            let (x0, w0) = (k.x, k.w);
            (k.x, k.w) = (x0 + 16.0, w0 - 32.0);
            let rotulos = [t("Nome"), t("Nome de usuário"), t("Senha"), t("Repita a senha")];
            let lw = rotulos.iter().map(|s| k.largura(s, T_CORPO, false)).fold(0.0, f32::max) + 12.0;
            let ids = ["u-nome", "u-login", "u-senha", "u-senha2"];
            for (i, rot) in rotulos.iter().enumerate() {
                let r = k.reservar(36.0);
                k.texto(rot, T_CORPO, false, c.texto, ret(r.x, r.y, lw, 34.0), Al::Esq);
                let campo = ret(r.x + lw, r.y, r.w - lw, 34.0);
                let dica = match i { 0 => t("Ex.: Ana Lima"), 1 => t("ex.: ana"), _ => String::new() };
                let enter = match i {
                    0 => { let antes = self.nome.clone(); let e = k.campo(ids[0], campo, &mut self.nome, &dica, false); if self.nome != antes && !self.login_editado { self.login = sugerir_login(&self.nome) } e }
                    1 => { let antes = self.login.clone(); let e = k.campo(ids[1], campo, &mut self.login, &dica, false); if self.login != antes { self.login_editado = true } e }
                    2 => k.campo(ids[2], campo, &mut self.senha, "", true),
                    _ => k.campo(ids[3], campo, &mut self.senha2, "", true),
                };
                if enter { if i < 3 { k.m.foco = Some(ids[i + 1].into()) } else { self.criar() } }
                k.espaco(8.0);
            }
            let r = k.reservar(36.0);
            if let Some(n) = k.interruptor(ret(r.x, r.y + 7.0, 44.0, 22.0), self.admin) { self.admin = n }
            k.texto(&t("Administrador — pode instalar programas, mudar o sistema e criar ou apagar contas"), T_CORPO, false, c.texto, ret(r.x + 54.0, r.y, r.w - 54.0, 36.0), Al::Esq);
            let problema = self.problema();
            let msg = if !self.erro_novo.is_empty() { self.erro_novo.clone() } else if !self.nome.is_empty() || !self.senha.is_empty() { problema.clone() } else { String::new() };
            if !msg.is_empty() { k.paragrafo(&msg, T_CORPO, if self.erro_novo.is_empty() { c.texto3 } else { c.perigo }) }
            k.espaco(4.0);
            let r = k.reservar(36.0);
            let (l1, l2) = (t("Criar conta"), t("Cancelar"));
            let (w1, w2) = (largura_botao(k, &l1, '\0'), largura_botao(k, &l2, '\0'));
            let ocupado = self.criando.rodando();
            if k.botao_se(ret(r.dir() - w1, r.y + 2.0, w1, 32.0), &l1, '\0', Tipo::Primario, problema.is_empty(), ocupado) { self.criar() }
            if k.botao_em(ret(r.dir() - w1 - 10.0 - w2, r.y + 2.0, w2, 32.0), &l2, '\0', Tipo::Normal) { self.limpar_novo(); self.novo_aberto = false; k.m.foco = None }
            k.espaco(12.0);
            (k.x, k.w) = (x0, w0);
        });

        if self.lista.len() > 1 {
            k.aviso(INFORMATION_OUTLINE, &t("Com mais de uma conta, o login automático fica desligado: ao ligar o computador, cada pessoa escolhe a própria conta e digita a senha."), c.realce);
        }
    }
}
