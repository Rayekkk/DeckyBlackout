// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! The real backend program, killed while it mutes: the guard it started on its own gives the sound back at once.
//! (In the unit tests the program is libtest, which does not know the guard's argument, so only here can it be seen.)
#![cfg(unix)]

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::time::{Duration, Instant};

const PACTL: &str = r#"#!/bin/sh
cd "$(dirname "$0")" || exit 1
case "$*" in
  "-f json info") echo '{"default_sink_name": "card", "default_source_name": "mic"}' ;;
  "-f json list sinks") echo "[{\"name\": \"card\", \"mute\": $(cat sink), \"active_port\": null}]" ;;
  "-f json list sources") echo '[]' ;;
  "set-sink-mute card 1") echo true > sink ;;
  "set-sink-mute card 0") echo false > sink ;;
  subscribe) while echo "Event 'change' on sink #1"; do sleep 0.1; done ;;
  *) exit 1 ;;
esac
"#;

#[test]
fn a_killed_backend_does_not_leave_the_sound_muted() {
    let folder = std::env::temp_dir().join(format!("blackout-guard-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    for part in ["bin", "settings", "data"] {
        std::fs::create_dir_all(folder.join(part)).unwrap();
    }
    let pactl = folder.join("bin/pactl");
    std::fs::write(&pactl, PACTL).unwrap();
    std::fs::set_permissions(&pactl, std::fs::Permissions::from_mode(0o755)).unwrap();
    let sink = folder.join("bin/sink");
    std::fs::write(&sink, "false").unwrap();
    let muted = || std::fs::read_to_string(&sink).unwrap().trim() == "true";
    let until = |what: &str, done: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(5), "{what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };

    let path = std::env::var("PATH").unwrap_or_default();
    // not CARGO_BIN_EXE_backend: built on Windows and run in WSL, that is a Windows path
    let test = std::env::current_exe().unwrap();
    let program = test.parent().unwrap().with_file_name("backend");
    let mut backend = Command::new(program)
        .env("PATH", format!("{}:{path}", folder.join("bin").display()))
        .env("DECKY_PLUGIN_SETTINGS_DIR", folder.join("settings"))
        .env("DECKY_PLUGIN_RUNTIME_DIR", folder.join("data"))
        .env("DECKY_USER_HOME", &folder)
        .env("DRL_PLUGIN_SOCKET", folder.join("socket"))
        .spawn()
        .unwrap();
    let socket = folder.join("socket");
    let stream = std::cell::RefCell::new(None);
    until("no socket", &|| {
        *stream.borrow_mut() = UnixStream::connect(&socket).ok();
        stream.borrow().is_some()
    });
    let mut stream = stream.into_inner().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut lines = BufReader::new(stream.try_clone().unwrap());
    for (id, call) in [
        (1, r#""method":"set_on","args":[true]"#),
        (2, r#""method":"report_screen","args":["covered"]"#),
        (3, r#""method":"set_option","args":["mute_sound",true]"#),
    ] {
        writeln!(stream, "{{\"id\":{id},{call}}}").unwrap();
        loop {
            let mut line = String::new();
            assert!(lines.read_line(&mut line).unwrap() > 0, "backend ended");
            if line.replace(' ', "").contains(&format!("\"id\":{id}")) {
                break;
            }
        }
    }
    until("not muted", &|| muted());

    backend.kill().unwrap();
    backend.wait().unwrap();
    until("still muted", &|| !muted());
    let _ = std::fs::remove_dir_all(&folder);
}
