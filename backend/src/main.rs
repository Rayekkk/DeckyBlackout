// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! Decky Blackout's backend. It remembers what the user wants (`on` and the options) in settings.json; the panel's side
//! (src/blackout.ts) draws the black, because only it reaches Steam's UI, and reports what is really on the screen.
//! The two are kept apart: `on` is the wish, `screen` the effect.

mod audio;
mod service;
mod state;

use std::rc::Rc;

use dk::json;
use dk::plugin::Plugin;
use dk::rpc::{Boundary, Ready, TypedMethods, on};

use audio::{Audio, GUARD, Guard, Pactl, System};
use service::Blackout;

/// Changes at every start of the console, not when only Steam or Decky restarts.
const BOOT_ID: &str = "/proc/sys/kernel/random/boot_id";

fn plugin<P: Pactl + 'static>(blackout: Rc<Blackout<P>>, ready: Ready) -> Plugin {
    let known = blackout.clone();
    let rpc = Boundary::new(Some(ready.clone())).state(move || {
        let state = known.public();
        async move { Ok(state) }
    });
    let (boot, end) = (blackout.clone(), blackout.clone());
    Plugin::new()
        .rpc(
            &rpc,
            "get_state",
            &[],
            &[],
            on(&blackout, Blackout::get_state),
        )
        .rpc(
            &rpc,
            "set_on",
            &["on"],
            &[("auto", json!(false))],
            on(&blackout, Blackout::set_on),
        )
        .rpc(
            &rpc,
            "set_strength",
            &["percent"],
            &[],
            on(&blackout, Blackout::set_strength),
        )
        .rpc(
            &rpc,
            "set_auto_minutes",
            &["minutes"],
            &[],
            on(&blackout, Blackout::set_auto_minutes),
        )
        .rpc(
            &rpc,
            "set_option",
            &["name", "on"],
            &[],
            on(&blackout, Blackout::set_option),
        )
        .rpc(
            &rpc,
            "report_screen",
            &["status"],
            &[],
            on(&blackout, Blackout::report_screen),
        )
        .rpc(
            &rpc,
            "updates_check",
            &[],
            &[("channel", json!("stable"))],
            on(&blackout, Blackout::updates_check),
        )
        .rpc(
            &rpc,
            "updates_download",
            &["version"],
            &[("channel", json!("stable"))],
            on(&blackout, Blackout::updates_download),
        )
        .on_main(move || async move {
            boot.start();
            ready.set();
            boot.follow().await;
        })
        .on_unload(move || async move { end.stop().await })
}

fn main() {
    dk::plugin::relay_if_asked(); // first: under Decky Loader main runs twice
    let folders = (dk::plugin::settings_dir(), dk::plugin::runtime_dir());
    let (Some(settings), Some(data)) = folders else {
        eprintln!(
            "Decky Blackout cannot start: Decky did not say where the settings and data folders are"
        );
        std::process::exit(1);
    };
    let muted = data.join("muted.json");
    if std::env::args().nth(1).as_deref() == Some(GUARD) {
        return Guard::serve(muted);
    }
    let boot = std::fs::read_to_string(BOOT_ID).unwrap_or_default();
    let version = dk::plugin_version(
        &dk::plugin::plugin_dir().unwrap_or_default(),
        env!("CARGO_PKG_VERSION"),
    );
    let home = dk::plugin::user_home().unwrap_or_default();
    let blackout = Blackout::new(
        Audio::open(System, muted),
        settings.join("settings.json"),
        boot.trim().to_owned(),
        version,
        &home,
    );
    plugin(Rc::new(blackout), Ready::new()).run()
}

#[cfg(all(test, unix))]
mod process_tests;
#[cfg(test)]
mod tests;
