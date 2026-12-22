// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! What the panel's calls do, and the loop that keeps the sound devices as the state wants them.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use dk::fs::{Json, load_settings, write_json};
use dk::plugin::{emit, warn};
use dk::rpc::ok;
use dk::update::{Config, Updates};
use dk::{Error, Value};

use tokio::sync::Notify;
use tokio::time::sleep;

use crate::audio::{Audio, Events, Guard, Pactl};
use crate::state::State;

/// How often a black that is no longer reported, or a failed mute, is looked at again.
pub const CHECK: Duration = Duration::from_secs(5);
/// One plugged cable is many events.
const SETTLE: Duration = Duration::from_millis(150);
/// The loader kills the plugin 5 s after it asks it to stop.
pub const LAST: Duration = Duration::from_secs(4);

const REPOSITORY: &str = "Rayekkk/DeckyBlackout";
/// The folder inside the release ZIP, and the start of its name.
pub const FOLDER: &str = "DeckyBlackout";
pub const NO_HOME: &str = "Decky did not say where your home folder is.";

pub type Shared = Rc<RefCell<State>>;

/// Keeps the sound devices as the state wants them until the plugin ends.
pub async fn follow<P: Pactl>(shared: Shared, audio: Rc<Audio<P>>, changed: Rc<Notify>) {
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
pub fn apply(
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

pub fn flag(value: &Value, name: &str) -> Result<bool, Error> {
    value
        .as_bool()
        .ok_or_else(|| Error::refusal(format!("{name} must be true or false.")))
}

/// The plugin's own updater; without a home folder there is nowhere to save a download.
pub fn updater(home: &Path, version: &str) -> Option<Rc<Updates>> {
    if !home.is_absolute() {
        return None;
    }
    let mut config = Config::new(REPOSITORY, FOLDER, "Decky Blackout", version, home);
    config.package_name = Some("deckyblackout".into());
    config.flags = Some(vec![]);
    Some(Rc::new(Updates::new(config)))
}

/// The state left in settings.json, as of this boot of the console.
pub fn restore(path: &Path, boot: String) -> State {
    // a damaged file is kept aside by dk::fs and the defaults used
    let saved = load_settings(path, &State::defaults());
    if !saved.detail.is_empty() {
        warn!("settings: {}", saved.detail);
    }
    State::load(&saved.value, boot)
}
