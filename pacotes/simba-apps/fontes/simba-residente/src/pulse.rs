//! Áudio da Central direto pela libpulse (pipewire-pulse), sem abrir `pactl -f json` 3 vezes.
//! Devolve as listas no mesmo formato do JSON do pactl, para o resto do central.rs não mudar.

use std::cell::RefCell;
use std::rc::Rc;

use libpulse_binding::callbacks::ListResult;
use libpulse_binding::context::{introspect, Context, FlagSet, State};
use libpulse_binding::mainloop::standard::{IterateResult, Mainloop};
use libpulse_binding::proplist::Proplist;
use serde_json::{json, Map, Value};

#[derive(Default)]
pub struct Audio {
    pub padrao_sink: String,
    pub padrao_source: String,
    pub sinks: Vec<Value>,
    pub sources: Vec<Value>,
}

fn dispositivo(nome: Option<&str>, desc: Option<&str>, props: &Proplist, mudo: bool, vol: u32) -> Value {
    let mut p = Map::new();
    for k in ["object.id", "device.bus", "device.form_factor"] {
        if let Some(v) = props.get_str(k) {
            p.insert(k.into(), json!(v));
        }
    }
    json!({
        "name": nome.unwrap_or(""),
        "description": desc.unwrap_or(""),
        "properties": p,
        "mute": mudo,
        "volume": {"c0": {"value": vol}},
    })
}

fn rodar(ml: &mut Mainloop) -> bool {
    matches!(ml.iterate(true), IterateResult::Success(_))
}

pub fn ler() -> Option<Audio> {
    let mut ml = Mainloop::new()?;
    let mut ctx = Context::new(&ml, "simba-central")?;
    ctx.connect(None, FlagSet::NOAUTOSPAWN, None).ok()?;
    loop {
        if !rodar(&mut ml) {
            return None;
        }
        match ctx.get_state() {
            State::Ready => break,
            State::Failed | State::Terminated => return None,
            _ => {}
        }
    }
    let r = Rc::new(RefCell::new(Audio::default()));
    let faltam = Rc::new(RefCell::new(3u8));
    let intro = ctx.introspect();
    {
        let (r, f) = (r.clone(), faltam.clone());
        intro.get_server_info(move |i| {
            let mut a = r.borrow_mut();
            a.padrao_sink = i.default_sink_name.as_deref().unwrap_or("").to_string();
            a.padrao_source = i.default_source_name.as_deref().unwrap_or("").to_string();
            *f.borrow_mut() -= 1;
        });
    }
    {
        let (r, f) = (r.clone(), faltam.clone());
        intro.get_sink_info_list(move |l: ListResult<&introspect::SinkInfo>| match l {
            ListResult::Item(s) => r.borrow_mut().sinks.push(dispositivo(
                s.name.as_deref(),
                s.description.as_deref(),
                &s.proplist,
                s.mute,
                s.volume.get().first().map_or(0, |v| v.0),
            )),
            _ => *f.borrow_mut() -= 1,
        });
    }
    {
        let (r, f) = (r.clone(), faltam.clone());
        intro.get_source_info_list(move |l: ListResult<&introspect::SourceInfo>| match l {
            ListResult::Item(s) => r.borrow_mut().sources.push(dispositivo(
                s.name.as_deref(),
                s.description.as_deref(),
                &s.proplist,
                s.mute,
                s.volume.get().first().map_or(0, |v| v.0),
            )),
            _ => *f.borrow_mut() -= 1,
        });
    }
    while *faltam.borrow() > 0 {
        if !rodar(&mut ml) {
            return None;
        }
    }
    ctx.disconnect();
    drop(intro);
    Rc::try_unwrap(r).ok().map(RefCell::into_inner)
}
