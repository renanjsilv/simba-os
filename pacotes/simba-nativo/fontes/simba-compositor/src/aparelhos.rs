//! `simba.device`: ajustes por teclado, mouse e touchpad. O nome é o que `simbactl devices` mostra.

use crate::{estado::Simba, saida::Saida};
use serde_json::{json, Value};
use smithay::{
    input::keyboard::XkbConfig,
    reexports::input::{AccelProfile, ClickMethod, Device, DeviceCapability, SendEventsMode},
};

/// "AT Translated Set 2 keyboard" → "at-translated-set-2-keyboard", como no compositor.
pub fn nome_interno(n: &str) -> String { n.trim().chars().map(|c| if c.is_whitespace() || c == ',' { '-' } else { c.to_ascii_lowercase() }).collect() }

/// Layout, variante, modelo, regras e opções.
pub type Mapa = [String; 5];
const CAMPOS: [&str; 5] = ["kb_layout", "kb_variant", "kb_model", "kb_rules", "kb_options"];

impl Simba {
    /// Ajuste próprio do aparelho (o último `simba.device` com esse nome que o define).
    fn do_aparelho(&self, nome: &str, chave: &str) -> Option<&Value> {
        self.config.aparelhos.iter().rev().filter(|a| a["name"].as_str().is_some_and(|n| nome_interno(n) == nome)).find_map(|a| a.get(chave).filter(|v| !v.is_null()))
    }
    fn mapa_de(&self, nome: &str) -> Mapa {
        // layout próprio zera a variante geral: "br + abnt2" não vira "us + abnt2"
        let proprio = self.do_aparelho(nome, "kb_layout").is_some();
        std::array::from_fn(|i| match self.do_aparelho(nome, CAMPOS[i]).and_then(Value::as_str) {
            Some(v) => v.to_string(),
            None if proprio && i == 1 => String::new(),
            None => self.config.texto(&format!("input:{}", CAMPOS[i])).to_string(),
        })
    }

    /// Chamado a cada tecla: outro teclado, outro layout. Com uma tecla presa espera soltar.
    pub fn teclado_em_uso(&mut self, nome: &str) {
        if self.teclado.0 == nome { return }
        let nome = nome_interno(nome);
        if self.teclado.0 == nome { return }
        let mapa = self.mapa_de(&nome);
        if mapa != self.teclado.1 && !self.por_mapa(mapa) { return }
        self.teclado.0 = nome;
    }
    fn por_mapa(&mut self, m: Mapa) -> bool {
        let Some(t) = self.seat.get_keyboard() else { return false };
        if !t.pressed_keys().is_empty() { return false }
        let mods = t.modifier_state();
        let x = XkbConfig { layout: &m[0], variant: &m[1], model: &m[2], rules: &m[3], options: Some(m[4].clone()) };
        if t.set_xkb_config(self, x).is_err() { tracing::warn!("layout de teclado inválido: {} {}", m[0], m[1]) }
        // Caps e Num continuam como estavam
        t.set_modifier_state(mods);
        self.teclado.1 = m;
        true
    }
    /// A configuração mudou: o layout e os ajustes de mouse valem na hora.
    pub fn rever_aparelhos(&mut self) {
        let m = self.mapa_de(&self.teclado.0);
        if m != self.teclado.1 { self.por_mapa(m); }
        let l = if let Saida::Drm(d) = &self.saida { d.entradas.clone() } else { return };
        for mut d in l { self.ajustar_entrada(&mut d) }
    }

    pub fn ajustar_entrada(&self, d: &mut Device) {
        let c = &self.config;
        let nome = nome_interno(d.name());
        let toque = d.config_tap_finger_count() > 0;
        let v = |k: &str| self.do_aparelho(&nome, k).or_else(|| if toque { c.opcao(&format!("input:touchpad:{k}")) } else { None }).or_else(|| if toque && k == "natural_scroll" { None } else { c.opcao(&format!("input:{k}")) });
        let liga = |k: &str, p: bool| v(k).map_or(p, |x| x.as_bool().or_else(|| x.as_f64().map(|n| n != 0.0)).unwrap_or(p));
        let modo = if self.do_aparelho(&nome, "enabled").and_then(Value::as_bool) == Some(false) { SendEventsMode::DISABLED } else { SendEventsMode::ENABLED };
        if d.config_send_events_mode() != modo { let _ = d.config_send_events_set_mode(modo); }
        if toque {
            let _ = d.config_tap_set_enabled(liga("tap_to_click", true));
            let _ = d.config_dwt_set_enabled(liga("disable_while_typing", true));
            let _ = d.config_click_set_method(if liga("clickfinger_behavior", false) { ClickMethod::Clickfinger } else { ClickMethod::ButtonAreas });
        }
        if d.config_scroll_has_natural_scroll() { let _ = d.config_scroll_set_natural_scroll_enabled(liga("natural_scroll", false)); }
        if d.config_left_handed_is_available() { let _ = d.config_left_handed_set(liga("left_handed", false)); }
        if d.config_accel_is_available() {
            let _ = d.config_accel_set_speed(v("sensitivity").and_then(Value::as_f64).unwrap_or(0.0).clamp(-1.0, 1.0));
            let perfil = match v("accel_profile").and_then(Value::as_str).unwrap_or("") { "flat" => Some(AccelProfile::Flat), "adaptive" => Some(AccelProfile::Adaptive), _ => d.config_accel_default_profile() };
            if let Some(p) = perfil { let _ = d.config_accel_set_profile(p); }
        }
    }

    /// `simbactl devices`
    pub fn aparelhos_json(&self, mapa: &str) -> Value {
        let mut r = json!({ "mice": [], "keyboards": [], "tablets": [], "touch": [], "switches": [] });
        let mut por = |k: &str, v: Value| r[k].as_array_mut().unwrap().push(v);
        let teclado = |end: usize, nome: &str| {
            let m = self.mapa_de(nome);
            json!({ "address": format!("0x{end:x}"), "name": nome, "rules": m[3], "model": m[2], "layout": m[0], "variant": m[1], "options": m[4],
                "active_layout_index": 0, "active_keymap": mapa, "main": nome == self.teclado.0 || self.teclado.0.is_empty() })
        };
        let l: &[Device] = if let Saida::Drm(d) = &self.saida { &d.entradas } else { &[] };
        for (i, d) in l.iter().enumerate() {
            let (end, nome) = (i + 1, nome_interno(d.name()));
            if d.has_capability(DeviceCapability::Keyboard) { por("keyboards", teclado(end, &nome)) }
            if d.has_capability(DeviceCapability::Pointer) { por("mice", json!({ "address": format!("0x{end:x}"), "name": nome, "defaultSpeed": d.config_accel_default_speed() })) }
            if d.has_capability(DeviceCapability::Touch) { por("touch", json!({ "address": format!("0x{end:x}"), "name": nome })) }
            if d.has_capability(DeviceCapability::TabletTool) { por("tablets", json!({ "address": format!("0x{end:x}"), "type": "tablet", "name": nome })) }
            if d.has_capability(DeviceCapability::Switch) { por("switches", json!({ "address": format!("0x{end:x}"), "name": nome })) }
        }
        if l.is_empty() { por("keyboards", teclado(1, if self.teclado.0.is_empty() { "seat0" } else { &self.teclado.0 })) }
        r
    }
}

#[cfg(test)]
mod testes {
    #[test]
    fn nomes_como_no_compositor() { assert_eq!(super::nome_interno("AT Translated Set 2 keyboard"), "at-translated-set-2-keyboard") }
}
