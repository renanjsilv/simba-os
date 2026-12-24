//! `area-listar <script area> <pasta> [--ocultos] [--lixeira]`: a lista de ícones da Área de
//! trabalho com cache. A barra relista a cada 15 s e a cada mudança; o `area listar` em Python
//! custa ~70 ms. Aqui se tira uma "impressão digital" barata (stat da pasta, de cada item, da
//! Lixeira, dos campos do estado da Conta que a lista usa, do cache de ícones e do dconf, onde mora o tema) e, se nada
//! mudou, a resposta anterior sai do cache em $XDG_RUNTIME_DIR. Senão roda o script e guarda.
//! Sem cache (resposta depende do relógio ou do rclone): ~/Nuvem e, sincronizando, arquivo recente.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::Command;

use crate::Resultado;

fn carimbo(h: &mut DefaultHasher, p: &Path) {
    match std::fs::symlink_metadata(p) {
        Ok(m) => (m.mtime(), m.mtime_nsec(), m.size(), m.mode(), m.ino()).hash(h),
        Err(_) => 0u8.hash(h),
    }
}

fn impressao(args: &[String], pasta: &Path) -> Option<u64> {
    let home = crate::home();
    if pasta.starts_with(home.join("Nuvem")) {
        return None; // "disponível offline" depende do cache do rclone
    }
    let estado = home.join(".local/state/conta/estado.json");
    let e: serde_json::Value = std::fs::read_to_string(&estado).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let sincronizando = crate::sync::sim(&e, "sincronizando");
    let agora = crate::sync::agora_unix();
    let mut h = DefaultHasher::new();
    args.hash(&mut h);
    for v in ["SIMBA_IDIOMA", "LC_ALL", "LC_MESSAGES", "LANG", "XDG_DATA_HOME"] {
        std::env::var_os(v).hash(&mut h);
    }
    let mut nomes: Vec<_> = std::fs::read_dir(pasta).ok()?.filter_map(|e| e.ok().map(|e| e.file_name())).collect();
    nomes.sort();
    for n in &nomes {
        n.hash(&mut h);
        let p = pasta.join(n);
        carimbo(&mut h, &p);
        if sincronizando && std::fs::symlink_metadata(&p).is_ok_and(|m| agora - m.mtime() < 130) {
            return None; // "Sincronizando…" vale nos 2 primeiros minutos do arquivo: depende do relógio
        }
        if let Ok(m) = std::fs::metadata(&p) {
            (m.mtime(), m.is_dir()).hash(&mut h); // destino de links
        }
    }
    carimbo(&mut h, pasta);
    let dados = std::env::var_os("XDG_DATA_HOME").map(Into::into).unwrap_or_else(|| home.join(".local/share"));
    // do estado da Conta o "area listar" só lê estes campos; o arquivo em si é reescrito a
    // cada segundo durante a sincronização (progresso), o que zerava o cache e rodava o
    // Python ~1×/s por minutos a cada 5 min
    for k in ["sincronizando", "pausado", "pausado_ate", "resultado"] {
        e.get(k).map(|v| v.to_string()).hash(&mut h);
    }
    for p in [
        dados.join("Trash/files"),
        home.join(".config/conta/config.json"),
        home.join(".cache/configuracoes/icones.json"),
        crate::config_dir().join("dconf/user"),
    ] {
        carimbo(&mut h, &p);
    }
    Some(h.finish())
}

pub fn listar() -> Resultado {
    let args: Vec<String> = std::env::args().skip(2).collect();
    let (Some(script), Some(pasta)) = (args.first(), args.get(1)) else {
        return Err("uso: simba-residente area-listar <script area> <pasta> [--ocultos] [--lixeira]".into());
    };
    let antes = impressao(&args, Path::new(pasta));
    let dir = crate::runtime_dir().join("simba-area");
    let mut hn = DefaultHasher::new();
    args.hash(&mut hn);
    let cache = dir.join(format!("{:016x}.json", hn.finish()));
    if let Some(i) = antes {
        if let Ok(t) = std::fs::read_to_string(&cache) {
            if let Some((cab, corpo)) = t.split_once('\n') {
                if cab == format!("{i:016x}") {
                    std::io::stdout().write_all(corpo.as_bytes())?;
                    return Ok(());
                }
            }
        }
    }
    let mut cmd = Command::new(script);
    cmd.arg("listar").args(&args[1..]);
    let r = cmd.output()?;
    std::io::stdout().write_all(&r.stdout)?;
    std::io::stderr().write_all(&r.stderr)?;
    if !r.status.success() {
        let _ = std::fs::remove_file(&cache);
        std::process::exit(r.status.code().unwrap_or(1));
    }
    if let Some(i) = antes {
        let _ = std::fs::create_dir_all(&dir);
        let tmp = cache.with_extension("tmp");
        let mut conteudo = format!("{i:016x}\n").into_bytes();
        conteudo.extend_from_slice(&r.stdout);
        if std::fs::write(&tmp, conteudo).is_ok() {
            let _ = std::fs::rename(&tmp, &cache);
        }
    }
    Ok(())
}
