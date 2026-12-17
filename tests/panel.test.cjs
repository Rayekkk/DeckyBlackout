// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// The real panel and overlay code against a small stand-in for Steam's window and its composition requests.
const test = require('node:test');
const assert = require('node:assert/strict');
const { harness, all, find, findText, settle } = require('./frontend_harness.cjs');

const base = { on: false, strength: 100, keep_controls: false, after_restart: false, exit_on_button: false, exit_on_wake: false,
  mute_sound: false, mute_microphone: false, screen: 'off', sound_error: null,
  auto: false, auto_black: false, auto_minutes: 5, version: '0.1.0', home: '/home/deck' };
const ok = (over = {}) => ({ ok: true, state: { ...base, ...over } });

/** Steam's main window: a body, listeners, and the counter of requests for each level. `game`: one is running. */
function fakeSteam({ game = false, store = true } = {}) {
  const listeners = [];
  const newWindow = () => {
    const children = [];
    const body = { appendChild(el) { children.push(el); el.isConnected = true; } };
    return { children, document: { body, getElementById: id => children.find(c => c.id === id) ?? null,
      createElement: () => ({ style: {}, isConnected: false, addEventListener(name, fn) { this[`on${name}`] = fn; },
        remove() { const i = children.indexOf(this); if (i >= 0) children.splice(i, 1); this.isConnected = false; } }) },
    addEventListener: (name, fn) => listeners.push([name, fn]),
    removeEventListener: (name, fn) => { const i = listeners.findIndex(l => l[0] === name && l[1] === fn); if (i >= 0) listeners.splice(i, 1); } };
  };
  const counts = [0, 0, 0, 0, 0];
  const steam = { counts, listeners, game, hidden: false };
  const composition = {
    ChangeMinimumCompositionStateRequest(from, to) { if (from != null) counts[from]--; if (to != null) counts[to]++; },
    AddMinimumCompositionStateRequest(level) { this.ChangeMinimumCompositionStateRequest(null, level); },
    RemoveMinimumCompositionStateRequest(level) { this.ChangeMinimumCompositionStateRequest(level, null); },
    GetCompositionState: () => steam.hidden ? 0 : !steam.game ? 3 : counts[2] > 0 ? 2 : counts[1] > 0 ? 1 : 0,
  };
  const instance = steam.instance = { BrowserWindow: newWindow(), CompositionStateStore: store ? composition : undefined,
    MenuStore: { GetOpenSideMenu: () => steam.menu ?? 0 } };
  steam.rebuild = () => { for (const c of instance.BrowserWindow.children) c.isConnected = false; instance.BrowserWindow = newWindow(); };
  steam.black = () => instance.BrowserWindow?.children[0];
  steam.press = (button = 1, type = 'vgp_onbuttondown', is_repeat = false) => {
    const e = { type, detail: { button, is_repeat }, stopped: false, preventDefault() {}, stopImmediatePropagation() { this.stopped = true; } };
    for (const [name, fn] of [...listeners]) if (name === type) fn(e);
    return e.stopped ? 'swallowed' : 'passed';
  };
  steam.release = button => steam.press(button, 'vgp_onbuttonup');
  steam.move = (type, over = {}) => { for (const [name, fn] of [...listeners]) if (name === type) fn({ type, ...over }); };
  steam.inputs = new Set();
  steam.message = (code, down) => { for (const fn of [...steam.inputs]) fn(0, code, down); };
  steam.globals = { SteamClient: { Input: { RegisterForControllerInputMessages: fn => { steam.inputs.add(fn); return { unregister: () => steam.inputs.delete(fn) }; } } },
    SleepManager: { RegisterForNotifyResumeFromSuspend: fn => { steam.wake = fn; return () => { steam.wake = undefined; }; } },
    SteamUIStore: { WindowStore: { GamepadUIMainWindowInstance: instance } },
    document: newWindow().document };
  steam.ui = { Router: { get MainRunningApp() { return steam.game ? { appid: 1 } : null; } }, findSP: () => instance.BrowserWindow,
    getGamepadNavigationTrees: () => [{ m_window: instance.BrowserWindow }, {}],
    Navigation: { CloseSideMenus: () => { steam.closed = (steam.closed ?? 0) + 1; } } };
  return steam;
}

/** The started plugin; `state` answers the first read (null: the backend stays silent). */
async function start(steam, state = {}) {
  const h = harness({ ui: steam.ui, globals: steam.globals, keep: ['Content'], responses: { report_screen: { ok: true } } });
  const plugin = h.exports.default();
  const blackout = plugin.content.props.blackout;
  await settle();
  if (state) h.respond('get_state', ok(state));
  await settle();
  const reports = () => h.calls.filter(c => c.name === 'report_screen').map(c => c.args[0]);
  return { h, plugin, blackout, reports, panel: () => h.render(plugin.content.props) };
}
const toggle = (tree, label = 'Black screen') => find(tree, 'ToggleField', label);

test('a click covers a running game at once, before the backend answers', async () => {
  const steam = fakeSteam({ game: true });
  const { panel, h, reports } = await start(steam);
  toggle(panel()).props.onChange(true);
  assert.equal(steam.black().style.background, '#000');
  assert.equal(steam.black().style.opacity, '1');
  assert.deepEqual(steam.counts, [0, 0, 1, 0, 0]);
  assert.equal(h.calls.some(c => c.name === 'set_on'), false);
  await settle();
  h.respond('set_on', ok({ on: true }));
  await settle();
  assert.equal(toggle(panel()).props.checked, true);
  assert.match(toggle(panel()).props.description, /^The screen is black\./);
  assert.equal(reports().at(-1), 'covered');
});

test('quick clicks end at the last one and a late answer takes nothing back', async () => {
  const steam = fakeSteam({ game: true });
  const { blackout, h } = await start(steam);
  for (const on of [true, false, true, false, true]) { blackout.turn(on); await settle(); }
  h.respond('set_on', ok({ on: true }));  // the first click, answered late
  await settle();
  assert.ok(steam.black());
  blackout.turn(false);
  await settle();
  h.respond('set_on', ok({ on: true }));
  await settle();
  assert.equal(steam.black(), undefined);
  h.respond('set_on', ok({ on: false }));
  await settle();
  assert.equal(steam.black(), undefined);
  assert.equal(blackout.get().on, false);
  assert.deepEqual(steam.counts, [0, 0, 0, 0, 0]);
});

test('with a silent backend the screen still turns black and back, and the panel says what is missing', async () => {
  const steam = fakeSteam({ game: true });
  const { panel, h } = await start(steam, null);
  toggle(panel()).props.onChange(true);
  assert.ok(steam.black());
  toggle(panel()).props.onChange(false);
  assert.equal(steam.black(), undefined);
  h.fail('get_state');  // dropped by the queue: a write is waiting
  await settle();
  h.advance(10000);
  await settle();
  assert.ok(find(panel(), 'Field', 'Settings unavailable'));
});

test('a refused save keeps the black, shows the reason and is tried again', async () => {
  const steam = fakeSteam();
  const { panel, h, blackout } = await start(steam);
  panel(); await settle(); h.respond('get_state', ok()); await settle();
  blackout.turn(true);
  await settle();
  h.respond('set_on', { ok: false, error: 'No space', state: base });
  await settle();
  assert.ok(steam.black());
  assert.equal(h.toasts.length, 1);
  assert.ok(findText(panel(), 'No space'));
  void blackout.refresh();
  await settle();
  h.respond('get_state', ok());
  await settle();
  assert.deepEqual(h.respond('set_on', ok({ on: true })).args, [true, false]);
  await settle();
  assert.equal(blackout.get().on, true);
});

test('a dead backend is named in the panel and the toast', async () => {
  const steam = fakeSteam();
  const { panel, h, blackout } = await start(steam);
  blackout.turn(true);
  await settle();
  h.fail('set_on', {});
  await settle();
  assert.ok(steam.black());
  assert.match(h.toasts[0].body, /backend/);
  assert.ok(findText(panel(), 'backend'));
});

test('the black returns after a restart, also when the backend answers late', async () => {
  const steam = fakeSteam({ game: true });
  const { h } = await start(steam, null);
  h.fail('get_state');
  await settle();
  h.advance(5000);
  await settle();
  h.respond('get_state', ok({ on: true, strength: 60 }));
  await settle();
  assert.equal(steam.black().style.opacity, '0.6');
  assert.equal(steam.counts[2], 1);
});

test('a change made by a tool reaches the screen', async () => {
  const steam = fakeSteam();
  const { h } = await start(steam);
  for (const on of [true, false]) {
    h.emit('changed');
    await settle();
    h.respond('get_state', ok({ on }));
    await settle();
    assert.equal(!!steam.black(), on);
  }
});

test('keeping the controls leaves touch and buttons to the game, else both stop at the black', async () => {
  const steam = fakeSteam({ game: true });
  const { blackout, h } = await start(steam, { on: true });
  assert.equal(steam.black().style.pointerEvents, 'auto');
  for (const button of [1, 2, 12, 26]) assert.equal(steam.press(button), 'swallowed');
  // Steam, Quick Access and codes a new Steam may add: the way out must stay open
  for (const button of [27, 28, 29, undefined]) assert.equal(steam.press(button ?? null), 'passed');
  blackout.setOption('keep_controls', true);
  assert.equal(steam.black().style.pointerEvents, 'none');
  assert.equal(steam.press(), 'passed');
  assert.deepEqual(steam.counts, [0, 1, 0, 0, 0]);
  await settle();
  h.respond('set_option', ok({ on: true, keep_controls: true }));
  await settle();
  blackout.turn(false);
  assert.deepEqual(steam.counts, [0, 0, 0, 0, 0]);
  assert.equal(steam.listeners.length, 0);
});

test('without a way to cover games the plugin works and says so', async () => {
  const steam = fakeSteam({ game: true, store: false });
  const { panel, reports, h } = await start(steam, { on: true });
  assert.ok(steam.black());
  assert.ok(findText(panel(), 'This version of Steam offers no way to draw over a game.'));
  assert.doesNotMatch(toggle(panel()).props.description, /is black/);
  assert.equal(reports().at(-1), 'game');
  steam.game = false;
  h.advance(1000);
  await settle();
  assert.equal(findText(panel(), 'This version of Steam'), undefined);
  assert.equal(reports().at(-1), 'covered');
});

test('a game that comes to the front is noticed within a second', async () => {
  const steam = fakeSteam({ game: true });
  const { panel, reports, h } = await start(steam, { on: true });
  steam.hidden = true;
  h.advance(1000);
  await settle();
  assert.ok(findText(panel(), 'Steam is not showing the black over the game right now.'));
  assert.equal(reports().at(-1), 'game');
});

test('a rebuilt Steam window gets the black back; a missing one is reported', async () => {
  const steam = fakeSteam();
  const { panel, reports, h } = await start(steam, { on: true });
  steam.rebuild();
  h.advance(1000);
  assert.ok(steam.black());
  steam.ui.findSP = () => { throw new Error('gone'); };
  steam.globals.SteamUIStore.WindowStore.GamepadUIMainWindowInstance = undefined;
  for (const c of steam.instance.BrowserWindow.children) c.isConnected = false;
  h.advance(1000);
  await settle();
  assert.equal(reports().at(-1), 'failed');
  assert.ok(findText(panel(), "Steam's main window was not found."));
});

test('a black screen is reported every 10 s, a normal one only once', async () => {
  const steam = fakeSteam();
  const { blackout, reports, h } = await start(steam, { on: true });
  for (let i = 0; i < 25; i++) { h.advance(1000); await settle(); }
  assert.deepEqual(reports(), ['covered', 'covered', 'covered']);
  blackout.turn(false);
  await settle();
  h.advance(60000);
  await settle();
  assert.deepEqual(reports().slice(3), ['off']);
});

test('a slider move is seen at once and saved once', async () => {
  const steam = fakeSteam();
  const { panel, h } = await start(steam, { on: true });
  for (const percent of [80, 60, 40]) find(panel(), 'SliderField', 'Strength').props.onChange(percent);
  assert.equal(steam.black().style.opacity, '0.4');
  assert.match(toggle(panel()).props.description, /^The picture is 40% darker\./);
  h.advance(300);
  await settle();
  assert.deepEqual(h.calls.filter(c => c.name === 'set_strength').map(c => c.args), [[40]]);
  assert.equal(all(panel()).filter(n => n.type === 'SliderField')[0].props.min, 20);
});

test('removing the plugin leaves no black, no request and no timer', async () => {
  const steam = fakeSteam({ game: true });
  const { plugin, h } = await start(steam, { on: true });
  plugin.onDismount();
  assert.equal(steam.black(), undefined);
  assert.deepEqual(steam.counts, [0, 0, 0, 0, 0]);
  assert.equal(steam.listeners.length, 0);
  assert.equal(steam.wake, undefined);
  h.emit('changed');
  h.advance(60000);
  await settle();
  assert.equal(steam.black(), undefined);
  assert.equal(h.intervals.filter(t => !t.done).length, 0);
});

test('any button turns the black off when it is let go, and twenty times in a row the controls are free again', async () => {
  const steam = fakeSteam({ game: true });
  const { blackout, h, reports } = await start(steam, { on: true, exit_on_button: true, keep_controls: true });
  for (let i = 0; i < 20; i++) {
    blackout.turn(true);
    assert.equal(steam.counts[2], 1);  // keep_controls waits while a button turns the black off
    assert.equal(steam.press(1 + i), 'swallowed');
    assert.ok(steam.black());
    assert.equal(steam.release(1 + i), 'swallowed');
    assert.equal(steam.black(), undefined);
    assert.deepEqual(steam.counts, [0, 0, 0, 0, 0]);
    assert.equal(steam.press(1 + i), 'passed');
    await settle();
  }
  h.respond('set_on', ok({ on: false, exit_on_button: true }));
  await settle();
  assert.equal(blackout.get().on, false);
  assert.equal(reports().at(-1), 'off');
});

test('the press that turned the black on does not turn it off, nor do the system buttons', async () => {
  const steam = fakeSteam();
  const { blackout } = await start(steam, { exit_on_button: true });
  blackout.turn(true);
  steam.press(1, 'vgp_onbuttondown', true);  // still held from before
  steam.release(1);
  for (const button of [27, 28]) { steam.press(button); steam.release(button); }
  assert.ok(steam.black());
});

test('without the option a button changes nothing', async () => {
  const steam = fakeSteam();
  await start(steam, { on: true });
  steam.press(1); steam.release(1); steam.wake();
  assert.ok(steam.black());
});

test('waking up turns the black off only when wanted', async () => {
  const steam = fakeSteam();
  const { blackout } = await start(steam, { on: true, exit_on_wake: true });
  steam.wake();
  assert.equal(steam.black(), undefined);
  assert.equal(blackout.get().on, false);
});

test('the panel shows a sound problem and why the controls cannot stay active', async () => {
  const steam = fakeSteam();
  const { panel } = await start(steam, { on: true, exit_on_button: true, keep_controls: true, sound_error: 'It could not be muted.' });
  assert.ok(findText(panel(), 'It could not be muted.'));
  const keep = toggle(panel(), 'Keep controls active');
  assert.equal(keep.props.disabled, true);
  assert.match(toggle(panel()).props.description, /Any button turns it off\./);
});

/** Passes the time in the steps of the plugin's own checks. */
const pass = async (h, seconds) => { for (let i = 0; i < seconds; i += 2) { h.advance(2000); await settle(); } };

test('without input the screen turns black by itself, and any button or touch brings it back', async () => {
  for (const input of ['button', 'touch', 'system']) {
    const steam = fakeSteam();
    const { h, blackout, panel } = await start(steam, { auto_black: true, auto_minutes: 1, keep_controls: true });
    await pass(h, 56);
    assert.equal(steam.black(), undefined);
    await pass(h, 8);
    assert.ok(steam.black(), input);
    assert.equal(steam.closed, 1);  // an open menu would lie over the black
    assert.deepEqual(h.calls.find(c => c.name === 'set_on').args, [true, true]);
    assert.match(toggle(panel()).props.description, /Any button or touch turns it off\./);
    if (input === 'button') { assert.equal(steam.press(2), 'swallowed'); steam.release(2); }
    if (input === 'touch') steam.black().onclick();
    if (input === 'system') assert.equal(steam.press(28), 'passed');
    assert.equal(steam.black(), undefined, input);
    assert.equal(blackout.get().on, false);
    await pass(h, 30);
    assert.equal(steam.black(), undefined);
  }
});

test('input, a game and sleep start the time anew', async () => {
  const steam = fakeSteam();
  const { h } = await start(steam, { auto_black: true, auto_minutes: 1 });
  for (const use of [
    () => [...steam.inputs][0](), () => steam.move('pointerdown'), () => steam.move('keydown'),
    () => steam.move('mousemove', { movementX: 3, movementY: 0 }),
  ]) { await pass(h, 50); use(); }
  await pass(h, 50);
  assert.equal(steam.black(), undefined);
  steam.game = true;
  await pass(h, 600);
  assert.equal(steam.black(), undefined);
  steam.game = false;
  await pass(h, 50);
  assert.equal(steam.black(), undefined);
  steam.move('mousemove', { movementX: 0, movementY: 0 });  // the page moved, not the mouse
  await pass(h, 14);
  assert.ok(steam.black());
});

test('an automatic black ends when a game starts; one turned on by hand stays', async () => {
  for (const auto of [true, false]) {
    const steam = fakeSteam();
    const { h } = await start(steam, { on: true, auto, auto_black: true });
    steam.game = true;
    await pass(h, 4);
    assert.equal(!!steam.black(), !auto);
    if (!auto) { steam.black().onclick(); assert.ok(steam.black()); }
  }
});

test('without the option nothing listens; without Steam\'s word nothing turns on by itself', async () => {
  const steam = fakeSteam();
  const off = await start(steam, { auto_minutes: 1 });
  await pass(off.h, 120);
  assert.equal(steam.black(), undefined);
  assert.equal(steam.inputs.size + steam.listeners.length, 0);
  const deaf = fakeSteam();
  deaf.globals.SteamClient = {};
  const { h, panel } = await start(deaf, { auto_black: true, auto_minutes: 1 });
  await pass(h, 120);
  assert.equal(deaf.black(), undefined);
  assert.ok(findText(panel(), 'This version of Steam does not say when the console is used.'));
});

test('removing the plugin stops the automatic black', async () => {
  const steam = fakeSteam();
  const { h, plugin } = await start(steam, { auto_black: true, auto_minutes: 1 });
  await pass(h, 10);
  assert.equal(steam.inputs.size, 1);
  plugin.onDismount();
  assert.equal(steam.inputs.size + steam.listeners.length, 0);
  await pass(h, 120);
  assert.equal(steam.black(), undefined);
});

test('the first button after a touch, which comes only as a message, also turns the black off', async () => {
  const steam = fakeSteam();
  const { h, blackout } = await start(steam, { exit_on_button: true });
  const press = () => { steam.message(0, true); steam.message(0, false); h.advance(100); };
  steam.message(0, true);
  blackout.turn(true);
  steam.message(0, false);  // the press that turned it on
  h.advance(100);
  assert.ok(steam.black());
  steam.menu = 2;  // pressed in the Quick Access Menu above the black
  steam.message(1, true);
  steam.menu = 0;
  steam.message(1, false);
  h.advance(100);
  assert.ok(steam.black());
  press();
  assert.equal(steam.black(), undefined);
  assert.equal(steam.inputs.size, 0);
  // both sources: one exit, and a black turned on right after it stays
  blackout.turn(true);
  steam.press(1); steam.message(0, true); steam.release(1); steam.message(0, false);
  blackout.turn(true);
  h.advance(100);
  assert.ok(steam.black());
});

test('a newer release is offered on the main page, and About asks for exactly that version', async () => {
  const steam = fakeSteam();
  const { h, panel } = await start(steam);
  panel(); await settle(); h.respond('get_state', ok()); await settle();
  h.respond('updates_check', { ok: true, current_version: '0.1.0', latest_version: '1.0.0', update_available: true, download_available: true,
    size: 2e6, url: 'https://github.com/x.zip', sha256: 'a'.repeat(64), plugin: 'Decky Blackout' });
  await settle();
  assert.ok(findText(panel(), '1.0.0'));
  const link = all(panel()).filter(e => e.props?.onClick || e.props?.onActivate).find(e => findText(e, 'Version 0.1.0 · updates'));
  (link.props.onClick ?? link.props.onActivate)();
  const button = all(panel()).filter(e => e.props?.onClick).find(e => findText(e, 'Update to 1.0.0'));
  button.props.onClick();
  await settle();
  assert.deepEqual(h.calls.filter(c => c.name === 'updates_download').map(c => c.args), [['1.0.0']]);
});

test('a clock set back keeps the black reported and the automatic black on time', async () => {
  for (const auto of [false, true]) {
    const steam = fakeSteam();
    const { h, reports } = await start(steam, auto ? { auto_black: true, auto_minutes: 1 } : { on: true, mute_sound: true });
    await pass(h, 20);
    const before = reports().length;
    const { now } = h.window.Date;
    h.window.Date.now = () => now() - 3_600_000;  // the network corrects a clock that was an hour ahead
    await pass(h, 64);
    if (auto) assert.ok(steam.black());
    else assert.ok(reports().length - before >= 6);  // unreported for 25 s, the backend gives the sound back
  }
});
