//! Vigia do papel de parede da Conta (era o laço `conta fundo vigiar`, um Python residente).
//! Lê o link do papel a cada 2 s e o fundo.json da nuvem a cada CONTA_FUNDO_INTERVALO s
//! (rclone cat); só chama o Python quando há o que fazer:
//!   link trocado               → conta fundo trocou   (grava a data e envia)
//!   1ª vez com conexão         → conta fundo inicio   (puxa e envia, fica a troca mais recente)
//!   hash da nuvem ≠ combinado  → conta fundo puxar
//! Configuração do rclone cifrada ou variáveis de teste: roda o laço antigo em Python.

use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::sync::{agora_unix, conectado_rclone, iso_para_unix, sim};
use crate::Resultado;

fn ler(p: &PathBuf) -> Value {
    std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null)
}

fn conta(acao: &str) -> Option<i32> {
    Command::new("conta").args(["fundo", acao]).stdin(Stdio::null()).status().ok().and_then(|s| s.code())
}

/// hash do fundo.json da nuvem; Err = rede/limite do Google (espera mais)
fn hash_nuvem() -> Result<String, ()> {
    let mut filho = Command::new("rclone")
        .args(["--retries", "1", "--low-level-retries", "8", "--contimeout", "5s", "cat", "conta-gdrive:Simba Conta/fundo.json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| ())?;
    let fim = Instant::now() + Duration::from_secs(90);
    let st = loop {
        match filho.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() < fim => sleep(Duration::from_millis(200)),
            _ => {
                let _ = filho.kill();
                let _ = filho.wait();
                return Err(());
            }
        }
    };
    use std::io::Read;
    let (mut out, mut err) = (String::new(), String::new());
    if let Some(mut o) = filho.stdout.take() {
        let _ = o.read_to_string(&mut out);
    }
    if let Some(mut e) = filho.stderr.take() {
        let _ = e.read_to_string(&mut err);
    }
    if !st.success() {
        let e = err.to_lowercase();
        return if e.contains("not found") || e.contains("doesn't exist") { Ok(String::new()) } else { Err(()) };
    }
    let v: Value = serde_json::from_str(&out).unwrap_or(Value::Null);
    Ok(v.get("hash").and_then(Value::as_str).unwrap_or("").to_string())
}

pub fn vigiar() -> Resultado {
    if std::env::var_os("CONTA_REMOTO").is_some() || std::env::var_os("CONTA_HOME").is_some() || conectado_rclone().is_none() {
        let e = Command::new("conta").args(["fundo", "vigiar"]).exec();
        return Err(e.into());
    }
    let home = crate::home();
    let link = home.join(".local/state/simba/current/background");
    let cfg = home.join(".config/conta/config.json");
    let estado = home.join(".local/state/conta/estado.json");
    let combinado = home.join(".local/state/conta/fundo.json");
    let intervalo: u64 = std::env::var("CONTA_FUNDO_INTERVALO").ok().and_then(|v| v.parse().ok()).unwrap_or(60);
    let ler_link = || std::fs::read_link(&link).map(|p| p.into_os_string()).unwrap_or_default();

    let mut visto = ler_link();
    let mut proxima = Instant::now();
    let mut primeira = true;
    let mut espera = intervalo;
    loop {
        let c = ler(&cfg);
        let e = ler(&estado);
        let pausado = e.get("pausado_ate").and_then(Value::as_str).and_then(iso_para_unix).is_some_and(|ate| ate > agora_unix());
        let ligado = c.get("sincronizar_fundo").map_or(true, |_| sim(&c, "sincronizar_fundo")) && sim(&c, "escolha_feita");
        if ligado && !pausado {
            let mut ok = true;
            if ler_link() != visto {
                sleep(Duration::from_secs(2)); // trocas seguidas: envia só a última
                visto = ler_link();
                ok = conta("trocou") == Some(0);
            }
            if Instant::now() >= proxima {
                if conectado_rclone() == Some(true) {
                    if primeira {
                        // 3 = ainda sem conexão de verdade: tenta de novo na próxima rodada
                        let r = conta("inicio");
                        primeira = r == Some(3);
                        ok &= matches!(r, Some(0) | Some(3));
                    } else {
                        match hash_nuvem() {
                            Ok(h) => {
                                let ja = ler(&combinado).get("hash").and_then(Value::as_str).unwrap_or("").to_string();
                                if !h.is_empty() && h != ja {
                                    ok &= conta("puxar") == Some(0);
                                }
                            }
                            Err(()) => ok = false,
                        }
                    }
                }
                visto = ler_link();
                // rede caiu, limite do Google: espera cada vez mais (até 15 min)
                espera = if ok { intervalo } else { (espera * 2).min(900) };
                proxima = Instant::now() + Duration::from_secs(espera);
            } else if !ok {
                espera = (espera * 2).min(900);
                proxima = Instant::now() + Duration::from_secs(espera);
            }
        }
        sleep(Duration::from_secs(2));
    }
}
