// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! What the panel's calls do, and the loop that keeps the sound devices as the state wants them.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use dk::fs::{Json, load_json, sweep_temp, write_json};
use dk::plugin::{emit, info, warn};
use dk::rpc::ok;
use dk::update::{Channel, Config, Updates};
use dk::{Error, Value, json};

use tokio::sync::Notify;
use tokio::time::{sleep, timeout};

use crate::audio::{Audio, Events, Guard, Pactl, Wanted};
use crate::state::State;

/// How often a black that is no longer reported, or a failed mute, is looked at again.
pub const CHECK: Duration = Duration::from_secs(5);
/// One plugged cable is many events.
const SETTLE: Duration = Duration::from_millis(150);
/// The loader kills the plugin 5 s after it asks it to stop.
const LAST: Duration = Duration::from_secs(4);

const REPOSITORY: &str = "Rayekkk/DeckyBlackout";
/// The folder inside the release ZIP, and the start of its name.
pub const FOLDER: &str = "DeckyBlackout";
pub const NO_HOME: &str = "Decky did not say where your home folder is.";

/// The plugin's state between calls.
pub struct Blackout<P> {
    pub state: RefCell<State>,
    audio: Audio<P>,
    updates: Option<Updates>,
    /// settings.json
    path: PathBuf,
    /// It is there but could not be read: nothing is saved over it until it can be.
    unread: Cell<bool>,
    boot: String,
    /// The devices may have to change: `follow` looks again.
    pub changed: Notify,
}

impl<P: Pactl> Blackout<P> {
    pub fn new(audio: Audio<P>, path: PathBuf, boot: String, version: String, home: &Path) -> Self {
        let mut state = State::new(boot.clone());
        state.home = home.to_string_lossy().into_owned();
        let updates = updater(home, &version);
        state.version = version;
        Self {
            state: RefCell::new(state),
            audio,
            updates,
            path,
            unread: Cell::new(false),
            boot,
            changed: Notify::new(),
        }
    }

    /// Takes over the saved state, and removes the temp files of writes a kill cut short.
    pub fn start(&self) {
        if let Some(folder) = self.path.parent()
            && folder.is_dir()
            && let Err(e) = sweep_temp(folder)
        {
            warn!("leftover files not removed: {}", e.shown());
        }
        match self.load() {
            Ok(state) => *self.state.borrow_mut() = state,
            Err(e) => {
                warn!("settings not read: {}", e.shown());
                self.unread.set(true);
            }
        }
        info!(
            "started, black screen {}",
            if self.state.borrow().on { "on" } else { "off" }
        );
    }

    /// What settings.json holds, with what only the memory knows kept as it is.
    fn load(&self) -> Result<State, Error> {
        let mut state = restore(&self.path, self.boot.clone())?;
        let known = self.state.borrow();
        state.version.clone_from(&known.version);
        state.home.clone_from(&known.home);
        state.report = known.report;
        state.sound_error = known.sound_error;
        Ok(state)
    }

    /// The black goes with the plugin, so the sound comes back, whatever is saved.
    pub async fn stop(&self) {
        // in memory only: else the next event would mute the devices again before the plugin ends
        self.state.borrow_mut().on = false;
        if let Some(updates) = &self.updates {
            updates.close();
        }
        if timeout(LAST, self.audio.sync(Wanted::default()))
            .await
            .is_err()
        {
            warn!("the sound devices did not answer; they are unmuted at the next start");
        }
    }

    pub fn public(&self) -> Value {
        self.state.borrow().public()
    }

    /// Saves the state after `change`, then keeps it: a failed save changes nothing.
    fn apply(&self, change: impl FnOnce(&mut State) -> Result<(), Error>) -> Result<Value, Error> {
        let mut next = if self.unread.get() {
            self.load().map_err(|e| {
                warn!("settings not read: {}", e.shown());
                Error::refusal("Settings could not be read. The existing file was kept.")
            })?
        } else {
            self.state.borrow().clone()
        };
        let saved = next.saved();
        // a black from before the start would come out of nowhere now
        next.on &= !self.unread.get();
        change(&mut next)?;
        // the automatic black changes nothing in the file: a full disk does not matter to it
        if next.saved() != saved {
            write_json(&self.path, &next.saved(), &Json::default()).map_err(|e| {
                match e.errno() {
                    Some(code) => {
                        warn!("settings not saved: {}", e.shown());
                        Error::refusal(format!(
                            "The change could not be saved: {}.",
                            dk::strerror(code)
                        ))
                    }
                    None => e,
                }
            })?;
        }
        *self.state.borrow_mut() = next;
        self.unread.set(false);
        // Another caller than the panel (a tool) may have made the change: the panel reads the state again.
        emit("changed", vec![]);
        Ok(ok(Some(self.public())))
    }

    pub async fn get_state(self: Rc<Self>, (): ()) -> Result<Value, Error> {
        Ok(ok(Some(self.public())))
    }

    pub async fn set_on(self: Rc<Self>, (on, auto): (bool, bool)) -> Result<Value, Error> {
        let answer = self.apply(|s| {
            s.on = on;
            s.auto = on && auto;
            Ok(())
        });
        if answer.is_ok() {
            info!("black screen {}", if on { "on" } else { "off" });
        }
        self.changed.notify_one();
        answer
    }

    pub async fn set_strength(self: Rc<Self>, (percent,): (i64,)) -> Result<Value, Error> {
        self.apply(|s| s.set_strength(percent))
    }

    pub async fn set_auto_minutes(self: Rc<Self>, (minutes,): (i64,)) -> Result<Value, Error> {
        self.apply(|s| s.set_auto_minutes(minutes))
    }

    pub async fn set_option(self: Rc<Self>, (name, on): (String, bool)) -> Result<Value, Error> {
        let answer = self.apply(|s| s.set_option(&name, on));
        self.changed.notify_one();
        answer
    }

    /// What the panel's side sees on the screen: kept in memory only, and no `changed` event.
    pub async fn report_screen(self: Rc<Self>, (status,): (String,)) -> Result<Value, Error> {
        self.state.borrow_mut().report(&status)?;
        self.changed.notify_one();
        Ok(ok(None))
    }

    pub async fn updates_check(self: Rc<Self>, (channel,): (Channel,)) -> Result<Value, Error> {
        Ok(self.updates()?.check_in(channel, true).await)
    }

    pub async fn updates_download(
        self: Rc<Self>,
        (version, channel): (String, Channel),
    ) -> Result<Value, Error> {
        Ok(self.updates()?.download_from(channel, &version).await)
    }

    fn updates(&self) -> Result<&Updates, Error> {
        self.updates.as_ref().ok_or_else(|| Error::refusal(NO_HOME))
    }

    /// Keeps the sound devices as the state wants them until the plugin ends.
    pub async fn follow(&self) {
        let mut events = None;
        let mut guard = None;
        let mut last = None;
        let mut pending = true;
        loop {
            let (black, wanted) = {
                let state = self.state.borrow();
                (state.mutes(), state.wanted(Instant::now()))
            };
            // without a change there is nothing to ask PipeWire about
            if pending || last != Some((black, wanted)) || self.audio.error().is_some() {
                // listens before it looks, so nothing falls in between
                if self.audio.busy(wanted) && events.is_none() {
                    events = Events::start();
                }
                if self.audio.busy(wanted) && guard.is_none() {
                    guard = Guard::start();
                }
                self.audio.sync_under(black, wanted).await;
                let error = self.audio.error();
                if std::mem::replace(&mut self.state.borrow_mut().sound_error, error) != error {
                    emit("changed", vec![]);
                }
                last = Some((black, wanted));
            }
            if !self.audio.busy(wanted) {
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
                () = self.changed.notified() => false,
                alive = event => {
                    if !alive {
                        events = None;  // PipeWire restarts
                        sleep(CHECK).await;
                    }
                    sleep(SETTLE).await;
                    true
                }
                () = sleep(CHECK) => events.is_none() && self.audio.busy(wanted),
            };
        }
    }
}

/// The plugin's own updater; without a home folder there is nowhere to save a download.
pub fn updater(home: &Path, version: &str) -> Option<Updates> {
    if !home.is_absolute() {
        return None;
    }
    let mut config = Config::new(REPOSITORY, FOLDER, "Decky Blackout", version, home);
    config.package_name = Some("deckyblackout".into());
    config.flags = Some(vec![]);
    Some(Updates::new(config))
}

/// The state left in settings.json, as of this boot of the console; an error when the file is there but cannot be read.
pub fn restore(path: &Path, boot: String) -> Result<State, Error> {
    let options = Json {
        validate: Some(&dk::json::require_object),
        ..Json::default()
    };
    // dk::fs keeps a damaged file aside and gives its last good copy, or the defaults without one
    let loaded = load_json(path, json!({}), &options)?;
    if !loaded.detail.is_empty() {
        warn!("settings: {}", loaded.detail);
    }
    Ok(State::load(&loaded.value, boot))
}
