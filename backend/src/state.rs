// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! What the user wants, what is saved of it, and the last report of what the screen shows.

use std::time::{Duration, Instant};

use dk::{Error, Map, Value, json};

use crate::audio::Wanted;

/// Below this the picture looks untouched although the plugin says it is on.
pub const MIN_STRENGTH: i64 = 20;
pub const MAX_STRENGTH: i64 = 100;
const MINUTES: std::ops::RangeInclusive<i64> = 1..=60;
const DEFAULT_MINUTES: i64 = 5;
/// The panel's side reports every 10 s while the screen is black; an older report says nothing about the screen now
/// (Steam may have closed and taken the black with it).
pub const REPORT_LIFE: Duration = Duration::from_secs(25);
/// The switches of the panel, off in a fresh plugin except ON_AT_FIRST.
/// keep_controls: touch and buttons still reach what is under the black. after_restart: the black also comes back after
/// the whole console restarts. exit_on_button, exit_on_touch, exit_on_wake: what else turns the black off (the panel's
/// side does it).
/// mute_sound, mute_microphone: what is muted under the black. auto_black: turns on by itself while nobody uses the
/// console (the panel's side does it).
pub const OPTIONS: [&str; 8] = [
    "keep_controls",
    "after_restart",
    "exit_on_button",
    "exit_on_touch",
    "exit_on_wake",
    "mute_sound",
    "mute_microphone",
    "auto_black",
];
/// The power button is pressed, and a dark screen touched, to see it: one that stays black looks like a fault.
const ON_AT_FIRST: [&str; 2] = ["exit_on_wake", "exit_on_touch"];
/// off; covered; game: on, but not over the game; failed: on, but not drawn.
const STATUSES: [&str; 4] = ["off", "covered", "game", "failed"];

#[derive(Clone)]
pub struct State {
    pub on: bool,
    /// It turned on by itself. Such a black is not saved: after a restart of Decky the time without input starts anew.
    pub auto: bool,
    pub auto_minutes: i64,
    /// How much of the picture is taken away, in percent: 100 is black.
    pub strength: i64,
    /// In the order of OPTIONS.
    options: [bool; OPTIONS.len()],
    boot: String,
    /// For the panel's About page: what is installed, and the home folder it shortens to ~.
    pub version: String,
    pub home: String,
    pub report: Option<(&'static str, Instant)>,
    /// Why the sound is not as it should be.
    pub sound_error: Option<&'static str>,
    /// What else settings.json has, as from a later version: written back as it is.
    unknown: Map<String, Value>,
}

impl State {
    pub fn new(boot: String) -> Self {
        Self {
            on: false,
            auto: false,
            auto_minutes: DEFAULT_MINUTES,
            strength: MAX_STRENGTH,
            options: OPTIONS.map(|name| ON_AT_FIRST.contains(&name)),
            boot,
            version: String::new(),
            home: String::new(),
            report: None,
            sound_error: None,
            unknown: Map::new(),
        }
    }

    /// The content of settings.json.
    pub fn saved(&self) -> Value {
        let mut saved = self.known();
        for (key, value) in &self.unknown {
            saved[key] = value.clone();
        }
        saved
    }

    fn known(&self) -> Value {
        let mut saved = json!({
            "on": self.on && !self.auto,
            "strength": self.strength,
            "auto_minutes": self.auto_minutes,
        });
        for (name, on) in OPTIONS.iter().zip(self.options) {
            saved[*name] = json!(on);
        }
        saved["boot"] = json!(self.boot);
        saved
    }

    /// Takes over what settings.json holds; a value that is missing, of a wrong type or out of range has its default.
    pub fn load(saved: &Value, boot: String) -> Self {
        let mut state = Self::new(boot);
        let known = state.known();
        for (key, value) in saved.as_object().into_iter().flatten() {
            if known.get(key).is_none() {
                state.unknown.insert(key.clone(), value.clone());
            }
        }
        state.strength = saved["strength"]
            .as_i64()
            .filter(|v| (MIN_STRENGTH..=MAX_STRENGTH).contains(v))
            .unwrap_or(MAX_STRENGTH);
        state.auto_minutes = saved["auto_minutes"]
            .as_i64()
            .filter(|v| MINUTES.contains(v))
            .unwrap_or(DEFAULT_MINUTES);
        state.options =
            OPTIONS.map(|name| saved[name].as_bool().unwrap_or(ON_AT_FIRST.contains(&name)));
        // An unknown boot counts as a new one: a normal screen is the safe side.
        let same_boot = !state.boot.is_empty() && saved["boot"] == state.boot.as_str();
        state.on = saved["on"] == true && (same_boot || state.option("after_restart"));
        state
    }

    pub fn option(&self, name: &str) -> bool {
        OPTIONS
            .iter()
            .position(|o| *o == name)
            .is_some_and(|i| self.options[i])
    }

    pub fn set_option(&mut self, name: &str, on: bool) -> Result<(), Error> {
        let i = OPTIONS
            .iter()
            .position(|o| *o == name)
            .ok_or_else(|| Error::refusal("Unknown option."))?;
        self.options[i] = on;
        Ok(())
    }

    /// What this black mutes, also while it is not drawn now.
    pub fn mutes(&self) -> Wanted {
        Wanted {
            sound: self.on && self.option("mute_sound"),
            microphone: self.on && self.option("mute_microphone"),
        }
    }

    /// Only while the panel's side says it draws the black: without it (Desktop Mode) nobody would know why it is silent.
    pub fn wanted(&self, now: Instant) -> Wanted {
        if ["covered", "game"].contains(&self.screen(now)) {
            self.mutes()
        } else {
            Wanted::default()
        }
    }

    pub fn set_strength(&mut self, percent: i64) -> Result<(), Error> {
        if !(MIN_STRENGTH..=MAX_STRENGTH).contains(&percent) {
            return Err(Error::refusal(format!(
                "Strength must be a whole number from {MIN_STRENGTH} to {MAX_STRENGTH}."
            )));
        }
        self.strength = percent;
        Ok(())
    }

    pub fn set_auto_minutes(&mut self, minutes: i64) -> Result<(), Error> {
        if !MINUTES.contains(&minutes) {
            return Err(Error::refusal(
                "The time must be a whole number of minutes from 1 to 60.",
            ));
        }
        self.auto_minutes = minutes;
        Ok(())
    }

    pub fn report(&mut self, status: &str) -> Result<(), Error> {
        let known = STATUSES
            .into_iter()
            .find(|s| *s == status)
            .ok_or_else(|| Error::refusal("Unknown screen status."))?;
        self.report = Some((known, Instant::now()));
        Ok(())
    }

    fn screen(&self, now: Instant) -> &'static str {
        match self.report {
            // off is reported once: nothing repeats it while nothing is black
            Some(("off", _)) if !self.on => "off",
            None if !self.on => "off",
            Some((status, at)) if now.duration_since(at) < REPORT_LIFE => status,
            _ => "unknown",
        }
    }

    pub fn public(&self) -> Value {
        self.public_at(Instant::now())
    }

    pub fn public_at(&self, now: Instant) -> Value {
        let mut public = self.known();
        if let Value::Object(map) = &mut public {
            map.remove("boot");
        }
        public["on"] = json!(self.on);
        public["auto"] = json!(self.on && self.auto);
        public["screen"] = json!(self.screen(now));
        public["sound_error"] = json!(self.sound_error);
        public["version"] = json!(self.version);
        public["home"] = json!(self.home);
        public
    }
}
