// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
import { callable, definePlugin } from "@decky/api";
import { PanelSection, PanelSectionRow, SliderField, staticClasses, useQuickAccessVisible } from "@decky/ui";
import { AboutPage, UpdateBanner, UpdateChannel, UpdateCheck, UpdateController, UpdateDownload, UpdateSection } from "@rayek/deckykit/frontend/about";
import { colors, Icon, infoRow, PageHeader, PageShell, SectionLink, statusPlaceholder, Switch, useKeptState } from "@rayek/deckykit/frontend/ui";
import { FC, ReactNode, useEffect, useState } from "react";
import { Blackout, NAME, Option, reason, SILENT, SILENT_BLACK, View } from "./blackout";

declare const __PLUGIN_VERSION__: string;  // plugin.json's version, put in place by rollup.config.js

const MIN_STRENGTH = 20, MAX_STRENGTH = 100, STRENGTH_STEP = 5;

const MAX_MINUTES = 60;

const checkUpdates = callable<[channel?: UpdateChannel], UpdateCheck>("updates_check");
const downloadUpdate = callable<[version: string, channel?: UpdateChannel], UpdateDownload>("updates_download");

const summary = (view: View) => {
  const { on, auto, status, state } = view;
  if (problem(view)) return "The console keeps working.";  // the warning below says what is not covered
  if (!on || status !== "covered") return `${view.canCoverGames ? "Covers everything, also a running game." : "Covers Steam's own screens."} The console keeps working.`;
  const strength = state?.strength ?? MAX_STRENGTH;
  return `${strength === MAX_STRENGTH ? "The screen is black." : `The picture is ${strength}% darker.`} `
    + (auto || (state?.exit_on_button && state.exit_on_touch) ? "Any button or touch turns it off." : state?.exit_on_button ? "Any button turns it off."
      : state?.exit_on_touch ?? true ? "A touch turns it off." : "Open this menu to turn it off.");
};

/** Why the screen is not black although it should be; null when there is nothing to warn about. */
const problem = ({ status, canCoverGames }: View): [string, string] | null => {
  if (status === "failed") return ["The screen is not covered", "Steam's main window was not found. Restart Steam and try again."];
  if (status !== "game") return null;
  return ["The game is not covered", canCoverGames
    ? "Steam is not showing the black over the game right now."
    : "This version of Steam offers no way to draw over a game. Only Steam's own screens are covered."];
};

/** A control's text, with the reason under it when its last change was refused. */
const described = (text: string, refused?: string, silent = SILENT): ReactNode =>
  refused ? <>{text}<div role="alert" style={{ color: colors.error }}>{reason(refused, silent)}</div></> : text;

const Content: FC<{ blackout: Blackout; updates: UpdateController }> = ({ blackout, updates }) => {
  const [view, setView] = useState(blackout.get());
  const [about, setAbout] = useKeptState("about", false);
  const [left, setLeft] = useState(false);  // About was just closed: its row takes the D-pad back
  const visible = useQuickAccessVisible();
  useEffect(() => {
    const off = blackout.subscribe(() => setView(blackout.get()));
    setView(blackout.get());
    void blackout.refresh();
    return off;
  }, []);
  const { state, refused } = view;
  // A read that failed behind a waiting write leaves no error, only the silence.
  const error = view.error || (view.slow && SILENT);
  const warning = problem(view);
  const option = (name: Option, label: string, text: string, disabled = false) => <PanelSectionRow>
    <Switch label={label} description={described(text, refused[name])} checked={!!state?.[name] && !disabled} disabled={disabled}
      onChange={on => blackout.setOption(name, on)} />
  </PanelSectionRow>;
  // What About opens (the list of channels, questions, release notes) lies in Steam's main window, under the black.
  const openAbout = () => { blackout.makeRoom(); setAbout(true); };
  if (about && state) {
    const close = () => { setLeft(true); setAbout(false); };
    return <PageShell onBack={close}>
      <PageHeader title="About" back={NAME} onBack={close} focus={visible} />
      <AboutPage name={NAME} version={state.version} license="GPL-3.0-or-later" source="github.com/Rayekkk/DeckyBlackout"
        description="Turns an OLED screen black on demand while the console keeps running."
        notes="Copyright (c) 2026 Rayek. Not affiliated with or endorsed by Valve."
        updates={updates} home={state.home} />
    </PageShell>;
  }
  return <>
    {state && <UpdateBanner controller={updates} onOpen={openAbout} />}
    <PanelSection title="Screen">
      <PanelSectionRow>
        <Switch label="Black screen" description={described(summary(view), refused.on, SILENT_BLACK)} checked={view.on}
          onChange={async on => blackout.turn(on)} />
      </PanelSectionRow>
      {warning && infoRow(<span style={{ color: colors.warning }}>{warning[0]}</span>, warning[1])}
      {state && <PanelSectionRow>
        <SliderField label="Strength" description={described(
          "100% is fully black. Less only darkens the picture. Touch and buttons are blocked at any strength, unless Keep controls active is on.",
          refused.strength)}
          value={state.strength} min={MIN_STRENGTH} max={MAX_STRENGTH} step={STRENGTH_STEP} showValue valueSuffix="%"
          onChange={percent => blackout.setStrength(percent)} />
      </PanelSectionRow>}
    </PanelSection>
    {state ? <>
      {error && <PanelSection>{infoRow(<span style={{ color: colors.warning }}>Settings unavailable</span>, reason(error))}</PanelSection>}
      <PanelSection title="Automatic">
        {option("auto_black", "Turn on when not used",
          "While no game runs and nothing is pressed or touched, also during a video. Any button or touch turns it off.")}
        {state.auto_black && <PanelSectionRow>
          <SliderField label="After" description={described("Minutes without input.", refused.auto_minutes)}
            value={state.auto_minutes} min={1} max={MAX_MINUTES} step={1} showValue valueSuffix=" min"
            onChange={minutes => blackout.setAutoMinutes(minutes)} />
        </PanelSectionRow>}
        {state.auto_black && !view.seesActivity && infoRow(<span style={{ color: colors.warning }}>Does not turn on by itself</span>,
          "This version of Steam does not say when the console is used.")}
      </PanelSection>
      <PanelSection title="Turn off">
        {option("exit_on_button", "With any button", "Any button but Steam and Quick Access, which open their menus.")}
        {option("exit_on_touch", "With a touch", "When you lift the last finger. A swipe, or a tap that closes a menu, does not count.")}
        {option("exit_on_wake", "When the console wakes up", "After sleep the screen is back to normal.")}
      </PanelSection>
      <PanelSection title="Sound">
        {option("mute_sound", "Mute sound", "While the black screen is on. Then it is back as it was.")}
        {option("mute_microphone", "Mute microphone", "While the black screen is on. Then it is back as it was.")}
        {state.sound_error && infoRow(<span style={{ color: colors.warning }}>Sound problem</span>, state.sound_error)}
      </PanelSection>
      <PanelSection title="Behavior">
        {option("keep_controls", "Keep controls active", state.exit_on_button || state.exit_on_touch
          ? "Not together with turning off with any button or a touch."
          : "Touch and buttons still reach the game or Steam under the black.", state.exit_on_button || state.exit_on_touch)}
        {option("after_restart", "Return after a console restart", "After a restart of Steam or Decky, a black you turned on yourself returns anyway.")}
      </PanelSection>
      <PanelSection>
        <SectionLink title="About" icon={<><circle cx="12" cy="12" r="9" /><path d="M12 11v6m0-10h.01" /></>} focus={left && visible}
          onOpen={openAbout} description={`Version ${state.version} · updates`} />
      </PanelSection>
    </> : <>
      {statusPlaceholder({ title: "Options", label: "Settings unavailable", error: error ? reason(error) : null,
        onRetry: () => void blackout.refresh() })}
      {/* Helps when only the settings cannot be read: with a dead backend the check fails too, and the way is a ZIP through
          Decky. Not under the black: it would hide the list of channels. */}
      {error && !view.on && <UpdateSection controller={updates} version={__PLUGIN_VERSION__} />}
    </>}
  </>;
};

export default definePlugin(() => {
  const blackout = new Blackout();
  blackout.start();
  let downloads = 0;
  // belongs to the plugin, not the panel: closing the menu keeps a check or a download going
  const updates = new UpdateController({
    channels: true,
    check: checkUpdates,
    download: async (version, channel) => {
      // Decky's install window opens in Steam's main window, so the black would hide it
      blackout.makeRoom();
      const mine = ++downloads;
      const result = await downloadUpdate(version, channel);
      // a long download is time without input too; one left behind by a change of the channel opens no window
      if (result.ok && mine === downloads && updates.getSnapshot().busy === "download") blackout.makeRoom();
      return result;
    },
  }, "deckyblackout");
  updates.watch();
  return {
    name: NAME,
    titleView: <div className={staticClasses.Title}>{NAME}</div>,
    content: <Content blackout={blackout} updates={updates} />,
    icon: <Icon><rect x="2" y="5" width="20" height="14" rx="2" /><rect x="5" y="8" width="14" height="8" fill="currentColor" /></Icon>,
    onDismount: () => {
      updates.dispose();
      blackout.stop();
    },
  };
});
