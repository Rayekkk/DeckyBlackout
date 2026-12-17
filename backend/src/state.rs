// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! What the user wants, what is saved of it, and the last report of what the screen shows.

use std::time::{Duration, Instant};

use dk::{Error, Map, Value, json};

/// Below this the picture looks untouched although the plugin says it is on.
pub const MIN_STRENGTH: i64 = 20;
pub const MAX_STRENGTH: i64 = 100;
/// The panel's side reports every 10 s while the screen is black; an older report says nothing about the screen now
/// (Steam may have closed and taken the black with it).
pub const REPORT_LIFE: Duration = Duration::from_secs(25);
/// off; covered; game: on, but not over the game; failed: on, but not drawn.
const STATUSES: [&str; 4] = ["off", "covered", "game", "failed"];

#[derive(Clone)]
pub struct State {
    pub on: bool,
    /// How much of the picture is taken away, in percent: 100 is black.
    pub strength: i64,
    /// Touch and buttons still reach what is under the black.
    pub keep_controls: bool,
    /// The black also comes back after the whole console restarts.
    pub after_restart: bool,
    boot: String,
    report: Option<(&'static str, Instant)>,
}

impl State {
    pub fn new(boot: String) -> Self {
        Self {
            on: false,
            strength: MAX_STRENGTH,
            keep_controls: false,
            after_restart: false,
            boot,
            report: None,
        }
    }

    pub fn defaults() -> Map<String, Value> {
        match Self::new(String::new()).saved() {
            Value::Object(map) => map,
            _ => Map::new(),
        }
    }

    /// The content of settings.json.
    pub fn saved(&self) -> Value {
        json!({
            "on": self.on,
            "strength": self.strength,
            "keep_controls": self.keep_controls,
            "after_restart": self.after_restart,
            "boot": self.boot,
        })
    }

    /// Takes over what load_settings read: every key is there with its type, but a number may be out of range.
    pub fn load(saved: &Value, boot: String) -> Self {
        let mut state = Self::new(boot);
        state.strength = saved["strength"]
            .as_i64()
            .filter(|v| (MIN_STRENGTH..=MAX_STRENGTH).contains(v))
            .unwrap_or(MAX_STRENGTH);
        state.keep_controls = saved["keep_controls"] == true;
        state.after_restart = saved["after_restart"] == true;
        // An unknown boot counts as a new one: a normal screen is the safe side.
        let same_boot = !state.boot.is_empty() && saved["boot"] == state.boot.as_str();
        state.on = saved["on"] == true && (same_boot || state.after_restart);
        state
    }

    pub fn set_strength(&mut self, value: &Value) -> Result<(), Error> {
        self.strength = value
            .as_i64()
            .filter(|v| (MIN_STRENGTH..=MAX_STRENGTH).contains(v))
            .ok_or_else(|| {
                Error::refusal(format!(
                    "Strength must be a whole number from {MIN_STRENGTH} to {MAX_STRENGTH}."
                ))
            })?;
        Ok(())
    }

    pub fn report(&mut self, status: &Value) -> Result<(), Error> {
        let known = STATUSES
            .into_iter()
            .find(|s| status == s)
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
        json!({
            "on": self.on,
            "strength": self.strength,
            "keep_controls": self.keep_controls,
            "after_restart": self.after_restart,
            "screen": self.screen(now),
        })
    }
}
