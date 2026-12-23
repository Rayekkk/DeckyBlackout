// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

use std::path::Path;
use std::rc::Rc;

use dk::fs::fault;

use super::*;
use crate::service::{Blackout, CHECK};

const ON: Wanted = Wanted {
    sound: true,
    microphone: true,
};
const OFF: Wanted = Wanted {
    sound: false,
    microphone: false,
};

/// kind, name, active port, ports with their mute
type Sound = (
    &'static str,
    &'static str,
    &'static str,
    Vec<(&'static str, bool)>,
);

/// Sound devices as PipeWire has them: each port of a device keeps its own mute.
#[derive(Default)]
struct World {
    devices: Vec<Sound>,
    sink: &'static str,
    source: &'static str,
    refuse: bool,
    /// What `pactl` prints instead of its lists.
    prints: Option<String>,
    /// What `pactl info` prints instead of the default devices.
    info: Option<String>,
    /// Entries that are no devices, put into the lists at these places.
    junk: Vec<(usize, Value)>,
    changes: usize,
    /// A bug in the call after this many good ones.
    bug_in: Option<usize>,
    /// The console shuts down.
    ending: bool,
    /// Goes up when PipeWire starts again: its cookie.
    server: u32,
    /// Goes up when the devices are made anew, as WirePlumber does: their index.
    made: u32,
}
type Shared = Rc<RefCell<World>>;

impl World {
    fn console() -> Shared {
        Rc::new(RefCell::new(World {
            devices: vec![
                (
                    "sink",
                    "card",
                    "speaker",
                    vec![("speaker", false), ("headphones", false)],
                ),
                ("sink", "hdmi", "", vec![("", false)]),
                ("source", "mic", "internal", vec![("internal", false)]),
                ("source", "card.monitor", "", vec![("", false)]),
            ],
            sink: "card",
            source: "mic",
            ..World::default()
        }))
    }
    fn muted(&mut self, name: &str, port: &str) -> &mut bool {
        let device = self.devices.iter_mut().find(|d| d.1 == name).unwrap();
        &mut device.3.iter_mut().find(|p| p.0 == port).unwrap().1
    }
    fn plug(&mut self, name: &str, port: &'static str) {
        self.devices.iter_mut().find(|d| d.1 == name).unwrap().2 = port;
    }
}

impl Pactl for Shared {
    async fn call(&self, args: &[&str]) -> Result<String, Error> {
        let mut world = self.borrow_mut();
        world.bug_in = match world.bug_in {
            Some(0) => panic!("on trial"),
            left => left.map(|n| n - 1),
        };
        Ok(match args {
            ["-f", "json", "info"] if world.info.is_some() => world.info.clone().unwrap(),
            ["-f", "json", "info"] => {
                let cookie = format!("{:04x}:0000", world.server);
                json!({"default_sink_name": world.sink, "default_source_name": world.source, "cookie": cookie})
                    .to_string()
            }
            ["-f", "json", "list", _] if world.prints.is_some() => world.prints.clone().unwrap(),
            ["-f", "json", "list", kind] => {
                let mut list = vec![json!({"name": null}), json!("broken")];
                for (of, name, port, ports) in &world.devices {
                    if kind.strip_suffix('s') == Some(of) {
                        let muted = ports.iter().find(|p| p.0 == *port).unwrap().1;
                        let port = if port.is_empty() {
                            Value::Null
                        } else {
                            json!(port)
                        };
                        list.push(json!({"index": world.made, "name": name, "mute": muted, "active_port": port}));
                    }
                }
                for (at, junk) in &world.junk {
                    list.insert((*at).min(list.len()), junk.clone());
                }
                Value::from(list).to_string()
            }
            [command, name, on] => {
                assert!(["set-sink-mute", "set-source-mute"].contains(command));
                if world.refuse {
                    let text = format!(
                        "Command 'pactl {command} {name} {on}' returned non-zero exit status 1."
                    );
                    return Err(Error::new(dk::process::FAILED, text));
                }
                world.changes += 1;
                let device = world.devices.iter().find(|d| d.1 == *name);
                let port = device
                    .ok_or_else(|| Error::new(dk::process::FAILED, "No such entity"))?
                    .2;
                *world.muted(name, port) = *on == "1";
                String::new()
            }
            _ => panic!("pactl {args:?}"),
        })
    }
    async fn ending(&self) -> bool {
        self.borrow().ending
    }
}

struct Folder(PathBuf);
impl Folder {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("blackout-audio-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
    fn open(&self, world: &Shared) -> Audio<Shared> {
        Audio::open(world.clone(), self.0.join("muted.json"))
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn wait<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

#[test]
fn only_the_default_devices_are_muted_and_given_back() {
    let (folder, world) = (Folder::new("plain"), World::console());
    let audio = folder.open(&world);
    wait(audio.sync(ON));
    assert!(*world.borrow_mut().muted("card", "speaker"));
    assert!(*world.borrow_mut().muted("mic", "internal"));
    assert!(!*world.borrow_mut().muted("hdmi", ""));
    assert!(!*world.borrow_mut().muted("card.monitor", ""));
    wait(audio.sync(Wanted {
        sound: false,
        microphone: true,
    }));
    assert!(!*world.borrow_mut().muted("card", "speaker"));
    assert!(*world.borrow_mut().muted("mic", "internal"));
    wait(audio.sync(OFF));
    assert!(!*world.borrow_mut().muted("mic", "internal"));
    assert!(!audio.busy(OFF));
    assert_eq!(audio.error(), None);
}

#[test]
fn what_the_user_muted_or_unmuted_stays_so() {
    let (folder, world) = (Folder::new("user"), World::console());
    let audio = folder.open(&world);
    *world.borrow_mut().muted("card", "speaker") = true;
    wait(audio.sync(ON));
    // the microphone turned back on under the black, the speakers muted before it
    *world.borrow_mut().muted("mic", "internal") = false;
    wait(audio.sync(ON));
    wait(audio.sync(ON));
    assert!(!*world.borrow_mut().muted("mic", "internal"));
    // muted again by the user: theirs now
    *world.borrow_mut().muted("mic", "internal") = true;
    wait(audio.sync(OFF));
    assert!(*world.borrow_mut().muted("mic", "internal"));
    assert!(*world.borrow_mut().muted("card", "speaker"));
    // the next black starts afresh
    *world.borrow_mut().muted("mic", "internal") = false;
    wait(audio.sync(ON));
    assert!(*world.borrow_mut().muted("mic", "internal"));
}

#[test]
fn a_mute_lost_with_the_device_is_set_again_and_the_users_unmute_still_wins() {
    // PipeWire started again (its devices may get the same numbers), or only the devices were made anew
    for (server, made) in [(1, 0), (0, 1), (1, 1)] {
        let (folder, world) = (Folder::new("lost"), World::console());
        let speaker = |on: Option<bool>| {
            let mut world = world.borrow_mut();
            let mute = world.muted("card", "speaker");
            *mute = on.unwrap_or(*mute);
            *mute
        };
        let again = || {
            let mut world = world.borrow_mut();
            world.server += server;
            world.made += made;
        };
        let audio = folder.open(&world);
        wait(audio.sync(ON));
        // within a second after the mute: WirePlumber had not saved it, so the device comes back with its sound
        again();
        speaker(Some(false));
        wait(audio.sync(ON));
        assert!(speaker(None), "{server} {made}");
        // later: it comes back muted, and then the user turns the sound on
        again();
        wait(audio.sync(ON));
        assert!(speaker(None));
        speaker(Some(false));
        wait(audio.sync(ON));
        assert!(!speaker(None), "{server} {made}: the user's");
        // what the user decided holds through another start too
        again();
        wait(audio.sync(ON));
        assert!(!speaker(None), "{server} {made}: still the user's");
        wait(audio.sync(OFF));
        assert!(!speaker(None) && !audio.busy(OFF));
    }
}

#[test]
fn what_the_user_muted_stays_so_after_a_kill() {
    let (folder, world) = (Folder::new("user-kill"), World::console());
    *world.borrow_mut().muted("card", "speaker") = true;
    wait(folder.open(&world).sync(ON));
    wait(folder.open(&world).sync(OFF));
    assert!(*world.borrow_mut().muted("card", "speaker"));
    assert!(!*world.borrow_mut().muted("mic", "internal"));
}

#[test]
fn a_mute_that_comes_back_after_a_shutdown_is_undone_once() {
    // the black is off after the start, or returns with it
    for returns in [false, true] {
        let (folder, world) = (Folder::new("shutdown"), World::console());
        let muted = |on: Option<bool>| {
            let mut world = world.borrow_mut();
            [("card", "speaker"), ("mic", "internal")].map(|(name, port)| {
                let mute = world.muted(name, port);
                *mute = on.unwrap_or(*mute);
                *mute
            })
        };
        let audio = folder.open(&world);
        wait(audio.sync(ON));
        world.borrow_mut().ending = true;
        // the backend, its next look and the guard
        wait(audio.sync(OFF));
        wait(audio.sync(OFF));
        wait(folder.open(&world).sync(OFF));
        assert_eq!(muted(None), [false, false]);
        assert_eq!(audio.error(), None);
        // WirePlumber had not saved that yet
        muted(Some(true));
        world.borrow_mut().ending = false;
        let audio = folder.open(&world);
        if returns {
            wait(audio.sync(ON));
            assert_eq!(muted(None), [true, true]);
        }
        wait(audio.sync(OFF));
        assert_eq!(muted(None), [false, false]);
        // what the user mutes from now on is theirs
        muted(Some(true));
        wait(audio.sync(OFF));
        wait(folder.open(&world).sync(OFF));
        assert_eq!(muted(None), [true, true]);
    }
}

#[test]
fn headphones_plugged_in_under_the_black_leave_no_silent_speakers() {
    let (folder, world) = (Folder::new("headphones"), World::console());
    let audio = folder.open(&world);
    wait(audio.sync(ON));
    world.borrow_mut().plug("card", "headphones");
    wait(audio.sync(ON));
    assert!(*world.borrow_mut().muted("card", "headphones"));
    wait(audio.sync(OFF));
    assert!(!*world.borrow_mut().muted("card", "headphones"));
    // the speakers cannot be unmuted now: it waits, also through a restart of the backend
    assert!(*world.borrow_mut().muted("card", "speaker"));
    drop(audio);
    let audio = folder.open(&world);
    wait(audio.sync(OFF));
    assert!(audio.busy(OFF));
    world.borrow_mut().plug("card", "speaker");
    wait(audio.sync(OFF));
    assert!(!*world.borrow_mut().muted("card", "speaker"));
    assert!(!audio.busy(OFF));
}

#[test]
fn another_default_device_is_muted_too_and_one_that_left_is_unmuted_when_it_is_back() {
    let (folder, world) = (Folder::new("default"), World::console());
    let audio = folder.open(&world);
    wait(audio.sync(ON));
    let card = world.borrow_mut().devices.remove(0);
    world.borrow_mut().sink = "hdmi";
    wait(audio.sync(ON));
    assert!(*world.borrow_mut().muted("hdmi", ""));
    wait(audio.sync(OFF));
    assert!(!*world.borrow_mut().muted("hdmi", ""));
    world.borrow_mut().devices.push(card);
    wait(audio.sync(OFF));
    assert!(!*world.borrow_mut().muted("card", "speaker"));
    assert!(!audio.busy(OFF));
}

#[test]
fn a_backend_killed_at_any_step_leaves_no_silent_device() {
    for changes in 0..=2 {
        let (folder, world) = (Folder::new("killed"), World::console());
        {
            let audio = folder.open(&world);
            // stops after that many devices: the next one is only named in the file
            let wanted = Wanted {
                sound: changes > 0,
                microphone: changes > 1,
            };
            wait(audio.sync(wanted));
            world.borrow_mut().refuse = true;
            wait(audio.sync(ON));
            world.borrow_mut().refuse = false;
        }
        assert_eq!(world.borrow().changes, changes);
        let audio = folder.open(&world);
        wait(audio.sync(OFF));
        assert!(!*world.borrow_mut().muted("card", "speaker"));
        assert!(!*world.borrow_mut().muted("mic", "internal"));
        assert!(!audio.busy(OFF));
    }
}

#[test]
fn a_device_that_cannot_be_written_down_is_not_muted() {
    let (folder, world) = (Folder::new("full"), World::console());
    let audio = folder.open(&world);
    fault::fail_after_bytes(0, fault::ENOSPC);
    wait(audio.sync(ON));
    fault::clear();
    assert_eq!(world.borrow().changes, 0);
    assert_eq!(audio.error(), Some(NOT_SAVED));
    wait(audio.sync(ON));
    assert!(*world.borrow_mut().muted("card", "speaker"));
    assert_eq!(audio.error(), None);
}

#[test]
fn a_failed_mute_or_unmute_is_said_and_tried_again() {
    let (folder, world) = (Folder::new("refused"), World::console());
    let audio = folder.open(&world);
    world.borrow_mut().refuse = true;
    wait(audio.sync(ON));
    assert_eq!(
        audio.error(),
        Some("The sound or the microphone could not be muted.")
    );
    world.borrow_mut().refuse = false;
    wait(audio.sync(ON));
    assert_eq!(audio.error(), None);
    assert!(*world.borrow_mut().muted("card", "speaker"));
    world.borrow_mut().refuse = true;
    wait(audio.sync(OFF));
    assert!(audio.error().unwrap().contains("turned back on"));
    assert!(audio.busy(OFF));
    world.borrow_mut().refuse = false;
    wait(audio.sync(OFF));
    assert!(!*world.borrow_mut().muted("card", "speaker"));
    assert_eq!(audio.error(), None);
}

#[test]
fn a_silent_pipewire_is_no_problem_when_only_the_user_muted() {
    let (folder, world) = (Folder::new("theirs"), World::console());
    let audio = folder.open(&world);
    let answers = |on: bool| world.borrow_mut().prints = (!on).then(|| "Connection failure".into());
    // the speakers muted before the black, the microphone turned back on under it
    *world.borrow_mut().muted("card", "speaker") = true;
    wait(audio.sync(ON));
    *world.borrow_mut().muted("mic", "internal") = false;
    wait(audio.sync(ON));
    answers(false);
    wait(audio.sync(OFF));
    assert_eq!(audio.error(), None);
    assert!(!audio.busy(OFF));
    // with one that is still silent it is said
    answers(true);
    wait(audio.sync(ON));
    answers(false);
    wait(audio.sync(OFF));
    assert_eq!(audio.error(), Some(NOT_BACK));
    answers(true);
    wait(audio.sync(OFF));
    assert_eq!(audio.error(), None);
    assert!(!*world.borrow_mut().muted("mic", "internal"));
    assert!(*world.borrow_mut().muted("card", "speaker"));
}

#[test]
fn a_list_that_only_waits_to_be_saved_needs_no_pipewire() {
    let (folder, world) = (Folder::new("late-save"), World::console());
    let audio = folder.open(&world);
    wait(audio.sync(ON));
    fault::fail_after_bytes(0, fault::ENOSPC);
    wait(audio.sync(OFF));
    fault::clear();
    // the sound is back already
    world.borrow_mut().prints = Some("Connection failure".into());
    wait(audio.sync(OFF));
    assert_eq!(audio.error(), None);
    assert!(!folder.open(&world).busy(OFF));
}

#[test]
fn a_device_still_silent_is_said_before_one_that_cannot_be_muted() {
    let (folder, world) = (Folder::new("both"), World::console());
    let audio = folder.open(&world);
    let only = |sound| Wanted {
        sound,
        microphone: !sound,
    };
    wait(audio.sync(only(false)));
    world.borrow_mut().refuse = true;
    for full in [true, false] {
        if full {
            fault::fail_after_bytes(0, fault::ENOSPC);
        }
        wait(audio.sync(only(true)));
        fault::clear();
        assert!(*world.borrow_mut().muted("mic", "internal"));
        assert_eq!(audio.error(), Some(NOT_BACK));
    }
}

#[test]
fn an_error_for_the_log_does_not_name_the_device() {
    let (folder, world) = (Folder::new("log"), World::console());
    let audio = folder.open(&world);
    world.borrow_mut().refuse = true;
    let error = wait(audio.bring(ON, NOT_MUTED)).unwrap_err().1.shown();
    assert_eq!(error, "set-sink-mute: CalledProcessError");
}

#[test]
fn a_damaged_file_of_muted_devices_still_starts() {
    for text in [
        "",
        "{\"devices\": 5}",
        "{\"devices\": [5, {\"kind\": \"sink\"}, {\"kind\": \"x\", \"name\": \"a\", \"port\": \"\"}]}",
    ] {
        let (folder, world) = (Folder::new("damaged"), World::console());
        std::fs::write(folder.0.join("muted.json"), text).unwrap();
        assert!(!folder.open(&world).busy(OFF), "{text}");
    }
}

#[test]
fn only_changes_of_devices_count() {
    for line in [
        "Event 'change' on sink #59\n",
        "Event 'new' on source #2\n",
        "Event 'change' on server\n",
        "Event 'change' on card #48\n",
    ] {
        assert!(matters(line), "{line}");
    }
    for line in [
        "Event 'new' on client #2253\n",
        "Event 'change' on sink-input #7\n",
        "Event 'new' on source-output #7\n",
    ] {
        assert!(!matters(line), "{line}");
    }
}

#[test]
fn output_that_is_not_a_list_of_devices_mutes_nothing_and_forgets_nothing() {
    let (folder, world) = (Folder::new("output"), World::console());
    let list = r#"[{"name": "card", "mute": false, "active_port": "speaker"}]"#;
    let cut = (0..list.len()).map(|end| &list[..end]);
    let whole = [
        "null",
        "{}",
        "5",
        "[[], 5, null]",
        r#"[{"name": 5, "mute": false}]"#,
        r#"[{"name": "card", "mute": "no"}]"#,
        "Connection failure",
    ];
    let audio = folder.open(&world);
    for text in cut.clone().chain(whole) {
        world.borrow_mut().prints = Some(text.to_owned());
        wait(audio.sync(ON));
        assert_eq!(world.borrow().changes, 0, "{text}");
    }
    world.borrow_mut().prints = None;
    wait(audio.sync(ON));
    assert!(*world.borrow_mut().muted("card", "speaker"));
    for text in cut.chain(whole) {
        world.borrow_mut().prints = Some(text.to_owned());
        wait(audio.sync(OFF));
        assert!(audio.busy(OFF), "{text}");
    }
    world.borrow_mut().prints = None;
    wait(audio.sync(OFF));
    assert!(!*world.borrow_mut().muted("card", "speaker"));
}

#[test]
fn the_placeholder_of_a_console_without_sound_is_not_muted() {
    let (folder, world) = (Folder::new("null"), World::console());
    world.borrow_mut().devices = vec![("sink", NO_DEVICE, "", vec![("", false)])];
    world.borrow_mut().sink = NO_DEVICE;
    let audio = folder.open(&world);
    wait(audio.sync(ON));
    assert_eq!(world.borrow().changes, 0);
    assert_eq!(audio.error(), None);
}

#[test]
fn a_full_disk_does_not_keep_the_sound_muted() {
    let (folder, world) = (Folder::new("full-off"), World::console());
    let audio = folder.open(&world);
    wait(audio.sync(ON));
    fault::fail_after_bytes(0, fault::ENOSPC);
    wait(audio.sync(OFF));
    fault::clear();
    assert!(!*world.borrow_mut().muted("card", "speaker"));
    assert!(!*world.borrow_mut().muted("mic", "internal"));
    // the file still names them: it is written again, else the next start would unmute what the user muted
    assert_eq!(audio.error(), Some(NOT_SAVED));
    assert!(audio.busy(OFF));
    wait(audio.sync(OFF));
    assert!(!audio.busy(OFF));
    assert!(!folder.open(&world).busy(OFF));
}

#[test]
fn on_a_full_disk_a_device_still_silent_is_what_the_panel_says() {
    let (folder, world) = (Folder::new("full-silent"), World::console());
    let audio = folder.open(&world);
    wait(audio.sync(ON));
    audio.unsaved.set(true);
    world.borrow_mut().refuse = true;
    fault::fail_after_bytes(0, fault::ENOSPC);
    wait(audio.sync(OFF));
    fault::clear();
    assert_eq!(audio.error(), Some(NOT_BACK));
}

#[test]
fn a_bug_at_any_step_is_said_and_leaves_no_silent_device() {
    // what is muted, the default devices, their lists and the two mutes
    for (step, wanted, text) in (0..5).flat_map(|n| [(n, ON, NOT_MUTED), (n, OFF, NOT_BACK)]) {
        let (folder, world) = (Folder::new("bug"), World::console());
        let audio = folder.open(&world);
        let muted = || {
            let mut world = world.borrow_mut();
            (
                *world.muted("card", "speaker"),
                *world.muted("mic", "internal"),
            )
        };
        if wanted == OFF {
            wait(audio.sync(ON));
        }
        world.borrow_mut().bug_in = Some(step);
        wait(audio.sync(wanted));
        world.borrow_mut().bug_in = None;
        assert_eq!(audio.error(), Some(text), "{step}");
        // the plugin goes on, or is killed now
        for audio in [&audio, &folder.open(&world)] {
            wait(audio.sync(wanted));
            assert_eq!(muted(), (wanted == ON, wanted == ON), "{step}");
            assert_eq!(audio.error(), None, "{step}");
        }
        wait(audio.sync(OFF));
        assert_eq!(muted(), (false, false), "{step}");
        assert!(!audio.busy(OFF), "{step}");
    }
}

/// Runs the plugin's loop beside `script`, on a clock that jumps to the next timer.
fn following(name: &str, world: &Shared, script: impl AsyncFnOnce(&Blackout<Shared>)) {
    let folder = Folder::new(name);
    let (audio, path) = (folder.open(world), folder.0.join("settings.json"));
    let blackout = Blackout::new(audio, path, "a".into(), String::new(), Path::new(""));
    blackout.state.borrow_mut().on = true;
    blackout
        .state
        .borrow_mut()
        .set_option("mute_sound", true)
        .unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap();
    runtime.block_on(async {
        tokio::select! {
            () = blackout.follow() => unreachable!(),
            () = script(&blackout) => {}
        }
    });
}
const SOON: Duration = Duration::from_millis(50);

#[test]
fn the_sound_follows_what_is_reported_of_the_screen() {
    let world = World::console();
    let muted = || *world.borrow_mut().muted("card", "speaker");
    following("follow", &world, async |blackout| {
        let Blackout { state, changed, .. } = blackout;
        tokio::time::sleep(SOON).await;
        assert!(!muted(), "nothing is reported yet");
        for (status, expected) in [("covered", true), ("failed", false), ("covered", true)] {
            state.borrow_mut().report(status).unwrap();
            changed.notify_one();
            tokio::time::sleep(SOON).await;
            assert_eq!(muted(), expected, "{status}");
        }
        // a black that ends without a word, as when Steam closed: seen at the next look
        state.borrow_mut().on = false;
        tokio::time::sleep(CHECK + SOON).await;
        assert!(!muted());
    });
}

#[test]
fn what_the_user_decided_holds_through_the_pin_screen_until_the_black_ends() {
    // turned back on under the black, or muted before it
    for theirs in [false, true] {
        let world = World::console();
        let muted = || *world.borrow_mut().muted("card", "speaker");
        *world.borrow_mut().muted("card", "speaker") = theirs;
        following("pin", &world, async |blackout| {
            let Blackout { state, changed, .. } = blackout;
            let report = async |status| {
                state.borrow_mut().report(status).unwrap();
                changed.notify_one();
                tokio::time::sleep(SOON).await;
            };
            report("covered").await;
            assert!(muted());
            *world.borrow_mut().muted("card", "speaker") = theirs;
            tokio::time::sleep(CHECK + SOON).await;
            // Steam's PIN screen; nothing of the plugin's is muted, so a silent PipeWire is no problem
            world.borrow_mut().prints = Some("Connection failure".into());
            report("off").await;
            assert_eq!(state.borrow().sound_error, None);
            world.borrow_mut().prints = None;
            assert_eq!(muted(), theirs, "at the PIN screen");
            report("covered").await;
            assert_eq!(muted(), theirs, "after it");
            // the black ends at the PIN screen: the next one starts afresh
            report("off").await;
            for on in [false, true] {
                *world.borrow_mut().muted("card", "speaker") = false;
                state.borrow_mut().on = on;
                report("off").await;
            }
            report("covered").await;
            assert!(muted(), "the next black");
        });
    }
}

#[test]
fn a_refused_mute_is_shown_and_tried_again_without_a_click() {
    let world = World::console();
    world.borrow_mut().refuse = true;
    following("retry", &world, async |blackout| {
        let Blackout { state, changed, .. } = blackout;
        state.borrow_mut().report("covered").unwrap();
        changed.notify_one();
        tokio::time::sleep(SOON).await;
        assert!(state.borrow().sound_error.is_some());
        world.borrow_mut().refuse = false;
        tokio::time::sleep(CHECK + SOON).await;
        assert!(*world.borrow_mut().muted("card", "speaker"));
        assert_eq!(state.borrow().sound_error, None);
    });
}

#[test]
fn the_loop_goes_on_after_a_bug() {
    let world = World::console();
    let muted = || *world.borrow_mut().muted("card", "speaker");
    following("loop-bug", &world, async |blackout| {
        let Blackout { state, changed, .. } = blackout;
        for (status, black) in [("covered", true), ("off", false)] {
            world.borrow_mut().bug_in = Some(3);
            state.borrow_mut().report(status).unwrap();
            changed.notify_one();
            tokio::time::sleep(SOON).await;
            assert!(state.borrow().sound_error.is_some(), "{status}");
            world.borrow_mut().bug_in = None;
            tokio::time::sleep(CHECK + SOON).await;
            assert_eq!((muted(), state.borrow().sound_error), (black, None));
        }
    });
}

/// Whatever the outside world prints, in the forms it may print it (BUGHUNT B3, B7, B8; TESTING section 2).
mod outside {
    use proptest::prelude::*;

    use super::*;

    fn config() -> ProptestConfig {
        // every case writes to the disk; no regression files in the repository
        ProptestConfig {
            cases: 24,
            failure_persistence: None,
            ..ProptestConfig::default()
        }
    }

    /// Any Unicode, with the characters that break JSON and paths over-represented.
    fn text() -> impl Strategy<Value = String> {
        let special = ['"', '\\', '\n', '/', ' ', '\0', '\u{e9}', '\u{1F50A}'];
        let one = prop_oneof![any::<char>(), proptest::sample::select(special.to_vec())];
        proptest::collection::vec(one, 0..6).prop_map(|c| c.into_iter().collect())
    }

    /// Entries that are not devices, as a damaged or foreign list may hold them.
    fn junk() -> impl Strategy<Value = (usize, Value)> {
        let value = prop_oneof![
            Just(json!(null)),
            any::<i64>().prop_map(|n| json!(n)),
            text().prop_map(|t| json!(t)),
            text().prop_map(|t| json!({"name": t})),
            text().prop_map(|t| json!({"name": t, "mute": "no", "kind": 5})),
            Just(json!([])),
        ];
        (0..8usize, value)
    }

    fn leak(text: String) -> &'static str {
        Box::leak(text.into_boxed_str())
    }

    /// A speaker and a microphone with these names and ports, both the default.
    fn console(sink: (String, String), source: (String, String)) -> Shared {
        let (sink, source) = (
            (leak(sink.0), leak(sink.1)),
            (leak(source.0), leak(source.1)),
        );
        Rc::new(RefCell::new(World {
            devices: vec![
                ("sink", sink.0, sink.1, vec![(sink.1, false)]),
                ("source", source.0, source.1, vec![(source.1, false)]),
            ],
            sink: sink.0,
            source: source.0,
            ..World::default()
        }))
    }

    fn pair() -> impl Strategy<Value = ((String, String), (String, String))> {
        ((text(), text()), (text(), text())).prop_filter("distinct real names", |(a, b)| {
            a.0 != b.0 && a.0 != NO_DEVICE && b.0 != NO_DEVICE
        })
    }

    fn both(world: &Shared, sink: &str, source: &str) -> (bool, bool) {
        let mut world = world.borrow_mut();
        let port = |w: &World, name: &str| w.devices.iter().find(|d| d.1 == name).unwrap().2;
        let (sink_port, source_port) = (port(&world, sink), port(&world, source));
        (
            *world.muted(sink, sink_port),
            *world.muted(source, source_port),
        )
    }

    proptest! {
        #![proptest_config(config())]

        #[test]
        fn nothing_it_prints_or_leaves_in_the_file_ends_the_backend(
            list in proptest::collection::vec(any::<u8>(), 0..64),
            info in proptest::collection::vec(any::<u8>(), 0..64),
            file in proptest::collection::vec(any::<u8>(), 0..96),
        ) {
            let (folder, world) = (Folder::new("bytes"), World::console());
            std::fs::write(folder.0.join("muted.json"), &file).unwrap();
            let audio = folder.open(&world);
            let _ = audio.busy(OFF);
            world.borrow_mut().prints = Some(String::from_utf8_lossy(&list).into_owned());
            world.borrow_mut().info = Some(String::from_utf8_lossy(&info).into_owned());
            wait(audio.sync(ON));
            wait(audio.sync(OFF));
        }

        #[test]
        fn a_bad_entry_among_good_ones_costs_no_good_one(
            (sink, source) in pair(),
            junk in proptest::collection::vec(junk(), 0..4),
            in_file in proptest::collection::vec(junk(), 0..4),
        ) {
            let (folder, world) = (Folder::new("junk"), console(sink.clone(), source.clone()));
            world.borrow_mut().junk = junk;
            let audio = folder.open(&world);
            wait(audio.sync(ON));
            prop_assert_eq!(both(&world, &sink.0, &source.0), (true, true));
            // killed: the next start reads a file with bad entries between the good ones
            let path = folder.0.join("muted.json");
            let mut saved = dk::json::parse(&std::fs::read(&path).unwrap(), None).unwrap();
            for (at, bad) in in_file {
                let devices = saved["devices"].as_array_mut().unwrap();
                devices.insert(at.min(devices.len()), bad);
            }
            std::fs::write(&path, saved.to_string()).unwrap();
            drop(audio);
            let audio = folder.open(&world);
            wait(audio.sync(OFF));
            prop_assert_eq!(both(&world, &sink.0, &source.0), (false, false));
            prop_assert!(!audio.busy(OFF));
        }

        #[test]
        fn any_names_and_ports_come_back_unchanged_after_a_restart(
            (sink, source) in pair(),
        ) {
            let (folder, world) = (Folder::new("round"), console(sink.clone(), source.clone()));
            wait(folder.open(&world).sync(ON));
            prop_assert_eq!(both(&world, &sink.0, &source.0), (true, true));
            // write, read, write again: the second start gives back what the first muted
            let audio = folder.open(&world);
            prop_assert!(audio.busy(OFF));
            wait(audio.sync(OFF));
            prop_assert_eq!(both(&world, &sink.0, &source.0), (false, false));
            prop_assert!(!audio.busy(OFF));
        }
    }
}
