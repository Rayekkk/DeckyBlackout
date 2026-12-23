// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! Mutes the default speakers and microphone while the screen is black, and gives back exactly what it took.
//!
//! - muted.json names every device before it is muted. When the backend is killed, a second process of it (`Guard`)
//!   unmutes them at once; when that is gone too, the next start does.
//! - A device is its name and its port: WirePlumber remembers the mute of the speakers and of the headphones on one
//!   sound card separately. What is not there when the black ends is unmuted when it comes back.
//! - A device that was already muted, or that the user unmutes under the black, is the user's and is left alone.
//! - When the default device changes under the black, the new one is muted too.
//! - WirePlumber saves a mute about a second late, and not at its own end: at a shutdown the device is unmuted but may
//!   come back muted. So the file keeps what is unmuted then, and the next start looks again.
//! - For the same reason a device made anew (PipeWire or WirePlumber started again) may have lost its mute: only an
//!   unmute of the very device that was seen muted is the user's.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use dk::fs::{Json, load_settings, write_json};
use dk::plugin::warn;
use dk::process::{Options, run, session_env};
use dk::{Error, Map, Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, ChildStdout, Command};

const TIMEOUT: Duration = Duration::from_secs(2);
/// Short: the loader kills the plugin 5 s after it asks it to stop.
const ENDING_TIMEOUT: Duration = Duration::from_secs(1);
/// PipeWire's placeholder when there is no sound device.
const NO_DEVICE: &str = "auto_null";

const NOT_MUTED: &str = "The sound or the microphone could not be muted.";
const NOT_BACK: &str = "The sound or the microphone could not be turned back on.";
/// The devices themselves are as they should be, or were left unmuted because of this.
const NOT_SAVED: &str = "The list of muted devices could not be saved. Until it is, nothing new is muted. Make free space on the disk.";

/// What the devices need of the system; a fake one in the tests.
pub trait Pactl {
    /// Runs `pactl` with these arguments and gives its output.
    async fn call(&self, args: &[&str]) -> Result<String, Error>;
    /// The console shuts down or restarts now. Not known is a no: a list kept after an ordinary stop would undo what
    /// the user mutes later.
    async fn ending(&self) -> bool;
}

/// The system's own pactl, in the user's session, and its systemctl.
pub struct System;
impl Pactl for System {
    async fn call(&self, args: &[&str]) -> Result<String, Error> {
        let argv: Vec<&str> = std::iter::once("pactl")
            .chain(args.iter().copied())
            .collect();
        let options = Options {
            env: Some(session_env(&[("LC_ALL", "C.UTF-8")])),
            check: true,
            ..Options::default()
        };
        Ok(run(&argv, TIMEOUT, options).await?.stdout_text())
    }
    async fn ending(&self) -> bool {
        // its exit code is a failure for every state but "running"
        let argv = ["systemctl", "is-system-running"];
        run(&argv, ENDING_TIMEOUT, Options::default())
            .await
            .is_ok_and(|o| o.stdout_text().trim() == "stopping")
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Sink,
    Source,
}
impl Kind {
    const ALL: [Kind; 2] = [Kind::Sink, Kind::Source];
    fn name(self) -> &'static str {
        match self {
            Kind::Sink => "sink",
            Kind::Source => "source",
        }
    }
}

/// What should be muted now.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Wanted {
    pub sound: bool,
    pub microphone: bool,
}
impl Wanted {
    fn has(self, kind: Kind) -> bool {
        match kind {
            Kind::Sink => self.sound,
            Kind::Source => self.microphone,
        }
    }
    fn any(self) -> bool {
        self.sound || self.microphone
    }
}

#[derive(Clone, PartialEq)]
struct Device {
    kind: Kind,
    name: String,
    port: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Owner {
    /// Named in the file, but the mute has not been seen to work yet.
    Trying,
    Ours,
    /// The user decided about it during this black, so it stays as it is. Not in the file.
    User,
}

#[derive(Clone)]
struct Entry {
    device: Device,
    owner: Owner,
    /// `Found::made` when the owner was decided.
    made: String,
}

struct Found {
    device: Device,
    /// Another one when PipeWire or WirePlumber made the device anew: the server's cookie and the device's number.
    made: String,
    muted: bool,
    default: bool,
}

pub struct Audio<P> {
    pactl: P,
    path: PathBuf,
    entries: RefCell<Vec<Entry>>,
    /// muted.json does not say what `entries` says.
    unsaved: Cell<bool>,
    /// Why the devices are not as they should be; shown in the panel.
    error: RefCell<Option<&'static str>>,
    turn: tokio::sync::Mutex<()>,
}

impl<P: Pactl> Audio<P> {
    pub fn open(pactl: P, path: PathBuf) -> Self {
        let mut defaults = Map::new();
        defaults.insert("devices".to_owned(), json!([]));
        let saved = load_settings(&path, &defaults);
        if !saved.detail.is_empty() {
            warn!("muted devices: {}", saved.detail);
        }
        let entries = saved.value["devices"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|d| {
                let device = Device {
                    kind: Kind::ALL.into_iter().find(|k| d["kind"] == k.name())?,
                    name: d["name"].as_str()?.to_owned(),
                    port: d["port"].as_str()?.to_owned(),
                };
                Some(Entry {
                    device,
                    owner: Owner::Trying,
                    made: String::new(),
                })
            })
            .collect();
        Self {
            pactl,
            path,
            entries: RefCell::new(entries),
            unsaved: Cell::new(false),
            error: RefCell::new(None),
            turn: tokio::sync::Mutex::new(()),
        }
    }

    pub fn error(&self) -> Option<&'static str> {
        *self.error.borrow()
    }

    /// Something is muted or waits to be unmuted: the sound devices have to be watched.
    pub fn busy(&self, wanted: Wanted) -> bool {
        wanted.any() || self.unsaved.get() || self.owes()
    }

    /// A device the plugin muted, or was about to, is not given back yet.
    fn owes(&self) -> bool {
        self.entries.borrow().iter().any(|e| e.owner != Owner::User)
    }

    /// Brings the devices to `wanted`; what fails is in `error()` and is tried again by the next call.
    pub async fn sync(&self, wanted: Wanted) {
        self.sync_under(wanted, wanted).await;
    }

    /// `sync` under a black that mutes `black` while it is drawn: what the user decided holds until that ends, also
    /// while nothing is `wanted` because Steam's PIN screen hides the black.
    pub async fn sync_under(&self, black: Wanted, wanted: Wanted) {
        let _turn = self.turn.lock().await;
        // the user's own mutes are nobody's business once the black is off
        self.entries
            .borrow_mut()
            .retain(|e| e.owner != Owner::User || black.has(e.device.kind));
        if !self.busy(wanted) {
            return *self.error.borrow_mut() = None;
        }
        let text = if wanted.any() { NOT_MUTED } else { NOT_BACK };
        // after a bug too: else nobody would give the sound back
        let result = dk::caught_async(async { Ok(self.bring(wanted, text).await) })
            .await
            .unwrap_or_else(|e| Err((text, e)));
        let error = result.err().map(|(text, e)| {
            warn!("sound devices: {}", e.shown());
            text
        });
        *self.error.borrow_mut() = error;
    }

    /// The error is the panel's text (`text` when the devices cannot be read) and the log's reason.
    async fn bring(&self, wanted: Wanted, text: &'static str) -> Result<(), (&'static str, Error)> {
        // with nothing to mute or to give back a silent PipeWire is no problem
        let found = if wanted.any() || self.owes() {
            self.devices().await.map_err(|e| (text, e))?
        } else {
            vec![]
        };
        // the first failure is the one told: a device that is still silent matters most
        let mut failed = Ok(());
        // what is to be given back comes first: a failure to mute must not keep it
        let entries = self.entries.borrow().clone();
        let mut back = vec![];
        for entry in entries {
            if wanted.has(entry.device.kind) || entry.owner == Owner::User {
                continue;
            }
            // not there now: it stays in the file and is unmuted when it is back
            let Some(now) = found.iter().find(|f| f.device == entry.device) else {
                continue;
            };
            if now.muted
                && let Err(e) = self.mute(&entry.device, false).await
            {
                failed = Err((NOT_BACK, e));
                continue;
            }
            back.push(entry.device);
        }
        // asked only now: the sound does not wait for the answer
        if !back.is_empty() && !self.pactl.ending().await {
            self.unsaved.set(true);
            for device in &back {
                self.forget(device);
            }
        }
        if self.unsaved.get()
            && let Err(e) = self.save()
        {
            return failed.and(Err((NOT_SAVED, e)));
        }
        for now in found
            .iter()
            .filter(|f| f.default && wanted.has(f.device.kind))
        {
            match self.owner(now) {
                Some(Owner::User) => continue,
                Some(Owner::Ours) if now.muted => continue,
                Some(Owner::Trying) if now.muted => {
                    self.set_owner(now, Owner::Ours);
                    continue;
                }
                Some(Owner::Ours) => {
                    self.set_owner(now, Owner::User);
                    if let Err(e) = self.save() {
                        failed = failed.and(Err((NOT_SAVED, e)));
                    }
                    continue;
                }
                None if now.muted => {
                    self.set_owner(now, Owner::User);
                    continue;
                }
                Some(Owner::Trying) | None => {}
            }
            self.set_owner(now, Owner::Trying);
            if let Err(e) = self.save() {
                self.forget(&now.device);
                failed = failed.and(Err((NOT_SAVED, e)));
            } else if let Err(e) = self.mute(&now.device, true).await {
                // a late answer may have muted it after all, so it stays in the file
                failed = failed.and(Err((NOT_MUTED, e)));
            } else {
                self.set_owner(now, Owner::Ours);
            }
        }
        failed
    }

    fn owner(&self, now: &Found) -> Option<Owner> {
        let entries = self.entries.borrow();
        let entry = entries.iter().find(|e| e.device == now.device)?;
        // made anew since then: the mute has to be seen again
        let lost = entry.owner == Owner::Ours && entry.made != now.made;
        Some(if lost { Owner::Trying } else { entry.owner })
    }

    fn set_owner(&self, now: &Found, owner: Owner) {
        self.forget(&now.device);
        self.entries.borrow_mut().push(Entry {
            device: now.device.clone(),
            owner,
            made: now.made.clone(),
        });
    }

    fn forget(&self, device: &Device) {
        self.entries.borrow_mut().retain(|e| e.device != *device);
    }

    fn save(&self) -> Result<(), Error> {
        let devices: Vec<Value> = self
            .entries
            .borrow()
            .iter()
            .filter(|e| e.owner != Owner::User)
            .map(|e| json!({"kind": e.device.kind.name(), "name": e.device.name, "port": e.device.port}))
            .collect();
        self.unsaved.set(true);
        write_json(&self.path, &json!({"devices": devices}), &Json::default())?;
        self.unsaved.set(false);
        Ok(())
    }

    async fn mute(&self, device: &Device, on: bool) -> Result<(), Error> {
        let command = format!("set-{}-mute", device.kind.name());
        self.pactl
            .call(&[&command, &device.name, if on { "1" } else { "0" }])
            .await
            .map(drop)
            // its text quotes the whole command, and the name of a Bluetooth device holds its MAC address
            .map_err(|e| Error::other(format!("{command}: {}", e.name())))
    }

    async fn devices(&self) -> Result<Vec<Found>, Error> {
        let info = self.read(&["-f", "json", "info"]).await?;
        let mut found = vec![];
        for kind in Kind::ALL {
            let default = &info[format!("default_{}_name", kind.name())];
            let list = format!("{}s", kind.name());
            let list = self.read(&["-f", "json", "list", &list]).await?;
            for d in list.as_array().into_iter().flatten() {
                // an entry without these is skipped, the others count
                let (Some(name), Some(muted)) = (d["name"].as_str(), d["mute"].as_bool()) else {
                    continue;
                };
                if name == NO_DEVICE {
                    continue;
                }
                found.push(Found {
                    default: default == name,
                    made: format!("{} {}", info["cookie"], d["index"]),
                    device: Device {
                        kind,
                        name: name.to_owned(),
                        port: d["active_port"].as_str().unwrap_or_default().to_owned(),
                    },
                    muted,
                });
            }
        }
        Ok(found)
    }

    async fn read(&self, args: &[&str]) -> Result<Value, Error> {
        dk::json::parse(self.pactl.call(args).await?.as_bytes(), None)
    }
}

/// The argument that makes this program a guard.
pub const GUARD: &str = "--unmute-after-backend";

/// This program once more, waiting on a pipe from the backend: the pipe closes when the backend ends, however it does,
/// and the guard gives back what muted.json still names. Dropped (nothing is muted any more), it is killed instead.
pub struct Guard {
    _child: Child,
}
impl Guard {
    pub fn start() -> Option<Self> {
        let child = Command::new(std::env::current_exe().ok()?)
            .arg(GUARD)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn();
        match child {
            Ok(child) => Some(Self { _child: child }),
            Err(e) => {
                warn!("no guard for the muted devices: {e}");
                None
            }
        }
    }

    /// The guard's own side.
    pub fn serve(path: PathBuf) {
        // ends at the close of the pipe; nothing is ever written to it
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            runtime.block_on(Audio::open(System, path).sync(Wanted::default()));
        }
    }
}

/// `pactl subscribe`: says when a device or the default one changes, and costs nothing until then.
pub struct Events {
    lines: BufReader<ChildStdout>,
    _child: Child,
}
impl Events {
    pub fn start() -> Option<Self> {
        let mut command = Command::new("pactl");
        command
            .arg("subscribe")
            .env_clear()
            .envs(session_env(&[("LC_ALL", "C.UTF-8")]))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        dk::sys::die_with_plugin(&mut command);
        let mut child = command.spawn().ok()?;
        let lines = BufReader::new(child.stdout.take()?);
        Some(Self {
            lines,
            _child: child,
        })
    }

    /// Waits for the next change that matters; false when the program ended (PipeWire restarts).
    pub async fn next(&mut self) -> bool {
        let mut line = String::new();
        loop {
            line.clear();
            match self.lines.read_line(&mut line).await {
                Ok(0) | Err(_) => return false,
                Ok(_) if matters(&line) => return true,
                Ok(_) => {}
            }
        }
    }
}

/// Not the streams of the programs, nor the clients: every pactl of our own is one.
fn matters(line: &str) -> bool {
    [" on sink #", " on source #", " on server", " on card #"]
        .iter()
        .any(|what| line.contains(what))
}

#[cfg(test)]
#[path = "audio_tests.rs"]
mod tests;
