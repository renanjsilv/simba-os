//! Luz noturna: a programação de horário do `luz.conf` (a que Configurações › Tela grava) e os
//! pedidos `simba-shell nightlight …`. Quem colore a tela é o compositor.

use crate::{dados, compositor};
use std::time::{SystemTime, UNIX_EPOCH};

const NOITE: u32 = 4000;
const DIA: u32 = 6500;

/// Horário (minutos do dia) e temperatura; `None` = cores normais.
type Perfil = (u32, Option<u32>);
pub fn perfis(s: &str) -> Vec<Perfil> {
    let (mut l, mut dentro, mut hora, mut temp) = (vec![], false, None, None);
    for x in s.lines().map(|x| x.split('#').next().unwrap_or("").trim()) {
        if x.starts_with("profile") { (dentro, hora, temp) = (true, None, None) }
        else if x.starts_with('}') { if let (true, Some(h)) = (dentro, hora) { l.push((h, temp)) } dentro = false }
        else if let Some((k, v)) = x.split_once('=') {
            match (k.trim(), v.trim()) {
                ("time", v) => hora = v.split_once(':').and_then(|(h, m)| Some(h.trim().parse::<u32>().ok()? * 60 + m.trim().parse::<u32>().ok()?)).filter(|m| *m < 1440),
                ("temperature", v) => temp = v.parse().ok(),
                ("identity", "true" | "1" | "yes") => temp = None,
                _ => {}
            }
        }
    }
    l.sort();
    l
}
/// O que vale agora: o último que já começou; antes do primeiro do dia, o último de ontem.
pub fn vale(l: &[Perfil], minuto: u32) -> Option<Perfil> { l.iter().rev().find(|p| p.0 <= minuto).or(l.last()).copied() }
/// Minutos até o próximo começar.
fn falta(l: &[Perfil], minuto: u32) -> Option<u32> { l.iter().map(|p| (p.0 + 1440 - minuto - 1) % 1440 + 1).min() }

fn aplicar(t: Option<u32>) { compositor::luz(&t.map_or("identity".into(), |t| format!("temperature {t}"))); }

/// Dorme até o próximo horário. O relógio é o de parede: voltar da suspensão ou acertar a hora acorda na hora certa.
pub fn vigiar() {
    let pasta = dados::config().join("compositor");
    let _ = std::fs::create_dir_all(&pasta);
    let arq = pasta.join("luz.conf");
    // Seguro: descritores próprios, vivos enquanto o processo viver
    let (relogio, sinal) = unsafe { (libc::timerfd_create(libc::CLOCK_REALTIME, libc::TFD_CLOEXEC), libc::eventfd(0, libc::EFD_CLOEXEC)) };
    if relogio < 0 || sinal < 0 { return }
    // o arquivo pode ser um atalho para outra pasta: vigia as duas
    let real = std::fs::canonicalize(&arq).ok().and_then(|p| p.parent().map(Into::into)).unwrap_or(pasta.clone());
    let mut pastas = vec![pasta]; if real != pastas[0] { pastas.push(real) }
    dados::vigiar(pastas, move |_, n| if n == "luz.conf" { let v = 1u64; unsafe { libc::write(sinal, (&v as *const u64).cast(), 8); } });
    std::thread::spawn(move || {
        let mut antes: Option<Perfil> = None;
        loop {
            let l = perfis(&std::fs::read_to_string(&arq).unwrap_or_default());
            let d = dados::agora();
            let m = (d.tm_hour * 60 + d.tm_min) as u32;
            // só com cores normais não há programação: não mexe no que a pessoa ligou à mão
            let v = if l.iter().any(|p| p.1.is_some()) { vale(&l, m) } else { None };
            if v != antes { aplicar(v.and_then(|p| p.1)); antes = v }
            let n = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
            let quando = v.and_then(|_| falta(&l, m)).map_or(0, |f| n - d.tm_sec as i64 + f as i64 * 60);
            unsafe {
                let t = libc::itimerspec { it_interval: std::mem::zeroed(), it_value: libc::timespec { tv_sec: quando, tv_nsec: 0 } };
                libc::timerfd_settime(relogio, libc::TFD_TIMER_ABSTIME | libc::TFD_TIMER_CANCEL_ON_SET, &t, std::ptr::null_mut());
                let mut p = [libc::pollfd { fd: relogio, events: libc::POLLIN, revents: 0 }, libc::pollfd { fd: sinal, events: libc::POLLIN, revents: 0 }];
                libc::poll(p.as_mut_ptr(), 2, -1);
                let mut b = 0u64;
                for q in p { if q.revents != 0 { libc::read(q.fd, (&mut b as *mut u64).cast(), 8); } }
            }
        }
    });
}

/// `simba-barra luz status|toggle|enable|disable|refresh`: o mesmo que `simba-shell nightlight …` respondia.
pub fn pedido(a: &str) -> i32 {
    let t: Option<u32> = compositor::luz("temperature").chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok();
    let ligada = t.is_some_and(|t| t < 6000);
    match a {
        "status" => println!("{}", serde_json::json!({ "enabled": ligada, "temperature": t })),
        "toggle" | "enable" | "disable" => {
            let sim = a == "enable" || a == "toggle" && !ligada;
            compositor::luz(&format!("temperature {}", if sim { NOITE } else { DIA }));
            println!("{}", if sim { "enabled" } else { "disabled" });
        }
        "refresh" => {}
        _ => return 1,
    }
    0
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn programacao() {
        let l = perfis("# x\nprofile {\n    time = 20:00\n    temperature = 4000\n}\nprofile {\n time = 7:00 # manhã\n identity = true\n}\n#profile {\n# time = 9:00\n# }\n");
        assert_eq!(l, [(420, None), (1200, Some(4000))]);
        assert_eq!([vale(&l, 0), vale(&l, 420), vale(&l, 1199), vale(&l, 1300)], [Some((1200, Some(4000))), Some((420, None)), Some((420, None)), Some((1200, Some(4000)))]);
        assert_eq!([falta(&l, 419), falta(&l, 420), falta(&l, 1200)], [Some(1), Some(780), Some(660)]);
        assert_eq!(vale(&[], 5), None);
    }
}
