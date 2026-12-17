// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

use std::rc::Rc;

use dk::fs::fault;

use super::*;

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
    changes: usize,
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
        Ok(match args {
            ["-f", "json", "info"] => {
                json!({"default_sink_name": world.sink, "default_source_name": world.source})
                    .to_string()
            }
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
                        list.push(json!({"name": name, "mute": muted, "active_port": port}));
                    }
                }
                Value::from(list).to_string()
            }
            [command, name, on] => {
                assert!(["set-sink-mute", "set-source-mute"].contains(command));
                if world.refuse {
                    return Err(Error::new("CalledProcessError", "refused"));
                }
                world.changes += 1;
                let device = world.devices.iter().find(|d| d.1 == *name);
                let port = device
                    .ok_or_else(|| Error::new("CalledProcessError", "No such entity"))?
                    .2;
                *world.muted(name, port) = *on == "1";
                String::new()
            }
            _ => panic!("pactl {args:?}"),
        })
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
    assert!(audio.error().is_some());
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
