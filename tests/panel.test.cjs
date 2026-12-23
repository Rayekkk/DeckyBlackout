// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// The real panel and overlay code against a small stand-in for Steam's window and its composition requests.
const test = require('node:test');
const assert = require('node:assert/strict');
const { harness, all, find, findText, settle } = require('./frontend_harness.cjs');

const base = { on: false, strength: 100, keep_controls: false, after_restart: false, exit_on_button: false, exit_on_touch: false, exit_on_wake: false,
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
  /** What the page under the black got. */
  steam.under = [];
  /** Fingers on the black. As in a browser, they stay with it when it is gone, and one finger that did not move is followed
   *  by a click, unless its end was prevented: on whatever is under the finger by then. */
  steam.touch = (black = steam.black()) => {
    const on = new Map();
    let click = false;
    const send = (type, id, cancelable = true) => {
      const event = { type, cancelable, currentTarget: black, changedTouches: [{ identifier: id, ...on.get(id) }], prevented: false,
        preventDefault() { this.prevented = true; } };
      if (type === 'touchend') on.delete(id);
      black[`on${type}`]({ ...event, targetTouches: [...on.keys()], preventDefault: () => { event.prevented = true; } });
      return event.prevented;
    };
    return { down(id = 0, clientX = 100, clientY = 100) { on.set(id, { clientX, clientY }); click = on.size === 1; send('touchstart', id); },
      move(id, clientX, clientY = 100) { on.set(id, { clientX, clientY }); click = false; return send('touchmove', id); },
      up(id = 0, cancelable) {
        const prevented = send('touchend', id, cancelable);
        if (click && !prevented) for (const name of ['mousedown', 'click']) steam.black() ? steam.black()[`on${name}`]() : steam.under.push(name);
        return prevented;
      } };
  };
  /** One finger on the black and off it again; `between` happens while it is down. */
  steam.tap = between => { const finger = steam.touch(); finger.down(); between?.(); return finger.up(); };
  steam.click = between => { const black = steam.black(); black.onmousedown(); between?.(); black.onclick(); };
  steam.inputs = new Set();
  steam.message = (code, down) => { for (const fn of [...steam.inputs]) fn(0, code, down); };
  steam.globals = { SteamClient: { Input: { RegisterForControllerInputMessages: fn => { steam.inputs.add(fn); return { unregister: () => steam.inputs.delete(fn) }; } } },
    SleepManager: { RegisterForNotifyResumeFromSuspend: fn => { steam.wake = fn; return () => { steam.wake = undefined; }; } },
    SteamUIStore: { WindowStore: { GamepadUIMainWindowInstance: instance } },
    document: newWindow().document };
  steam.ui = { Router: { get MainRunningApp() { return steam.game ? { appid: 1 } : null; } }, findSP: () => instance.BrowserWindow,
    getGamepadNavigationTrees: () => [{ m_window: instance.BrowserWindow }, {}],
    Navigation: { CloseSideMenus: () => { steam.closed = (steam.closed ?? 0) + 1; steam.menu = 0; } } };
  return steam;
}

/** The started plugin; `state` answers the first read (null: the backend stays silent). */
async function start(steam, state = {}, responses = { report_screen: { ok: true } }) {
  const h = harness({ ui: steam.ui, globals: steam.globals, keep: ['Content'], responses });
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
  assert.equal(steam.black().style.opacity, '1');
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

// As Decky rejects a call into a plugin whose backend ended: no message, only the traceback of main.py.
const stopped = Object.assign(new Error(''), { pythonTraceback: "Traceback (most recent call last):\n" +
  "Exception: The plugin's backend stopped. Restart Decky; if it stops again, the Decky log says why.\n" });
const dead = [['no reason', {}], ['a stopped backend', stopped]];
for (const [what, error] of dead) test(`a dead backend is named in the panel and the toast: ${what}`, async () => {
  const steam = fakeSteam();
  const { panel, h, blackout } = await start(steam);
  blackout.turn(true);
  await settle();
  h.fail('set_on', error);
  await settle();
  assert.ok(steam.black());
  assert.match(h.toasts[0].body, /backend/);
  assert.ok(findText(toggle(panel()), 'Changes last until the next restart.'));
  // an option goes back, so nothing of it lasts
  toggle(panel(), 'Mute sound').props.onChange(true);
  await settle();
  assert.equal(toggle(panel(), 'Mute sound').props.checked, true, 'it moves at once');
  h.fail('set_option', error);
  await settle();
  assert.equal(toggle(panel(), 'Mute sound').props.checked, false);
  assert.ok(findText(toggle(panel(), 'Mute sound'), 'Restart Decky.'));
  assert.equal(findText(toggle(panel(), 'Mute sound'), 'Changes last'), undefined);
  assert.ok(h.toasts.every(t => !/Changes last/.test(t.body)));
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
  assert.equal(toggle(panel()).props.description, 'The console keeps working.');
  assert.equal(reports().at(-1), 'game');
  steam.game = false;
  h.advance(1000);
  await settle();
  assert.equal(findText(panel(), 'This version of Steam'), undefined);
  assert.equal(reports().at(-1), 'covered');
  toggle(panel()).props.onChange(false);
  assert.equal(toggle(panel()).props.description, "Covers Steam's own screens. The console keeps working.");
});

test('a game that comes to the front is noticed within a second', async () => {
  const steam = fakeSteam({ game: true });
  const { panel, reports, h } = await start(steam, { on: true });
  steam.hidden = true;
  h.advance(1000);
  await settle();
  assert.ok(findText(panel(), 'Steam is not showing the black over the game right now.'));
  assert.equal(toggle(panel()).props.description, 'The console keeps working.');
  assert.equal(reports().at(-1), 'game');
  toggle(panel()).props.onChange(false);
  assert.match(toggle(panel()).props.description, /also a running game/);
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
  assert.equal(toggle(panel()).props.description, 'The console keeps working.');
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

test('a touch turns the black off when it ends, and nothing under the black gets it', async () => {
  for (const game of [true, false]) {
    const steam = fakeSteam({ game });
    const { blackout, panel, h } = await start(steam, { on: true, exit_on_touch: true });
    assert.match(toggle(panel()).props.description, /A touch turns it off\./);
    h.advance(1000);
    steam.tap(() => {
      // the finger is still down: Steam and the game stay cut off
      assert.equal(steam.black().style.pointerEvents, 'auto');
      assert.equal(steam.counts[2], 1);
    });
    assert.equal(steam.black(), undefined);
    assert.deepEqual(steam.under, []);
    assert.equal(blackout.get().on, false);
    assert.deepEqual(steam.counts, [0, 0, 0, 0, 0]);
  }
});

test('a long touch, several fingers and a mouse end the black too, a swipe does not', async () => {
  for (const auto of [false, true]) {
    const steam = fakeSteam();
    const { h, blackout } = await start(steam, { on: true, auto, exit_on_touch: true });
    const again = () => { assert.equal(steam.black(), undefined); blackout.turn(true); h.advance(1000); };
    h.advance(1000);
    assert.equal(steam.black().style.touchAction, 'none');
    assert.equal(steam.tap(() => h.advance(3000)), true);  // prevented: no late click for what is under the black
    if (auto) { assert.equal(steam.black(), undefined); continue; }
    again();
    steam.click(() => h.advance(3000));
    again();
    let hand = steam.touch();  // a thumb that rests, and moves a little, while another finger taps twice
    hand.down(0);
    assert.equal(hand.move(0, 125), true);  // prevented, or its end could not be
    for (const id of [1, 2]) { hand.down(id, 500); assert.equal(hand.up(id), false); assert.ok(steam.black()); }
    hand.up(0);
    again();
    hand = steam.touch();
    hand.down(0); hand.move(0, 100, 160); hand.move(0, 100, 100);
    assert.equal(hand.up(0), true);
    assert.ok(steam.black(), 'a swipe');
    hand.down(0); hand.up(0);
    again();
    hand = steam.touch();
    hand.down(0); hand.up(0, false);  // cannot be prevented: the click that comes still finds the black, and ends it
    again();
    assert.deepEqual(steam.under, []);
  }
});

test('a finger left on a black that a button turned off presses nothing under it', async () => {
  const steam = fakeSteam();
  const { h } = await start(steam, { on: true, exit_on_button: true });
  h.advance(1000);
  steam.tap(() => { steam.press(); steam.release(); assert.equal(steam.black(), undefined); });
  assert.deepEqual(steam.under, []);
});

test('a finger left on a black that is gone does not end the next one', async () => {
  const steam = fakeSteam();
  const { h, blackout } = await start(steam, { on: true, exit_on_touch: true });
  h.advance(1000);
  const finger = steam.touch();
  finger.down();
  blackout.turn(false); blackout.turn(true);
  steam.touch().down();
  finger.up();
  assert.ok(steam.black());
});

test('a menu open under one of several fingers makes the whole touch not count', async () => {
  const steam = fakeSteam();
  const { h } = await start(steam, { on: true, exit_on_touch: true });
  steam.menu = 2;
  h.advance(300);
  const hand = steam.touch();
  hand.down(0);
  steam.menu = 0;
  h.advance(1000);
  hand.down(1); hand.up(1); hand.up(0);
  assert.ok(steam.black());
  steam.tap();
  assert.equal(steam.black(), undefined);
});

test('a long press opens no menu of its own', async () => {
  const steam = fakeSteam();
  await start(steam, { on: true });
  let prevented = false;
  steam.black().oncontextmenu({ preventDefault: () => { prevented = true; } });
  assert.ok(prevented);
});

test('without the option a touch changes nothing, also beside the one for buttons', async () => {
  const steam = fakeSteam();
  const { h, panel } = await start(steam, { on: true, exit_on_button: true });
  assert.match(toggle(panel()).props.description, /Any button turns it off\./);
  h.advance(1000);
  steam.tap();
  assert.ok(steam.black());
});

test('the touch that turns the black on or closes a menu does not turn it off', async () => {
  const steam = fakeSteam();
  const { h, blackout } = await start(steam, { exit_on_touch: true });
  const stays = why => { assert.ok(steam.black(), why); };
  steam.menu = 2;  // the switch in the Quick Access Menu
  blackout.turn(true);
  steam.black().onclick();
  stays('its end reaches the black');
  for (const menu of [1, 2]) {  // Steam's menu, Quick Access
    steam.menu = menu;
    h.advance(300);
    steam.tap();
    stays(`menu ${menu} open`);
    steam.tap(() => { steam.menu = 0; });
    stays(`menu ${menu} closes when the finger lands`);
    steam.menu = menu;
    h.advance(300);
    steam.tap(() => { steam.menu = 0; h.advance(1000); });
    stays(`menu ${menu} closes and the finger stays`);
    h.advance(1000);
    steam.menu = menu;
    h.advance(300);
    steam.menu = 0;  // closed before the touch arrives here
    h.advance(50);
    steam.tap();
    stays(`menu ${menu} has just closed`);
    h.advance(1000);
  }
  steam.tap(() => { steam.menu = 2; });
  stays('a swipe that opens a menu');
  steam.menu = 0;
  h.advance(1000);
  steam.tap();
  assert.equal(steam.black(), undefined);
  assert.equal(h.intervals.filter(t => !t.done && t.ms < 1000).length, 0);
});

test('a touch or click on the black beside an open menu closes the menu, and the black stays', async () => {
  for (const exit_on_touch of [true, false]) {
    for (const menu of [1, 2]) {  // Steam's menu, Quick Access
      const steam = fakeSteam();
      const { h, blackout } = await start(steam, { on: true, exit_on_touch });
      const open = () => { h.advance(1000); steam.menu = menu; h.advance(300); steam.closed = 0; };
      const swipe = () => { const finger = steam.touch(); finger.down(); finger.move(0, 200); finger.up(); };
      const beside = () => {  // a thumb that rested on the black before the menu opened
        steam.menu = 0;
        h.advance(1000);
        const hand = steam.touch();
        hand.down(0);
        steam.menu = menu;
        hand.down(1); hand.up(1); hand.up(0);
      };
      for (const use of [() => steam.tap(), () => steam.tap(() => h.advance(1000)), () => steam.click(), beside]) {
        open();
        use();
        assert.equal(steam.closed, 1);
        assert.ok(steam.black());
      }
      open();
      swipe();
      assert.equal(steam.closed, 0, 'a swipe');
      steam.menu = 0;
      h.advance(1000);
      steam.tap(() => { steam.menu = menu; });
      assert.equal(steam.closed, 0, 'a menu opened with a button while a finger rests on the black');
      steam.menu = 0;
      steam.tap();
      assert.equal(steam.closed, 0, 'a menu that has just closed');
      steam.menu = menu;  // the switch in the menu turns the black on, and its click ends on the black
      blackout.turn(false);
      blackout.turn(true);
      steam.black().onclick();
      assert.equal(steam.closed, 0, 'the touch that turns the black on');
      assert.ok(steam.black());
    }
  }
});

test('a Steam that does not tell of its menus gets no exit by touch', async () => {
  const steam = fakeSteam();
  steam.instance.MenuStore = undefined;
  const { h } = await start(steam, { on: true, exit_on_touch: true });
  h.advance(1000);
  steam.tap();
  assert.ok(steam.black());
});

test('the controls are not kept active while a touch or a button turns the black off', async () => {
  for (const [over, kept] of [[{ exit_on_touch: true }, false], [{ exit_on_button: true }, false], [{}, true]]) {
    const steam = fakeSteam({ game: true });
    const { panel } = await start(steam, { on: true, keep_controls: true, ...over });
    assert.equal(steam.black().style.pointerEvents, kept ? 'none' : 'auto');
    assert.deepEqual(steam.counts, kept ? [0, 1, 0, 0, 0] : [0, 0, 1, 0, 0]);
    const keep = toggle(panel(), 'Keep controls active').props;
    assert.deepEqual([keep.disabled, keep.checked], [!kept, kept]);
    assert.match(keep.description, kept ? /still reach the game/ : /Not together with turning off with any button or a touch\./);
  }
});

test('an automatic black ends with any touch, whatever the option says and also beside a menu', async () => {
  for (const exit_on_touch of [true, false]) {
    const steam = fakeSteam();
    const { h, blackout } = await start(steam, { on: true, auto: true, exit_on_touch });
    steam.menu = 2;
    h.advance(300);
    steam.tap();
    assert.equal(blackout.get().on, false);
    assert.equal(steam.closed, undefined);  // the menu stays
  }
});

test('without the option a button changes nothing', async () => {
  const steam = fakeSteam();
  await start(steam, { on: true });
  steam.press(1); steam.release(1); steam.wake();
  assert.ok(steam.black());
});

test('waking up turns the black off, one turned on by hand only when wanted', async () => {
  // without the settings a normal screen is the safe side
  for (const [state, stays] of [[{ on: true, exit_on_wake: true }, false], [{ on: true, exit_on_wake: false }, true],
    [{ on: true, auto: true, exit_on_wake: false }, false], [null, false]]) {
    const steam = fakeSteam();
    const { blackout } = await start(steam, state);
    if (!state) blackout.turn(true);
    assert.ok(steam.black());
    steam.wake();
    assert.equal(!!steam.black(), stays, JSON.stringify(state));
    assert.equal(blackout.get().on, stays);
  }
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
    () => [...steam.inputs][0](), () => steam.move('pointerdown'), () => steam.move('keydown'), () => steam.move('wheel'),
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

test('after sleep with a PIN the black comes back only when waking up does not turn it off', async () => {
  for (const exit_on_wake of [true, false]) {
    const steam = fakeSteam();
    let locked = false;
    steam.globals.securitystore = { IsLockScreenActive: () => locked };
    const { h } = await start(steam, { on: true, exit_on_wake });
    locked = true;
    steam.wake();
    h.advance(1000);
    await settle();
    assert.equal(steam.black(), undefined);
    locked = false;
    h.advance(1000);
    await settle();
    assert.equal(!!steam.black(), !exit_on_wake);
  }
});

test('the black leaves Steam\'s PIN screen free and comes back after it', async () => {
  const steam = fakeSteam();
  let locked = false;
  steam.globals.securitystore = { IsLockScreenActive: () => locked };
  const { h, blackout, reports } = await start(steam, { on: true });
  assert.ok(steam.black());
  locked = true;
  h.advance(1000);
  await settle();
  assert.equal(steam.black(), undefined);
  assert.equal(steam.press(1), 'passed');  // the PIN is typed with buttons
  assert.deepEqual(steam.counts, [0, 0, 0, 0, 0]);
  assert.equal(blackout.get().on, true);
  assert.equal(reports().at(-1), 'off');
  locked = false;
  h.advance(1000);
  await settle();
  assert.ok(steam.black());
  assert.equal(reports().at(-1), 'covered');
});

test('an automatic black ends also at a PIN screen that is gone at once', async () => {
  const steam = fakeSteam();
  let locked = false;
  steam.globals.securitystore = { IsLockScreenActive: () => locked };
  const { h, blackout } = await start(steam, { on: true, auto: true, auto_black: true });
  assert.ok(steam.black());
  locked = true;
  h.advance(1000);  // one check of the black, none of the automatic black
  await settle();
  locked = false;
  h.advance(1000);
  await settle();
  assert.equal(steam.black(), undefined);
  assert.equal(blackout.get().on, false);
});

test('an automatic black ends at the PIN screen and does not start over it', async () => {
  const steam = fakeSteam();
  let locked = true;
  steam.globals.securitystore = { IsLockScreenActive: () => locked };
  const { h, blackout } = await start(steam, { on: true, auto: true, auto_black: true, auto_minutes: 1 });
  await pass(h, 4);
  assert.equal(blackout.get().on, false);
  h.respond('set_on', ok({ auto_black: true, auto_minutes: 1 }));
  await settle();
  await pass(h, 120);
  assert.equal(blackout.get().on, false);
  locked = false;
  await pass(h, 50);
  assert.equal(steam.black(), undefined);  // the time starts anew
  await pass(h, 14);
  assert.ok(steam.black());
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
  const saves = () => h.calls.filter(c => c.name === 'set_on').map(c => c.args);
  toggle(panel()).props.onChange(true);
  await settle();
  h.respond('set_on', ok({ on: true }));
  await settle();
  assert.ok(steam.black());
  const link = all(panel()).filter(e => e.props?.onClick || e.props?.onActivate).find(e => findText(e, 'Version 0.1.0 · updates'));
  (link.props.onClick ?? link.props.onActivate)();
  await settle();
  assert.equal(steam.black(), undefined);  // it would hide the list of channels and every window About opens
  const button = all(panel()).filter(e => e.props?.onClick).find(e => findText(e, 'Update to 1.0.0'));
  button.props.onClick();
  await settle();
  assert.deepEqual(h.calls.filter(c => c.name === 'updates_download').map(c => c.args), [['1.0.0', 'stable']]);
  assert.equal(steam.black(), undefined);  // it would hide Decky's install window
  assert.deepEqual(saves(), [[true, false], [false, false]]);
});

test('the update channel chosen in About goes with every check and download', async () => {
  const { h, panel } = await start(fakeSteam());
  const newer = latest_version => ({ ok: true, current_version: '0.1.0', latest_version, update_available: true, download_available: true });
  const args = name => h.calls.filter(c => c.name === name).map(c => c.args);
  const press = text => { const e = all(panel()).filter(n => n.props?.onClick || n.props?.onActivate).find(n => findText(n, text));
    (e.props.onClick ?? e.props.onActivate)(); };
  h.respond('updates_check', newer('1.0.0'));
  await settle();
  press('Version 0.1.0 · updates');
  press('Update to 1.0.0');
  await settle();
  h.respond('updates_download', { ok: false, error: 'The disk is full.' });
  await settle();
  find(panel(), 'DropdownItem', 'Update channel').props.onChange({ data: 'beta' });
  h.respond('updates_check', newer('1.1.0-pre.1'));
  await settle();
  press('Update to 1.1.0-pre.1');
  await settle();
  assert.deepEqual(args('updates_check'), [['stable'], ['beta']]);
  assert.deepEqual(args('updates_download'), [['1.0.0', 'stable'], ['1.1.0-pre.1', 'beta']]);
});

test('the black that turned on during a long download does not hide the install window', async () => {
  for (const seconds of [70, 50]) {
    const steam = fakeSteam();
    const { h, panel } = await start(steam, { auto_black: true, auto_minutes: 1 });
    panel(); await settle(); h.respond('get_state', ok({ auto_black: true, auto_minutes: 1 })); await settle();
    h.respond('updates_check', { ok: true, current_version: '0.1.0', latest_version: '1.0.0', update_available: true, download_available: true,
      size: 2e6, url: 'https://github.com/x.zip', sha256: 'a'.repeat(64), plugin: 'Decky Blackout' });
    await settle();
    const link = all(panel()).filter(e => e.props?.onClick || e.props?.onActivate).find(e => findText(e, 'Version 0.1.0 · updates'));
    (link.props.onClick ?? link.props.onActivate)();
    all(panel()).filter(e => e.props?.onClick).find(e => findText(e, 'Update to 1.0.0')).props.onClick();
    await settle();
    await pass(h, seconds);
    assert.equal(!!steam.black(), seconds === 70);
    h.respond('updates_download', { ok: true, path: '/home/deck/Downloads/x.zip', plugin: 'Decky Blackout', version: '1.0.0', sha256: 'a'.repeat(64) });
    await settle();
    assert.equal(steam.black(), undefined);
    await pass(h, 50);
    assert.equal(steam.black(), undefined);  // the time starts anew
  }
});

test('a download left behind by a change of the channel does not turn the black off when it ends', async () => {
  const newer = latest_version => ({ ok: true, current_version: '0.1.0', latest_version, update_available: true, download_available: true });
  const zip = version => ({ ok: true, path: '/home/deck/Downloads/x.zip', plugin: 'Decky Blackout', version, sha256: 'a'.repeat(64) });
  // the new channel is only checked, or its own download runs already; back on the first channel the names are the same
  for (const [channels, again] of [[['beta'], false], [['beta'], true], [['beta', 'stable'], true]]) {
    const steam = fakeSteam();
    const { h, panel, blackout } = await start(steam);
    const press = text => { const e = all(panel()).filter(n => n.props?.onClick || n.props?.onActivate).find(n => findText(n, text));
      (e.props.onClick ?? e.props.onActivate)(); };
    h.respond('updates_check', newer('1.0.0'));
    await settle();
    press('Version 0.1.0 · updates');
    press('Update to 1.0.0');
    await settle();
    for (const channel of channels) {
      find(panel(), 'DropdownItem', 'Update channel').props.onChange({ data: channel });
      await settle();
      h.respond('updates_check', newer('1.0.0'));
      await settle();
    }
    if (again) { press('Update to 1.0.0'); await settle(); }
    blackout.turn(true);
    await settle();
    h.respond('updates_download', zip('1.0.0'));  // the old one
    await settle();
    assert.ok(steam.black(), `${channels} ${again}`);
    if (!again) continue;
    h.respond('updates_download', zip('1.0.0'));
    await settle();
    assert.equal(steam.black(), undefined, 'the install window opens now');
  }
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

test('every switch and slider reaches the backend, and a refusal is said under it', async () => {
  const steam = fakeSteam();
  const { h, panel } = await start(steam, { auto_black: true });
  panel(); await settle(); h.respond('get_state', ok({ auto_black: true })); await settle();
  const refused = { ok: false, error: 'No space', state: { ...base, auto_black: true } };
  for (const [label, name, on] of [['Turn on when not used', 'auto_black', false], ['With any button', 'exit_on_button', true],
    ['When the console wakes up', 'exit_on_wake', true], ['With a touch', 'exit_on_touch', true], ['Mute sound', 'mute_sound', true], ['Mute microphone', 'mute_microphone', true],
    ['Keep controls active', 'keep_controls', true], ['Return after a console restart', 'after_restart', true]]) {
    toggle(panel(), label).props.onChange(on);
    assert.equal(toggle(panel(), label).props.checked, on, label);  // at once
    await settle();
    assert.deepEqual(h.respond('set_option', refused).args, [name, on]);
    await settle();
    assert.equal(toggle(panel(), label).props.checked, !on, label);
    assert.ok(findText(toggle(panel(), label), 'No space'), label);
  }
  for (const [label, name] of [['Strength', 'set_strength'], ['After', 'set_auto_minutes']]) {
    const slider = () => find(panel(), 'SliderField', label);
    for (const value of [30, 40, 50]) slider().props.onChange(value);
    h.advance(300);
    await settle();
    assert.deepEqual(h.respond(name, refused).args, [50]);
    await settle();
    assert.deepEqual(h.calls.filter(c => c.name === name).length, 1);
    assert.ok(findText(slider(), 'No space'), label);
  }
});

test('the panel says that the controls are blocked also under a darker picture', async () => {
  const { panel } = await start(fakeSteam(), { strength: 40 });
  assert.match(find(panel(), 'SliderField', 'Strength').props.description, /Touch and buttons are blocked at any strength/);
});

test('the panel offers only what works: no time without the automatic black, no controls beside any button', async () => {
  const steam = fakeSteam();
  const { panel } = await start(steam, { exit_on_button: true, keep_controls: true });
  assert.equal(find(panel(), 'SliderField', 'After'), undefined);
  assert.equal(toggle(panel(), 'Keep controls active').props.checked, false);
});

test('a retry reads the settings that could not be read', async () => {
  const steam = fakeSteam();
  const { h, panel } = await start(steam, null);
  panel();
  await settle();
  h.fail('get_state');
  await settle();
  while (h.calls.some(c => c.name === 'get_state' && !c.settled)) { h.fail('get_state'); await settle(); }
  const retry = all(panel()).find(n => n.props?.onClick && findText(n, 'Try again'));
  retry.props.onClick();
  await settle();
  h.respond('get_state', ok({ strength: 60 }));
  await settle();
  assert.equal(find(panel(), 'SliderField', 'Strength').props.value, 60);
});

test('without the settings the panel still offers the update', async () => {
  const steam = fakeSteam();
  const { h, panel } = await start(steam, null);
  const check = () => all(panel()).find(n => n.props?.onClick && findText(n, 'Check for updates'));
  assert.equal(check(), undefined);  // still loading
  while (h.calls.some(c => c.name === 'get_state' && !c.settled)) { h.fail('get_state'); await settle(); }
  assert.ok(find(panel(), 'Field', 'Settings unavailable'));
  assert.ok(find(panel(), 'Field', 'Installed version 0.0.0-test'));
  h.respond('updates_check', { ok: true, current_version: '0.1.0', latest_version: '1.0.0', update_available: true, download_available: true });
  await settle();
  all(panel()).find(n => n.props?.onClick && findText(n, 'Update to 1.0.0')).props.onClick();
  await settle();
  assert.deepEqual(h.calls.filter(c => c.name === 'updates_download').map(c => c.args), [['1.0.0', 'stable']]);
  h.respond('updates_download', { ok: false, error: 'The disk is full.' });
  await settle();
  // its list of channels would open under the black
  toggle(panel()).props.onChange(true);
  assert.ok(steam.black());
  assert.equal(check(), undefined);
  assert.match(toggle(panel()).props.description, /A touch turns it off\./);
  toggle(panel()).props.onChange(false);
  assert.ok(check());
  // the settings are read after all: About has the section
  await settle();
  const waits = name => h.calls.some(c => c.name === name && !c.settled);
  while (waits('set_on')) { h.respond('set_on', ok()); await settle(); }
  assert.ok(find(panel(), 'SliderField', 'Strength'));
  assert.equal(check(), undefined);
});

test('a backend that died since the settings were read is said in the panel, over the old settings', async () => {
  const { h, panel } = await start(fakeSteam(), { mute_sound: true });
  panel(); await settle(); h.respond('get_state', ok({ mute_sound: true })); await settle();
  const said = () => findText(panel(), 'The plugin\'s backend is not answering. Restart Decky.');
  const open = async () => { h.unmount(); panel(); await settle(); };
  assert.equal(said(), undefined);
  await open();
  h.fail('get_state', stopped);
  await settle();
  assert.equal(said().type, 'Field');
  assert.equal(toggle(panel(), 'Mute sound').props.checked, true);
  await open();
  h.respond('get_state', ok({ mute_sound: true }));
  await settle();
  assert.equal(said(), undefined);
});

test('About goes back to the panel', async () => {
  const steam = fakeSteam();
  const { panel } = await start(steam);
  const press = text => {
    const { props } = all(panel()).filter(n => n.props?.onClick || n.props?.onActivate).findLast(n => findText(n, text));
    (props.onClick ?? props.onActivate)();
  };
  press('· updates');
  assert.equal(toggle(panel()), undefined);
  press('Decky Blackout');
  assert.ok(toggle(panel()));
});

test('a closed panel is not written to, and the check every second does not draw it again', async () => {
  const steam = fakeSteam();
  const { h, blackout, panel } = await start(steam, { on: true });
  panel(); await settle(); h.respond('get_state', ok({ on: true })); await settle();
  let before = h.writes;
  h.advance(5000);
  await settle();
  assert.equal(h.writes, before);
  h.unmount();
  before = h.writes;
  blackout.turn(false);
  await settle();
  assert.equal(h.writes, before);
});

test('a black that ends while a report is on its way is reported too, so the sound comes back', async () => {
  const steam = fakeSteam();
  const { h, blackout, reports } = await start(steam, { on: true, mute_sound: true }, {});
  blackout.turn(false);
  await settle();
  assert.deepEqual(reports(), ['covered']);
  h.respond('report_screen', { ok: true });
  await settle();
  assert.deepEqual(reports(), ['covered', 'off']);
  // a backend that does not answer is not asked again at once
  blackout.turn(true);
  h.fail('report_screen');
  await settle();
  assert.equal(reports().length, 2);
});

test('an automatic black that could not be saved stays an automatic one', async () => {
  const steam = fakeSteam();
  const { h, blackout } = await start(steam);
  blackout.turn(true, true);
  await settle();
  h.respond('set_on', { ok: false, error: 'No space', state: base });
  await settle();
  void blackout.refresh();
  await settle();
  h.fail('get_state');  // the backend is gone: nothing to save to
  await settle();
  assert.equal(h.calls.filter(c => c.name === 'set_on').length, 1);
  void blackout.refresh();
  await settle();
  h.respond('get_state', ok());
  await settle();
  assert.deepEqual(h.respond('set_on', ok({ on: true, auto: true })).args, [true, true]);
});

test('sleep is not a time without input', async () => {
  const steam = fakeSteam();
  const { h } = await start(steam, { auto_black: true, auto_minutes: 1 });
  await pass(h, 50);
  const { now } = h.window.Date;
  h.window.Date.now = () => now() + 3_600_000;  // an hour passed while nothing ran
  await pass(h, 50);
  assert.equal(steam.black(), undefined);
  await pass(h, 14);
  assert.ok(steam.black());
});

test('turning the automatic black off stops the listening', async () => {
  const steam = fakeSteam();
  const { h, blackout } = await start(steam, { auto_black: true });
  await pass(h, 4);
  assert.equal(steam.inputs.size, 1);
  blackout.setOption('auto_black', false);
  await pass(h, 4);
  assert.equal(steam.inputs.size + steam.listeners.length, 0);
});

test('only open Steam windows are listened to; without any nothing turns on by itself', async () => {
  const steam = fakeSteam();
  const { h, panel } = await start(steam, { auto_black: true, auto_minutes: 1 });
  await pass(h, 4);
  const count = steam.listeners.length;
  steam.rebuild();
  await pass(h, 4);
  assert.equal(steam.listeners.length, count);
  for (const trees of [() => [], () => { throw new Error('gone'); }]) {
    steam.ui.getGamepadNavigationTrees = trees;
    await pass(h, 120);
    assert.equal(steam.black(), undefined);
    assert.ok(findText(panel(), 'does not say when the console is used'));
  }
});

test('waking up with a normal screen saves nothing', async () => {
  const steam = fakeSteam();
  const { h } = await start(steam, { exit_on_wake: true });
  steam.wake();
  await settle();
  assert.equal(h.calls.some(c => c.name === 'set_on'), false);
});

test('turning on and off leaves no timer, and removing the plugin ends the wait for a silent backend', async () => {
  const steam = fakeSteam();
  const { h, blackout } = await start(steam);
  const running = () => h.intervals.filter(t => !t.done).length;
  const before = running();
  for (let i = 0; i < 5; i++) { blackout.turn(true); blackout.turn(false); }
  assert.equal(running(), before);
  const silent = await start(fakeSteam(), null);
  silent.h.fail('get_state');
  await settle();
  silent.plugin.onDismount();
  silent.h.advance(60000);
  await settle();
  assert.equal(silent.h.calls.filter(c => c.name === 'get_state').length, 1);
});

test('a button let go just before the black was turned off and on again does not end the new one', async () => {
  const steam = fakeSteam();
  const { h, blackout } = await start(steam, { exit_on_button: true });
  blackout.turn(true);
  steam.message(0, true); steam.message(0, false);
  blackout.turn(false); blackout.turn(true);
  h.advance(500);
  assert.ok(steam.black());
});

test('a new window store gets the request, the old one gives it back', async () => {
  const steam = fakeSteam({ game: true });
  const { h, blackout } = await start(steam, { on: true });
  const counts = [0, 0, 0];
  steam.instance.CompositionStateStore = {
    AddMinimumCompositionStateRequest: level => { counts[level]++; }, RemoveMinimumCompositionStateRequest: level => { counts[level]--; },
    ChangeMinimumCompositionStateRequest: (from, to) => { counts[from]--; counts[to]++; }, GetCompositionState: () => 2,
  };
  h.advance(1000);
  assert.deepEqual([steam.counts[2], counts], [0, [0, 0, 1]]);
  blackout.turn(false);
  assert.deepEqual(counts, [0, 0, 0]);
});

test('a Steam that changed inside still gets a black, once, and nothing throws', async () => {
  const steam = fakeSteam({ game: true });
  const body = steam.instance.BrowserWindow;
  const left = body.document.createElement('div');
  left.id = 'decky-blackout';
  body.document.body.appendChild(left);  // from a plugin that was killed
  steam.instance.CompositionStateStore = { GetCompositionState: () => 3 };  // the requests are gone
  const off = [];
  steam.globals.SteamClient.Input.RegisterForControllerInputMessages = () => () => { off.push(1); };
  steam.globals.SteamUIStore = undefined;
  const { blackout } = await start(steam, { on: true });
  assert.equal(body.children.length, 1);
  assert.notEqual(body.children[0], left);
  assert.equal(blackout.get().status, 'game');  // Steam does not say more than that a game runs
  blackout.turn(false);
  assert.equal(body.children.length, 0);
  assert.equal(off.length, 1);
  const partly = fakeSteam({ game: true });
  partly.instance.CompositionStateStore = { GetCompositionState: () => 3 };
  const { blackout: other } = await start(partly, { on: true });
  assert.equal(other.get().canCoverGames, false);
});

test('updates are looked for without opening the panel', async () => {
  const { h } = await start(fakeSteam());
  h.advance(60000);
  await settle();
  assert.ok(h.calls.some(c => c.name === 'updates_check'));
});

test('a slider still being moved is saved before the settings are read again', async () => {
  const steam = fakeSteam();
  const { h, blackout } = await start(steam);
  const before = h.calls.length;
  blackout.setStrength(40);
  h.emit('changed');
  await settle();
  h.respond('set_strength', ok({ strength: 40 }));
  await settle();
  assert.deepEqual(h.calls.slice(before).map(c => c.name).filter(n => n !== 'report_screen'), ['set_strength', 'get_state']);
});

test('choosing the update channel, whose menu unmounts the panel, leaves About open', async () => {
  const { h, plugin, panel } = await start(fakeSteam());
  find(panel(), 'Field', 'About').props.onActivate();
  find(panel(), 'DropdownItem', 'Update channel').props.onMenuWillOpen(() => {});
  panel();
  assert.ok(find(h.remount(plugin.content.props), 'DropdownItem', 'Update channel'));
  assert.ok(toggle(h.remount(plugin.content.props)), 'opened by the user: the main page');
});
