const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const source = file => fs.readFileSync(require.resolve("../" + file), "utf8");
const shim = source("fm-shim.js");
const app = source("web/app.js");

test("Android retains synchronous state and callback requests", () => {
  const calls = [];
  class XMLHttpRequest {
    open(method, path, async) { calls.push([path, async]); }
    setRequestHeader() {}
    getResponseHeader() {}
    send() { this.status = 200; this.responseText = "{}"; this.onload?.(); }
  }
  const window = { FMcb: (id, result) => calls.push([id, result]) };
  vm.runInNewContext(shim, { window, XMLHttpRequest });
  assert.equal(window.FMRead, undefined);
  assert.equal(window.FM.state(), "{}");
  window.FM.search(7, "test");
  assert.deepEqual(calls, [["/fm/state", false], ["/fm/search", true], [7, "{}"]]);
});

test("desktop rejects malformed data, failed requests and timeout", async () => {
  let expire;
  const ctx = {
    window: { FM_DESKTOP: true }, AbortController, clearTimeout() {},
    setTimeout(fn, ms) { assert.equal(ms, 5000); expire = fn; },
  };
  vm.runInNewContext(shim, ctx);
  const read = ctx.window.FMRead;
  ctx.fetch = async () => ({ ok: false });
  await assert.rejects(read("state"), { bağlantıyok: true });
  ctx.fetch = async () => ({ ok: true, json: async () => [] });
  await assert.rejects(read("state"), { bağlantıyok: true });
  ctx.fetch = (_, { signal }) => new Promise((_, reject) => signal.addEventListener("abort", () => reject()));
  const pending = read("state");
  expire();
  await assert.rejects(pending, { bağlantıyok: true });
});

test("only complete current snapshots render, hidden requests update media only", async () => {
  const applied = [], media = [];
  const ctx = {
    AbortController, document: { hidden: false }, window: {},
    lrev: 1, qrev: 1, arev: 1, screv: 1, prefs: {},
    applySnapshot: s => applied.push(s.pos), mediaTick: s => media.push(s.pos),
    schedulePoll() {}, showErr: assert.fail,
  };
  // Exercise the production polling function without constructing the WebView DOM.
  vm.runInNewContext(app.slice(app.indexOf("  let pendingRead ="), app.indexOf("  function poll()")), ctx);
  const state = { playing: true, lrev: 1, qrev: 1, arev: 1, screv: 1 };
  let release;
  ctx.window.FMRead = () => new Promise(resolve => { release = resolve; });
  const stale = ctx.refreshDesktop();
  ctx.window.FMRead = async () => ({ ...state, pos: 2 });
  await ctx.refreshDesktop();
  release({ ...state, pos: 1 });
  await stale;
  ctx.window.FMRead = async name => {
    if (name === "queue") throw { bağlantıyok: true };
    return { ...state, qrev: 2, pos: 3 };
  };
  await ctx.refreshDesktop();
  ctx.window.FMRead = async name => name === "queue" ? [] : { ...state, qrev: 2, pos: 4 };
  await ctx.refreshDesktop();
  ctx.document.hidden = true;
  await ctx.refreshDesktop(true);
  assert.deepEqual(applied, [2, 4]);
  assert.deepEqual(media, [4]);
});
