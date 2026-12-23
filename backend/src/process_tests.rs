// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! The whole backend as a process of its own, as Decky runs it, with a `pactl` that keeps the mutes in two files.
//! The process is this test program again, started at one of the ignored tests at the end.

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use dk::Value;
use dk::fs::{Json, write_json};

use super::*;
use crate::audio::Events;

const PACTL: &str = r#"#!/bin/sh
cd "$(dirname "$0")" || exit 1
case "$*" in
  "-f json info") echo "$HOME $LC_ALL" > env; echo '{"default_sink_name": "card", "default_source_name": "mic"}' ;;
  "-f json list sinks") echo "[{\"name\": \"card\", \"mute\": $(cat sink), \"active_port\": null}]" ;;
  "-f json list sources") echo "[{\"name\": \"mic\", \"mute\": $(cat source), \"active_port\": null}]" ;;
  set-*) [ ! -e refuse ] || exit 1 ;;
esac
case "$*" in
  -f*) ;;
  "set-sink-mute card 1") echo true > sink ;;
  "set-sink-mute card 0") echo false > sink ;;
  subscribe) [ ! -e quiet ] || exec sleep 60; while echo "Event 'change' on sink #1"; do sleep 0.1; done ;;
  *) exit 1 ;;
esac
"#;

struct Console(PathBuf);
impl Console {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("blackout-run-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        for part in ["bin", "settings", "data", "cwd"] {
            std::fs::create_dir_all(folder.join(part)).unwrap();
        }
        let console = Self(folder);
        console.program("pactl", PACTL);
        console.program("systemctl", "#!/bin/sh\necho running\n");
        std::fs::write(console.0.join("bin/sink"), "false").unwrap();
        std::fs::write(console.0.join("bin/source"), "false").unwrap();
        console
    }
    fn program(&self, name: &str, script: &str) {
        let path = self.0.join("bin").join(name);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    fn muted(&self) -> bool {
        std::fs::read_to_string(self.0.join("bin/sink"))
            .unwrap()
            .trim()
            == "true"
    }
    /// Waits for what another process does.
    fn until(&self, what: &str, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            // less than CHECK: what is told must not wait for the next look
            assert!(start.elapsed() < Duration::from_secs(4), "{what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    fn command(&self, test: &str) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        let path = std::env::var("PATH").unwrap_or_default();
        command
            .args(["--exact", &format!("process_tests::{test}"), "--ignored"])
            .current_dir(self.0.join("cwd"))
            .env("PATH", format!("{}:{path}", self.0.join("bin").display()))
            .env("DECKY_PLUGIN_SETTINGS_DIR", self.0.join("settings"))
            .env("DECKY_PLUGIN_RUNTIME_DIR", self.0.join("data"))
            .env("DECKY_USER_HOME", &self.0)
            .env("HOME", self.0.join("not-the-users-home"))
            .env("LC_ALL", "inherited")
            .env("DRL_PLUGIN_SOCKET", self.0.join("socket"))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }
    fn start(&self) -> Backend {
        let child = self.command("as_backend").spawn().unwrap();
        let socket = self.0.join("socket");
        let start = Instant::now();
        // the first connection is the loader's: kept for the calls
        let stream = loop {
            match UnixStream::connect(&socket) {
                Ok(stream) => break stream,
                Err(e) => assert!(start.elapsed() < Duration::from_secs(10), "{e}"),
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let lines = BufReader::new(stream.try_clone().unwrap());
        Backend {
            child,
            stream,
            lines,
            changed: 0,
        }
    }
}
impl Drop for Console {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Backend {
    child: Child,
    stream: UnixStream,
    lines: BufReader<UnixStream>,
    /// The `changed` events that came in between the answers so far.
    changed: usize,
}
impl Backend {
    fn send(&mut self, mut message: Value) -> Value {
        message["id"] = json!(7);
        writeln!(self.stream, "{message}").unwrap();
        loop {
            let mut line = String::new();
            assert!(
                self.lines.read_line(&mut line).unwrap() > 0,
                "the backend ended"
            );
            let answer = dk::json::parse(line.as_bytes(), None).unwrap();
            if answer["id"] == 7 {
                assert_eq!(answer["success"], true, "{answer}");
                return answer["res"].clone();
            }
            self.changed += usize::from(answer["event"] == "changed");
        }
    }
    fn call(&mut self, method: &str, args: Value) -> Value {
        let answer = self.send(json!({"method": method, "args": args}));
        assert_eq!(answer["ok"], true, "{method}: {answer}");
        answer["state"].clone()
    }
}
impl Drop for Backend {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Black and muted, as the panel does it.
fn black(console: &Console) -> Backend {
    let mut backend = console.start();
    backend.call("set_on", json!([true]));
    backend.call("report_screen", json!(["covered"]));
    assert!(!console.muted());
    backend.call("set_option", json!(["mute_sound", true]));
    console.until("not muted", || console.muted());
    backend
}

#[test]
fn removing_the_plugin_gives_the_sound_back_and_keeps_it() {
    let console = Console::new("unload");
    let mut backend = black(&console);
    backend.send(json!({"lifecycle": "unload"}));
    assert!(!console.muted());
    // a late report of the screen must not mute it again while the plugin ends
    backend.call("report_screen", json!(["covered"]));
    std::thread::sleep(Duration::from_millis(500));
    assert!(!console.muted());
}

#[test]
fn pactl_runs_in_the_users_session_with_a_plain_locale() {
    let console = Console::new("env");
    let _backend = black(&console);
    let env = std::fs::read_to_string(console.0.join("bin/env")).unwrap();
    let (home, locale) = env.trim().split_once(' ').unwrap();
    // the session's HOME is the user's own, not the one this process inherited; without it pactl misses PipeWire
    assert_ne!(Path::new(home), console.0.join("not-the-users-home"));
    assert_eq!(locale, "C.UTF-8");
}

#[test]
fn after_a_kill_the_next_start_gives_the_sound_back_and_remembers_the_black() {
    let console = Console::new("restart");
    let backend = black(&console);
    let dead = backend.child.id().to_string();
    drop(backend);
    assert!(console.muted());
    let files = || {
        std::fs::read_dir(console.0.join("settings"))
            .unwrap()
            .count()
    };
    let before = files();
    dk::fs::fault::kill_at_step(3);
    let _ = write_json(
        &console.0.join("settings/settings.json"),
        &json!({}),
        &Json::default(),
    );
    dk::fs::fault::clear();
    // what a killed save leaves carries the number of its process
    for file in std::fs::read_dir(console.0.join("settings")).unwrap() {
        let file = file.unwrap().path();
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let name = name.replace(&std::process::id().to_string(), &dead);
        std::fs::rename(&file, file.with_file_name(name)).unwrap();
    }
    assert!(files() > before, "the killed save left nothing");
    let mut backend = console.start();
    let state = backend.call("get_state", json!([]));
    assert_eq!(
        (&state["on"], &state["mute_sound"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(state["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(state["home"], json!(console.0.to_string_lossy()));
    assert_eq!(files(), before);
    // Steam has not drawn it yet
    assert_eq!(state["screen"], "unknown");
    console.until("still muted", || !console.muted());
    backend.call("report_screen", json!(["covered"]));
    console.until("not muted again", || console.muted());
}

#[test]
fn a_mute_that_pactl_refuses_is_said_until_it_works() {
    let console = Console::new("refuse");
    let refuse = console.0.join("bin/refuse");
    std::fs::write(&refuse, "").unwrap();
    let mut backend = console.start();
    backend.call("set_option", json!(["mute_sound", true]));
    backend.call("set_on", json!([true]));
    backend.call("report_screen", json!(["covered"]));
    let backend = RefCell::new(backend);
    let error = || backend.borrow_mut().call("get_state", json!([]))["sound_error"].clone();
    // the panel hears about the error, and its end, only from `changed`: once each, none while it stays
    let events = || {
        std::thread::sleep(Duration::from_millis(1500));
        error();
        backend.borrow().changed
    };
    let settings = backend.borrow().changed;
    console.until("no error", || error().is_string());
    assert!(!console.muted());
    assert_eq!(events(), settings + 1, "error told");
    std::fs::remove_file(&refuse).unwrap();
    console.until("still an error", || error().is_null());
    assert!(console.muted());
    assert_eq!(events(), settings + 2, "end told");
}

#[test]
fn the_guard_gives_the_sound_back_when_the_backend_is_gone() {
    let console = Console::new("guard");
    std::fs::write(console.0.join("bin/sink"), "true").unwrap();
    let named = json!({"devices": [{"kind": "sink", "name": "card", "port": ""}]});
    std::fs::write(console.0.join("data/muted.json"), named.to_string()).unwrap();
    let mut guard = console.command("as_guard").spawn().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(console.muted() && guard.try_wait().unwrap().is_none());
    drop(guard.stdin.take());
    assert!(guard.wait().unwrap().success());
    assert!(!console.muted());
}

#[test]
fn the_watch_and_the_guard_stay_as_long_as_the_mute() {
    let console = Console::new("helpers");
    // no events, so nothing makes the backend start them again
    std::fs::write(console.0.join("bin/quiet"), "").unwrap();
    let backend = RefCell::new(black(&console));
    // the guard ends at once here (the test program does not know its argument), but ps lists it until it is dropped
    let helpers = || {
        let mut backend = backend.borrow_mut();
        // an idle backend clears a killed process from the list only when something wakes it
        backend.call("get_state", json!([]));
        let ps = Command::new("ps")
            .args(["-o", "pid=", "--ppid", &backend.child.id().to_string()])
            .output()
            .unwrap();
        String::from_utf8(ps.stdout).unwrap().lines().count()
    };
    // long enough for the pactl that muted to end, and shorter than CHECK
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(helpers(), 2);
    backend.borrow_mut().call("set_on", json!([false]));
    console.until("still there", || helpers() == 0);
    assert!(!console.muted());
}

#[test]
fn only_a_shutdown_keeps_the_list_for_the_next_start() {
    for (systemctl, kept) in [
        (
            "[ \"$*\" = is-system-running ] && echo stopping; exit 1",
            true,
        ),
        ("echo degraded; exit 1", false),
        ("exit 1", false),
        ("exec sleep 30", false),
    ] {
        for by_guard in [false, true] {
            let console = Console::new("shutdown");
            console.program("systemctl", &format!("#!/bin/sh\n{systemctl}\n"));
            let mut backend = black(&console);
            if by_guard {
                drop(backend);
                let mut guard = console.command("as_guard").spawn().unwrap();
                drop(guard.stdin.take());
                assert!(guard.wait().unwrap().success());
            } else {
                backend.send(json!({"lifecycle": "unload"}));
                drop(backend);
            }
            assert!(!console.muted(), "{systemctl}");
            // PipeWire has the device muted again: WirePlumber's late save, or the user after an ordinary stop
            std::fs::write(console.0.join("bin/sink"), "true").unwrap();
            console.program("systemctl", "#!/bin/sh\necho running\n");
            let _backend = console.start();
            if kept {
                console.until("still muted", || !console.muted());
            } else {
                std::thread::sleep(Duration::from_millis(500));
                assert!(console.muted(), "{systemctl}");
            }
        }
    }
}

#[test]
fn without_its_folders_the_backend_ends_and_writes_nothing() {
    for missing in ["DECKY_PLUGIN_SETTINGS_DIR", "DECKY_PLUGIN_RUNTIME_DIR"] {
        let console = Console::new("folders");
        let mut command = console.command("as_backend");
        let mut child = command.env_remove(missing).spawn().unwrap();
        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break Some(status);
            }
            if start.elapsed() > Duration::from_secs(5) {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(status.and_then(|s| s.code()), Some(1), "{missing}");
        let written = std::fs::read_dir(console.0.join("cwd")).unwrap().count();
        assert_eq!(written, 0, "{missing}");
    }
}

#[test]
fn only_a_device_wakes_the_watch_and_the_end_of_pactl_is_seen() {
    let console = Console::new("events");
    // the clients are what our own pactl calls make; sink inputs are the programs'
    std::fs::write(
        console.0.join("bin/pactl"),
        "#!/bin/sh\necho \"Event 'new' on client #1\"\necho \"Event 'change' on sink-input #2\"\necho \"Event 'change' on sink #3\"\n",
    )
    .unwrap();
    let status = console.command("as_events").status().unwrap();
    assert!(status.success());
}

#[test]
#[ignore = "the backend's process, started by the tests above"]
fn as_backend() {
    main();
}

#[test]
#[ignore = "the guard's process, started by the tests above"]
fn as_guard() {
    Guard::serve(dk::plugin::runtime_dir().unwrap().join("muted.json"));
}

#[test]
#[ignore = "the watch's process, started by the tests above"]
fn as_events() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut events = Events::start().unwrap();
        // bounded: a watch that never ends would answer true for ever
        let mut woke = 0;
        while woke < 10 && events.next().await {
            woke += 1;
        }
        assert_eq!(woke, 1);
    });
}
