# Decky Blackout guide

Everything that does not fit in the [README](../README.md). New here? Start with [Installation](../README.md#installation) and [Quick start](../README.md#quick-start).

**Use it:** [Every option](#using-decky-blackout) · [Troubleshooting](#troubleshooting) · [Updates](#updates)<br>
**Go deeper:** [What was tested](#what-was-tested) · [How it works](#how-it-works) · [Development](#development) · [Credits](#credits)

## Using Decky Blackout

Everything is in one panel in the Quick Access Menu.

<p align="center"><img src="screenshots/panel.png" alt="The top of the panel: the black screen, its strength, and the automatic black set to 10 minutes" width="340"> <img src="screenshots/options.png" alt="The rest of the panel: muting under the black, behavior and About" width="340"></p>

### Screen

- **Black screen** covers everything Steam shows, also a running game. The game is not paused, and its sound goes on. The switch acts at once. The line under it says what is on the screen now and how to turn the black off.
- **Strength** is how much of the picture is taken away, from 20% to 100%. 100% is fully black; less only darkens the picture, and a game less than Steam's own screens: at 60%, white (255) becomes 170 in a game and 102 in Steam. Touch and buttons are blocked at any strength, unless [**Keep controls active**](#behavior) is on.

The Quick Access Menu and Steam's menu open above the black, so there is always a way to turn it off. The black comes back after Steam or Decky restarts. One that turned on by itself comes back only when Steam alone restarts.

When Steam asks for its PIN, the black goes away within a second, because nothing opens above that screen. It comes back after the PIN, unless it turned on by itself or waking the console up [turned it off](#turn-off).

A game under the black still uses the battery and the graphics chip.

### Automatic

- **Turn on when not used** turns the screen black when nothing has been pressed or touched for a while. It is off by default, and it only works while no game runs. The time starts again when a game ends and when the console wakes up.
- **After** is that time, from 1 to 60 minutes. It is 5 minutes by default.

Any button or touch but a swipe turns this black off, whatever the switches below say. So do starting a game and waking the console up. What you press or touch does nothing else, except that the Steam and Quick Access buttons also open their menus. With a mouse, click: moving it or typing on a keyboard does not turn the black off.

Two things to know: a video you watch in Steam without touching the console is covered too, and moving only the right stick does not count as using the console, because Steam does not report it.

### Turn off

- **With any button**: any button but Steam and Quick Access turns the black off when you let it go, and neither the game nor Steam gets the press. Those two open their menus as usual, and the black stays.
- **With a touch**: a touch of the black, short or long, turns it off when you lift the last finger, and neither the game nor Steam gets it. A click with a mouse counts too. A swipe does not count, nor does the tap that closes the Quick Access Menu or Steam's menu, or one right after a menu closed.
- **When the console wakes up**: after sleep the screen is back to normal. Turn it off to keep a black you turned on yourself.

**With any button** is off by default, the other two are on. **Black screen** in the panel always works.

### Sound

- **Mute sound** and **Mute microphone** mute the current output and input while the screen is black. Both are off by default.

What was muted before stays muted. If you turn the sound back on under the black, for example with the volume buttons, it stays on until the black ends, also after the PIN screen. Only a restart of Decky under the black mutes it again. When you switch to another output under the black, for example to headphones, that one is muted too, and each gets its sound back.

### Behavior

- **Keep controls active**: touch and buttons still reach the game or Steam under a black you turned on yourself. One that [turned on by itself](#automatic) always blocks them, because any press turns it off. Without this option they are blocked, also when the picture is only darker, so nothing is pressed by accident. It does not work together with **With any button** or **With a touch**, because the same press cannot play the game and turn the black off.
- **Return after a console restart**: the black also comes back after the whole console restarts. It is off by default, because a black screen after switching the console on looks like a fault.

### About

The last row of the panel: the version, the license, Rayek's store and [updates](#updates).

**Use Rayek's store** sets Decky's store channel to Rayek's store (`https://decky.rayek.workers.dev`) after you confirm. While it is selected, plugins from the official store get no update offers. To go back, set **Store channel** to **Default** in **Decky Settings → General**.

## Troubleshooting

| What you see | What to do |
|---|---|
| The screen stays black | Press the Quick Access button and turn **Black screen** off |
| "The screen is not covered" | Steam's main window was not found. Restart Steam and try again |
| "The game is not covered" · "Steam is not showing the black over the game right now." | The black returns over the game by itself when Steam shows it again |
| "The game is not covered" · "This version of Steam offers no way to draw over a game." | A Steam update changed what the plugin uses. Only Steam's own screens are covered. Look for a newer version of the plugin |
| "Does not turn on by itself" | This version of Steam does not report when the console is used. Turn the black on yourself |
| The screen turned black during a video | Raise **After**, or turn off **Turn on when not used** |
| **Keep controls active** is greyed out | Turn off **With any button** and **With a touch** first |
| "Sound problem" · "The list of muted devices could not be saved. …" | Make free space on the disk. Until the list is saved, nothing new is muted. What is already muted gets its sound back when the black ends |
| "Sound problem" with another text | PipeWire did not answer. The plugin tries again every few seconds |
| "The change could not be saved: …" | Make free space and try again. **Black screen** works until the next restart, the other options go back |
| "Settings could not be read. The existing file was kept." | Your user may not read `~/homebrew/settings/DeckyBlackout/settings.json`. Make it readable again and restart Decky. Until then the panel shows the defaults and saves nothing, but **Black screen** works |
| "The plugin's backend is not answering." or "Settings unavailable" | Restart Decky. **Black screen** works meanwhile, the other options do not. With the black off, **Updates** is in the panel or in **About**. If the check fails there too, install the newest ZIP through Decky, as in [Installation](../README.md#from-a-zip-file) |

**Reporting a problem:** [open an issue](https://github.com/Rayekkk/DeckyBlackout/issues) with your device, SteamOS version, plugin version and the newest file from `~/homebrew/logs/DeckyBlackout/`.

## Updates

The plugin asks GitHub for a newer release when it starts and then once a day. You can turn **Check automatically** off in **About**. This is the only thing it uses the network for.

When there is a newer release, a row at the top of the panel opens **About**. **Hide update banner** in **About** removes that row; updates still show in **About** and in Decky's plugin list. **Update to &lt;version&gt;** saves its ZIP to your Downloads folder, checks it against the size and SHA-256 GitHub states, and opens Decky's install window. Confirm it to update. Your settings stay.

Opening **About** turns the black off: its lists and questions and Decky's install window would open under it, like every window of Steam and Decky.

**Update channel** in **About** says which versions are offered: **Stable**, the default, only full releases; **Beta** also test versions such as `1.1.0-pre.1` before their full release. Back on **Stable** you keep the installed version until a newer full release is out.

## What was tested

On a Legion Go 2 with Decky 4.0.0. Buttons, sticks, touch, the mouse, the keyboard and the extra sound devices were virtual ones, made by software, unless stated otherwise.

On SteamOS 3.9.10:

- Marvel's Spider-Man Remastered with an HDR picture, Hades and Portal 2: the black is 0, 0, 0 in every pixel of a screenshot of all layers. Button presses under the black did not reach the game, the ones after it did. In Hades the same with a keyboard.
- **Keep controls active** in the same three games: a press reaches the game and the black stays.
- In Steam: moving the mouse and typing leave the automatic black on, a click and any button turn it off, and nothing under it is pressed. Both the mouse and the keyboard start the time of **After** again.
- **With a touch**, in Steam and over Hades: a tap, a touch of up to 3 seconds and two fingers turn the black off when the last finger is lifted, a swipe does not. Neither the game nor Steam got any of it. A tap beside an open menu closes the menu, and the black stays.
- By hand, with music playing, **With any button**, **With a touch** and **Mute sound** on: a built-in button and a touch of the screen each brought the picture and the sound back, a swipe did not.
- Desktop Mode and back with the black on: the black came back about 4 seconds after Steam's screen did. In Desktop Mode nothing is black, and the muted sound came back after about 30 seconds.
- The black came back after Steam and Decky restarted. With the backend stopped, it still turned on and off.
- Muting, with virtual outputs and a virtual microphone: switching to another output, an output that disappears and returns, what was muted before, and the backend killed. The sound was back every time.
- PipeWire restarting under the black, five times: the output stayed muted and got its sound back later.
- Sleep and waking up, in Steam and with Hades running, 20 seconds each: with **When the console wakes up** off, the black and the muting stayed; with it on, the black was gone and the sound back 0.1 s after waking up.
- Two real console restarts under the black with the output muted: the sound was back after each. The black returned only with **Return after a console restart**.
- Nothing pressed for a minute, with the black and without it: the backend used no measurable processor time and 8 MB of memory.
- The check for updates on both channels. There was no release yet to download.

On SteamOS 3.9.8, not repeated since:

- Hollow Knight: 40 exits with button presses, none reached the game. A game started under the black is covered too.
- The automatic black goes away with touch, the left stick and the Quick Access button. In a game nothing happened in 140 seconds without input.
- Muting while the output changes to the headphone port and back.

On an Odin 3 (ARM) with Armada 20261224 and Decky Loader 4.0.0:

- In Steam and over Hollow Knight: a screenshot of all layers over the game was fully black, and 60% in Steam only darkened the picture.
- Muting on a virtual output, and the sound back after the black. Decky restarted with the black off.
- Not checked there: turning the black off with buttons or a touch, sleep, and the black coming back after a restart.

Not checked: other handhelds, the light of the panel itself, the built-in sticks, PipeWire restarting within a second after the muting, a real mouse and keyboard, real headphones, HDMI and Bluetooth sound, Remote Play, the PIN screen after real sleep, and the update from a real release.

## How it works

The black is an element in the main window of Steam's interface. To get it above a game, the plugin asks Steam to show that window over the game, the same way Steam does it for its own menus. None of this is an official interface, so a Steam update may take it away. The plugin checks every second what Steam really shows, and the panel says when a game is not covered.

Without **Keep controls active** Steam takes the controls while the black is on, so the game gets neither touch nor buttons. They go back to the game when the black goes.

Muting uses `pactl`. The plugin writes down each device before it mutes it, and unmutes only what is on that list. A second process waits while something is muted: if the backend ends without cleaning up, it turns the sound back on. If that process is gone too, the next start of the plugin does it. When the console shuts down under the black, PipeWire may not save that the sound is back, so the next start checks those devices again.

The backend is a program in Rust that runs as your user. It keeps the settings and mutes the sound. The plugin does not touch the display's power or brightness.

## Development

Requires Node.js 24, Rust through rustup (the toolchain and both musl targets are pinned in `backend/rust-toolchain.toml`) and Python 3.14.

```bash
npm ci --ignore-scripts --no-audit --no-fund
npm run typecheck      # frontend types
npm run test:frontend  # panel tests against a stand-in for Steam
npm run test:backend   # the panel calls only methods the backend has
npm run test:rust      # backend: format, clippy, tests, cargo deny
npm run build          # compile the frontend and the backend for x86_64 and aarch64
npm run package        # create artifacts/DeckyBlackout-<version>.zip and its .sha256
npm run check          # all of the above
```

Install the result through Decky's **Install Plugin from ZIP**. Steam and PipeWire are stand-ins in the tests, so a change to the black or the sound still needs a check on a handheld.

The code shared with my other Decky plugins comes from [DeckyKit-RS](https://github.com/Rayekkk/DeckyKit-RS) at one tag, named in `package.json`, `backend/Cargo.toml` and `.github/workflows/`.

## Credits

- [Decky Loader](https://decky.xyz) and [@decky/ui](https://github.com/SteamDeckHomebrew/decky-frontend-lib) - the plugin loader and the interface library

Component licenses are listed in [NOTICE](../NOTICE).
