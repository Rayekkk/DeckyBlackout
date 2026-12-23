// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

use std::path::{Path, PathBuf};
use std::time::Instant;

use dk::Value;
use dk::fs::{Json, fault, read_json};
use dk::rpc::UNEXPECTED;
use proptest::prelude::*;

use super::*;
use crate::audio::Wanted;
use crate::service::{FOLDER, NO_HOME, restore, updater};
use crate::state::{OPTIONS, REPORT_LIFE, State};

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
    fn blackout(&self, boot: &str) -> Rc<Blackout<System>> {
        let audio = Audio::open(System, self.0.join("muted.json"));
        let (boot, version) = (boot.to_owned(), String::new());
        let blackout = Blackout::new(audio, self.file(), boot, version, Path::new(""));
        blackout.start();
        Rc::new(blackout)
    }
    /// The plugin as after its start in this boot of the console.
    fn start(&self, boot: &str) -> Plugin {
        let ready = Ready::new();
        ready.set();
        plugin(self.blackout(boot), ready)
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
            "exit_on_wake": true, "exit_on_touch": true, "mute_sound": false, "mute_microphone": false, "auto_black": false,
            "auto": false, "auto_minutes": 5, "screen": "off", "sound_error": null,
            "version": "", "home": ""})
    );
}

#[test]
fn waking_up_and_a_touch_end_the_black_unless_turned_off() {
    for name in ["exit_on_wake", "exit_on_touch"] {
        for (file, expected) in [
            (json!({}), true),
            (json!({name: "no"}), true),
            (json!({name: false}), false),
            (json!({name: true}), true),
        ] {
            let state = loaded("a", file.clone());
            assert_eq!(state.option(name), expected, "{file}");
            assert_eq!(state.saved()[name], expected, "{file}");
        }
    }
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
            "set_auto_minutes",
            json!(0),
            "The time must be a whole number of minutes from 1 to 60.",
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
        ("on", true, "Unknown option."),
        ("", false, "Unknown option."),
    ] {
        let before = state(&plugin);
        let answer = plugin
            .call("set_option", vec![json!(name), json!(on)])
            .unwrap();
        assert_eq!(answer["error"], text);
        assert_eq!(answer["state"], before);
    }
}

#[test]
fn arguments_of_a_wrong_type_change_nothing() {
    let folder = Folder::new("types");
    let plugin = folder.start("a");
    let before = state(&plugin);
    for (method, args) in [
        ("set_on", vec![json!("yes")]),
        ("set_on", vec![json!(true), json!(5)]),
        ("set_strength", vec![json!(50.5)]),
        ("set_strength", vec![json!("50")]),
        ("set_auto_minutes", vec![json!(2.5)]),
        ("set_auto_minutes", vec![json!("5")]),
        ("set_option", vec![json!(5), json!(true)]),
        ("set_option", vec![json!("mute_sound"), json!(1)]),
        ("report_screen", vec![json!(null)]),
        ("updates_download", vec![json!(1)]),
    ] {
        let answer = plugin.call(method, args.clone()).unwrap();
        assert_eq!(answer["error"], UNEXPECTED, "{method} {args:?}");
        assert_eq!(state(&plugin), before, "{method} {args:?}");
    }
    assert!(!folder.file().exists());
}

#[test]
fn sound_is_muted_only_while_a_black_is_reported() {
    let mut s = State::new("a".to_owned());
    let now = Instant::now();
    s.set_option("mute_sound", true).unwrap();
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
        s.report(status).unwrap();
        assert_eq!(
            s.wanted(now),
            Wanted {
                sound,
                microphone: false
            },
            "{status}"
        );
    }
    s.report("covered").unwrap();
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
fn a_full_disk_does_not_matter_to_a_change_that_saves_nothing() {
    let folder = Folder::new("full-auto");
    let plugin = folder.start("a");
    fault::fail_after_bytes(0, fault::ENOSPC);
    let [on, off, by_hand] = [(true, true), (false, false), (true, false)]
        .map(|(on, auto)| plugin.call("set_on", vec![json!(on), json!(auto)]).unwrap());
    fault::clear();
    assert_eq!(
        (&on["ok"], &on["state"]["on"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(
        (&off["ok"], &off["state"]["on"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(by_hand["ok"], false);
}

#[test]
fn settings_that_cannot_be_read_are_kept_and_used_once_they_can_be() {
    let folder = Folder::new("unread");
    let kept = folder.0.join("kept");
    let file = json!({"on": true, "boot": "a", "strength": 40, "mute_sound": true});
    std::fs::create_dir_all(folder.file()).unwrap(); // a folder cannot be read, also as root
    std::fs::write(&kept, file.to_string()).unwrap();
    let plugin = folder.start("a");
    let before = state(&plugin);
    for (method, args) in [
        ("set_auto_minutes", vec![json!(9)]),
        ("set_on", vec![json!(true), json!(false)]),
    ] {
        let answer = plugin.call(method, args).unwrap();
        assert_eq!(
            answer["error"],
            "Settings could not be read. The existing file was kept."
        );
        assert_eq!(answer["state"], before);
    }
    std::fs::remove_dir(folder.file()).unwrap();
    std::fs::rename(&kept, folder.file()).unwrap();
    let read = || read_json(&folder.file(), json!({}), &Json::default()).unwrap();
    // the black in the file does not come on now, nor with the next start
    let answer = plugin.call("set_on", vec![json!(false)]).unwrap();
    assert_eq!(
        (&answer["ok"], &read()["on"]),
        (&json!(true), &json!(false))
    );
    let answer = plugin.call("set_auto_minutes", vec![json!(9)]).unwrap();
    let file = read();
    for (name, value) in [
        ("on", json!(false)),
        ("strength", json!(40)),
        ("mute_sound", json!(true)),
        ("auto_minutes", json!(9)),
    ] {
        assert_eq!(
            (&answer["state"][name], &file[name]),
            (&value, &value),
            "{name}"
        );
    }
}

#[test]
fn what_the_screen_shows_is_still_known_once_the_settings_can_be_read() {
    let folder = Folder::new("reread");
    std::fs::create_dir_all(folder.file()).unwrap(); // a folder cannot be read, also as root
    let blackout = folder.blackout("a");
    std::fs::remove_dir(folder.file()).unwrap();
    std::fs::write(folder.file(), r#"{"mute_sound": true}"#).unwrap();
    blackout.state.borrow_mut().sound_error = Some("no answer");
    let ready = Ready::new();
    ready.set();
    let plugin = plugin(blackout.clone(), ready);
    // the panel's side reports before it saves, and repeats the report only after 10 s
    plugin
        .call("report_screen", vec![json!("covered")])
        .unwrap();
    let answer = plugin.call("set_on", vec![json!(true)]).unwrap();
    assert_eq!(
        (&answer["state"]["screen"], &answer["state"]["sound_error"]),
        (&json!("covered"), &json!("no answer"))
    );
    assert!(blackout.state.borrow().wanted(Instant::now()).sound);
}

#[cfg(unix)]
#[test]
fn a_settings_file_closed_to_the_user_is_not_replaced() {
    use std::os::unix::fs::PermissionsExt;
    let folder = Folder::new("closed");
    std::fs::create_dir_all(&folder.0).unwrap();
    let text = r#"{"strength": 40}"#;
    std::fs::write(folder.file(), text).unwrap();
    let mode = |mode| {
        std::fs::set_permissions(folder.file(), std::fs::Permissions::from_mode(mode)).unwrap();
    };
    mode(0);
    if std::fs::read(folder.file()).is_ok() {
        return; // root reads it anyway
    }
    let answer = folder.start("a").call("set_strength", vec![json!(60)]);
    assert_eq!(answer.unwrap()["ok"], false);
    mode(0o600);
    assert_eq!(std::fs::read_to_string(folder.file()).unwrap(), text);
}

#[test]
fn what_a_later_version_keeps_in_the_file_stays() {
    let folder = Folder::new("later");
    std::fs::create_dir_all(&folder.0).unwrap();
    // `screen` is a name the panel's state has
    let later = json!({"new": {"a": [1, null]}, "strength": "x", "screen": "red", "on": false});
    std::fs::write(folder.file(), later.to_string()).unwrap();
    let plugin = folder.start("a");
    let shown = state(&plugin);
    assert_eq!(
        (&shown["screen"], &shown["new"]),
        (&json!("off"), &json!(null))
    );
    for (method, args, name, value) in [
        ("set_on", vec![json!(true), json!(false)], "on", json!(true)),
        ("set_strength", vec![json!(60)], "strength", json!(60)),
        ("set_auto_minutes", vec![json!(9)], "auto_minutes", json!(9)),
        (
            "set_option",
            vec![json!("mute_sound"), json!(true)],
            "mute_sound",
            json!(true),
        ),
    ] {
        // also after a restart
        for plugin in [&plugin, &folder.start("a")] {
            assert_eq!(plugin.call(method, args.clone()).unwrap()["ok"], true);
            let file = read_json(&folder.file(), json!({}), &Json::default()).unwrap();
            assert_eq!(file[name], value, "{method}");
            for kept in ["new", "screen"] {
                assert_eq!(file[kept], later[kept], "{method}");
            }
        }
    }
}

/// What goes wrong in a call.
#[derive(Clone, Copy, Debug)]
enum Trouble {
    Refused,
    Panic,
    /// A bug after the file is written.
    PanicAtTheEnd,
    DiskFull,
    /// This step of the save fails.
    Step(usize),
}

/// Every call that changes something, refused, panicking and with a save that fails at any step: the user reads why, what
/// is in memory is what is on disk (but for a bug after the file is written: there the file is ahead), and the same call
/// made again does what it does when nothing went wrong.
#[test]
fn a_call_that_failed_says_why_and_works_when_made_again() {
    let left = |folder: &Folder, blackout: &Blackout<System>| {
        let file = std::fs::read_to_string(folder.file()).unwrap_or_default();
        (blackout.state.borrow().saved(), file)
    };
    for (method, good, refused, saves) in [
        ("set_on", vec![json!(true), json!(false)], None, true),
        (
            "set_strength",
            vec![json!(60)],
            Some((vec![json!(19)], "Strength must be")),
            true,
        ),
        (
            "set_auto_minutes",
            vec![json!(9)],
            Some((vec![json!(0)], "The time must be")),
            true,
        ),
        (
            "set_option",
            vec![json!("mute_sound"), json!(true)],
            Some((vec![json!("on"), json!(true)], "Unknown option.")),
            true,
        ),
        (
            "report_screen",
            vec![json!("game")],
            Some((vec![json!("black")], "Unknown screen status.")),
            false,
        ),
    ] {
        let ready = |name: &str| {
            let folder = Folder::new(name);
            let blackout = folder.blackout("a");
            let started = Ready::new();
            started.set();
            let plugin = plugin(blackout.clone(), started);
            plugin.call("set_strength", vec![json!(50)]).unwrap();
            (folder, blackout, plugin)
        };
        let (folder, blackout, plugin) = ready("trial-good");
        assert_eq!(plugin.call(method, good.clone()).unwrap()["ok"], true);
        let (want, shown) = (left(&folder, &blackout), state(&plugin));
        let steps = (0..12).map(Trouble::Step);
        let troubles = [
            Trouble::Refused,
            Trouble::Panic,
            Trouble::PanicAtTheEnd,
            Trouble::DiskFull,
        ];
        for trouble in troubles.into_iter().chain(steps) {
            let at = format!("{method} {trouble:?}");
            let (folder, blackout, plugin) = ready("trial");
            let before = left(&folder, &blackout);
            let mut args = good.clone();
            let mut says = saves.then_some("The change could not be saved: ");
            let (mut all, mut read) = (None, None);
            match trouble {
                Trouble::Refused => {
                    let Some((bad, text)) = &refused else {
                        continue;
                    };
                    (args, says) = (bad.clone(), Some(*text));
                }
                Trouble::Panic => {
                    all = Some(blackout.state.borrow_mut());
                    says = Some(UNEXPECTED);
                }
                Trouble::PanicAtTheEnd => {
                    read = Some(blackout.state.borrow());
                    says = Some(UNEXPECTED);
                }
                Trouble::DiskFull => fault::fail_after_bytes(0, fault::ENOSPC),
                Trouble::Step(k) => fault::fail_at_step(k, fault::EIO),
            }
            let answer = plugin.call(method, args).unwrap();
            fault::clear();
            drop((all, read));
            if matches!(trouble, Trouble::Step(_)) && answer["ok"] == true {
                // past the point where the new file is in place
                assert_eq!(left(&folder, &blackout), want, "{at}");
                continue;
            }
            match says {
                Some(says) => {
                    assert_eq!(answer["ok"], false, "{at}: {answer}");
                    let error = answer["error"].as_str().unwrap();
                    assert!(error.starts_with(says), "{at}: {error}");
                    if !matches!(trouble, Trouble::PanicAtTheEnd) {
                        assert_eq!(left(&folder, &blackout), before, "{at}");
                    }
                }
                None => assert_eq!(answer["ok"], true, "{at}: {answer}"),
            }
            let again = plugin.call(method, good.clone()).unwrap();
            assert_eq!(again["ok"], true, "{at}: {again}");
            assert_eq!(left(&folder, &blackout), want, "{at}");
            assert_eq!(state(&plugin), shown, "{at}");
        }
    }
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
fn settings_that_are_json_but_no_object_come_back_from_the_good_copy() {
    let folder = Folder::new("no-object");
    let answer = folder.start("a").call("set_strength", vec![json!(40)]);
    assert_eq!(answer.unwrap()["ok"], true);
    for text in ["[]", "null", "7"] {
        std::fs::write(folder.file(), text).unwrap();
        assert_eq!(state(&folder.start("a"))["strength"], 40, "{text}");
    }
}

proptest! {
    // every case writes to the disk; no regression files in the repository
    #![proptest_config(ProptestConfig { cases: 32, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn any_bytes_in_the_settings_file_still_start(bytes in proptest::collection::vec(any::<u8>(), 0..96), cut in 0..400usize) {
        let folder = Folder::new("bytes");
        std::fs::create_dir_all(&folder.0).unwrap();
        let whole = saved(true, true, "a").to_string().into_bytes();
        for file in [&bytes[..], &whole[..cut.min(whole.len())]] {
            std::fs::write(folder.file(), file).unwrap();
            let state = restore(&folder.file(), "a".to_owned()).unwrap();
            prop_assert!((20..=100).contains(&state.strength));
        }
    }

    #[test]
    fn one_bad_setting_costs_no_other_and_the_rest_is_read_as_written(
        strength in 20..=100i64, minutes in 1..=60i64, on: bool, options: [bool; OPTIONS.len()],
        boot in "\\PC{1,8}", bad in 0..OPTIONS.len() + 3,
        junk in proptest::sample::select(vec![json!(null), json!("x"), json!([]), json!({}), json!(i64::MAX)]),
    ) {
        let folder = Folder::new("one-bad");
        std::fs::create_dir_all(&folder.0).unwrap();
        let mut file = json!({"on": on, "strength": strength, "auto_minutes": minutes, "boot": boot});
        for (name, on) in OPTIONS.iter().zip(options) {
            file[*name] = json!(on);
        }
        std::fs::write(folder.file(), file.to_string()).unwrap();
        prop_assert_eq!(restore(&folder.file(), boot.clone()).unwrap().saved(), file.clone());
        let names = [&["on", "strength", "auto_minutes"][..], &OPTIONS[..]].concat();
        file[names[bad]] = junk;
        std::fs::write(folder.file(), file.to_string()).unwrap();
        file[names[bad]] = State::new(String::new()).saved()[names[bad]].clone();
        prop_assert_eq!(restore(&folder.file(), boot).unwrap().saved(), file);
    }
}

#[test]
fn an_old_report_is_no_proof_of_a_black_screen() {
    let mut s = State::new("a".to_owned());
    let at = |s: &State, later| s.public_at(Instant::now() + later)["screen"].clone();
    s.on = true;
    s.report("covered").unwrap();
    assert_eq!(at(&s, REPORT_LIFE / 2), "covered");
    assert_eq!(at(&s, REPORT_LIFE), "unknown");
    s.report("game").unwrap();
    assert_eq!(at(&s, REPORT_LIFE / 2), "game");
    // turned off, but the panel's side has not said that the black is gone
    s.on = false;
    s.report("covered").unwrap();
    assert_eq!(at(&s, REPORT_LIFE), "unknown");
    s.report("off").unwrap();
    assert_eq!(at(&s, REPORT_LIFE * 10), "off");
}

#[test]
fn an_old_off_report_does_not_say_off_while_the_black_is_on() {
    let mut s = State::new("a".to_owned());
    s.on = true;
    s.report("off").unwrap();
    let at = |later| s.public_at(Instant::now() + later)["screen"].clone();
    assert_eq!(at(REPORT_LIFE / 2), "off");
    assert_eq!(at(REPORT_LIFE), "unknown");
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

#[test]
fn an_automatic_black_is_shown_but_not_saved() {
    let folder = Folder::new("auto");
    let plugin = folder.start("a");
    plugin.call("set_strength", vec![json!(50)]).unwrap(); // the file is there
    let on = |auto| plugin.call("set_on", vec![json!(true), auto]).unwrap()["state"].clone();
    let file = || read_json(&folder.file(), json!({}), &Json::default()).unwrap();
    let shown = on(json!(true));
    assert_eq!((&shown["on"], &shown["auto"]), (&json!(true), &json!(true)));
    assert_eq!(file()["on"], false);
    assert_eq!(state(&folder.start("a"))["on"], false);
    let shown = on(json!(false));
    assert_eq!(
        (&shown["on"], &shown["auto"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(file()["on"], true);
}

#[test]
fn the_idle_time_is_kept_within_an_hour() {
    let folder = Folder::new("minutes");
    let plugin = folder.start("a");
    for (value, ok) in [
        (json!(1), true),
        (json!(60), true),
        (json!(0), false),
        (json!(61), false),
        (json!(2.5), false),
        (json!("5"), false),
    ] {
        let answer = plugin
            .call("set_auto_minutes", vec![value.clone()])
            .unwrap();
        assert_eq!(answer["ok"], ok, "{value}");
    }
    assert_eq!(state(&folder.start("a"))["auto_minutes"], 60);
    let mut file = saved(false, false, "a");
    file["auto_minutes"] = json!(1000);
    assert_eq!(loaded("a", file).auto_minutes, 5);
}

#[test]
fn an_update_needs_a_home_folder_and_takes_the_zip_that_package_json_names() {
    let folder = Folder::new("updates");
    let plugin = folder.start("a");
    for (name, args) in [
        ("updates_check", vec![]),
        ("updates_download", vec![json!("1.0.0")]),
    ] {
        let answer = plugin.call(name, args).unwrap();
        assert_eq!(answer["ok"], false, "{name}");
        assert_eq!(answer["error"], NO_HOME, "{name}");
    }
    assert!(updater(Path::new(""), "1.0.0").is_none());
    assert!(updater(&std::env::temp_dir(), "1.0.0").is_some());
    let package: Value = serde_json_from(include_str!("../../package.json"));
    assert_eq!(package["decky"]["folder"], FOLDER);
    assert_eq!(package["name"], "deckyblackout");
    let named: Value = serde_json_from(include_str!("../../plugin.json"));
    assert_eq!(named["name"], "Decky Blackout");
    assert_eq!(named["flags"], json!([]));
}

fn serde_json_from(text: &str) -> Value {
    dk::json::parse(text.as_bytes(), None).unwrap()
}
