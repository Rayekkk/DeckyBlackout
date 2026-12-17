// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! Decky Blackout's backend. It remembers what the user wants (`on` and the options) in settings.json; the panel's side
//! (src/blackout.ts) draws the black, because only it reaches Steam's UI, and reports what is really on the screen.
//! The two are kept apart: `on` is the wish, `screen` the effect.

mod state;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use dk::fs::{Json, load_settings, sweep_temp, write_json};
use dk::plugin::{Plugin, emit, info, warn};
use dk::rpc::{Boundary, Methods, Ready, ok};
use dk::{Error, Value};

use state::State;

/// Changes at every start of the console, not when only Steam or Decky restarts.
const BOOT_ID: &str = "/proc/sys/kernel/random/boot_id";

type Shared = Rc<RefCell<State>>;

/// Saves the state after `change`, then keeps it: a failed save changes nothing.
fn apply(
    shared: &Shared,
    path: &Path,
    change: impl FnOnce(&mut State) -> Result<(), Error>,
) -> Result<Value, Error> {
    let mut next = shared.borrow().clone();
    change(&mut next)?;
    write_json(path, &next.saved(), &Json::default()).map_err(|e| match e.errno() {
        Some(code) => {
            warn!("settings not saved: {}", e.shown());
            Error::refusal(format!(
                "The change could not be saved: {}.",
                dk::strerror(code)
            ))
        }
        None => e,
    })?;
    *shared.borrow_mut() = next;
    // Another caller than the panel (a tool) may have made the change: the panel reads the state again.
    emit("changed", vec![]);
    Ok(ok(Some(shared.borrow().public())))
}

fn flag(value: &Value, name: &str) -> Result<bool, Error> {
    value
        .as_bool()
        .ok_or_else(|| Error::refusal(format!("{name} must be true or false.")))
}

/// The state left in settings.json, as of this boot of the console.
fn restore(path: &Path, boot: String) -> State {
    // a damaged file is kept aside by dk::fs and the defaults used
    let saved = load_settings(path, &State::defaults());
    if !saved.detail.is_empty() {
        warn!("settings: {}", saved.detail);
    }
    State::load(&saved.value, boot)
}

fn plugin(shared: Shared, path: PathBuf, boot: String, ready: Ready) -> Plugin {
    let known = shared.clone();
    let rpc = Boundary::new(Some(ready.clone())).state(move || {
        let state = known.borrow().public();
        async move { Ok(state) }
    });
    let get = shared.clone();
    let (on, on_path) = (shared.clone(), path.clone());
    let (strength, strength_path) = (shared.clone(), path.clone());
    let (controls, controls_path) = (shared.clone(), path.clone());
    let (restart, restart_path) = (shared.clone(), path.clone());
    let report = shared.clone();
    Plugin::new()
        .rpc(&rpc, "get_state", &[], &[], move |[]| {
            let state = get.borrow().public();
            async move { Ok(ok(Some(state))) }
        })
        .rpc(&rpc, "set_on", &["on"], &[], move |[value]| {
            let answer = flag(&value, "on").and_then(|value| {
                apply(&on, &on_path, |s| {
                    s.on = value;
                    Ok(())
                })
            });
            if answer.is_ok() {
                info!("black screen {}", if value == true { "on" } else { "off" });
            }
            async move { answer }
        })
        .rpc(&rpc, "set_strength", &["percent"], &[], move |[value]| {
            let answer = apply(&strength, &strength_path, |s| s.set_strength(&value));
            async move { answer }
        })
        .rpc(&rpc, "set_keep_controls", &["keep"], &[], move |[value]| {
            let answer = flag(&value, "keep").and_then(|value| {
                apply(&controls, &controls_path, |s| {
                    s.keep_controls = value;
                    Ok(())
                })
            });
            async move { answer }
        })
        .rpc(&rpc, "set_after_restart", &["keep"], &[], move |[value]| {
            let answer = flag(&value, "keep").and_then(|value| {
                apply(&restart, &restart_path, |s| {
                    s.after_restart = value;
                    Ok(())
                })
            });
            async move { answer }
        })
        // What the panel's side sees on the screen: kept in memory only, and no `changed` event.
        .rpc(&rpc, "report_screen", &["status"], &[], move |[value]| {
            let answer = report.borrow_mut().report(&value).map(|()| ok(None));
            async move { answer }
        })
        .on_main(move || async move {
            if let Some(folder) = path.parent()
                && folder.is_dir()
                && let Err(e) = sweep_temp(folder)
            {
                warn!("leftover files not removed: {}", e.shown());
            }
            let state = restore(&path, boot);
            info!(
                "started, black screen {}",
                if state.on { "on" } else { "off" }
            );
            *shared.borrow_mut() = state;
            ready.set();
        })
}

fn main() {
    let boot = std::fs::read_to_string(BOOT_ID).unwrap_or_default();
    plugin(
        Rc::new(RefCell::new(State::new(String::new()))),
        dk::plugin::settings_dir()
            .unwrap_or_default()
            .join("settings.json"),
        boot.trim().to_owned(),
        Ready::new(),
    )
    .run()
}

#[cfg(test)]
mod tests;
