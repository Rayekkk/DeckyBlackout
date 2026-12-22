// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! Decky Blackout's backend. It remembers what the user wants (`on` and the options) in settings.json; the panel's side
//! (src/blackout.ts) draws the black, because only it reaches Steam's UI, and reports what is really on the screen.
//! The two are kept apart: `on` is the wish, `screen` the effect.

mod audio;
mod service;
mod state;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use dk::fs::sweep_temp;
use dk::plugin::{Plugin, info, warn};
use dk::rpc::{Boundary, Methods, Ready, ok};
use dk::update::Updates;
use dk::{Error, json};

use tokio::sync::Notify;
use tokio::time::timeout;

use audio::{Audio, GUARD, Guard, Pactl, System, Wanted};
use service::{LAST, NO_HOME, Shared, apply, flag, follow, restore, updater};
use state::State;

/// Changes at every start of the console, not when only Steam or Decky restarts.
const BOOT_ID: &str = "/proc/sys/kernel/random/boot_id";

fn plugin<P: Pactl + 'static>(
    shared: Shared,
    audio: Rc<Audio<P>>,
    updates: Option<Rc<Updates>>,
    path: PathBuf,
    boot: String,
    ready: Ready,
) -> Plugin {
    let changed = Rc::new(Notify::new());
    let (on_changed, option_changed, report_changed) =
        (changed.clone(), changed.clone(), changed.clone());
    let (last, ending) = (audio.clone(), shared.clone());
    let known = shared.clone();
    let rpc = Boundary::new(Some(ready.clone())).state(move || {
        let state = known.borrow().public();
        async move { Ok(state) }
    });
    let get = shared.clone();
    let (on, on_path) = (shared.clone(), path.clone());
    let (strength, strength_path) = (shared.clone(), path.clone());
    let (minutes, minutes_path) = (shared.clone(), path.clone());
    let (option, option_path) = (shared.clone(), path.clone());
    let report = shared.clone();
    let (check, download) = (updates.clone(), updates.clone());
    Plugin::new()
        .rpc(&rpc, "get_state", &[], &[], move |[]| {
            let state = get.borrow().public();
            async move { Ok(ok(Some(state))) }
        })
        .rpc(
            &rpc,
            "set_on",
            &["on"],
            &[("auto", json!(false))],
            move |[value, auto]| {
                let answer = flag(&value, "on").and_then(|value| {
                    let auto = flag(&auto, "auto")?;
                    apply(&on, &on_path, |s| {
                        s.on = value;
                        s.auto = value && auto;
                        Ok(())
                    })
                });
                if answer.is_ok() {
                    info!("black screen {}", if value == true { "on" } else { "off" });
                }
                on_changed.notify_one();
                async move { answer }
            },
        )
        .rpc(&rpc, "set_strength", &["percent"], &[], move |[value]| {
            let answer = apply(&strength, &strength_path, |s| s.set_strength(&value));
            async move { answer }
        })
        .rpc(
            &rpc,
            "set_auto_minutes",
            &["minutes"],
            &[],
            move |[value]| {
                let answer = apply(&minutes, &minutes_path, |s| s.set_auto_minutes(&value));
                async move { answer }
            },
        )
        .rpc(
            &rpc,
            "set_option",
            &["name", "on"],
            &[],
            move |[name, value]| {
                let answer = flag(&value, "on")
                    .and_then(|value| apply(&option, &option_path, |s| s.set_option(&name, value)));
                option_changed.notify_one();
                async move { answer }
            },
        )
        // What the panel's side sees on the screen: kept in memory only, and no `changed` event.
        .rpc(&rpc, "report_screen", &["status"], &[], move |[value]| {
            let answer = report.borrow_mut().report(&value).map(|()| ok(None));
            report_changed.notify_one();
            async move { answer }
        })
        .rpc(&rpc, "updates_check", &[], &[], move |[]| {
            let updates = check.clone();
            async move {
                let updates = updates.ok_or_else(|| Error::refusal(NO_HOME))?;
                Ok(updates.check(true).await)
            }
        })
        .rpc(
            &rpc,
            "updates_download",
            &["version"],
            &[],
            move |[version]| {
                let updates = download.clone();
                async move {
                    let updates = updates.ok_or_else(|| Error::refusal(NO_HOME))?;
                    Ok(updates.download(version.as_str().unwrap_or_default()).await)
                }
            },
        )
        .on_main(move || async move {
            if let Some(folder) = path.parent()
                && folder.is_dir()
                && let Err(e) = sweep_temp(folder)
            {
                warn!("leftover files not removed: {}", e.shown());
            }
            let mut state = restore(&path, boot);
            {
                let known = shared.borrow();
                state.version.clone_from(&known.version);
                state.home.clone_from(&known.home);
            }
            info!(
                "started, black screen {}",
                if state.on { "on" } else { "off" }
            );
            *shared.borrow_mut() = state;
            ready.set();
            follow(shared, audio, changed).await;
        })
        // The black goes with the plugin, so the sound comes back, whatever is saved.
        .on_unload(move || async move {
            // in memory only: else the next event would mute the devices again before the plugin ends
            ending.borrow_mut().on = false;
            if let Some(updates) = updates {
                updates.close();
            }
            if timeout(LAST, last.sync(Wanted::default())).await.is_err() {
                warn!("the sound devices did not answer; they are unmuted at the next start");
            }
        })
}

fn main() {
    let folders = (dk::plugin::settings_dir(), dk::plugin::runtime_dir());
    let (Some(settings), Some(data)) = folders else {
        eprintln!(
            "Decky Blackout cannot start: Decky did not say where the settings and data folders are"
        );
        std::process::exit(1);
    };
    let muted = data.join("muted.json");
    if std::env::args().nth(1).as_deref() == Some(GUARD) {
        return Guard::serve(muted);
    }
    let boot = std::fs::read_to_string(BOOT_ID).unwrap_or_default();
    let version = dk::plugin_version(
        &dk::plugin::plugin_dir().unwrap_or_default(),
        env!("CARGO_PKG_VERSION"),
    );
    let home = dk::plugin::user_home().unwrap_or_default();
    let mut state = State::new(String::new());
    state.version = version.clone();
    state.home = home.to_string_lossy().into_owned();
    plugin(
        Rc::new(RefCell::new(state)),
        Rc::new(Audio::open(System, muted)),
        updater(&home, &version),
        settings.join("settings.json"),
        boot.trim().to_owned(),
        Ready::new(),
    )
    .run()
}

#[cfg(all(test, unix))]
mod process_tests;
#[cfg(test)]
mod tests;
