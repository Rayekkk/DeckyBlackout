// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
import { definePlugin } from "@decky/api";
import { PanelSection, PanelSectionRow, SliderField, ToggleField, staticClasses } from "@decky/ui";
import { colors, Icon, infoRow, statusPlaceholder } from "@rayek/deckykit/frontend/ui";
import { FC, ReactNode, useEffect, useState } from "react";
import { Blackout, NAME, Option, reason, SILENT, View } from "./blackout";

const MIN_STRENGTH = 20, MAX_STRENGTH = 100, STRENGTH_STEP = 5;

const summary = ({ on, status, state }: View) => {
  if (!on || status !== "covered") return "Covers everything, also a running game. The console keeps working.";
  const strength = state?.strength ?? MAX_STRENGTH;
  return `${strength === MAX_STRENGTH ? "The screen is black." : `The picture is ${strength}% darker.`} `
    + (state?.exit_on_button ? "Any button turns it off." : "Open this menu to turn it off.");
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
const described = (text: string, refused?: string): ReactNode =>
  refused ? <>{text}<div role="alert" style={{ color: colors.error }}>{reason(refused)}</div></> : text;

const Content: FC<{ blackout: Blackout }> = ({ blackout }) => {
  const [view, setView] = useState(blackout.get());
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
    <ToggleField label={label} description={described(text, refused[name])} checked={!!state?.[name] && !disabled} disabled={disabled}
      onChange={on => blackout.setOption(name, on)} />
  </PanelSectionRow>;
  return <>
    <PanelSection title="Screen">
      <PanelSectionRow>
        <ToggleField label="Black screen" description={described(summary(view), refused.on)} checked={view.on}
          onChange={on => blackout.turn(on)} />
      </PanelSectionRow>
      {warning && infoRow(<span style={{ color: colors.warning }}>{warning[0]}</span>, warning[1])}
      {state && <PanelSectionRow>
        <SliderField label="Strength" description={described("100% is fully black. Less only darkens the picture.", refused.strength)}
          value={state.strength} min={MIN_STRENGTH} max={MAX_STRENGTH} step={STRENGTH_STEP} showValue valueSuffix="%"
          onChange={percent => blackout.setStrength(percent)} />
      </PanelSectionRow>}
    </PanelSection>
    {state ? <>
      <PanelSection title="Turn off">
        {option("exit_on_button", "With any button", "Any button but Steam and Quick Access, which open their menus.")}
        {option("exit_on_wake", "When the console wakes up", "After sleep the screen is back to normal.")}
      </PanelSection>
      <PanelSection title="Sound">
        {option("mute_sound", "Mute sound", "While the black screen is on. Then it is back as it was.")}
        {option("mute_microphone", "Mute microphone", "While the black screen is on. Then it is back as it was.")}
        {state.sound_error && infoRow(<span style={{ color: colors.warning }}>Sound problem</span>, state.sound_error)}
      </PanelSection>
      <PanelSection title="Behavior">
        {option("keep_controls", "Keep controls active", state.exit_on_button
          ? "Not together with turning off with any button."
          : "Touch and buttons still reach the game or Steam under the black.", state.exit_on_button)}
        {option("after_restart", "Return after a console restart", "After a restart of Steam or Decky the black always returns.")}
      </PanelSection>
    </> : statusPlaceholder({ title: "Options", label: "Settings unavailable", error: error ? reason(error) : null,
      onRetry: () => void blackout.refresh() })}
  </>;
};

export default definePlugin(() => {
  const blackout = new Blackout();
  blackout.start();
  return {
    name: NAME,
    titleView: <div className={staticClasses.Title}>{NAME}</div>,
    content: <Content blackout={blackout} />,
    icon: <Icon><rect x="2" y="5" width="20" height="14" rx="2" /><rect x="5" y="8" width="14" height="8" fill="currentColor" /></Icon>,
    onDismount: () => blackout.stop(),
  };
});
