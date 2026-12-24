//! O mínimo de EGL + OpenGL ES para desenhar um efeito (shader) fora da tela e trazer os pixels de volta.
//! As bibliotecas do sistema são abertas na hora: só quem usa (o orbe do Draco) paga a memória do driver.

use std::{cell::Cell, os::fd::{FromRawFd, OwnedFd}, ffi::{c_char, c_void, CStr, CString}, ptr::{null, null_mut}};

type P = *mut c_void;
macro_rules! gl {
    ($($n:ident($($t:ty),*) $(-> $r:ty)?;)*) => {
        #[allow(non_snake_case)]
        struct Gl { $($n: unsafe extern "C" fn($($t),*) $(-> $r)?),* }
        impl Gl {
            /// Seguro só com um `f` que devolva funções de verdade com estes nomes.
            unsafe fn abrir(f: impl Fn(&CStr) -> P) -> Option<Gl> {
                Some(Gl { $($n: { let p = f(CStr::from_bytes_with_nul(concat!(stringify!($n), "\0").as_bytes()).ok()?); if p.is_null() { return None } std::mem::transmute::<P, unsafe extern "C" fn($($t),*) $(-> $r)?>(p) }),* })
            }
        }
    };
}
gl! {
    glCreateShader(u32) -> u32; glShaderSource(u32, i32, *const *const c_char, *const i32); glCompileShader(u32); glGetShaderiv(u32, u32, *mut i32); glGetShaderInfoLog(u32, i32, *mut i32, *mut c_char);
    glCreateProgram() -> u32; glAttachShader(u32, u32); glLinkProgram(u32); glGetProgramiv(u32, u32, *mut i32); glUseProgram(u32);
    glGetUniformLocation(u32, *const c_char) -> i32; glUniform1f(i32, f32); glUniform4f(i32, f32, f32, f32, f32);
    glGenVertexArrays(i32, *mut u32); glBindVertexArray(u32); glDrawArrays(u32, i32, i32); glViewport(i32, i32, i32, i32);
    glGenTextures(i32, *mut u32); glDeleteTextures(i32, *const u32); glTexParameteri(u32, u32, i32); glPixelStorei(u32, i32); glTexSubImage2D(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void); glBindTexture(u32, u32); glTexStorage2D(u32, i32, u32, i32, i32);
    glGenFramebuffers(i32, *mut u32); glDeleteFramebuffers(i32, *const u32); glEnable(u32); glDisable(u32); glBlendFunc(u32, u32); glClearColor(f32, f32, f32, f32); glClear(u32); glFlush(); glBindFramebuffer(u32, u32); glFramebufferTexture2D(u32, u32, u32, u32, i32); glCheckFramebufferStatus(u32) -> u32;
    glReadPixels(i32, i32, i32, i32, u32, u32, P); glGetError() -> u32;
}

/// Um efeito compilado e onde fica cada número que ele recebe.
pub struct Efeito { prog: u32, onde: i32, nums: Vec<(&'static str, i32)> }
/// Funções do EGL para entregar uma textura a outro programa.
struct Saida { d: P, c: P,
    imagem: unsafe extern "C" fn(P, P, u32, P, *const isize) -> P, solta: unsafe extern "C" fn(P, P) -> u32,
    pergunta: unsafe extern "C" fn(P, P, *mut i32, *mut i32, *mut u64) -> u32, exporta: unsafe extern "C" fn(P, P, *mut i32, *mut i32, *mut i32) -> u32 }
pub struct Gpu { g: Gl, fbo: u32, alvo: Cell<(u32, i32, i32)>, saida: Option<Saida>, direto: Cell<Option<(i32, i32)>>, folha: Cell<(u32, i32, i32)>, cola: Cell<u32> }
/// Uma tela na memória da placa, com os descritores que o compositor precisa para mostrá-la sem cópia.
pub struct Quadro { tex: u32, fbo: u32, pub w: i32, pub h: i32, pub formato: u32, pub modo: u64, pub planos: Vec<(OwnedFd, u32, u32)> }

const VERTICE: &str = "#version 300 es\nuniform vec4 onde;\nout vec2 qt_TexCoord0;\nvoid main() { vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2)); qt_TexCoord0 = p * onde.xy + onde.zw; gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0); }";

/// Com duas placas, a que cuida da tela (a mesma que o compositor escolhe): desenhar na outra obrigaria a copiar tudo e a acordá-la.
/// Seguro só com um `f` que devolva funções de verdade do EGL.
unsafe fn placa_da_tela(f: impl Fn(&CStr) -> P) -> Option<P> {
    let no = std::fs::read_dir("/sys/class/drm").ok()?.flatten().find(|e| e.file_name().to_string_lossy().starts_with("renderD") && std::fs::read_to_string(e.path().join("device/boot_vga")).is_ok_and(|v| v.trim() == "1"))?;
    let no = format!("/dev/dri/{}", no.file_name().to_string_lossy());
    let f1 = |n: &CStr| { let p = f(n); (!p.is_null()).then_some(p) };
    let listar: unsafe extern "C" fn(i32, *mut P, *mut i32) -> u32 = std::mem::transmute(f1(c"eglQueryDevicesEXT")?);
    let texto: unsafe extern "C" fn(P, i32) -> *const c_char = std::mem::transmute(f1(c"eglQueryDeviceStringEXT")?);
    let (mut v, mut n) = ([null_mut(); 16], 0);
    if listar(16, v.as_mut_ptr(), &mut n) == 0 { return None }
    v[..n.clamp(0, 16) as usize].iter().copied().find(|d| { let t = texto(*d, 0x3377); !t.is_null() && CStr::from_ptr(t).to_bytes() == no.as_bytes() })
}

impl Gpu {
    /// Contexto sem janela, preso à linha de execução que chamou.
    pub fn abrir() -> Option<Gpu> {
        // Seguro: assinaturas do EGL 1.5/GLES 3.0; todo ponteiro é conferido antes de usar
        unsafe {
            let lib = libc::dlopen(c"libEGL.so.1".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
            if lib.is_null() { return None }
            let egl = |n: &CStr| { let p = libc::dlsym(lib, n.as_ptr()); (!p.is_null()).then_some(p) };
            let achar: unsafe extern "C" fn(*const c_char) -> P = std::mem::transmute(egl(c"eglGetProcAddress")?);
            let tela: unsafe extern "C" fn(u32, P, *const isize) -> P = std::mem::transmute(egl(c"eglGetPlatformDisplay")?);
            let iniciar: unsafe extern "C" fn(P, *mut i32, *mut i32) -> u32 = std::mem::transmute(egl(c"eglInitialize")?);
            let api: unsafe extern "C" fn(u32) -> u32 = std::mem::transmute(egl(c"eglBindAPI")?);
            let contexto: unsafe extern "C" fn(P, P, P, *const i32) -> P = std::mem::transmute(egl(c"eglCreateContext")?);
            let usar: unsafe extern "C" fn(P, P, P, P) -> u32 = std::mem::transmute(egl(c"eglMakeCurrent")?);
            let d = placa_da_tela(|n| achar(n.as_ptr())).map_or(null_mut(), |p| tela(0x313F, p, null())); // EGL_PLATFORM_DEVICE_EXT
            let d = if d.is_null() { tela(0x31DD, null_mut(), null()) } else { d }; // EGL_PLATFORM_SURFACELESS_MESA
            if d.is_null() || iniciar(d, null_mut(), null_mut()) == 0 || api(0x30A0) == 0 { return None }
            let c = contexto(d, null_mut(), null_mut(), [0x3098, 3, 0x3038].as_ptr());
            if c.is_null() || usar(d, null_mut(), null_mut(), c) == 0 { return None }
            let g = Gl::abrir(|n| achar(n.as_ptr()))?;
            let (mut v, mut f) = (0, 0);
            (g.glGenVertexArrays)(1, &mut v);
            (g.glBindVertexArray)(v);
            (g.glGenFramebuffers)(1, &mut f);
            (g.glBindFramebuffer)(0x8D40, f);
            let f1 = |n: &CStr| { let p = achar(n.as_ptr()); (!p.is_null()).then_some(p) };
            let saida = (|| Some(Saida { d, c,
                imagem: std::mem::transmute::<P, unsafe extern "C" fn(P, P, u32, P, *const isize) -> P>(f1(c"eglCreateImage")?), solta: std::mem::transmute::<P, unsafe extern "C" fn(P, P) -> u32>(f1(c"eglDestroyImage")?),
                pergunta: std::mem::transmute::<P, unsafe extern "C" fn(P, P, *mut i32, *mut i32, *mut u64) -> u32>(f1(c"eglExportDMABUFImageQueryMESA")?), exporta: std::mem::transmute::<P, unsafe extern "C" fn(P, P, *mut i32, *mut i32, *mut i32) -> u32>(f1(c"eglExportDMABUFImageMESA")?) }))();
            Some(Gpu { g, fbo: f, alvo: Cell::new((0, 0, 0)), saida, direto: Cell::new(None), folha: Cell::new((0, 0, 0)), cola: Cell::new(0) })
        }
    }
    pub fn efeito(&self, fonte: &str, nums: &[&'static str]) -> Option<Efeito> {
        let g = &self.g;
        // Seguro: contexto ativo nesta linha de execução; textos com o zero no fim
        unsafe {
            let prog = (g.glCreateProgram)();
            for (tipo, s) in [(0x8B31, VERTICE), (0x8B30, fonte)] {
                let (o, s, mut ok) = ((g.glCreateShader)(tipo), CString::new(s).ok()?, 0);
                (g.glShaderSource)(o, 1, &s.as_ptr(), null());
                (g.glCompileShader)(o);
                (g.glGetShaderiv)(o, 0x8B81, &mut ok);
                if ok == 0 {
                    let mut b = [0u8; 1024];
                    (g.glGetShaderInfoLog)(o, 1023, null_mut(), b.as_mut_ptr().cast());
                    eprintln!("simba-barra: efeito não compilou: {}", String::from_utf8_lossy(&b).trim_end_matches('\0'));
                    return None;
                }
                (g.glAttachShader)(prog, o);
            }
            let mut ok = 0;
            (g.glLinkProgram)(prog);
            (g.glGetProgramiv)(prog, 0x8B82, &mut ok);
            if ok == 0 { return None }
            let nums = nums.iter().filter_map(|n| Some((*n, (g.glGetUniformLocation)(prog, CString::new(*n).ok()?.as_ptr())))).collect();
            Some(Efeito { prog, onde: (g.glGetUniformLocation)(prog, c"onde".as_ptr()), nums })
        }
    }
    /// Uma tela nova para entregar ao compositor; `None` se o driver não souber.
    pub fn quadro(&self, w: i32, h: i32) -> Option<Quadro> {
        let (g, s) = (&self.g, self.saida.as_ref()?);
        // Seguro: contexto ativo; os vetores têm lugar para os 4 planos que o EGL pode devolver
        unsafe {
            let (mut tex, mut fbo) = (0, 0);
            (g.glGenTextures)(1, &mut tex);
            (g.glBindTexture)(0x0DE1, tex);
            (g.glTexStorage2D)(0x0DE1, 1, 0x8058, w, h);
            (g.glGenFramebuffers)(1, &mut fbo);
            (g.glBindFramebuffer)(0x8D40, fbo);
            (g.glFramebufferTexture2D)(0x8D40, 0x8CE0, 0x0DE1, tex, 0);
            let mut q = Quadro { tex, fbo, w, h, formato: 0, modo: 0, planos: vec![] };
            let certo = (g.glCheckFramebufferStatus)(0x8D40) == 0x8CD5;
            (g.glBindFramebuffer)(0x8D40, self.fbo);
            let img = if certo { (s.imagem)(s.d, s.c, 0x30B1, tex as usize as P, [0x3038isize].as_ptr()) } else { null_mut() };
            if !img.is_null() {
                let (mut cc, mut n, mut modos, mut fds, mut passos, mut inicios) = (0, 0, [0u64; 4], [-1i32; 4], [0i32; 4], [0i32; 4]);
                if (s.pergunta)(s.d, img, &mut cc, &mut n, modos.as_mut_ptr()) != 0 && (1..=4).contains(&n) && (s.exporta)(s.d, img, fds.as_mut_ptr(), passos.as_mut_ptr(), inicios.as_mut_ptr()) != 0 {
                    (q.formato, q.modo) = (cc as u32, modos[0]);
                    for i in 0..n as usize {
                        // plano sem descritor próprio mora no mesmo do primeiro
                        let fd = if fds[i] >= 0 { fds[i] } else { libc::fcntl(fds[0], libc::F_DUPFD_CLOEXEC, 0) };
                        if fd >= 0 { q.planos.push((OwnedFd::from_raw_fd(fd), inicios[i] as u32, passos[i] as u32)) }
                    }
                    if q.planos.len() != n as usize { q.planos.clear() }
                }
                (s.solta)(s.d, img);
            }
            if q.planos.is_empty() { self.soltar(q); return None }
            Some(q)
        }
    }
    pub fn soltar(&self, q: Quadro) { unsafe { (self.g.glDeleteFramebuffers)(1, &q.fbo); (self.g.glDeleteTextures)(1, &q.tex) } }   // Seguro: contexto ativo, nomes criados em `quadro`
    /// Até o `entregar`, o que se `pintar` e `colar` vai para `q`, uma camada sobre a outra.
    pub fn mirar(&self, q: &Quadro) {
        let g = &self.g;
        // Seguro: contexto ativo
        unsafe {
            (g.glBindFramebuffer)(0x8D40, q.fbo);
            (g.glViewport)(0, 0, q.w, q.h);
            (g.glClearColor)(0.0, 0.0, 0.0, 0.0);
            (g.glClear)(0x4000);
            (g.glEnable)(0x0BE2);
            (g.glBlendFunc)(1, 0x0303);
        }
        self.direto.set(Some((q.w, q.h)));
    }
    pub fn entregar(&self) { unsafe { (self.g.glDisable)(0x0BE2); (self.g.glFlush)(); (self.g.glBindFramebuffer)(0x8D40, self.fbo) } self.direto.set(None) }   // Seguro: contexto ativo
    pub fn direto(&self) -> bool { self.direto.get().is_some() }
    /// O efeito direto na tela mirada, na área em pixels `[x, y, w, h]` (pode passar das beiradas).
    pub fn pintar(&self, e: &Efeito, v: &[f32], onde: [f32; 4], a: [i32; 4]) {
        let g = &self.g;
        // Seguro: contexto ativo
        unsafe {
            (g.glViewport)(a[0], a[1], a[2], a[3]);
            (g.glUseProgram)(e.prog);
            for ((_, onde), v) in e.nums.iter().zip(v) { (g.glUniform1f)(*onde, *v) }
            (g.glUniform4f)(e.onde, onde[0], onde[1], onde[2], onde[3]);
            (g.glDrawArrays)(4, 0, 3);
        }
    }
    /// Cola na tela mirada o pedaço `[x, y, w, h]` de um desenho feito em CPU do tamanho da tela.
    pub fn colar(&self, pm: &[u8], a: [i32; 4]) {
        let (g, Some((w, h))) = (&self.g, self.direto.get()) else { return };
        let (x, y) = (a[0].clamp(0, w), a[1].clamp(0, h));
        let (pw, ph) = ((a[0] + a[2]).min(w) - x, (a[1] + a[3]).min(h) - y);
        if pw <= 0 || ph <= 0 || pm.len() < (w * h * 4) as usize { return }
        if self.cola.get() == 0 {
            let Some(e) = self.efeito("#version 300 es\nprecision highp float;\nuniform sampler2D folha;\nin vec2 qt_TexCoord0;\nout vec4 c;\nvoid main() { c = texelFetch(folha, ivec2(gl_FragCoord.xy), 0); }", &[]) else { return };
            self.cola.set(e.prog);
        }
        // Seguro: contexto ativo; a leitura fica dentro de `pm` (tamanho conferido acima)
        unsafe {
            let (mut t, tw, th) = self.folha.get();
            if (tw, th) != (w, h) {
                if t != 0 { (g.glDeleteTextures)(1, &t) }
                (g.glGenTextures)(1, &mut t);
                (g.glBindTexture)(0x0DE1, t);
                (g.glTexStorage2D)(0x0DE1, 1, 0x8058, w, h);
                (g.glTexParameteri)(0x0DE1, 0x2801, 0x2600);
                self.folha.set((t, w, h));
            }
            (g.glBindTexture)(0x0DE1, t);
            (g.glPixelStorei)(0x0CF2, w);
            (g.glTexSubImage2D)(0x0DE1, 0, x, y, pw, ph, 0x1908, 0x1401, pm.as_ptr().add(((y * w + x) * 4) as usize).cast());
            (g.glPixelStorei)(0x0CF2, 0);
            (g.glViewport)(x, y, pw, ph);
            (g.glUseProgram)(self.cola.get());
            (g.glDrawArrays)(4, 0, 3);
        }
    }
    /// Desenha o efeito em w×h (`onde`: escala e começo das coordenadas dele, `[1, 1, 0, 0]` = a área toda) e escreve em `sai` (RGBA já multiplicado pela opacidade, de cima para baixo).
    pub fn desenhar(&self, e: &Efeito, v: &[f32], onde: [f32; 4], w: u32, h: u32, sai: &mut Vec<u8>) -> bool {
        let (g, w, h) = (&self.g, w as i32, h as i32);
        if w <= 0 || h <= 0 { return false }
        let (tex, tw, th) = self.alvo.get();
        // Seguro: contexto ativo; `sai` tem w*h*4 bytes na hora da leitura
        unsafe {
            if w > tw || h > th {
                let (nw, nh, mut t) = (w.max(tw), h.max(th), 0);
                if tex != 0 { (g.glDeleteTextures)(1, &tex) }
                (g.glGenTextures)(1, &mut t);
                (g.glBindTexture)(0x0DE1, t);
                (g.glTexStorage2D)(0x0DE1, 1, 0x8058, nw, nh);
                (g.glFramebufferTexture2D)(0x8D40, 0x8CE0, 0x0DE1, t, 0);
                self.alvo.set((t, nw, nh));
                if (g.glCheckFramebufferStatus)(0x8D40) != 0x8CD5 { self.alvo.set((t, 0, 0)); return false }
            }
            (g.glViewport)(0, 0, w, h);
            (g.glUseProgram)(e.prog);
            for ((_, onde), v) in e.nums.iter().zip(v) { (g.glUniform1f)(*onde, *v) }
            (g.glUniform4f)(e.onde, onde[0], onde[1], onde[2], onde[3]);
            // um triângulo que cobre tudo: não precisa limpar antes nem misturar
            (g.glDrawArrays)(4, 0, 3);
            sai.resize((w * h * 4) as usize, 0);
            (g.glReadPixels)(0, 0, w, h, 0x1908, 0x1401, sai.as_mut_ptr().cast());
            (g.glGetError)() == 0
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn desenha_de_cima_para_baixo() {
        let Some(g) = Gpu::abrir() else { return };   // máquina sem driver nenhum
        let e = g.efeito("#version 300 es\nprecision highp float;\nin vec2 qt_TexCoord0;\nout vec4 c;\nuniform float k;\nvoid main() { c = vec4(qt_TexCoord0.y < 0.5 ? k : 0.0, 0.0, 0.0, 1.0); }", &["k"]).unwrap();
        let mut b = vec![];
        assert!(g.desenhar(&e, &[1.0], [1.0, 1.0, 0.0, 0.0], 4, 4, &mut b));
        assert_eq!((b[0], b[3], b[4 * 4 * 3]), (255, 255, 0));
        // menor depois de maior reaproveita a mesma textura
        assert!(g.desenhar(&e, &[1.0], [1.0, 1.0, 0.0, 0.0], 2, 2, &mut b) && b.len() == 16 && b[0] == 255);
    }
}
