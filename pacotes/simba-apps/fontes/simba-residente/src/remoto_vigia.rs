//! simba-remoto-vigia: deixa o PC pronto para acesso remoto gastando poucos MB.
//!
//! O Simba Remoto em segundo plano era o app Python inteiro (GTK 4 + aiortc, ~200 MB) só para
//! escutar pedidos. Este vigia faz a parte ociosa com o mesmo protocolo (PROTOCOLO.md):
//!   - rede local: UDP 21118 — responde "quem está aí?" (SRQ1), anuncia o PC (SRA1) e recebe
//!     pedidos cifrados (SRM1 + ident_lan);
//!   - DHT Mainline (BEP 44): sonda o item do cliente (sal "c0") e publica os endereços diretos
//!     e os nós sondados (sal "e0"), como host.py faz;
//!   - ícone da bandeja (o mesmo de remoto.rs).
//! Quando chega um pedido válido, grava-o em $XDG_RUNTIME_DIR/simba-remoto/ofertas, solta a
//! porta e abre `simba-remoto --segundo-plano --da-vigia` (Python), que trata o pedido, faz a
//! sessão WebRTC e sai sozinho quando fica ocioso. Enquanto o app Python estiver aberto (nome
//! com.simba.Remoto no D-Bus) o vigia fica pausado; depois volta a vigiar.
//!
//! Mudou o protocolo em sinal.py/dht.py? Mude aqui também (e o dicionário: remoto_dicionario.bin
//! é sinal.DICIONARIO byte a byte).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read as _, Write as _};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::ChaCha20Poly1305;
use ed25519_dalek::{Signer, SigningKey, Verifier, VerifyingKey};
use ksni::blocking::TrayMethods;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use zbus::blocking::{fdo::DBusProxy, Connection};

use crate::remoto::{arquivo_autostart, codigo as codigo_atual, Remoto, APP_ID};
use crate::{config_dir, home, runtime_dir, Resultado};

const PORTA_LAN: u16 = 21118;
const MAGICO: &[u8] = b"SRM1";
const ANUNCIO: &[u8] = b"SRA1";
const CONSULTA: &[u8] = b"SRQ1";
const AAD: &[u8] = b"simba-remoto/1";
const DICIONARIO: &[u8] = include_bytes!("remoto_dicionario.bin");
const INICIAIS: &[(&str, u16)] = &[
    ("router.bittorrent.com", 6881),
    ("dht.transmissionbt.com", 6881),
    ("router.utorrent.com", 6881),
    ("dht.libtorrent.org", 25401),
    ("dht.aelitis.com", 6881),
];
const K: usize = 8;
const ALFA: usize = 8;

fn agora() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn log(msg: &str) {
    eprintln!("simba-remoto-vigia: {msg}");
}

// ---------------------------------------------------------------- bencode
#[derive(Clone, Debug)]
enum B {
    I(i64),
    S(Vec<u8>),
    L(Vec<B>),
    D(BTreeMap<Vec<u8>, B>),
}

impl B {
    fn s(x: impl AsRef<[u8]>) -> B {
        B::S(x.as_ref().to_vec())
    }
    fn cod(&self, out: &mut Vec<u8>) {
        match self {
            B::I(i) => out.extend(format!("i{i}e").as_bytes()),
            B::S(s) => {
                out.extend(format!("{}:", s.len()).as_bytes());
                out.extend(s);
            }
            B::L(l) => {
                out.push(b'l');
                l.iter().for_each(|x| x.cod(out));
                out.push(b'e');
            }
            B::D(d) => {
                out.push(b'd');
                for (k, v) in d {
                    B::S(k.clone()).cod(out);
                    v.cod(out);
                }
                out.push(b'e');
            }
        }
    }
    fn bytes(&self) -> Vec<u8> {
        let mut v = Vec::new();
        self.cod(&mut v);
        v
    }
    fn dec(b: &[u8], i: &mut usize, prof: u32) -> Option<B> {
        if prof > 32 {
            return None;
        }
        match *b.get(*i)? {
            b'i' => {
                let fim = b[*i..].iter().position(|&c| c == b'e')? + *i;
                let n = std::str::from_utf8(&b[*i + 1..fim]).ok()?.parse().ok()?;
                *i = fim + 1;
                Some(B::I(n))
            }
            b'l' => {
                *i += 1;
                let mut l = Vec::new();
                while *b.get(*i)? != b'e' {
                    l.push(B::dec(b, i, prof + 1)?);
                }
                *i += 1;
                Some(B::L(l))
            }
            b'd' => {
                *i += 1;
                let mut d = BTreeMap::new();
                while *b.get(*i)? != b'e' {
                    let B::S(k) = B::dec(b, i, prof + 1)? else { return None };
                    let v = B::dec(b, i, prof + 1)?;
                    d.insert(k, v);
                }
                *i += 1;
                Some(B::D(d))
            }
            b'0'..=b'9' => {
                let dp = b[*i..].iter().position(|&c| c == b':')? + *i;
                let n: usize = std::str::from_utf8(&b[*i..dp]).ok()?.parse().ok()?;
                let ini = dp + 1;
                let fim = ini.checked_add(n)?;
                if fim > b.len() {
                    return None;
                }
                *i = fim;
                Some(B::S(b[ini..fim].to_vec()))
            }
            _ => None,
        }
    }
    fn get(&self, k: &str) -> Option<&B> {
        match self {
            B::D(d) => d.get(k.as_bytes()),
            _ => None,
        }
    }
    fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            B::S(s) => Some(s),
            _ => None,
        }
    }
    fn as_int(&self) -> Option<i64> {
        match self {
            B::I(i) => Some(*i),
            _ => None,
        }
    }
}

fn dic(pares: Vec<(&str, B)>) -> BTreeMap<Vec<u8>, B> {
    pares.into_iter().map(|(k, v)| (k.as_bytes().to_vec(), v)).collect()
}

// ---------------------------------------------------------------- chaves (sinal.Chaves)
struct Chaves {
    codigo: String,
    nome: String,
    assin: SigningKey,
    publica: [u8; 32],
    aead: ChaCha20Poly1305,
    ident_lan: [u8; 8],
}

impl Chaves {
    fn new(codigo: &str, nome: &str) -> Option<Chaves> {
        let dig: String = codigo.chars().filter(char::is_ascii_digit).collect();
        if dig.len() != 9 {
            return None;
        }
        let mut mestre = [0u8; 64];
        pbkdf2::pbkdf2_hmac::<Sha256>(dig.as_bytes(), b"simba-remoto/v1", 20000, &mut mestre);
        let assin = SigningKey::from_bytes(mestre[..32].try_into().ok()?);
        let publica = assin.verifying_key().to_bytes();
        let aead = ChaCha20Poly1305::new_from_slice(&mestre[32..]).ok()?;
        let mut h = Sha256::new();
        h.update(&mestre[32..]);
        h.update(b"lan");
        let ident_lan = h.finalize()[..8].try_into().ok()?;
        Some(Chaves { codigo: dig, nome: nome.into(), assin, publica, aead, ident_lan })
    }

    fn selar(&self, cab: &serde_json::Value, sdp: &str) -> Option<Vec<u8>> {
        let mut texto = serde_json::to_vec(cab).ok()?;
        texto.push(b'\n');
        texto.extend(sdp.as_bytes());
        let mut c = flate2::Compress::new(flate2::Compression::new(9), true);
        c.set_dictionary(DICIONARIO).ok()?;
        let mut comp = Vec::with_capacity(texto.len() + 64);
        c.compress_vec(&texto, &mut comp, flate2::FlushCompress::Finish).ok()?;
        let mut nonce = [0u8; 12];
        std::fs::File::open("/dev/urandom").ok()?.read_exact(&mut nonce).ok()?;
        let cif = self.aead.encrypt((&nonce).into(), Payload { msg: &comp, aad: AAD }).ok()?;
        Some([&nonce[..], &cif].concat())
    }

    fn abrir(&self, dados: &[u8]) -> Option<(serde_json::Value, String)> {
        if dados.len() < 28 {
            return None;
        }
        let comp = self.aead.decrypt(dados[..12].into(), Payload { msg: &dados[12..], aad: AAD }).ok()?;
        let mut d = flate2::Decompress::new(true);
        let mut texto = Vec::with_capacity(comp.len() * 4 + 256);
        let mut pos = 0;
        for _ in 0..64 {
            if texto.capacity() - texto.len() < 1024 {
                texto.reserve(4096);
            }
            let antes = d.total_in();
            match d.decompress_vec(&comp[pos..], &mut texto, flate2::FlushDecompress::Finish) {
                Ok(flate2::Status::StreamEnd) => break,
                Ok(_) => {}
                Err(e) if e.needs_dictionary().is_some() => {
                    d.set_dictionary(DICIONARIO).ok()?;
                }
                Err(_) => return None,
            }
            pos += (d.total_in() - antes) as usize;
            if texto.len() > 256 * 1024 {
                return None;
            }
        }
        let corte = texto.iter().position(|&c| c == b'\n').unwrap_or(texto.len());
        let cab = serde_json::from_slice(&texto[..corte]).ok()?;
        let sdp = String::from_utf8_lossy(texto.get(corte + 1..).unwrap_or(&[])).into_owned();
        Some((cab, sdp))
    }

    fn alvo(&self, sal: &[u8]) -> [u8; 20] {
        let mut h = Sha1::new();
        h.update(self.publica);
        h.update(sal);
        h.finalize().into()
    }
}

fn assinatura_buffer(sal: &[u8], seq: i64, v: &[u8]) -> Vec<u8> {
    let mut b = b"4:salt".to_vec();
    B::s(sal).cod(&mut b);
    b.extend(format!("3:seqi{seq}e1:v").as_bytes());
    B::s(v).cod(&mut b);
    b
}

fn ler_config() -> Option<(String, String)> {
    let t = std::fs::read_to_string(config_dir().join("simba-remoto/config.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&t).ok()?;
    let codigo = v.get("codigo")?.as_str()?.to_string();
    let nome = v.get("nome").and_then(|n| n.as_str()).map(String::from).unwrap_or_else(nome_maquina);
    Some((codigo, nome))
}

fn nome_maquina() -> String {
    let mut b = [0u8; 256];
    if unsafe { libc::gethostname(b.as_mut_ptr() as *mut libc::c_char, b.len()) } == 0 {
        let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        return String::from_utf8_lossy(&b[..n]).into_owned();
    }
    "linux".into()
}

// ---------------------------------------------------------------- interfaces de rede
struct Interfaces {
    broadcasts: Vec<Ipv4Addr>,
    v4: Vec<Ipv4Addr>,
    v6: Vec<Ipv6Addr>,
}

fn interfaces() -> Interfaces {
    let mut r = Interfaces { broadcasts: vec![], v4: vec![], v6: vec![] };
    unsafe {
        let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut ifap) != 0 {
            return r;
        }
        let mut p = ifap;
        while !p.is_null() {
            let ifa = &*p;
            let lo = ifa.ifa_flags & libc::IFF_LOOPBACK as u32 != 0;
            if !ifa.ifa_addr.is_null() && !lo {
                match (*ifa.ifa_addr).sa_family as i32 {
                    libc::AF_INET => {
                        let sin = &*(ifa.ifa_addr as *const libc::sockaddr_in);
                        let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                        if ip.is_private() && !r.v4.contains(&ip) {
                            r.v4.push(ip);
                        }
                        if ifa.ifa_flags & libc::IFF_BROADCAST as u32 != 0 && !ifa.ifa_ifu.is_null() {
                            let b = &*(ifa.ifa_ifu as *const libc::sockaddr_in);
                            let bip = Ipv4Addr::from(u32::from_be(b.sin_addr.s_addr));
                            if !bip.is_unspecified() && !r.broadcasts.contains(&bip) {
                                r.broadcasts.push(bip);
                            }
                        }
                    }
                    libc::AF_INET6 => {
                        let sin6 = &*(ifa.ifa_addr as *const libc::sockaddr_in6);
                        let ip = Ipv6Addr::from(sin6.sin6_addr.s6_addr);
                        if ip.segments()[0] & 0xe000 == 0x2000 && !r.v6.contains(&ip) {
                            r.v6.push(ip); // global (2000::/3)
                        }
                    }
                    _ => {}
                }
            }
            p = ifa.ifa_next;
        }
        libc::freeifaddrs(ifap);
    }
    r.v4.sort_by_key(|a| a.to_string());
    r.v6.sort_by_key(|a| a.to_string());
    r
}

// ---------------------------------------------------------------- estado compartilhado
struct Comum {
    pausado: AtomicBool,
    geracao: AtomicU64,
    lan_ativos: AtomicUsize,
    chaves: Mutex<Option<Arc<Chaves>>>,
    /// nós e tokens de escrita do sal "h0" (onde vai a resposta), para o Python responder já
    tokens_h0: Mutex<Option<(f64, Vec<(SocketAddr, Vec<u8>)>)>>,
}

struct LanGuard<'a>(&'a AtomicUsize);
impl Drop for LanGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn pausar_e_soltar_lan(c: &Comum) {
    c.pausado.store(true, Ordering::SeqCst);
    let fim = Instant::now() + Duration::from_millis(500);
    while c.lan_ativos.load(Ordering::SeqCst) > 0 && Instant::now() < fim {
        std::thread::sleep(Duration::from_millis(15));
    }
}

impl Comum {
    /// Espera ficar ativo; devolve a geração e as chaves desse período.
    fn esperar_ativo(&self) -> (u64, Arc<Chaves>) {
        loop {
            if !self.pausado.load(Ordering::SeqCst) {
                let g = self.geracao.load(Ordering::SeqCst);
                if let Some(c) = self.chaves.lock().unwrap().clone() {
                    return (g, c);
                }
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }
    fn ativo(&self, g: u64) -> bool {
        !self.pausado.load(Ordering::SeqCst) && self.geracao.load(Ordering::SeqCst) == g
    }
}

struct Oferta {
    origem: &'static str,
    selado: Vec<u8>,
    addr: Option<SocketAddr>,
}

fn socket_lan(v6: bool) -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let s = Socket::new(if v6 { Domain::IPV6 } else { Domain::IPV4 }, Type::DGRAM, Some(Protocol::UDP))?;
    s.set_reuse_address(true)?;
    let addr: SocketAddr = if v6 {
        s.set_only_v6(true)?;
        (Ipv6Addr::UNSPECIFIED, PORTA_LAN).into()
    } else {
        s.set_broadcast(true)?;
        (Ipv4Addr::UNSPECIFIED, PORTA_LAN).into()
    };
    s.bind(&addr.into())?;
    let u: UdpSocket = s.into();
    u.set_read_timeout(Some(Duration::from_millis(150)))?;
    Ok(u)
}

fn anuncio(ch: &Chaves) -> Vec<u8> {
    let nome: String = ch.nome.chars().take(40).collect();
    let j = serde_json::json!({"c": ch.codigo, "n": nome, "s": "linux"});
    [ANUNCIO, &serde_json::to_vec(&j).unwrap_or_default()].concat()
}

/// Uma thread por família (IPv4 com broadcast, IPv6): solta a porta quando pausa.
fn laco_lan(c: Arc<Comum>, tx: mpsc::Sender<Oferta>, v6: bool) {
    let mut buf = [0u8; 4096];
    loop {
        let (g, ch) = c.esperar_ativo();
        let sock = match socket_lan(v6) {
            Ok(s) => s,
            Err(e) => {
                if !v6 {
                    log(&format!("porta {PORTA_LAN} indisponível: {e}"));
                }
                std::thread::sleep(Duration::from_secs(if v6 { 60 } else { 5 }));
                continue;
            }
        };
        c.lan_ativos.fetch_add(1, Ordering::SeqCst);
        let _guard = LanGuard(&c.lan_ativos);
        let meu = anuncio(&ch);
        // como _laco_anuncio: pergunta quem está aí, anuncia já e de novo em 0,5 s; depois a cada 20 s
        let mut proximo = Instant::now();
        let mut n = 0;
        if !v6 {
            for d in destinos_broadcast() {
                let _ = sock.send_to(CONSULTA, (d, PORTA_LAN));
            }
        }
        while c.ativo(g) {
            if !v6 && Instant::now() >= proximo {
                for d in destinos_broadcast() {
                    let _ = sock.send_to(&meu, (d, PORTA_LAN));
                }
                proximo = Instant::now() + Duration::from_millis(if n < 2 { 500 } else { 20_000 });
                n += 1;
            }
            let Ok((tam, de)) = sock.recv_from(&mut buf) else { continue };
            let d = &buf[..tam];
            if d.starts_with(CONSULTA) {
                let _ = sock.send_to(&meu, de);
            } else if d.starts_with(MAGICO) && d.len() > 12 && d[4..12] == ch.ident_lan {
                let _ = tx.send(Oferta { origem: "lan", selado: d[12..].to_vec(), addr: Some(de) });
            }
        }
    }
}

fn destinos_broadcast() -> Vec<Ipv4Addr> {
    let mut d = vec![Ipv4Addr::BROADCAST, Ipv4Addr::LOCALHOST];
    for b in interfaces().broadcasts {
        if !d.contains(&b) {
            d.push(b);
        }
    }
    d
}

// ---------------------------------------------------------------- DHT (dht.py)
type Dict = BTreeMap<Vec<u8>, B>;

struct Dht {
    sock: UdpSocket,
    id: [u8; 20],
    bons: HashMap<SocketAddr, [u8; 20]>,
    iniciais: Vec<SocketAddr>,
    iniciais_em: Option<Instant>,
    salvo_em: Instant,
    tid: u32,
}

fn cache_nos() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".cache"))
        .join("simba-remoto/nos-dht.json")
}

fn dist(a: &[u8; 20], b: &[u8; 20]) -> [u8; 20] {
    let mut r = [0u8; 20];
    for i in 0..20 {
        r[i] = a[i] ^ b[i];
    }
    r
}

fn nos_compactos(b: &[u8]) -> Vec<([u8; 20], SocketAddr)> {
    b.chunks_exact(26)
        .filter_map(|c| {
            let porta = u16::from_be_bytes([c[24], c[25]]);
            let ip = Ipv4Addr::new(c[20], c[21], c[22], c[23]);
            (porta != 0).then(|| (c[..20].try_into().unwrap(), SocketAddr::from((ip, porta))))
        })
        .collect()
}

enum Resp {
    Ok(B),
    Erro,
}

impl Dht {
    fn new() -> std::io::Result<Dht> {
        let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        let mut id = [0u8; 20];
        std::fs::File::open("/dev/urandom")?.read_exact(&mut id)?;
        let mut d = Dht { sock, id, bons: HashMap::new(), iniciais: vec![], iniciais_em: None,
                          salvo_em: Instant::now(), tid: u32::from_le_bytes(id[..4].try_into().unwrap()) };
        if let Ok(t) = std::fs::read_to_string(cache_nos()) {
            if let Ok(serde_json::Value::Array(l)) = serde_json::from_str(&t) {
                for x in l {
                    let (Some(ip), Some(porta), Some(nid)) = (x[0].as_str(), x[1].as_u64(), x[2].as_str()) else { continue };
                    let Ok(ip) = ip.parse::<IpAddr>() else { continue };
                    if let Some(nid) = hex_20(nid) {
                        d.bons.insert(SocketAddr::new(ip, porta as u16), nid);
                    }
                }
            }
        }
        Ok(d)
    }

    fn salvar_cache(&mut self, ja: bool) {
        if !ja && self.salvo_em.elapsed() < Duration::from_secs(300) {
            return;
        }
        self.salvo_em = Instant::now();
        let l: Vec<serde_json::Value> = self.bons.iter().take(300)
            .map(|(a, n)| serde_json::json!([a.ip().to_string(), a.port(), hex(n)]))
            .collect();
        if l.is_empty() {
            return;
        }
        let arq = cache_nos();
        let _ = std::fs::create_dir_all(arq.parent().unwrap());
        let tmp = arq.with_extension("json.vigia");
        if std::fs::write(&tmp, serde_json::to_vec(&l).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(tmp, arq);
        }
    }

    fn enviar(&mut self, addr: SocketAddr, metodo: &str, mut args: Dict) -> Vec<u8> {
        self.tid = self.tid.wrapping_add(1);
        let tid = self.tid.to_be_bytes().to_vec();
        args.insert(b"id".to_vec(), B::s(self.id));
        let p = B::D(dic(vec![("t", B::S(tid.clone())), ("y", B::s("q")), ("q", B::s(metodo)),
                              ("a", B::D(args)), ("ro", B::I(1))]));
        let _ = self.sock.send_to(&p.bytes(), addr);
        tid
    }

    /// Um pacote até `ate`: (tid, de quem, resposta).
    fn receber(&mut self, ate: Instant) -> Option<(Vec<u8>, SocketAddr, Resp)> {
        let mut buf = [0u8; 2048];
        loop {
            let falta = ate.checked_duration_since(Instant::now())?;
            let _ = self.sock.set_read_timeout(Some(falta.max(Duration::from_millis(1))));
            let (n, de) = self.sock.recv_from(&mut buf).ok()?;
            let mut i = 0;
            let Some(msg) = B::dec(&buf[..n], &mut i, 0) else { continue };
            let Some(tid) = msg.get("t").and_then(B::as_bytes) else { continue };
            let tid = tid.to_vec();
            match msg.get("y").and_then(B::as_bytes) {
                Some(b"r") => {
                    let Some(r) = msg.get("r").cloned() else { continue };
                    if let Some(nid) = r.get("id").and_then(B::as_bytes).and_then(|x| <[u8; 20]>::try_from(x).ok()) {
                        if self.bons.len() < 3000 {
                            self.bons.insert(de, nid);
                        }
                    }
                    return Some((tid, de, Resp::Ok(r)));
                }
                Some(b"e") => return Some((tid, de, Resp::Erro)),
                _ => continue,
            }
        }
    }

    fn iniciais(&mut self) -> Vec<SocketAddr> {
        if self.iniciais_em.map_or(true, |t| t.elapsed() > Duration::from_secs(600)) || self.iniciais.is_empty() {
            self.iniciais_em = Some(Instant::now());
            self.iniciais = INICIAIS.iter()
                .filter_map(|(h, p)| (*h, *p).to_socket_addrs().ok())
                .flatten()
                .filter(SocketAddr::is_ipv4)
                .collect();
        }
        let mut v: Vec<SocketAddr> = self.bons.keys().copied().collect();
        v.extend(self.iniciais.iter().copied());
        v
    }

    /// Busca iterativa dos K nós mais próximos do alvo (dht.DHT.busca).
    fn busca(&mut self, alvo: &[u8; 20], seq_min: Option<i64>, vivo: &dyn Fn() -> bool) -> Vec<(SocketAddr, B)> {
        let mut candidatos: HashMap<SocketAddr, Option<[u8; 20]>> = HashMap::new();
        for a in self.iniciais() {
            candidatos.insert(a, self.bons.get(&a).copied());
        }
        let mut consultados: HashSet<SocketAddr> = HashSet::new();
        let mut respostas: HashMap<SocketAddr, ([u8; 20], B)> = HashMap::new();
        let mut voando: HashMap<Vec<u8>, (SocketAddr, Instant)> = HashMap::new();
        let mut args = dic(vec![("target", B::s(alvo))]);
        if let Some(s) = seq_min {
            args.insert(b"seq".to_vec(), B::I(s));
        }
        let inicio = Instant::now();
        while inicio.elapsed() < Duration::from_secs(12) && vivo() {
            let mut melhores: Vec<[u8; 20]> = respostas.values().map(|(n, _)| dist(n, alvo)).collect();
            melhores.sort();
            let limite = (melhores.len() >= K).then(|| melhores[K - 1]);
            let mut fila: Vec<(SocketAddr, Option<[u8; 20]>)> = candidatos.iter()
                .filter(|(a, n)| !consultados.contains(*a)
                        && limite.map_or(true, |l| n.map_or(false, |n| dist(&n, alvo) < l)))
                .map(|(a, n)| (*a, *n))
                .collect();
            fila.sort_by_key(|(_, n)| n.map(|n| dist(&n, alvo)).unwrap_or([0xff; 20]));
            let mut fila = fila.into_iter();
            while voando.len() < ALFA {
                let Some((a, _)) = fila.next() else { break };
                consultados.insert(a);
                let tid = self.enviar(a, "get", args.clone());
                voando.insert(tid, (a, Instant::now() + Duration::from_millis(1200)));
            }
            if voando.is_empty() {
                break;
            }
            let prazo = voando.values().map(|(_, p)| *p).min().unwrap();
            match self.receber(prazo) {
                Some((tid, de, resp)) => {
                    if voando.get(&tid).map(|(a, _)| *a) != Some(de) {
                        continue;
                    }
                    voando.remove(&tid);
                    if let Resp::Ok(r) = resp {
                        let Some(nid) = r.get("id").and_then(B::as_bytes).and_then(|x| <[u8; 20]>::try_from(x).ok()) else { continue };
                        for (nid2, a2) in nos_compactos(r.get("nodes").and_then(B::as_bytes).unwrap_or(&[])) {
                            candidatos.entry(a2).or_insert(Some(nid2));
                        }
                        respostas.insert(de, (nid, r));
                    }
                }
                None => {
                    let agora = Instant::now();
                    let vencidos: Vec<Vec<u8>> = voando.iter().filter(|(_, (_, p))| *p <= agora).map(|(t, _)| t.clone()).collect();
                    for t in vencidos {
                        if let Some((a, _)) = voando.remove(&t) {
                            self.bons.remove(&a);
                        }
                    }
                }
            }
        }
        self.salvar_cache(false);
        let mut res: Vec<([u8; 20], SocketAddr, B)> = respostas.into_iter().map(|(a, (n, r))| (dist(&n, alvo), a, r)).collect();
        res.sort_by(|x, y| x.0.cmp(&y.0));
        res.into_iter().take(K * 2).map(|(_, a, r)| (a, r)).collect()
    }

    fn valido(r: &B, publica: &[u8; 32], sal: &[u8]) -> Option<(i64, Vec<u8>)> {
        let v = r.get("v")?.as_bytes()?;
        let seq = r.get("seq")?.as_int()?;
        let sig: [u8; 64] = r.get("sig")?.as_bytes()?.try_into().ok()?;
        if r.get("k")?.as_bytes()? != publica {
            return None;
        }
        VerifyingKey::from_bytes(publica).ok()?
            .verify(&assinatura_buffer(sal, seq, v), &ed25519_dalek::Signature::from_bytes(&sig)).ok()?;
        Some((seq, v.to_vec()))
    }

    /// Sondagem rápida de nós conhecidos (dht.DHT.obter com `nos`): volta no primeiro valor novo.
    fn obter_rapido(&mut self, ch: &Chaves, sal: &[u8], nos: &[SocketAddr], seq_min: i64) -> Option<(i64, Vec<u8>)> {
        let alvo = ch.alvo(sal);
        let args = dic(vec![("target", B::s(alvo)), ("seq", B::I(seq_min))]);
        let mut pend: HashMap<Vec<u8>, SocketAddr> = HashMap::new();
        for a in nos {
            let tid = self.enviar(*a, "get", args.clone());
            pend.insert(tid, *a);
        }
        let ate = Instant::now() + Duration::from_millis(1500);
        let mut melhor: Option<(i64, Vec<u8>)> = None;
        while !pend.is_empty() {
            let Some((tid, de, resp)) = self.receber(ate) else { break };
            if pend.get(&tid) != Some(&de) {
                continue;
            }
            pend.remove(&tid);
            if let Resp::Ok(r) = resp {
                if let Some((s, v)) = Dht::valido(&r, &ch.publica, sal) {
                    if s > seq_min && melhor.as_ref().map_or(true, |m| s > m.0) {
                        melhor = Some((s, v));
                    }
                }
            }
            if melhor.is_some() {
                break;
            }
        }
        for a in pend.values() {
            self.bons.remove(a);
        }
        melhor
    }

    fn gravar(&mut self, ch: &Chaves, sal: &[u8], v: &[u8], seq: i64, alvos: &[(SocketAddr, Vec<u8>)]) -> usize {
        let sig = ch.assin.sign(&assinatura_buffer(sal, seq, v)).to_bytes();
        let mut pend = HashSet::new();
        for (a, tok) in alvos {
            let args = dic(vec![("k", B::s(ch.publica)), ("salt", B::s(sal)), ("seq", B::I(seq)),
                                ("sig", B::s(sig)), ("v", B::s(v)), ("token", B::S(tok.clone()))]);
            pend.insert(self.enviar(*a, "put", args));
        }
        let ate = Instant::now() + Duration::from_millis(1500);
        let mut ok = 0;
        while ok < alvos.len().min(3) {
            let Some((tid, _, resp)) = self.receber(ate) else { break };
            if pend.remove(&tid) && matches!(resp, Resp::Ok(_)) {
                ok += 1;
            }
        }
        ok
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn hex_20(s: &str) -> Option<[u8; 20]> {
    if s.len() != 40 {
        return None;
    }
    let mut r = [0u8; 20];
    for i in 0..20 {
        r[i] = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(r)
}

/// Sondagem do pedido do cliente (CanalDHT.receber, papel "host") + publicação dos endereços
/// diretos (_laco_enderecos).
fn laco_dht(c: Arc<Comum>, tx: mpsc::Sender<Oferta>) {
    let mut dht = match Dht::new() {
        Ok(d) => d,
        Err(e) => {
            log(&format!("DHT indisponível: {e}"));
            return;
        }
    };
    let mut ultimo_seq: HashMap<String, i64> = HashMap::new();
    loop {
        let (g, ch) = c.esperar_ativo();
        let vivo = || c.ativo(g);
        let sal = b"c0";
        let alvo = ch.alvo(sal);
        let mut nos: Vec<SocketAddr> = vec![];
        let mut fixos: Vec<SocketAddr> = vec![];
        let mut ultima_busca: Option<Instant> = None;
        let mut ultimo_end: Option<Instant> = None;
        while vivo() {
            let volta = Instant::now();
            let minimo = (*ultimo_seq.get(&ch.codigo).unwrap_or(&0)).max(((agora() - 160.0) * 1000.0) as i64);
            let mut lista: Vec<SocketAddr> = fixos.clone();
            lista.extend(nos.iter().filter(|a| !fixos.contains(a)));
            lista.truncate(24);
            let mut achado = if lista.is_empty() { None } else { dht.obter_rapido(&ch, sal, &lista, minimo) };
            if achado.is_none() && ultima_busca.map_or(true, |t| t.elapsed() > Duration::from_secs(5)) && vivo() {
                ultima_busca = Some(Instant::now());
                let res = dht.busca(&alvo, Some(minimo), &vivo);
                if !res.is_empty() {
                    nos = res.iter().map(|(a, _)| *a).collect();
                }
                achado = res.iter()
                    .filter_map(|(_, r)| Dht::valido(r, &ch.publica, sal))
                    .filter(|(s, _)| *s > minimo)
                    .max_by_key(|(s, _)| *s);
            }
            if let Some((seq, v)) = achado {
                if let Some(selado) = juntar_pedacos(&mut dht, &ch, &v, &vivo) {
                    ultimo_seq.insert(ch.codigo.clone(), seq);
                    let _ = tx.send(Oferta { origem: "dht", selado, addr: None });
                }
            }
            if !nos.is_empty() && ultimo_end.map_or(true, |t| t.elapsed() > Duration::from_secs(240)) && vivo() {
                ultimo_end = Some(Instant::now());
                fixos = publicar_enderecos(&mut dht, &ch, &nos, &fixos, &vivo);
            }
            // tokens de escrita valem ~10 min; o Python os aceita por 5 min (CanalDHT.enviar)
            let velhos = c.tokens_h0.lock().unwrap().as_ref().map_or(true, |(t, _)| agora() - t > 200.0);
            if velhos && vivo() {
                let res = dht.busca(&ch.alvo(b"h0"), None, &vivo);
                let alvos: Vec<(SocketAddr, Vec<u8>)> = res.iter()
                    .filter_map(|(a, r)| Some((*a, r.get("token")?.as_bytes()?.to_vec())))
                    .take(K * 2)
                    .collect();
                if !alvos.is_empty() {
                    *c.tokens_h0.lock().unwrap() = Some((agora(), alvos));
                }
            }
            if let Some(f) = Duration::from_secs(1).checked_sub(volta.elapsed()) {
                std::thread::sleep(f);
            }
        }
        dht.salvar_cache(true);
    }
}

fn juntar_pedacos(dht: &mut Dht, ch: &Chaves, v: &[u8], vivo: &dyn Fn() -> bool) -> Option<Vec<u8>> {
    if v.len() < 10 || v[0] != 0 {
        return None;
    }
    let total = v[1] as usize;
    if total == 0 || total > 4 {
        return None;
    }
    let mid = &v[2..10];
    let mut partes = vec![v[10..].to_vec()];
    for i in 1..total.min(4) {
        let sal = format!("c{i}");
        let res = dht.busca(&ch.alvo(sal.as_bytes()), None, vivo);
        let parte = res.iter()
            .filter_map(|(_, r)| Dht::valido(r, &ch.publica, sal.as_bytes()))
            .map(|(_, x)| x)
            .find(|x| x.len() >= 10 && &x[2..10] == mid && x[0] as usize == i)?;
        partes.push(parte[10..].to_vec());
    }
    (partes.len() == total).then(|| partes.concat())
}

fn publicar_enderecos(dht: &mut Dht, ch: &Chaves, nos: &[SocketAddr], anteriores: &[SocketAddr],
                      vivo: &dyn Fn() -> bool) -> Vec<SocketAddr> {
    let ifs = interfaces();
    let lista: Vec<serde_json::Value> = ifs.v6.iter().map(|ip| ip.to_string())
        .chain(ifs.v4.iter().map(|ip| ip.to_string()))
        .map(|ip| serde_json::json!([ip, PORTA_LAN]))
        .collect();
    let meus: Vec<SocketAddr> = nos.iter().filter(|a| a.is_ipv4()).take(12).copied().collect();
    let mut fixos = meus.clone();
    fixos.extend(anteriores.iter().take(12).filter(|a| !meus.contains(a)));
    let n: Vec<serde_json::Value> = meus.iter().map(|a| serde_json::json!([a.ip().to_string(), a.port()])).collect();
    let cab = serde_json::json!({"v": 1, "t": "end", "ts": agora() as i64, "a": lista, "n": n});
    if let Some(selado) = ch.selar(&cab, "") {
        let res = dht.busca(&ch.alvo(b"e0"), None, vivo);
        let alvos: Vec<(SocketAddr, Vec<u8>)> = res.iter()
            .filter_map(|(a, r)| Some((*a, r.get("token")?.as_bytes()?.to_vec())))
            .take(K * 2)
            .collect();
        if !alvos.is_empty() && vivo() {
            let ok = dht.gravar(ch, b"e0", &selado, (agora() * 1000.0) as i64, &alvos);
            log(&format!("endereços publicados na DHT ({ok} nós)"));
        }
    }
    fixos
}

// ---------------------------------------------------------------- controle
fn pasta_run() -> PathBuf {
    runtime_dir().join("simba-remoto")
}

/// Confere o pedido (sinal.Chaves.abrir + as checagens de host._tratar) antes de acordar o Python.
fn oferta_valida(ch: &Chaves, o: &Oferta, inicio: f64, vistos: &mut HashSet<String>) -> Option<String> {
    let (cab, _) = ch.abrir(&o.selado)?;
    if cab.get("t")?.as_str()? != "oferta" {
        return None;
    }
    let sid = cab.get("sid")?.as_str()?.to_string();
    let ts = cab.get("ts")?.as_f64()?;
    if sid.is_empty() || vistos.contains(&sid) || (agora() - ts).abs() > 40.0 || ts < inicio - 5.0 {
        return None;
    }
    vistos.insert(sid.clone());
    Some(sid)
}

fn guardar_oferta(o: &Oferta, sid: &str, tokens: Option<(f64, Vec<(SocketAddr, Vec<u8>)>)>) -> std::io::Result<()> {
    let dir = pasta_run().join("ofertas");
    std::fs::create_dir_all(&dir)?;
    let nome: String = sid.chars().filter(|c| c.is_ascii_alphanumeric()).take(40).collect();
    let j = serde_json::json!({
        "origem": o.origem, "selado": hex(&o.selado), "recebido": agora(),
        "addr": o.addr.map(|a| serde_json::json!([a.ip().to_string(), a.port()])),
        "tokens_ts": tokens.as_ref().map(|t| t.0),
        "tokens": tokens.map(|t| t.1.iter().map(|(a, k)| serde_json::json!([a.ip().to_string(), a.port(), hex(k)])).collect::<Vec<_>>()),
    });
    let tmp = dir.join(format!(".{nome}.tmp"));
    std::fs::write(&tmp, serde_json::to_vec(&j)?)?;
    std::fs::rename(tmp, dir.join(format!("{nome}.json")))
}

fn abrir_python(inicio: f64) -> Option<Child> {
    use std::os::unix::process::CommandExt;
    Command::new("simba-remoto")
        .args(["--segundo-plano", "--da-vigia"])
        .env("SIMBA_REMOTO_INICIO", format!("{inicio}"))
        .stdin(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| log(&format!("não abriu o simba-remoto: {e}")))
        .ok()
}

/// Uma instância por sessão (flock), com o PID publicado para o app Python.
fn trava() -> Option<std::fs::File> {
    use std::os::unix::io::AsRawFd;
    let dir = pasta_run();
    std::fs::create_dir_all(&dir).ok()?;
    let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("vigia.lock")).ok()?;
    if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return None;
    }
    let _ = std::fs::File::create(dir.join("vigia.pid")).and_then(|mut p| write!(p, "{}", std::process::id()));
    Some(f)
}

pub fn main() -> Resultado {
    let Some(_trava) = trava() else {
        return Ok(()); // já tem um vigia nesta sessão
    };
    let inicio = agora();
    let comum = Arc::new(Comum {
        pausado: AtomicBool::new(true),
        geracao: AtomicU64::new(0),
        lan_ativos: AtomicUsize::new(0),
        chaves: Mutex::new(None),
        tokens_h0: Mutex::new(None),
    });
    let (tx, rx) = mpsc::channel::<Oferta>();
    for v6 in [false, true] {
        let (c, t) = (comum.clone(), tx.clone());
        std::thread::spawn(move || laco_lan(c, t, v6));
    }
    {
        let (c, t) = (comum.clone(), tx.clone());
        std::thread::spawn(move || laco_dht(c, t));
    }
    drop(tx);

    let con = Connection::session()?;
    let dbus = DBusProxy::new(&con)?;
    let c_abrir = comum.clone();
    let tray = Remoto {
        con: con.clone(),
        codigo: codigo_atual(),
        auto: arquivo_autostart().exists(),
        sair: false,
        vigia: true,
        ao_abrir: Some(Arc::new(move || pausar_e_soltar_lan(&c_abrir))),
    };
    let h = tray.assume_sni_available(true).spawn()?;

    let mut filho: Option<Child> = None;
    let mut vistos: HashSet<String> = HashSet::new();
    let mut primeira_vez = true;
    let mut ultimo_tray = Instant::now();
    loop {
        let pausado = comum.pausado.load(Ordering::SeqCst);
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(o) if !pausado => {
                let ch = comum.chaves.lock().unwrap().clone();
                if let Some(sid) = ch.and_then(|ch| oferta_valida(&ch, &o, inicio, &mut vistos)) {
                    log(&format!("pedido via {}: abrindo o Simba Remoto", o.origem));
                    let tokens = comum.tokens_h0.lock().unwrap().clone();
                    if guardar_oferta(&o, &sid, tokens).is_ok() {
                        pausar_e_soltar_lan(&comum);
                        filho = abrir_python(inicio);
                    }
                }
            }
            _ => {}
        }
        if let Some(f) = filho.as_mut() {
            if !matches!(f.try_wait(), Ok(None)) {
                filho = None;
            }
        }
        let app = dbus.name_has_owner(APP_ID.try_into()?).unwrap_or(false);
        if app || filho.is_some() {
            if !comum.pausado.swap(true, Ordering::SeqCst) {
                log("app aberto: vigia em pausa");
            }
        } else if comum.pausado.load(Ordering::SeqCst) {
            match ler_config().and_then(|(c, n)| Chaves::new(&c, &n)) {
                Some(ch) => {
                    let mudou = comum.chaves.lock().unwrap().as_ref().map_or(true, |a| a.codigo != ch.codigo);
                    if mudou {
                        *comum.tokens_h0.lock().unwrap() = None;
                    }
                    *comum.chaves.lock().unwrap() = Some(Arc::new(ch));
                    comum.geracao.fetch_add(1, Ordering::SeqCst);
                    comum.pausado.store(false, Ordering::SeqCst);
                    log("vigiando pedidos de acesso");
                    // descarta o que chegou antes da pausa
                    while rx.try_recv().is_ok() {}
                }
                None if primeira_vez => {
                    // 1º uso: o app cria o endereço (config.json) e sai quando ficar ocioso
                    pausar_e_soltar_lan(&comum);
                    filho = abrir_python(inicio);
                }
                None => {}
            }
            primeira_vez = false;
        }
        if ultimo_tray.elapsed() > Duration::from_secs(3) {
            ultimo_tray = Instant::now();
            h.update(|t| {
                t.codigo = codigo_atual();
                t.auto = arquivo_autostart().exists();
            });
        }
        if h.update(|t| t.sair) != Some(false) {
            h.shutdown().wait();
            let _ = std::fs::remove_file(pasta_run().join("vigia.pid"));
            return Ok(());
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn bencode_ida_e_volta() {
        let b = B::D(dic(vec![("a", B::I(-3)), ("b", B::L(vec![B::s("xy")]))]));
        let v = b.bytes();
        assert_eq!(v, b"d1:ai-3e1:bl2:xyee");
        let mut i = 0;
        assert_eq!(B::dec(&v, &mut i, 0).unwrap().bytes(), v);
    }

    #[test]
    fn selar_e_abrir() {
        let ch = Chaves::new("123456789", "teste").unwrap();
        let cab = serde_json::json!({"v": 1, "t": "end", "ts": 1});
        let s = ch.selar(&cab, "a=x").unwrap();
        let (c, sdp) = ch.abrir(&s).unwrap();
        assert_eq!(c["t"], "end");
        assert_eq!(sdp, "a=x");
    }

    fn de_hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    /// Valores gerados pelo sinal.py/dht.py (Python): o vigia tem de bater byte a byte.
    #[test]
    fn igual_ao_python() {
        let ch = Chaves::new("123 456 789", "x").unwrap();
        assert_eq!(hex(&ch.publica), "0b82ef2c7bc6f3416cda15c6a1fd7a704feb042a33ab307bc7edc69c1f1d8a3c");
        assert_eq!(hex(&ch.ident_lan), "fd26162805cd5077");
        let (cab, sdp) = ch.abrir(&de_hex("a4708b64545def74ffc75dfd2d400949756c2187e9ed6003bbab08a9739af9735b1b1db29c84a5090ce0f6e31b04af38941122e7f61e5a21180f5a6331d8a9c98ffba166")).unwrap();
        assert_eq!(cab["sid"], "abc");
        assert_eq!(cab["nome"], "Celular");
        assert!(sdp.starts_with("v=0"));
        let sig = ch.assin.sign(&assinatura_buffer(b"e0", 42, b"xyz")).to_bytes();
        assert_eq!(hex(&sig), "8bbc1c9edd0488f9e6df4bf36361ea0d6b0513241198cfa951dc2d00b5628adc5465a0c09a482027cd7ab333e55bd037c4826e55bfbb4b84b1a972997e1a8e0c");
    }
}

