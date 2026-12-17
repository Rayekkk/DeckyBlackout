// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! Decky Blackout's backend. It remembers what the user wants (`on` and the options) in settings.json; the panel's side
//! (src/blackout.ts) draws the black, because only it reaches Steam's UI, and reports what is really on the screen.
//! The two are kept apart: `on` is the wish, `screen` the effect.

mod audio;
mod state;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use dk::fs::{Json, load_settings, sweep_temp, write_json};
use dk::plugin::{Plugin, emit, info, warn};
use dk::rpc::{Boundary, Methods, Ready, ok};
use dk::update::{Config, Updates};
use dk::{Error, Value, json};

use tokio::sync::Notify;
use tokio::time::{sleep, timeout};

use audio::{Audio, Events, GUARD, Guard, Pactl, System, Wanted};
use state::State;

/// Changes at every start of the console, not when only Steam or Decky restarts.
const BOOT_ID: &str = "/proc/sys/kernel/random/boot_id";

/// How often a black that is no longer reported, or a failed mute, is looked at again.
const CHECK: Duration = Duration::from_secs(5);
/// One plugged cable is many events.
const SETTLE: Duration = Duration::from_millis(150);
/// The loader kills the plugin 5 s after it asks it to stop.
const LAST: Duration = Duration::from_secs(4);

const REPOSITORY: &str = "Rayekkk/DeckyBlackout";
/// The folder inside the release ZIP, and the start of its name.
const FOLDER: &str = "DeckyBlackout";
const NO_HOME: &str = "Decky did not say where your home folder is.";

type Shared = Rc<RefCell<State>>;

/// Keeps the sound devices as the state wants them until the plugin ends.
async fn follow<P: Pactl>(shared: Shared, audio: Rc<Audio<P>>, changed: Rc<Notify>) {
    let mut events = None;
    let mut guard = None;
    let mut last = None;
    let mut pending = true;
    loop {
        let wanted = shared.borrow().wanted(Instant::now());
        // without a change there is nothing to ask PipeWire about
        if pending || last != Some(wanted) || audio.error().is_some() {
            // listens before it looks, so nothing falls in between
            if audio.busy(wanted) && events.is_none() {
                events = Events::start();
            }
            if audio.busy(wanted) && guard.is_none() {
                guard = Guard::start();
            }
            audio.sync(wanted).await;
            let error = audio.error();
            if std::mem::replace(&mut shared.borrow_mut().sound_error, error) != error {
                emit("changed", vec![]);
            }
            last = Some(wanted);
        }
        if !audio.busy(wanted) {
            events = None;
            guard = None;
        }
        let event = async {
            match &mut events {
                Some(events) => events.next().await,
                None => std::future::pending().await,
            }
        };
        pending = tokio::select! {
            () = changed.notified() => false,
            alive = event => {
                if !alive {
                    events = None;  // PipeWire restarts
                    sleep(CHECK).await;
                }
                sleep(SETTLE).await;
                true
            }
            () = sleep(CHECK) => events.is_none() && audio.busy(wanted),
        };
    }
}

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

/// The plugin's own updater; without a home folder there is nowhere to save a download.
fn updater(home: &Path, version: &str) -> Option<Rc<Updates>> {
    if !home.is_absolute() {
        return None;
    }
    let mut config = Config::new(REPOSITORY, FOLDER, "Decky Blackout", version, home);
    config.package_name = Some("deckyblackout".into());
    config.flags = Some(vec![]);
    Some(Rc::new(Updates::new(config)))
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
