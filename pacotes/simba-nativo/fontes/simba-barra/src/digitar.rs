//! `simba-digitar`: digita um texto ou aperta teclas no programa em foco, em qualquer layout e com acentos.
//! `simba-digitar [-M mod] [-m mod] [-k tecla] [-P tecla] [-p tecla] [-s ms] [-d ms] [--] texto… | -`
//! Cada letra ganha uma tecla só dela num teclado virtual, no lugar em que o teclado de verdade a teria: programas que olham a
//! posição da tecla (e não a letra) também entendem.

use smithay_client_toolkit::reexports::{
    client::{globals::{registry_queue_init, GlobalListContents}, protocol::{wl_keyboard::KeymapFormat, wl_registry, wl_seat::WlSeat}, Connection, Dispatch, EventQueue, Proxy, QueueHandle},
    protocols_misc::zwp_virtual_keyboard_v1::client::{zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1 as Gerente, zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1 as Teclado},
};
use std::{io::{Read, Seek, Write}, os::fd::AsFd, time::{Duration, Instant}};

struct Nada;
macro_rules! mudo { ($($t:ty: $d:ty),*) => { $(impl Dispatch<$t, $d> for Nada { fn event(_: &mut Self, _: &$t, _: <$t as Proxy>::Event, _: &$d, _: &Connection, _: &QueueHandle<Self>) {} })* } }
mudo!(wl_registry::WlRegistry: GlobalListContents, WlSeat: (), Gerente: (), Teclado: ());

#[derive(Clone, PartialEq, Debug)]
enum Passo { Toque(String), Desce(String), Sobe(String), Mod(u32, bool), Espera(u64) }

const LETRAS: &str = "1234567890-= \tqwertyuiop[]\r asdfghjkl;'` \\zxcvbnm,./";
const NOMES: [(&str, u32); 40] = [
    ("Escape", 1), ("BackSpace", 14), ("Tab", 15), ("Return", 28), ("Control_L", 29), ("Shift_L", 42), ("Shift_R", 54), ("Alt_L", 56), ("space", 57), ("Caps_Lock", 58),
    ("F1", 59), ("F2", 60), ("F3", 61), ("F4", 62), ("F5", 63), ("F6", 64), ("F7", 65), ("F8", 66), ("F9", 67), ("F10", 68), ("F11", 87), ("F12", 88),
    ("KP_Enter", 96), ("Control_R", 97), ("Print", 99), ("Alt_R", 100), ("Home", 102), ("Up", 103), ("Page_Up", 104), ("Prior", 104), ("Left", 105), ("Right", 106),
    ("End", 107), ("Down", 108), ("Page_Down", 109), ("Next", 109), ("Insert", 110), ("Delete", 111), ("Super_L", 125), ("Menu", 127),
];
/// Quantas teclas diferentes cabem num mapa (o X11 só conhece códigos até 255).
const CABEM: usize = 90;

fn simbolo(c: char) -> String {
    match c { '\n' | '\r' => "Return".into(), '\t' => "Tab".into(), '\u{8}' => "BackSpace".into(), '\u{1b}' => "Escape".into(), ' ' => "space".into(), c => format!("U{:04X}", c as u32) }
}
fn posicao(s: &str) -> Option<u32> {
    if let Some(n) = NOMES.iter().find(|n| n.0 == s) { return Some(n.1) }
    let c = s.strip_prefix('U').and_then(|h| (h.len() >= 4).then(|| u32::from_str_radix(h, 16).ok().and_then(char::from_u32))?).or_else(|| { let mut c = s.chars(); c.next().filter(|_| c.next().is_none()) })?.to_ascii_lowercase();
    if c.is_control() || c == ' ' { return None }
    LETRAS.chars().position(|x| x == c).map(|i| i as u32 + 2)
}
/// Um código para cada símbolo: o do teclado de verdade, ou um livre que não faça nada sozinho.
fn codigos(s: &[&str]) -> Vec<u32> {
    let mut r = vec![0; s.len()];
    for (i, x) in s.iter().enumerate() { if let Some(p) = posicao(x).filter(|p| !r.contains(p)) { r[i] = p } }
    let livres: Vec<u32> = (183..=247).chain((2..=13).chain(16..=27).chain(30..=41).chain(43..=53)).filter(|c| !r.contains(c)).collect();
    for (x, l) in r.iter_mut().filter(|x| **x == 0).zip(livres) { *x = l }
    r
}
fn mapa(s: &[&str], c: &[u32]) -> String {
    let mut m = String::from("xkb_keymap {\nxkb_keycodes \"simba\" { minimum = 8; maximum = 255;\n");
    for k in c { m += &format!("<K{k}> = {};\n", k + 8) }
    m += "};\nxkb_types \"simba\" { include \"complete\" };\nxkb_compatibility \"simba\" { include \"complete\" };\nxkb_symbols \"simba\" {\n";
    for (s, k) in s.iter().zip(c) { m += &format!("key <K{k}> {{[{s}]}};\n") }
    m + "};\n};\n"
}
fn modificador(s: &str) -> Option<u32> {
    Some(match s.to_lowercase().as_str() { "shift" => 1, "capslock" => 2, "ctrl" => 4, "alt" => 8, "logo" | "win" => 64, "altgr" => 128, _ => return None })
}
fn ler(a: &[String], mut entrada: impl Read) -> Result<Vec<Passo>, String> {
    let (mut r, mut pausa, mut so_texto, mut textos, mut i) = (vec![], 0u64, false, 0, a.iter());
    while let Some(o) = i.next() {
        if so_texto || !o.starts_with('-') || o == "-" {
            let mut s = o.clone();
            if o == "-" && !so_texto { s.clear(); entrada.read_to_string(&mut s).map_err(|e| e.to_string())?; }
            if textos > 0 { r.push(Passo::Toque("space".into())) }
            textos += 1;
            for c in s.chars() { r.push(Passo::Toque(simbolo(c))); if pausa > 0 { r.push(Passo::Espera(pausa)) } }
            continue;
        }
        if o == "--" { so_texto = true; continue }
        let v = i.next().ok_or(format!("falta o valor de {o}"))?;
        let ms = || v.parse::<u64>().map_err(|_| format!("tempo inválido: {v}"));
        // o nome vai para dentro do mapa de teclas: só letras, números e _
        let tecla = || if v.is_empty() || !v.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') { let mut c = v.chars(); match (c.next(), c.next()) { (Some(x), None) => Ok(simbolo(x)), _ => Err(format!("tecla desconhecida: {v}")) } } else { Ok(v.clone()) };
        r.push(match o.as_str() {
            "-k" => Passo::Toque(tecla()?), "-P" => Passo::Desce(tecla()?), "-p" => Passo::Sobe(tecla()?),
            "-M" | "-m" => Passo::Mod(modificador(v).ok_or(format!("modificador desconhecido: {v}"))?, o == "-M"),
            "-s" => Passo::Espera(ms()?), "-d" => { pausa = ms()?; continue }
            _ => return Err(format!("opção desconhecida: {o}")),
        });
    }
    if r.is_empty() { Err("uso: simba-digitar [-M mod] [-m mod] [-k tecla] [-s ms] [-d ms] [--] texto… | -".into()) } else { Ok(r) }
}
/// Parte os passos em pedaços cujas teclas cabem num mapa só.
fn pedacos(p: &[Passo]) -> Vec<(Vec<&str>, &[Passo])> {
    let (mut r, mut usadas, mut ini) = (vec![], Vec::<&str>::new(), 0);
    for (i, x) in p.iter().enumerate() {
        let (Passo::Toque(s) | Passo::Desce(s) | Passo::Sobe(s)) = x else { continue };
        if usadas.contains(&s.as_str()) { continue }
        if usadas.len() == CABEM { r.push((std::mem::take(&mut usadas), &p[ini..i])); ini = i }
        usadas.push(s);
    }
    r.push((usadas, &p[ini..]));
    r
}
fn digitar(p: &[Passo]) -> Result<(), Box<dyn std::error::Error>> {
    let con = Connection::connect_to_env()?;
    let (globais, mut fila): (_, EventQueue<Nada>) = registry_queue_init(&con)?;
    let qh = fila.handle();
    let (g, assento): (Gerente, WlSeat) = (globais.bind(&qh, 1..=1, ())?, globais.bind(&qh, 1..=7, ())?);
    let t = g.create_virtual_keyboard(&assento, &qh, ());
    let (q0, mut mods, mut baixas) = (Instant::now(), 0u32, Vec::<u32>::new());
    let mut mandar = |t: &Teclado, k: u32, desce: bool| -> Result<(), Box<dyn std::error::Error>> {
        t.key(q0.elapsed().as_millis() as u32, k, desce as u32);
        fila.roundtrip(&mut Nada)?;
        std::thread::sleep(Duration::from_millis(2));
        Ok(())
    };
    for (s, passos) in pedacos(p) {
        // tecla segura não atravessa a troca de mapa
        for k in baixas.drain(..) { mandar(&t, k, false)? }
        let c = codigos(&s);
        // Seguro: memfd novo, só nosso
        let mut f = unsafe { use std::os::fd::FromRawFd; let fd = libc::memfd_create(c"simba-digitar".as_ptr(), libc::MFD_CLOEXEC); if fd < 0 { return Err(std::io::Error::last_os_error().into()) } std::fs::File::from_raw_fd(fd) };
        let m = mapa(&s, &c);
        f.write_all(m.as_bytes())?;
        f.write_all(&[0])?;
        f.rewind()?;
        t.keymap(KeymapFormat::XkbV1 as u32, f.as_fd(), m.len() as u32 + 1);
        if mods != 0 { t.modifiers(mods & !2, 0, mods & 2, 0) }
        let cod = |n: &String| c[s.iter().position(|x| x == n).unwrap_or(0)];
        for x in passos {
            match x {
                Passo::Toque(n) => { mandar(&t, cod(n), true)?; mandar(&t, cod(n), false)? }
                Passo::Desce(n) => { baixas.push(cod(n)); mandar(&t, cod(n), true)? }
                Passo::Sobe(n) => { baixas.retain(|k| *k != cod(n)); mandar(&t, cod(n), false)? }
                Passo::Mod(m, l) => { mods = if *l { mods | m } else { mods & !m }; t.modifiers(mods & !2, 0, mods & 2, 0) }
                Passo::Espera(ms) => { con.flush()?; std::thread::sleep(Duration::from_millis(*ms)) }
            }
        }
    }
    for k in baixas { mandar(&t, k, false)? }
    if mods != 0 { t.modifiers(0, 0, 0, 0) }
    t.destroy();
    fila.roundtrip(&mut Nada)?;
    Ok(())
}
pub fn rodar(a: &[String]) -> i32 {
    match ler(a, std::io::stdin()).map_err(Into::into).and_then(|p| digitar(&p)) { Ok(()) => 0, Err(e) => { eprintln!("simba-digitar: {e}"); 1 } }
}

#[cfg(test)]
mod testes {
    use super::*;
    fn p(a: &[&str]) -> Result<Vec<Passo>, String> { ler(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>(), "ab".as_bytes()) }
    #[test]
    fn opcoes() {
        assert_eq!(p(&["-M", "shift", "-k", "Insert", "-m", "shift"]).unwrap(), [Passo::Mod(1, true), Passo::Toque("Insert".into()), Passo::Mod(1, false)]);
        assert_eq!(p(&["--", "-k"]).unwrap().len(), 2);
        assert_eq!(p(&["-"]).unwrap(), p(&["ab"]).unwrap());
        assert!(p(&["-k", "a]};"]).is_err() && p(&["-M", "nada"]).is_err() && p(&[]).is_err() && p(&["-k"]).is_err());
    }
    #[test]
    fn teclas_no_lugar() {
        for (s, c) in [("U0061", 30), ("a", 30), ("U0031", 2), ("U007A", 44), ("U002F", 53), ("U0071", 16), ("Return", 28), ("space", 57), ("U005C", 43)] { assert_eq!(posicao(s), Some(c), "{s}") }
        assert_eq!(posicao("U00E7"), None);
        let c = codigos(&["U0061", "U0041", "U00E7"]);
        assert_eq!(c[0], 30);
        assert!(c[1] > 180 && c[2] > 180 && c[1] != c[2]);
    }
    #[test]
    fn texto_enorme_vira_varios_mapas() {
        let t: String = (0..500).map(|i| char::from_u32(0x4e00 + i % 250).unwrap()).collect();
        let l = p(&[&t]).unwrap();
        let d = pedacos(&l);
        assert_eq!(d.iter().map(|x| x.1.len()).sum::<usize>(), 500);
        for (s, _) in d { let mut c = codigos(&s); assert!(c.iter().all(|c| (1..=247).contains(c))); let n = c.len(); c.sort(); c.dedup(); assert_eq!(c.len(), n) }
    }
}
