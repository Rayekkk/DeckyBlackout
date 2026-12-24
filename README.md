<p><img src="docs/banner.png" alt="Decky Blackout: Black OLED screen while the console runs" width="100%"></p>

<div align="center">

[![Release](https://img.shields.io/github/v/release/Rayekkk/DeckyBlackout?label=release&style=flat-square&logoColor=white&logo=github&color=C2410C)](https://github.com/Rayekkk/DeckyBlackout/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/Rayekkk/DeckyBlackout/total?label=downloads&style=flat-square&logoColor=white&color=15803D&logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCIgZmlsbD0iI2ZmZiI%2BPHBhdGggZD0iTTkgMmg2djhoNWwtOCA4LTgtOGg1ek0zIDIwaDE4djJIM3oiLz48L3N2Zz4%3D)](https://github.com/Rayekkk/DeckyBlackout/releases)
[![Last commit](https://img.shields.io/github/last-commit/Rayekkk/DeckyBlackout?label=last%20commit&style=flat-square&logoColor=white&logo=git&color=0969DA)](https://github.com/Rayekkk/DeckyBlackout/commits/main)
[![License](https://img.shields.io/github/license/Rayekkk/DeckyBlackout?label=license&style=flat-square&logoColor=white&logo=opensourceinitiative&color=9A6700)](LICENSE)<br>
[![Tested on](https://img.shields.io/badge/tested_on-Legion_Go_2_%7C_Odin_3-6E40C9?style=flat-square&logoColor=white)](#requirements)
[![SteamOS 3.9.10](https://img.shields.io/badge/SteamOS-3.9.10-0E7490?style=flat-square&logoColor=white&logo=steam)](#requirements)

**A black screen on demand for handhelds with an OLED display, on SteamOS.** One switch in the Quick Access Menu covers everything, also a running game. Downloads, the game and its sound keep going under it.

[Features](#features) · [Requirements](#requirements) · [Installation](#installation) · [Quick start](#quick-start) · [Common problems](#common-problems) · [Documentation](#documentation)

</div>

<table align="center">
<tr>
<td align="center" width="50%"><a href="docs/screenshots/panel.png"><img src="docs/screenshots/panel.png" alt="The top of the panel: the black screen, its strength, and the automatic black set to 10 minutes" width="340"></a><br><a href="docs/GUIDE.md#screen">Black screen</a></td>
<td align="center" width="50%"><a href="docs/screenshots/options.png"><img src="docs/screenshots/options.png" alt="The rest of the panel: muting under the black, behavior and About" width="340"></a><br><a href="docs/GUIDE.md#sound">Sound and behavior</a></td>
</tr>
</table>

## Features

| Feature | What you can do |
|---|---|
| **[Black screen](docs/GUIDE.md#screen)** | Cover Steam and a running game at once. A black you turned on yourself comes back after Steam or Decky restarts |
| **[Strength](docs/GUIDE.md#screen)** | Choose full black, or only a darker picture |
| **[Automatic](docs/GUIDE.md#automatic)** | Let the screen turn black after 1 to 60 minutes without input. It never does so while a game runs |
| **[Turn off](docs/GUIDE.md#turn-off)** | Choose what else turns the black off: a touch and waking the console up, both on from the start, or any button |
| **[Sound](docs/GUIDE.md#sound)** | Mute the sound and the microphone while the screen is black. Afterwards they are as they were |
| **[Behavior](docs/GUIDE.md#behavior)** | Keep touch and buttons working under the black instead of turning it off, or bring it back after a console restart |
| **[Updates](docs/GUIDE.md#updates)** | Get new versions through **About → Check for updates** |

When the black cannot cover a game, the panel says so and why.

**Safety:** the Steam and Quick Access buttons always work under the black, so you can open the menu and turn it off. If the plugin's backend stops while the sound is muted, a second process turns the sound back on. The plugin does not run as root, and it does not switch the display off.

## Requirements

| Requirement | Details |
|---|---|
| **Device** | A SteamOS handheld with an OLED screen. Tested on the **Legion Go 2** and, more briefly, the **Odin 3** (Armada) |
| **System** | SteamOS in Gaming Mode, tested on 3.9.10; also Armada 20261224 |
| **Plugin loader** | The newest stable [Decky Loader](https://decky.xyz), tested on 4.0.0 |
| **Extra packages** | None |

Not checked yet: other handhelds, whether the OLED panel gives off no light at all, real headphones, HDMI and Bluetooth sound, the built-in sticks and a real mouse and keyboard (virtual ones were used), Remote Play, the PIN screen after real sleep, and an update from a real release. [The full list](docs/GUIDE.md#what-was-tested)

## Installation

### From Rayek's store (recommended)

1. In Gaming Mode, open **Quick Access Menu → Decky → Settings → General**.
2. Set **Store channel** to **Custom** and paste this address:

   ```
   https://decky.rayek.workers.dev
   ```

3. Open Decky's **Store** tab and install **Decky Blackout**.

Plugins from the official store stay installed, but get no update offers while this channel is selected. To go back, set **Store channel** to **Default**.

### From a ZIP file

1. Download `DeckyBlackout-<version>.zip` from [Releases](https://github.com/Rayekkk/DeckyBlackout/releases/latest).
2. In **Decky → Settings → General**, turn on **Developer mode**.
3. Open **Developer**, choose **Install Plugin from ZIP** and select the file.

### Updating and uninstalling

- **Update:** open **About → Check for updates** and choose **Update to &lt;version&gt;**. Nothing is installed without your confirmation. Your settings stay.
- **Uninstall:** remove Decky Blackout in **Decky Settings → Plugins**. The black goes away and the sound comes back. Your settings stay in `~/homebrew/settings/DeckyBlackout/`; delete that folder to remove them too.

## Quick start

1. Open the Quick Access Menu, go to Decky and choose **Decky Blackout**.
2. Turn on **Black screen** and close the menu. The whole screen is black.
3. Tap the screen: the picture is back.
4. Or press the Quick Access button: the menu opens above the black. Turn **Black screen** off there. **With any button** adds a third way.

## Common problems

| What you see | What to do |
|---|---|
| The screen stays black | Press the Quick Access button and turn **Black screen** off |
| "The game is not covered" | Steam does not show the black over the game right now, or this version of Steam offers no way to. The text under it says which |
| The screen turned black during a video | Nothing was touched for the time in **After**. Raise it, or turn off **Turn on when not used** |
| The sound is not muted under the black | It was turned back on under the black, for example with the volume buttons. The plugin leaves that as it is |
| "Settings unavailable" | Restart Decky. **Black screen** works without the settings too |

More answers are in the [full guide](docs/GUIDE.md#troubleshooting). Still stuck? [Open an issue](https://github.com/Rayekkk/DeckyBlackout/issues) with your device, SteamOS version and the version of Decky Blackout.

## Documentation

- [Guide](docs/GUIDE.md): every option for the [screen](docs/GUIDE.md#screen), the [automatic black](docs/GUIDE.md#automatic), [turning it off](docs/GUIDE.md#turn-off) and the [sound](docs/GUIDE.md#sound)
- [Troubleshooting](docs/GUIDE.md#troubleshooting) and [what was tested](docs/GUIDE.md#what-was-tested)
- [How it works](docs/GUIDE.md#how-it-works): how the black gets over a game, and how muting is undone
- [Updates](docs/GUIDE.md#updates) and [changelog](CHANGELOG.md)
- [Building from source](docs/GUIDE.md#development)

## AI disclosure

Most of this code was written by AI. What I tested, and what I haven't, is listed under [Requirements](#requirements), and every release is in the [changelog](CHANGELOG.md). I'm an IT engineer, I know what this code does, and I run it on my own hardware. Bugs are on me, not the AI.

## About this project

Released under [GPL-3.0-or-later](LICENSE) with [additional terms](ADDITIONAL-TERMS.md). The logo and banner are not covered by it, see [NOTICE](NOTICE). Thanks to the [people and projects](docs/GUIDE.md#credits) it builds on. Not affiliated with Valve.
