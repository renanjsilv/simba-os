//! Regras `simba.monitor`: posição, escala, giro, espelhado, desligado; valem ao ligar o monitor e
//! também na hora em que a configuração muda.

use crate::{desenho::Elem, estado::Simba, janelas::Mon, saida::Saida};
use serde_json::Value;
use smithay::{
    backend::renderer::{element::utils::{CropRenderElement, Relocate, RelocateRenderElement, RescaleRenderElement}, gles::GlesRenderer},
    desktop::{layer_map_for_output, utils::with_surfaces_surface_tree},
    output::{Output, Scale},
    reexports::{calloop::timer::{TimeoutAction, Timer}, wayland_server::{backend::GlobalId, protocol::wl_surface::WlSurface}},
    utils::{Physical, Point, Rectangle, Size, Transform},
    wayland::{compositor::send_surface_state, fractional_scale::with_fractional_scale, seat::WaylandFocus},
};
use std::time::Duration;

/// Monitor ligado que não é uma área própria: repete outro (`espelha`) ou está desligado na configuração.
pub struct Extra { pub output: Output, pub espelha: Option<String> }

pub type ElemEspelho = CropRenderElement<RelocateRenderElement<RescaleRenderElement<Elem>>>;

const GIROS: [Transform; 8] = [Transform::Normal, Transform::_90, Transform::_180, Transform::_270, Transform::Flipped, Transform::Flipped90, Transform::Flipped180, Transform::Flipped270];
/// Número do compositor (e do protocolo): 0 a 7.
pub fn numero_do_giro(t: Transform) -> usize { GIROS.iter().position(|g| *g == t).unwrap_or(0) }

fn numero(v: &Value) -> Option<f64> { v.as_f64().or_else(|| v.as_str()?.parse().ok()) }
pub fn em_pe(o: &Output) -> Size<i32, Physical> { o.current_transform().transform_size(o.current_mode().map(|m| m.size).unwrap_or((1, 1).into())) }

/// Lugar de um monitor dado o que já está posto: "1920x0", "auto", "auto-left", "auto-up"...
fn lugar(pedido: &str, tam: (i32, i32), postos: &[crate::geometria::Ret]) -> (i32, i32) {
    if let Some((x, y)) = pedido.split_once('x').and_then(|(x, y)| Some((x.trim().parse().ok()?, y.trim().parse().ok()?))) { return (x, y) }
    let ponta = |f: fn(&crate::geometria::Ret) -> i32, maior: bool| { let l = postos.iter().map(f); if maior { l.max() } else { l.min() }.unwrap_or(0) };
    if postos.is_empty() { return (0, 0) }
    match pedido.trim_start_matches("auto-").trim_start_matches("center-") {
        "left" => (ponta(|r| r.loc.x, false) - tam.0, 0),
        "up" => (0, ponta(|r| r.loc.y, false) - tam.1),
        "down" => (0, ponta(|r| r.loc.y + r.size.h, true)),
        _ => (ponta(|r| r.loc.x + r.size.w, true), 0),
    }
}

impl Simba {
    /// Ajuste do monitor na configuração: o nome exato vence a descrição, que vence o genérico ("").
    pub fn regra_monitor(&self, o: &Output) -> Value {
        let f = o.physical_properties();
        let desc = format!("{} {}", f.make, f.model);
        self.regra_de(&o.name(), &desc)
    }
    pub fn regra_de(&self, nome: &str, desc: &str) -> Value {
        let l = &self.config.monitores;
        let achar = |f: &dyn Fn(&str) -> bool| l.iter().rev().find(|m| m["output"].as_str().is_some_and(f)).cloned();
        achar(&|n| n == nome).or_else(|| achar(&|n| n.strip_prefix("desc:").is_some_and(|d| !d.is_empty() && desc.starts_with(d.trim())))).or_else(|| achar(&|n| n.is_empty())).unwrap_or(Value::Null)
    }

    pub fn adicionar_tela(&mut self, o: Output) {
        self.extras.push(Extra { output: o, espelha: None });
        self.rever_monitores();
    }
    pub fn remover_tela(&mut self, nome: &str) {
        self.extras.retain(|x| x.output.name() != nome);
        self.apagadas.retain(|n| n != nome);
        self.tirar_area(nome);
        self.rever_monitores();
    }

    /// Tira o monitor da área de trabalho; as janelas dele esperam na área delas.
    fn tirar_area(&mut self, nome: &str) -> Option<Output> {
        let i = self.mons.iter().position(|m| m.output.name() == nome)?;
        let m = self.mons.remove(i);
        for l in layer_map_for_output(&m.output).layers() { l.layer_surface().send_close() }
        self.espaco.unmap_output(&m.output);
        if let Some(i) = self.globais_tela.iter().position(|(n, _)| n == nome) {
            // desliga já e apaga depois: um programa pode estar pedindo este monitor agora mesmo
            let g: GlobalId = self.globais_tela.remove(i).1;
            self.dh.disable_global::<Self>(g.clone());
            let _ = self.laco.insert_source(Timer::from_duration(Duration::from_secs(5)), move |_, _, e| { e.dh.remove_global::<Self>(g.clone()); TimeoutAction::Drop });
        }
        self.trava.telas.retain(|(o, _)| *o != m.output);
        self.avisar("monitorremoved", nome);
        Some(m.output)
    }

    fn por_area(&mut self, o: Output) {
        self.globais_tela.push((o.name(), o.create_global::<Self>(&self.dh)));
        let area = (1..).map(|n: i32| n.to_string()).find(|a| self.mon_da_area(a).is_none()).unwrap();
        let id = (0..).find(|i| self.mons.iter().all(|m| m.id != *i)).unwrap();
        let nome = o.name();
        self.mons.push(Mon { id, output: o, anterior: area.clone(), area, especial: None });
        self.avisar("monitoradded", &nome);
    }

    /// Decide o papel de cada monitor (área própria, espelho, desligado) e aplica as regras.
    pub fn rever_monitores(&mut self) {
        let primeiro = self.mons.is_empty();
        let todos: Vec<Output> = self.mons.iter().map(|m| m.output.clone()).chain(self.extras.iter().map(|x| x.output.clone())).collect();
        let regras: Vec<Value> = todos.iter().map(|o| self.regra_monitor(o)).collect();
        let nomes: Vec<String> = todos.iter().map(|o| o.name()).collect();
        let fora = |i: usize| regras[i]["disabled"] == true || regras[i]["mode"] == "disable";
        let mut papel: Vec<Option<Extra>> = (0..todos.len()).map(|i| {
            let alvo = regras[i]["mirror"].as_str().filter(|a| !a.is_empty());
            // só espelha quem está ligado e não é espelho de outro
            let alvo = alvo.and_then(|a| (0..todos.len()).find(|k| *k != i && nomes[*k] == a && !fora(*k) && regras[*k]["mirror"].as_str().is_none_or(str::is_empty)));
            if fora(i) { Some(Extra { output: todos[i].clone(), espelha: None }) }
            else { alvo.map(|k| Extra { output: todos[i].clone(), espelha: Some(nomes[k].clone()) }) }
        }).collect();
        // nunca fica sem nenhuma tela
        if !papel.is_empty() && papel.iter().all(Option::is_some) { papel[0] = None }

        let mut mudou = false;
        for (i, o) in todos.iter().enumerate() {
            mudou |= self.aplicar_modo(o, &regras[i]);
            let giro = numero(&regras[i]["transform"]).and_then(|n| GIROS.get(n as usize)).copied().unwrap_or(Transform::Normal);
            // na janela de experiência o giro é o da própria janela
            if !matches!(self.saida, Saida::Janela(_)) && o.current_transform() != giro { o.change_current_state(None, Some(giro), None, None); mudou = true }
            let (modo, mm) = (o.current_mode().map(|m| m.size).unwrap_or_default(), o.physical_properties().size);
            let auto = if mm.w > 0 && modo.w as f64 / (mm.w as f64 / 25.4) > 180.0 { 2.0 } else { 1.0 };
            let escala = numero(&regras[i]["scale"]).filter(|e| (0.5..=4.0).contains(e)).unwrap_or(auto);
            if o.current_scale().fractional_scale() != escala { o.change_current_state(None, None, Some(Scale::Fractional(escala)), None); mudou = true }
        }

        let extras: Vec<Extra> = papel.iter_mut().filter_map(Option::take).collect();
        let e_extra = |n: &str| extras.iter().any(|x| x.output.name() == n);
        for (n, o) in nomes.iter().zip(&todos) {
            let tem = self.mons.iter().any(|m| m.output == *o);
            if e_extra(n) && tem { self.tirar_area(n); mudou = true }
        }
        for x in &extras {
            let antes = self.extras.iter().find(|a| a.output == x.output);
            if antes.is_none_or(|a| a.espelha != x.espelha) { mudou = true }
            if x.espelha.is_none() { if let Saida::Drm(d) = &mut self.saida { d.apagar(&x.output.name()) } }
        }
        self.extras = extras;

        // lugares: primeiro os fixos, depois os automáticos, na ordem em que foram ligados
        let ativos: Vec<usize> = (0..todos.len()).filter(|i| !self.extras.iter().any(|x| x.output == todos[*i])).collect();
        let fixo = |i: usize| regras[i]["position"].as_str().is_some_and(|p| !p.starts_with("auto") && p.contains('x'));
        let mut postos = vec![];
        for i in ativos.iter().copied().filter(|i| fixo(*i)).chain(ativos.iter().copied().filter(|i| !fixo(*i))) {
            let (o, t) = (&todos[i], em_pe(&todos[i]).to_f64().to_logical(todos[i].current_scale().fractional_scale()).to_i32_round::<i32>());
            let p = lugar(regras[i]["position"].as_str().unwrap_or("auto"), (t.w, t.h), &postos);
            postos.push(crate::geometria::ret(p.0, p.1, t.w, t.h));
            if o.current_location() != p.into() || self.espaco.output_geometry(o).is_none() {
                o.change_current_state(None, None, None, Some(p.into()));
                self.espaco.map_output(o, p);
                mudou = true;
            }
        }
        for i in ativos { if !self.mons.iter().any(|m| m.output == todos[i]) { self.por_area(todos[i].clone()); mudou = true } }

        if !mudou { return }
        let p = self.ponteiro.current_location();
        if let Some(t) = self.mons.first().map(|m| m.tela()).filter(|_| primeiro || !self.mons.iter().any(|m| m.tela().to_f64().contains(p))) {
            self.ponteiro.set_location((t.loc.x as f64 + t.size.w as f64 / 2.0, t.loc.y as f64 + t.size.h as f64 / 2.0).into());
        }
        self.telas_mudaram();
        for m in &self.mons {
            let t = m.tela().size;
            if let Some((_, s)) = self.trava.telas.iter().find(|(o, _)| *o == m.output) {
                s.with_pending_state(|e| e.size = Some((t.w as u32, t.h as u32).into()));
                s.send_configure();
            }
        }
        self.avisar_escalas();
    }

    /// Troca o modo de vídeo quando a regra pede outro (só no vídeo de verdade).
    fn aplicar_modo(&mut self, o: &Output, regra: &Value) -> bool {
        let Saida::Drm(d) = &mut self.saida else { return false };
        match d.trocar_modo(&o.name(), regra) {
            Ok(None) => false,
            Ok(Some(m)) => { o.change_current_state(Some(m), None, None, None); true }
            Err(e) => { tracing::warn!("modo de {}: {e}", o.name()); false }
        }
    }

    /// Diz a todos os programas em que escala desenhar.
    pub fn avisar_escalas(&self) {
        for j in self.jans.values() { self.avisar_escala(j) }
        for m in &self.mons { for l in layer_map_for_output(&m.output).layers() { escala_da_arvore(l.wl_surface(), &m.output) } }
        for (o, s) in &self.trava.telas { escala_da_arvore(s.wl_surface(), o) }
    }
    /// Janela que passou para um monitor de outra escala.
    pub fn avisar_escala(&self, j: &crate::janelas::Jan) {
        if let (Some(s), Some(m)) = (j.window.wl_surface(), self.mon_da_janela(j)) { escala_da_arvore(&s, &m.output) }
    }

    /// O que o monitor `o` mostra quando repete o monitor `i`: a mesma cena, encolhida ou aumentada, com
    /// tarja preta se a proporção for outra.
    pub fn elementos_espelho(&mut self, r: &mut GlesRenderer, i: usize, o: &Output) -> Vec<ElemEspelho> {
        let fonte = &self.mons[i].output;
        let esc = fonte.current_scale().fractional_scale();
        let (de, para) = (em_pe(fonte), em_pe(o));
        // a cena está em pixels da fonte; o alvo tem de concordar com a escala dela
        if o.current_scale().fractional_scale() != esc { o.change_current_state(None, None, Some(Scale::Fractional(esc)), None) }
        let k = (para.w as f64 / de.w as f64).min(para.h as f64 / de.h as f64);
        let tam: Size<i32, Physical> = de.to_f64().upscale(k).to_i32_round();
        let canto = Point::from(((para.w - tam.w) / 2, (para.h - tam.h) / 2));
        let v = self.elementos(r, i, true);
        v.into_iter().filter_map(|e| {
            let e = RelocateRenderElement::from_element(RescaleRenderElement::from_element(e, (0, 0).into(), k), canto, Relocate::Relative);
            CropRenderElement::from_element(e, esc, Rectangle::new(canto, tam))
        }).collect()
    }
    pub fn fonte_do_espelho(&self, x: &Extra) -> Option<usize> { let n = x.espelha.as_ref()?; self.mons.iter().position(|m| m.output.name() == *n) }
}

fn escala_da_arvore(s: &WlSurface, o: &Output) {
    let e = o.current_scale();
    with_surfaces_surface_tree(s, |s, st| {
        send_surface_state(s, st, e.integer_scale(), o.current_transform());
        with_fractional_scale(st, |f| f.set_preferred_scale(e.fractional_scale()));
    });
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::geometria::ret;
    #[test]
    fn lugares() {
        let l = [ret(0, 0, 1920, 1080), ret(1920, 0, 1000, 700)];
        assert_eq!(lugar("100x-50", (10, 10), &l), (100, -50));
        assert_eq!(lugar("auto", (10, 10), &l), (2920, 0));
        assert_eq!(lugar("auto-left", (800, 10), &l), (-800, 0));
        assert_eq!(lugar("auto-up", (10, 600), &l), (0, -600));
        assert_eq!(lugar("auto-down", (10, 600), &l), (0, 1080));
        assert_eq!(lugar("auto-left", (800, 10), &[]), (0, 0));
    }
    #[test]
    fn giros_como_no_compositor() { assert_eq!((numero_do_giro(Transform::_90), numero_do_giro(Transform::Flipped270)), (1, 7)) }
}
