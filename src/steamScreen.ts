// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
//
// Everything that depends on Steam's own UI, in one place: the black element in Steam's main window and the request
// that makes gamescope show that window over a running game. Steam asks for the same thing for its notifications and
// menus (CompositionStateStore). None of this is Decky's API, so nothing here runs on import and nothing throws:
// when a Steam update takes a part away, status() says what is no longer covered.
import { findSP } from "@decky/ui";
import { runningApp } from "@rayek/deckykit/frontend/steamInternals";

/** off; covered: the black is on the screen; game: drawn, but Steam's window is not over the game; failed: not drawn. */
export type ScreenStatus = "off" | "covered" | "game" | "failed";

/** Steam's levels: 0 hides its window behind the game, 1 shows it and leaves touch and buttons to the game, 2 takes them. */
const SHOW = 1, SHOW_AND_TAKE_INPUT = 2;

interface CompositionStore {
  AddMinimumCompositionStateRequest(level: number, token: string): void;
  ChangeMinimumCompositionStateRequest(from: number, to: number, token: string): void;
  RemoveMinimumCompositionStateRequest(level: number, token: string): void;
  GetCompositionState(): number | null;
}
interface MainWindow {
  BrowserWindow?: Window;
  CompositionStateStore?: Partial<CompositionStore>;
  MenuStore?: { GetOpenSideMenu?(): number };
}

const ID = "decky-blackout";
/** The controller buttons as Steam hands them to the focused element of its window. */
const BUTTON_EVENTS = ["vgp_onbuttondown", "vgp_onbuttonup"];
/** Steam's button codes (GamepadButton in @decky/ui): 1 to 26 are ordinary, 27 is Steam, 28 is Quick Access. */
const LAST_ORDINARY_BUTTON = 26;
const LATE_MS = 100;
const SYSTEM_BUTTONS = [27, 28];
/** How often it is looked whether a menu of Steam is open above the black, and how long after it a touch is still taken
 *  for one meant for that menu. */
const MENU_MS = 250, MENU_CLOSED_MS = 700;
const TOUCH_EVENTS = ["touchstart", "touchmove", "touchend"] as const;
/** A finger that moved further than this swiped; a long press or a resting thumb always moves a little. */
const SWIPE_PX = 40;

/** What was used under the black. button: an ordinary one, pressed and let go. system: Steam or Quick Access. tap: a touch
 *  or click meant for the black. menu: one beside an open menu above it, which Steam does not close: it sees only what
 *  lands on its own screen. touch: one that may have been meant for a menu that opened or closed around it. */
export type Input = "button" | "system" | "tap" | "menu" | "touch";

let said = "";
/** Says each problem once, not at every check. */
const attempt = <T,>(what: () => T): T | undefined => {
  try {
    return what();
  } catch (e) {
    if (said !== String(e)) console.warn("[DeckyBlackout] Steam", said = String(e));
    return undefined;
  }
};

const mainWindow = () => attempt(() => (window as {
  SteamUIStore?: { WindowStore?: { GamepadUIMainWindowInstance?: MainWindow } };
}).SteamUIStore?.WindowStore?.GamepadUIMainWindowInstance);

/** Steam's own menu or the Quick Access Menu; 0 is none, undefined when this Steam does not say. */
const openMenu = () => attempt(() => mainWindow()?.MenuStore?.GetOpenSideMenu?.());

/** Steam's messages of the ordinary controller buttons, in all its windows and with codes of their own; silent while a
 *  game has the controls. Undefined when this Steam has none, else what ends them. */
export function onControllerButton(handler: (code: number, down: boolean) => void): (() => void) | undefined {
  type Registration = { unregister?: () => void } | (() => void) | undefined;
  const registration = attempt(() => (window as { SteamClient?: { Input?: {
    RegisterForControllerInputMessages?: (handler: (pad: number, code: number, down: boolean) => void) => Registration;
  } } }).SteamClient?.Input?.RegisterForControllerInputMessages?.((_pad, code, down) => handler(code, down)));
  return registration && (() => {
    attempt(() => typeof registration === "function" ? registration() : registration.unregister?.());
  });
}

const compositionStore = (): CompositionStore | undefined => {
  const store = mainWindow()?.CompositionStateStore;
  const complete = store && (["Add", "Change", "Remove"] as const)
    .every(verb => typeof store[`${verb}MinimumCompositionStateRequest`] === "function")
    && typeof store.GetCompositionState === "function";
  return complete ? store as CompositionStore : undefined;
};

/** Steam asks for its PIN. That screen lies under the black, takes the Steam and Quick Access buttons for itself, and
 *  nothing else leads out: whatever covers it locks the user out. False when this Steam does not say. */
export const lockScreenShown = () =>
  attempt(() => (window as { securitystore?: { IsLockScreenActive?(): boolean } }).securitystore?.IsLockScreenActive?.()) === true;

export class SteamScreen {
  private element?: HTMLElement;
  private view?: Window;
  private held?: { store: CompositionStore; level: number };
  private keepControls = false;
  /** The ordinary button that went down under the black and is still held. */
  private pressed = 0;
  private messages?: () => void;
  /** The same from the messages, and the wait for the better source. */
  private messaged?: number;
  private late?: ReturnType<typeof setTimeout>;
  /** What the touch on the black is, as it began. A menu may still open under the finger: a swipe. */
  private began: Input = "touch";
  /** Where the fingers on the black came down, and whether one of them swiped. */
  private readonly fingers = new Map<number, Touch>();
  private swiped = false;
  private menuAt = -Infinity;
  private menus?: ReturnType<typeof setInterval>;

  /** @param onInput something was used under the black, while it takes the controls */
  constructor(private readonly onInput: (input: Input) => void) {}

  /** Draws the black, or corrects what is there; called again every second, so a rebuilt window gets it back. */
  show(strength: number, keepControls: boolean) {
    this.keepControls = keepControls;
    attempt(() => this.draw(strength));
    attempt(() => this.hold(keepControls ? SHOW : SHOW_AND_TAKE_INPUT));
  }

  hide() {
    attempt(() => this.erase());
    attempt(() => this.release());
  }

  status(): ScreenStatus {
    if (!this.element) return "off";
    if (!this.element.isConnected) return "failed";
    const level = attempt(() => compositionStore()?.GetCompositionState());
    // Without Steam's answer only its own screens are sure to be covered.
    const visible = typeof level === "number" ? level > 0 : !runningApp();
    return visible ? "covered" : "game";
  }

  /** This Steam can show its window over a game. */
  canCoverGames() {
    return !!compositionStore();
  }

  private draw(strength: number) {
    const view = mainWindow()?.BrowserWindow ?? attempt(() => findSP());
    if (view !== this.view || !this.element?.isConnected) {
      this.erase();
      // Marks the black as wanted even without a window: status() then says failed, not off.
      this.element = (view?.document ?? document).createElement("div");
      if (!view?.document?.body) return;
      this.view = view;
      view.document.getElementById(ID)?.remove();  // left by a plugin that could not clean up
      this.element.id = ID;
      for (const name of TOUCH_EVENTS) this.element.addEventListener(name, this.touch);
      // the menu of a long press would take the end of the touch away
      this.element.addEventListener("contextmenu", event => event.preventDefault());
      // the mouse: a click is its last event, nothing is left for what is under the black
      this.element.addEventListener("mousedown", () => { this.began = this.begin(); });
      this.element.addEventListener("click", this.used);
      this.noMenu();
      this.menus = setInterval(this.noMenu, MENU_MS);
      view.document.body.appendChild(this.element);
      for (const name of BUTTON_EVENTS) view.addEventListener(name, this.swallow, true);
      this.messages = onControllerButton(this.message);
    }
    Object.assign(this.element!.style, {
      position: "fixed", inset: "0", zIndex: "2147483000", background: "#000",
      opacity: String(strength / 100), touchAction: "none", pointerEvents: this.keepControls ? "none" : "auto",
    });
  }

  private erase() {
    const { view, element } = this;
    this.view = this.element = undefined;
    this.pressed = 0;
    this.messages?.();
    this.messages = this.messaged = undefined;
    clearTimeout(this.late);
    clearInterval(this.menus);
    this.began = "touch";
    for (const name of BUTTON_EVENTS) attempt(() => view?.removeEventListener(name, this.swallow, true));
    element?.remove();
  }

  private begin = (): Input => this.noMenu() ? "tap" : openMenu() ? "menu" : "touch";

  private used = () => { attempt(() => this.onInput(this.began === "tap" && !this.noMenu() ? "touch" : this.began)); };

  /** A click comes only after a short touch of one finger, so the end of the last finger counts instead. */
  private touch = (event: TouchEvent) => {
    if (event.currentTarget !== this.element) {  // a finger still on a black that is gone
      if (event.cancelable) event.preventDefault();  // its click would go to what was under it
      return;
    }
    const changed = Array.from(event.changedTouches), on = event.targetTouches.length;
    if (event.type === "touchstart") {
      if (on === changed.length) {
        this.fingers.clear();
        this.swiped = false;
        this.began = "tap";
      }
      for (const finger of changed) this.fingers.set(finger.identifier, finger);
      const now = this.begin();
      if (now !== "tap") this.began = now;
    } else if (event.type === "touchmove") {
      if (event.cancelable) event.preventDefault();  // else the browser takes it for scrolling, and the end cannot be prevented
      for (const { identifier, clientX, clientY } of changed) {
        const from = this.fingers.get(identifier);
        if (from && Math.hypot(clientX - from.clientX, clientY - from.clientY) > SWIPE_PX) this.swiped = true;
      }
    } else if (!on && event.cancelable) {
      event.preventDefault();  // else a click follows, and it would go to what is under the black
      if (!this.swiped) this.used();
    }
  };

  /** No menu of Steam is open above the black, nor was a moment ago; false when this Steam does not say. */
  private noMenu = () => {
    const menu = openMenu();
    if (menu) this.menuAt = performance.now();
    return menu === 0 && performance.now() - this.menuAt > MENU_CLOSED_MS;
  };

  /** A button must not press something in Steam that nobody can see. The Steam and Quick Access buttons come the same way
   *  and must pass: they open the menu that turns the black off. So does any code not known to be an ordinary button. */
  private swallow = (event: Event) => {
    const { button, is_repeat } = (event as CustomEvent<{ button?: number; is_repeat?: boolean } | undefined>).detail ?? {};
    if (this.keepControls || !button) return;
    if (button > LAST_ORDINARY_BUTTON) {
      if (SYSTEM_BUTTONS.includes(button) && event.type === BUTTON_EVENTS[0]) attempt(() => this.onInput("system"));
      return;
    }
    event.preventDefault();
    event.stopImmediatePropagation();
    if (event.type === BUTTON_EVENTS[0]) {
      // A repeat is of a press from before the black, for example the one that turned it on.
      if (!is_repeat) this.pressed = button;
    } else if (button === this.pressed) {
      // Only now: a game that got the controls back with the button still down would take it for a press.
      this.pressed = 0;
      attempt(() => this.onInput("button"));
    }
  };

  /** The first button after a touch only ends Steam's touch mode, and its press never comes as an event. The messages tell
   *  of it. They also tell of buttons pressed in a menu above the black, which are not meant for it. */
  private message = (code: number, down: boolean) => {
    if (this.keepControls) return;
    if (down) {
      this.messaged = openMenu() === 0 ? code : undefined;
    } else if (code === this.messaged) {
      this.messaged = undefined;
      // after the event, if there is one
      clearTimeout(this.late);
      this.late = setTimeout(() => attempt(() => this.onInput("button")), LATE_MS);
    }
  };

  /** Steam counts the requests of each level: every added one is removed once, at the level it has. */
  private hold(level: number) {
    const store = compositionStore();
    const held = this.held;
    if (held && held.store === store) {
      if (held.level === level) return;
      this.held = { store, level };
      store.ChangeMinimumCompositionStateRequest(held.level, level, ID);
      return;
    }
    this.release();
    if (!store) return;
    this.held = { store, level };
    store.AddMinimumCompositionStateRequest(level, ID);
  }

  private release() {
    const held = this.held;
    this.held = undefined;
    held?.store.RemoveMinimumCompositionStateRequest(held.level, ID);
  }
}
