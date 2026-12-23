const { test } = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const app = require("node:fs").readFileSync(require.resolve("../web/app.js"), "utf8");

test("desktop cover changes discard stale loads and sample each artwork once", () => {
  const mini = { dataset: {}, hidden: false };
  const prefs = {};
  let img, color, reads = 0;
  const ctx = {
    drawImage() { reads++; },
    getImageData() { return { data: [240, 110, 32, 255] }; },
  };
  const apply = vm.runInNewContext(
    app.slice(app.indexOf("  function artworkKey"), app.indexOf("  function artHtml")) +
    app.slice(app.indexOf("  function applyPlayerAccent"), app.indexOf("  function accentFromImg")) +
    "applyPlayerAccent", {
      DESKTOP: true, prefs, playerOpen: false, coverAccentCache: new Map(),
      coverAccentId: null, pendingAccentId: null, coverAccent: "",
      $: sel => sel === "#mini" ? mini : img,
      document: { createElement: () => ({ getContext: () => ctx }) },
      setAccent: value => { color = value; },
    });
  const song = { id: "a" };
  img = { complete: true, naturalWidth: 16 };
  apply(song);
  apply(song);
  assert.equal(color, "rgb(240 110 32)");
  assert.equal(reads, 1);
  let load;
  img = { addEventListener(type, fn) { if (type === "load") load = fn; }, naturalWidth: 16 };
  apply({ ...song, av: 2 });
  assert.equal(color, "");
  img = null;
  apply({ id: "b" });
  load();
  assert.equal(color, "");
  apply(song);
  assert.equal(color, "rgb(240 110 32)");
  prefs.playerAccent = "fixed";
  apply(song);
  assert.equal(color, "");
  prefs.playerAccent = "cover";
  apply({ id: "c" });
  assert.equal(color, "");
  assert.equal(reads, 1);
});

test("desktop motion preference overrides page timing without losing custom speed", () => {
  const media = { matches: false };
  const duration = vm.runInNewContext(
    app.slice(app.indexOf("  const reducedMotion ="), app.indexOf("  function applyAnim()")) + "ams", {
      DESKTOP: true, window: { matchMedia: () => media },
      ANIMS: [{ k: "tab", base: 200 }, { k: "over", base: 260 }],
      anim: { tab: { on: false }, over: { on: true, speed: 2 } },
    });
  assert.equal(duration("tab"), 0);
  assert.equal(duration("over"), 130);
  media.matches = true;
  assert.equal(duration("over"), 0);
  media.matches = false;
  assert.equal(duration("over"), 130);
});

test("Windows fullscreen exits before closing the player and preserves an exit on failure", () => {
  const calls = [];
  let escape, click, hidden = false, accepted = true;
  const button = {
    addEventListener(_, fn) { click = fn; },
    setAttribute(name, value) { this[name] = value; },
  };
  const source = app.slice(app.indexOf("  let playerFullscreen"), app.indexOf("  let setPage"));
  const quickSearch = { open: true };
  const close = vm.runInNewContext(source + "closePlayer", {
    DESKTOP: true, playerOpen: true, quickSearch,
    window: {
      FM_WINDOWS: true,
      FM: { playerFullscreen(on) { calls.push(on); return accepted; } },
      addEventListener(_, fn, capture) { assert.equal(capture, true); escape = fn; },
    },
    document: { createElement: () => button },
    $: () => ({ before(el) { assert.equal(el, button); } }),
    hideOver() { hidden = true; }, ico: name => name,
    scheduleVideoRect() {}, renderMini() {}, toast() {},
  });
  click();
  assert.match(button["aria-label"], /Esc/);
  escape({ key: "Escape" });
  assert.deepEqual(calls, [true]);
  quickSearch.open = false;
  let stopped = false;
  escape({ key: "Escape", preventDefault() {}, stopImmediatePropagation() { stopped = true; } });
  assert.ok(stopped);
  assert.equal(hidden, false);
  click();
  accepted = false;
  close();
  assert.equal(hidden, false);
  accepted = true;
  close();
  assert.equal(hidden, true);
  assert.deepEqual(calls, [true, false, true, false, false]);
});

test("other platforms do not install Windows player controls", () => {
  const source = app.slice(app.indexOf("  let playerFullscreen"), app.indexOf("  let setPage"));
  for (const DESKTOP of [false, true]) vm.runInNewContext(source, { DESKTOP, window: {} });
});

test("mini window waits for fullscreen exit and keeps the dialog on restore failure", () => {
  const calls = [];
  let accepted = false;
  const source = app.slice(app.indexOf("  function setFloatingPlayer"), app.indexOf("  if (DESKTOP && window.FM_WINDOWS)", app.indexOf("  function setFloatingPlayer")));
  const context = {
    window: { FM: { playerMini(on) { calls.push(on); return accepted; } } },
    playerFullscreen: true, setPlayerFullscreen: () => false,
    floatingPlayer: { showModal() { this.open = true; }, close() { this.open = false; } },
    S: { pos: 500 }, $: () => ({ focus() {} }), toast() {},
    renderFloatingPlayer() {}, paintProgress() {}, syncVideoRect() {}, scheduleVideoRect() {},
  };
  const change = vm.runInNewContext(source + "setFloatingPlayer", context);
  change(true);
  assert.deepEqual(calls, []);
  context.playerFullscreen = false;
  change(true);
  assert.ok(!context.floatingPlayer.open);
  accepted = true;
  change(true);
  assert.ok(context.floatingPlayer.open);
  accepted = false;
  change(false);
  assert.ok(context.floatingPlayer.open);
  accepted = true;
  change(false);
  assert.equal(context.floatingPlayer.open, false);
  assert.deepEqual(calls, [true, true, false, false]);
});

test("seek preview clamps to the bar and follows its viewport offset", () => {
  const fraction = vm.runInNewContext(app.slice(app.indexOf("  function seekFraction"),
    app.indexOf("  function quickResults")) + "seekFraction");
  const rect = { left: 125, width: 400 };
  assert.equal(fraction(100, rect), 0);
  assert.equal(fraction(225, rect), 0.25);
  assert.equal(fraction(550, rect), 1);
  assert.equal(fraction(150, { left: 125, width: 0 }), 0);
});
