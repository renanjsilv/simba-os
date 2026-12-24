mod aparelhos;
mod animacao;
mod captura;
mod desfoque;
mod config;
mod desenho;
mod drm;
mod entrada;
mod estado;
mod foco;
mod geometria;
mod grupos;
mod ipc;
mod janelas;
mod monitores;
mod protocolos;
mod saida;
mod x11;

use estado::Simba;
use saida::{Res, Saida};
use smithay::reexports::{calloop::{timer::{TimeoutAction, Timer}, EventLoop}, wayland_server::Display};
use std::{path::PathBuf, sync::atomic::{AtomicU64, Ordering}, time::Duration};

const AJUDA: &str = "simba-compositor: compositor Wayland do Simba OS

  simba-compositor               escolhe sozinho: janela dentro de outra sessão, tela real num terminal
  --janela                       roda numa janela
  --tela                         assume a tela (terminal de texto ou tela de entrada)
  --invisivel [LxA]              sem tela, para testes
  --config <arquivo.lua>         padrão: ~/.config/compositor/compositor.lua
  --sem-inicio                   não abre os programas de início da configuração
  --barra <programa>             barra nativa: abre, reabre se cair e esconde a barra e os avisos antigos
  --por <segundos>               fecha sozinho depois desse tempo (para experimentar sem risco)
  --conferir                     só confere a configuração e sai
  -- <comando>                   programa para abrir junto";

fn main() {
    tracing_subscriber::fmt().with_writer(std::io::stderr)
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_env("SIMBA_LOG").unwrap_or_else(|_| "warn,simba_compositor=info".into())).init();
    if let Err(e) = rodar() {
        eprintln!("simba-compositor: {e}");
        std::process::exit(1);
    }
}

/// Com a tela tomada, um travamento deixaria o computador sem vídeo nem teclado. Se nada for
/// mostrado em 25 s ou o laço parar por 20 s, o processo sai e a tela de entrada volta.
fn proteger_tela(e: &Simba) -> Res<()> {
    static BATIDAS: AtomicU64 = AtomicU64::new(0);
    e.laco.insert_source(Timer::from_duration(Duration::from_secs(25)), |_, _, e| {
        if let Saida::Drm(d) = &e.saida { if !d.mostrou {
            tracing::error!("nenhuma imagem chegou ao monitor em 25 s; saindo");
            e.sinal.stop();
        } }
        TimeoutAction::Drop
    }).map_err(|e| e.to_string())?;
    e.laco.insert_source(Timer::immediate(), |_, _, _| {
        BATIDAS.fetch_add(1, Ordering::Relaxed);
        TimeoutAction::ToDuration(Duration::from_secs(5))
    }).map_err(|e| e.to_string())?;
    std::thread::spawn(|| {
        let mut antes = 0;
        loop {
            std::thread::sleep(Duration::from_secs(20));
            let agora = BATIDAS.load(Ordering::Relaxed);
            if agora == antes {
                eprintln!("simba-compositor: travado há 20 s; saindo para devolver a tela");
                // Seguro: sai sem rodar destrutores, que poderiam travar também
                unsafe { libc::_exit(4) }
            }
            antes = agora;
        }
    });
    Ok(())
}

// ── tela de entrada ─────────────────────────────────────────────────────────
const PORTA: &str = "/run/simba-entrada/porta";
/// A tela de entrada continua à vista, em outro terminal, enquanto a sessão se prepara?
fn atras_da_entrada() -> bool {
    let Ok(n) = std::env::var("XDG_VTNR") else { return false };
    std::fs::read_to_string("/sys/class/tty/tty0/active").is_ok_and(|t| t.trim() != format!("tty{n}"))
}
pub fn dizer_a_entrada(s: &str) -> bool {
    use std::io::Write;
    std::os::unix::net::UnixStream::connect(PORTA).and_then(|mut c| writeln!(c, "{s}")).is_ok()
}

fn rodar() -> Res<()> {
    let dentro = std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some();
    let mut modo = if dentro { "janela" } else { "tela" };
    let casa = std::env::var("HOME")?;
    let mut barra = None;
    let (mut tamanho, mut arquivo, mut inicio, mut comando) = ((1366, 768), PathBuf::from(casa).join(".config/compositor/compositor.lua"), true, vec![]);
    let mut args = std::env::args().skip(1).peekable();
    let mut conferir = false;
    let mut limite: Option<u64> = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--janela" => modo = "janela",
            "--tela" => modo = "tela",
            "--invisivel" => {
                modo = "invisivel";
                if let Some((w, h)) = args.peek().and_then(|t| t.split_once('x')).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))) { tamanho = (w, h); args.next(); }
            }
            "--config" => arquivo = args.next().ok_or("--config precisa de um arquivo")?.into(),
            "--sem-inicio" => inicio = false,
            "--barra" => barra = Some(args.next().ok_or("--barra precisa de um programa")?),
            "--conferir" => conferir = true,
            "--por" => limite = Some(args.next().and_then(|s| s.parse().ok()).ok_or("--por precisa de segundos")?),
            "--" => { comando = args.by_ref().collect(); }
            "--help" | "-h" => { println!("{AJUDA}"); return Ok(()) }
            "--version" => { println!("simba-compositor {}", env!("CARGO_PKG_VERSION")); return Ok(()) }
            o => return Err(format!("opção desconhecida: {o}\n\n{AJUDA}").into()),
        }
    }

    let barra = barra.filter(|b: &String| std::path::Path::new(b).is_file() && !b.contains('\''));
    let config = config::Config::nova(arquivo);
    if conferir {
        for e in &config.erros { println!("erro: {e}") }
        println!("{} atalhos, {} regras de janela", config.atalhos.len(), config.regras.len());
        return if config.erros.is_empty() { Ok(()) } else { Err("a configuração tem erros".into()) };
    }

    let mut laco: EventLoop<'static, Simba> = EventLoop::try_new()?;
    let display = Display::<Simba>::new()?;
    let (saida, output) = match modo {
        "invisivel" => Saida::invisivel(tamanho.0, tamanho.1).map(|(s, o)| (s, Some(o)))?,
        "janela" => Saida::janela(&laco.handle()).map(|(s, o)| (s, Some(o)))?,
        _ => {
            // computador lento: a tela de entrada fica sabendo que esta sessão está viva, no começo e com a placa pronta
            if barra.is_some() { dizer_a_entrada("vivo"); }
            let s = drm::Drm::abrir(&laco.handle(), barra.is_some() || !comando.is_empty(), barra.is_some() && atras_da_entrada())?;
            if barra.is_some() { dizer_a_entrada("vivo"); }
            (s, None)
        }
    };
    let mut e = Simba::novo(display, laco.handle(), laco.get_signal(), config, saida);
    e.preparar_gpu();
    match output { Some(o) => e.adicionar_tela(o), None => e.procurar_monitores() }
    e.abrir_ipc()?;
    e.iniciar_xwayland();
    println!("WAYLAND_DISPLAY={}\nSIMBA_INSTANCIA={}", e.soquete, e.assinatura);
    // antes dos programas de início, para ser ela quem recebe os avisos do sistema
    if let Some(b) = barra {
        e.iniciar_programa(&format!("i=0; while [ $i -lt 5 ]; do '{b}' && exit; i=$((i+1)); sleep 1; done"));
        e.barra = Some(b);
    }
    // atrás da tela de entrada só a barra e o fundo abrem; o resto espera a área de trabalho aparecer
    e.falta_inicio = inicio && matches!(&e.saida, Saida::Drm(d) if d.esta_atras());
    if e.falta_inicio { e.iniciar_programa("systemctl --user import-environment $(env | cut -d= -f1); dbus-update-activation-environment --systemd --all") }
    if inicio && !e.falta_inicio { e.config.evento("compositor.start") }
    e.executar_pendentes();
    if !comando.is_empty() { e.iniciar_programa(&comando.join(" ")) }

    if let Some(s) = limite {
        let t = Timer::from_duration(std::time::Duration::from_secs(s));
        let _ = e.laco.insert_source(t, |_, _, e| { e.sinal.stop(); TimeoutAction::Drop });
    }

    if modo == "tela" { proteger_tela(&e)? }

    laco.run(None, &mut e, |e| {
        e.espaco.refresh();
        e.popups.cleanup();
        e.agendar();
        if let Err(err) = e.dh.flush_clients() { tracing::warn!("clientes: {err}") }
    })?;
    let _ = std::fs::remove_dir_all(&e.pasta_ipc);
    Ok(())
}
