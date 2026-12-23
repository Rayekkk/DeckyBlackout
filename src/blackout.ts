// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
//
// The black screen as the user wants it. A click acts at once and never waits for the backend, which only remembers
// it: with a dead backend the screen still turns black and back. What the backend is told of the screen is what
// SteamScreen sees, not what was asked for.
import { addEventListener, callable, removeEventListener } from "@decky/api";
import { Result, settle } from "@rayek/deckykit/frontend/result";
import { watchRunningApp } from "@rayek/deckykit/frontend/steamInternals";
import { notify } from "@rayek/deckykit/frontend/ui";
import { createWriteQueue, QueueView } from "@rayek/deckykit/frontend/writeQueue";
import { closeMenus, SteamActivity } from "./steamActivity";
import { Input, lockScreenShown, ScreenStatus, SteamScreen } from "./steamScreen";

export const NAME = "Decky Blackout";
export const SILENT = "The plugin's backend is not answering. Restart Decky.";
/** The same under the black's own switch, the only one that works without the backend. */
export const SILENT_BLACK = "The plugin's backend is not answering. Changes last until the next restart.";
/** A call that Decky could not deliver comes back without a reason, or with main.py's text for a stopped backend. */
export const reason = (text?: string, silent = SILENT) =>
  !text || /^(Unknown error$|the plugin's backend stopped)/i.test(text) ? silent : text;

/** The switches the backend keeps (OPTIONS in backend/src/state.rs). */
export type Option = "keep_controls" | "after_restart" | "exit_on_button" | "exit_on_touch" | "exit_on_wake" | "mute_sound" | "mute_microphone"
  | "auto_black";
export interface State extends Record<Option, boolean> {
  on: boolean;
  /** Turned on by itself: any input turns it off, and it does not come back after a restart of Decky. */
  auto: boolean;
  /** Minutes without input before that. */
  auto_minutes: number;
  /** Percent of the picture taken away: 100 is black. */
  strength: number;
  screen: ScreenStatus | "unknown";
  /** Why the sound is not as the switches say; null when it is. */
  sound_error: string | null;
  /** The installed version, and the home folder that paths are shortened by. */
  version: string;
  home: string;
}
export interface View extends QueueView<State> {
  on: boolean;
  auto: boolean;
  /** False when this Steam does not say whether the console is used: then nothing turns on by itself. */
  seesActivity: boolean;
  status: ScreenStatus;
  canCoverGames: boolean;
}

const getState = callable<[], Result<State>>("get_state");
const setOn = callable<[on: boolean, auto: boolean], Result<State>>("set_on");
const setStrength = callable<[percent: number], Result<State>>("set_strength");
const setAutoMinutes = callable<[minutes: number], Result<State>>("set_auto_minutes");
const setOption = callable<[name: Option, on: boolean], Result<State>>("set_option");
const reportScreen = callable<[status: ScreenStatus], Result<never>>("report_screen");

/** How often the black is checked while it is on: Steam may rebuild its window or put the game back on top. */
const CHECK_MS = 1000;
/** The backend forgets a report after 25 s. */
const REPORT_MS = 10_000;
const RETRY_MS = 5000;
const SLIDER_MS = 300;
/** Checks come every 2 s; a longer gap was sleep, which is not a time without input. */
const SLEPT_MS = 10_000;

export class Blackout {
  private readonly queue = createWriteQueue<State>(getState,
    { onError: result => notify(NAME, reason(result.error)) });
  private readonly screen = new SteamScreen(input => this.used(input));
  private readonly activity = new SteamActivity(() => { this.usedAt = Date.now(); });
  private readonly listeners = new Set<() => void>();
  private on = false;
  private auto = false;
  private seesActivity = true;
  private usedAt = 0;
  private checkedAt = 0;
  private clicks = 0;
  /** The last click has not reached the backend yet, or could not be saved: until it is, the click counts. */
  private waiting = false;
  private unsaved = false;
  private timer?: ReturnType<typeof setInterval>;
  private retry?: ReturnType<typeof setTimeout>;
  /** `at` is not the time of day: that can be set back, and the backend would miss the reports. */
  private reported?: { status: ScreenStatus; at: number };
  private reporting = false;
  private stopped = false;
  private unwatch?: () => void;
  private view: View = this.look();

  start() {
    this.queue.subscribe(this.follow);
    addEventListener("changed", this.changed);
    this.unwatch = watchRunningApp("DeckyBlackout", {
      check: async app => this.watch(!!app),
      // waking the console up is using it; without the settings a normal screen is the safe side
      resume: () => { if (this.auto || (this.queue.get().state?.exit_on_wake ?? true)) this.leave(); },
    });
    void this.load();
  }

  stop() {
    this.stopped = true;
    this.unwatch?.();
    this.activity.stop();
    clearTimeout(this.retry);
    clearInterval(this.timer);
    removeEventListener("changed", this.changed);
    this.queue.dispose();
    this.listeners.clear();
    this.screen.hide();
  }

  get = () => this.view;
  subscribe(listener: () => void) {
    this.listeners.add(listener);
    return () => { this.listeners.delete(listener); };
  }

  turn(on: boolean, auto = false) {
    const click = ++this.clicks;
    this.on = on;
    this.auto = on && auto;
    this.usedAt = Date.now();
    this.waiting = true;
    this.unsaved = false;
    this.draw();
    void this.queue.write("on", () => setOn(on, on && auto)).then(result => {
      if (click !== this.clicks) return;  // a newer click decides
      this.waiting = false;
      this.unsaved = !result.ok;
      this.follow();
    });
  }
  setStrength(percent: number) {
    void this.queue.write("strength", () => setStrength(percent), { patch: { strength: percent }, delayMs: SLIDER_MS });
  }
  setAutoMinutes(minutes: number) {
    void this.queue.write("auto_minutes", () => setAutoMinutes(minutes), { patch: { auto_minutes: minutes }, delayMs: SLIDER_MS });
  }
  setOption(name: Option, on: boolean) {
    return this.queue.write(name, () => setOption(name, on), { patch: { [name]: on } });
  }

  /** The panel opened, or the backend's state changed: read it, and save again what could not be saved. */
  async refresh() {
    await this.queue.flush();
    await this.queue.read();
    if (this.unsaved && !this.queue.get().error && !this.stopped) this.turn(this.on, this.auto);
  }

  /** Something is about to open that the black would hide: no black now, and the time without input starts anew. */
  makeRoom() {
    this.usedAt = Date.now();
    this.leave();
  }

  private leave() {
    if (this.on && !this.stopped) this.turn(false);
  }

  private used(input: Input) {
    const { state } = this.queue.get();
    if (this.auto || (input === "button" && state?.exit_on_button) || (input === "tap" && (state?.exit_on_touch ?? true))) this.leave();
    else if (input === "menu") closeMenus();
  }

  /** Every 2 s and when a game starts or ends: the automatic black, only while no game runs and Steam asks for no PIN. */
  private watch(game: boolean) {
    if (this.stopped) return;
    const now = Date.now();
    const slept = now < this.checkedAt || now - this.checkedAt > SLEPT_MS;  // or the clock was set
    this.checkedAt = now;
    const { state } = this.queue.get();
    const locked = lockScreenShown();
    if (!state?.auto_black) this.activity.stop();
    else this.seesActivity = this.activity.listen();
    if (this.on) {
      if (this.auto && game) this.leave();
    } else if (!state?.auto_black || !this.seesActivity || game || locked || slept) {
      this.usedAt = now;
    } else if (now - this.usedAt >= state.auto_minutes * 60_000) {
      closeMenus();
      this.turn(true, true);
    }
    this.publish();
  }

  private changed = () => { void this.refresh(); };

  /** The first read, until there is an answer: the black must come back after Steam or Decky restarts. */
  private async load() {
    await this.refresh();
    if (!this.stopped && !this.queue.get().state) this.retry = setTimeout(() => void this.load(), RETRY_MS);
  }

  private follow = () => {
    const { state } = this.queue.get();
    if (state && !this.waiting && !this.unsaved) {
      this.on = state.on;
      this.auto = state.on && state.auto;
    }
    this.draw();
  };

  private draw = () => {
    if (this.stopped) return;
    const { state } = this.queue.get();
    if (this.on) {
      // the black comes back after the PIN, the automatic one does not
      if (lockScreenShown()) {
        if (this.auto) return this.leave();
        this.screen.hide();
      }
      // a button or a touch that turns the black off cannot also play the game under it
      else this.screen.show(state?.strength ?? 100, !!state?.keep_controls && !state.exit_on_button && !state.exit_on_touch && !this.auto);
      this.timer ??= setInterval(this.draw, CHECK_MS);
    } else {
      this.screen.hide();
      clearInterval(this.timer);
      this.timer = undefined;
    }
    void this.report();
    this.publish();
  };

  /** One report at a time; the newest status is sent once the running one has answered. */
  private async report() {
    const status = this.screen.status();
    const known = this.reported;
    if (this.reporting || this.stopped || !this.queue.get().state) return;
    if (known?.status === status && (status === "off" || performance.now() - known.at < REPORT_MS)) return;
    this.reporting = true;
    const result = await settle(reportScreen(status));
    this.reporting = false;
    // A failed report waits for the next check, not for a tight loop.
    this.reported = { status, at: performance.now() };
    if (result.ok && this.screen.status() !== status) void this.report();
  }

  private look(): View {
    return { ...this.queue.get(), on: this.on, auto: this.auto, seesActivity: this.seesActivity, status: this.screen.status(), canCoverGames: this.screen.canCoverGames() };
  }

  private publish() {
    const next = this.look();
    const same = (Object.keys(next) as (keyof View)[]).every(key => Object.is(next[key], this.view[key]));
    if (same) return;  // the check every second must not re-render the panel
    this.view = next;
    for (const listener of [...this.listeners]) listener();
  }
}
