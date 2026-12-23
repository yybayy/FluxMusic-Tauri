const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const app = fs.readFileSync(require.resolve("../web/app.js"), "utf8");
function load(name, next, globals = {}) {
  const start = app.indexOf("  function " + name + "(");
  return vm.runInNewContext(app.slice(start, app.indexOf("  function " + next + "(", start)) + "\n" + name, globals);
}

test("pointer menus stay inside all four corners and preserve interior coordinates", () => {
  const position = load("menuPosition", "bindContext");
  for (const x of [0, 100, 800]) for (const y of [0, 100, 600]) {
    const [left, top] = position(x, y, 260, 400, 800, 600);
    assert.ok(left >= 6 && left + 260 <= 794 && top >= 6 && top + 400 <= 594);
    if (x === 100) assert.equal(left, x);
    if (y === 100) assert.equal(top, y);
  }
});

test("recent queries tolerate damaged preferences, promote duplicates and cap at ten", () => {
  const recent = load("recentQueries", "submitQuery", { J: (s, fallback) => {
    try { return JSON.parse(s); } catch { return fallback; }
  } });
  assert.deepEqual([...recent("{")], []);
  assert.deepEqual([...recent('["a",null,1,"b"]', "b")], ["b", "a"]);
  const rows = Array.from({ length: 12 }, (_, i) => String(i));
  assert.deepEqual([...recent(JSON.stringify(rows), "11")], ["11", ...rows.slice(0, 9)]);
});

test("queue menu targets the selected duplicate and ignores a later revision", () => {
  const song = { id: "yt:1", title: "A" };
  const calls = [];
  let items;
  const globals = {
    DESKTOP: true, arev: 1, qrev: 3, queue: [{...song}, song], lib: [],
    likedNow: () => false, artistKey: () => "", hiddenSongs: new Map(),
    FM: { jump: i => calls.push(["jump", i]), remove: i => calls.push(["remove", i]) },
    menu: data => { items = data.items; }
  };
  load("openSongMenu", "pickList", globals)(song, { kind: "queue", k: 1, rev: 3 });
  items[0].fn();
  items.find(it => it.danger).fn();
  globals.qrev++;
  items.find(it => it.danger).fn();
  assert.deepEqual(calls, [["jump", 1], ["remove", 1]]);
});

test("late search results cannot replace a newer request for the same query", async () => {
  const pending = [], saved = [];
  const noop = () => {};
  const element = { value: "rock", blur: noop, replaceChildren: noop };
  const globals = {
    $: () => element, DESKTOP: true, MODE: "yt", S: { online: true }, tab: "search",
    hints: { remember: q => saved.push(q) }, closePlayer: noop, closeSettings: noop,
    closeSheetAll: noop, renderSearch: noop, spinner: noop, sFilter: "all",
    searchGeneration: 0, sLastQ: "", sLastF: "", sResults: [], sAll: null,
    call: () => new Promise(resolve => pending.push(resolve))
  };
  const start = app.indexOf("  function doSearch(");
  const end = app.indexOf('  $("#s-form").addEventListener', start);
  const search = vm.runInNewContext(app.slice(start, end) + "\ndoSearch", globals);
  search(false, true);
  search(); // Filter refreshes and provider switches must not record the query again.
  pending[1]({ items: [{ id: "new" }] });
  await Promise.resolve();
  pending[0]({ items: [{ id: "old" }] });
  await Promise.resolve();
  assert.deepEqual(saved, ["rock"]);
  assert.equal(globals.sResults[0].id, "new");
});
