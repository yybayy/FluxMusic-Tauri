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
