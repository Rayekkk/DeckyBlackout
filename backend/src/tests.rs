// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

use std::time::Instant;

use dk::fs::{fault, read_json};
use dk::json;

use super::*;
use crate::state::{OPTIONS, REPORT_LIFE};

/// A settings folder of its own, removed at the end.
struct Folder(PathBuf);
impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("blackout-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        Self(folder)
    }
    fn file(&self) -> PathBuf {
        self.0.join("settings.json")
    }
    /// The plugin as after its start in this boot of the console.
    fn start(&self, boot: &str) -> Plugin {
        let ready = Ready::new();
        ready.set();
        let shared = Rc::new(RefCell::new(restore(&self.file(), boot.to_owned())));
        let audio = Rc::new(Audio::open(System, self.0.join("muted.json")));
        plugin(shared, audio, self.file(), boot.to_owned(), ready)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn state(plugin: &Plugin) -> Value {
    plugin.call("get_state", vec![]).unwrap()["state"].clone()
}

fn loaded(boot: &str, saved: Value) -> State {
    State::load(&saved, boot.to_owned())
}

fn saved(on: bool, after_restart: bool, boot: &str) -> Value {
    json!({"on": on, "strength": 100, "keep_controls": false, "after_restart": after_restart, "boot": boot})
}

#[test]
fn a_fresh_plugin_is_off_and_fully_black_when_turned_on() {
    let folder = Folder::new("fresh");
    assert_eq!(
        state(&folder.start("a")),
        json!({"on": false, "strength": 100, "keep_controls": false, "after_restart": false, "exit_on_button": false,
            "exit_on_wake": false, "mute_sound": false, "mute_microphone": false, "screen": "off", "sound_error": null})
    );
}

#[test]
fn every_setting_is_answered_and_saved() {
    let folder = Folder::new("saved");
    let plugin = folder.start("a");
    plugin.call("set_strength", vec![json!(60)]).unwrap();
    for name in OPTIONS {
        plugin
            .call("set_option", vec![json!(name), json!(true)])
            .unwrap();
    }
    let answer = plugin.call("set_on", vec![json!(true)]).unwrap();
    let file = read_json(&folder.file(), json!({}), &Json::default()).unwrap();
    for name in OPTIONS {
        assert_eq!(answer["state"][name], true, "{name}");
        assert_eq!(file[name], true, "{name}");
    }
    for kept in [&answer["state"], &file] {
        assert_eq!((&kept["on"], &kept["strength"]), (&json!(true), &json!(60)));
    }
    assert_eq!(answer["state"]["screen"], "unknown");
    assert_eq!(file["boot"], "a");
}

#[test]
fn bad_values_are_refused_with_the_state_as_it_is() {
    let folder = Folder::new("refused");
    let plugin = folder.start("a");
    for (method, value, text) in [
        ("set_on", json!("yes"), "on must be true or false."),
        (
            "set_strength",
            json!(19),
            "Strength must be a whole number from 20 to 100.",
        ),
        (
            "set_strength",
            json!(101),
            "Strength must be a whole number from 20 to 100.",
        ),
        (
            "set_strength",
            json!(50.5),
            "Strength must be a whole number from 20 to 100.",
        ),
        ("report_screen", json!("black"), "Unknown screen status."),
    ] {
        let before = state(&plugin);
        let answer = plugin.call(method, vec![value]).unwrap();
        assert_eq!(answer["ok"], false, "{method}");
        assert_eq!(answer["error"], text);
        assert_eq!(answer["state"], before);
    }
}

#[test]
fn an_unknown_option_is_refused() {
    let folder = Folder::new("option");
    let plugin = folder.start("a");
    for (name, on, text) in [
        (json!("on"), json!(true), "Unknown option."),
        (json!(5), json!(true), "Unknown option."),
        (json!("mute_sound"), json!(1), "on must be true or false."),
    ] {
        let answer = plugin.call("set_option", vec![name, on]).unwrap();
        assert_eq!(answer["error"], text);
        assert_eq!(answer["state"], state(&plugin));
    }
}

#[test]
fn sound_is_muted_only_while_a_black_is_reported() {
    let mut s = State::new("a".to_owned());
    let now = Instant::now();
    s.set_option(&json!("mute_sound"), true).unwrap();
    assert_eq!(s.wanted(now), Wanted::default());
    s.on = true;
    // nothing draws it: Desktop Mode, or Steam is still starting
    assert_eq!(s.wanted(now), Wanted::default());
    for (status, sound) in [
        ("covered", true),
        ("game", true),
        ("failed", false),
        ("off", false),
    ] {
        s.report(&json!(status)).unwrap();
        assert_eq!(
            s.wanted(now),
            Wanted {
                sound,
                microphone: false
            },
            "{status}"
        );
    }
    s.report(&json!("covered")).unwrap();
    assert_eq!(s.wanted(Instant::now() + REPORT_LIFE), Wanted::default());
    s.on = false;
    assert_eq!(s.wanted(now), Wanted::default());
}

#[test]
fn black_survives_steam_and_decky_but_not_the_console() {
    // the same boot: only Steam or Decky restarted
    assert!(loaded("a", saved(true, false, "a")).on);
    // another boot: only with the switch
    assert!(!loaded("b", saved(true, false, "a")).on);
    assert!(loaded("b", saved(true, true, "a")).on);
    assert!(!loaded("b", saved(false, true, "a")).on);
    // a boot that cannot be read is never the same one
    assert!(!loaded("", saved(true, false, "")).on);
}

#[test]
fn a_full_disk_says_so_and_changes_nothing() {
    let folder = Folder::new("full");
    let plugin = folder.start("a");
    plugin.call("set_on", vec![json!(true)]).unwrap();
    fault::fail_after_bytes(0, fault::ENOSPC);
    let answer = plugin.call("set_on", vec![json!(false)]).unwrap();
    fault::clear();
    assert_eq!(answer["ok"], false);
    let text = answer["error"].as_str().unwrap();
    assert!(
        text.starts_with("The change could not be saved: "),
        "{text}"
    );
    assert!(!text.contains("blackout-full"), "{text}");
    assert_eq!(state(&plugin)["on"], true);
    assert_eq!(
        read_json(&folder.file(), json!({}), &Json::default()).unwrap()["on"],
        true
    );
}

#[test]
fn a_damaged_settings_file_still_starts() {
    for text in [
        "",
        "\0\0\0\0",
        "{\"on\": tr",
        "[]",
        "{\"on\": \"yes\", \"strength\": \"x\"}",
    ] {
        let folder = Folder::new("damaged");
        std::fs::create_dir_all(&folder.0).unwrap();
        std::fs::write(folder.file(), text).unwrap();
        let state = state(&folder.start("a"));
        assert_eq!(
            (&state["on"], &state["strength"]),
            (&json!(false), &json!(100)),
            "{text:?}"
        );
    }
}

#[test]
fn an_old_report_is_no_proof_of_a_black_screen() {
    let mut s = State::new("a".to_owned());
    let at = |s: &State, later| s.public_at(Instant::now() + later)["screen"].clone();
    s.on = true;
    s.report(&json!("covered")).unwrap();
    assert_eq!(at(&s, REPORT_LIFE / 2), "covered");
    assert_eq!(at(&s, REPORT_LIFE), "unknown");
    s.report(&json!("game")).unwrap();
    assert_eq!(at(&s, REPORT_LIFE / 2), "game");
    // turned off, but the panel's side has not said that the black is gone
    s.on = false;
    s.report(&json!("covered")).unwrap();
    assert_eq!(at(&s, REPORT_LIFE), "unknown");
    s.report(&json!("off")).unwrap();
    assert_eq!(at(&s, REPORT_LIFE * 10), "off");
}

#[test]
fn a_saved_strength_out_of_range_becomes_full_black() {
    for (value, kept) in [
        (20, 20),
        (100, 100),
        (19, 100),
        (0, 100),
        (-1, 100),
        (i64::MAX, 100),
    ] {
        let mut file = saved(false, false, "a");
        file["strength"] = json!(value);
        assert_eq!(loaded("a", file).strength, kept);
    }
}
