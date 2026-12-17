// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
//
// Whether somebody uses the console, as Steam's UI sees it: buttons, triggers and the left stick from Steam's controller
// messages (all its windows at once), touch, mouse and keyboard from the windows themselves. The right stick alone is not
// seen: Steam reports it only in a mode that is one switch for the whole client. Over a game most of this is silent, so
// it says nothing about a player. Nothing here runs on import and nothing throws.
import { getGamepadNavigationTrees, Navigation } from "@decky/ui";
import { onControllerButton } from "./steamScreen";

const EVENTS = ["pointerdown", "mousemove", "wheel", "keydown"];

const attempt = <T,>(what: () => T): T | undefined => {
  try {
    return what();
  } catch {
    return undefined;
  }
};

/** Steam's menus lie over the black and would stay lit. */
export const closeMenus = () => { attempt(() => Navigation.CloseSideMenus()); };

export class SteamActivity {
  private readonly windows = new Set<Window>();
  private buttons?: () => void;

  constructor(private readonly onActivity: () => void) {}

  /** Listens, also in the windows opened since the last call; false when this Steam does not say enough. */
  listen(): boolean {
    this.buttons ??= onControllerButton(this.onActivity);
    const trees: { m_window?: Window }[] = attempt(() => getGamepadNavigationTrees()) ?? [];
    const open = new Set(trees.map(tree => tree?.m_window).filter((w): w is Window => !!w));
    for (const w of this.windows) if (!open.has(w)) this.leave(w);
    for (const w of open) {
      if (this.windows.has(w)) continue;
      this.windows.add(w);
      for (const name of EVENTS) attempt(() => w.addEventListener(name, this.seen, { capture: true, passive: true }));
    }
    return !!this.buttons && open.size > 0;
  }

  stop() {
    this.buttons?.();
    this.buttons = undefined;
    for (const w of [...this.windows]) this.leave(w);
  }

  private leave(w: Window) {
    this.windows.delete(w);
    for (const name of EVENTS) attempt(() => w.removeEventListener(name, this.seen, { capture: true }));
  }

  private seen = (event: Event) => {
    // the browser also sends a move when the page changes under a mouse that lies still
    const { movementX, movementY } = event as MouseEvent;
    if (event.type !== "mousemove" || movementX || movementY) this.onActivity();
  };
}
