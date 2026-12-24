//! Backend do portal Wallpaper: "Definir como plano de fundo" (Nautilus etc.) chama
//! simba-theme-bg-set, que só cria um symlink — a imagem não é movida.
//! Ativado pelo D-Bus (org.freedesktop.impl.portal.desktop.simba.service).

use zbus::blocking::connection;
use zbus::interface;
use zbus::zvariant::{ObjectPath, OwnedValue};

use crate::{rodar, Resultado};

struct Wallpaper;

#[interface(name = "org.freedesktop.impl.portal.Wallpaper")]
impl Wallpaper {
    #[zbus(name = "SetWallpaperURI")]
    fn set_wallpaper_uri(
        &self,
        _handle: ObjectPath<'_>,
        _app_id: &str,
        _parent_window: &str,
        uri: &str,
        _options: std::collections::HashMap<String, OwnedValue>,
    ) -> u32 {
        match caminho(uri) {
            Some(p) if rodar(&["simba-theme-bg-set", &p]) => 0,
            _ => 2,
        }
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        1
    }
}

/// file:///home/x/Imagem%20boa.png → /home/x/Imagem boa.png (só arquivos locais)
fn caminho(uri: &str) -> Option<String> {
    let resto = if let Some(r) = uri.strip_prefix("file://") {
        // file://host/caminho: o host é ignorado (como o urlparse do Python)
        &r[r.find('/')?..]
    } else if uri.contains("://") || uri.is_empty() {
        return None;
    } else {
        uri
    };
    let resto = resto.split(['?', '#']).next().unwrap_or("");
    if resto.is_empty() {
        return None;
    }
    let b = resto.as_bytes();
    let mut saida = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                saida.push(v);
                i += 3;
                continue;
            }
        }
        saida.push(b[i]);
        i += 1;
    }
    Some(String::from_utf8_lossy(&saida).into_owned())
}

pub fn main() -> Resultado {
    let _con = connection::Builder::session()?
        .name("org.freedesktop.impl.portal.desktop.simba")?
        .serve_at("/org/freedesktop/portal/desktop", Wallpaper)?
        .build()?;
    loop {
        std::thread::park();
    }
}

#[cfg(test)]
mod testes {
    use super::caminho;

    #[test]
    fn uris() {
        assert_eq!(caminho("file:///home/r/Imagem%20boa.png").as_deref(), Some("/home/r/Imagem boa.png"));
        assert_eq!(caminho("file://localhost/a/b%C3%A9.jpg").as_deref(), Some("/a/bé.jpg"));
        assert_eq!(caminho("/a/b.png").as_deref(), Some("/a/b.png"));
        assert_eq!(caminho("https://x/y.png"), None);
        assert_eq!(caminho("file:///a/100%.png").as_deref(), Some("/a/100%.png"));
    }
}
