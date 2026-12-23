const { test } = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const source = require("node:fs").readFileSync(require.resolve("../web/app.js"), "utf8");

function fixture() {
  const button = { classList: { toggle() {} }, setAttribute() {} };
  const env = {
    refreshCollection(kind) { env.refreshed = kind; },
    DESKTOP: true, S: { online: true }, acct: { loggedIn: true }, arev: 3,
    sh: { artistId: "artist", shelves: [], subscription: { revision: 3, channel: "channel", subscribed: false } },
    $: () => button, button, toast() {}, requests: [],
    confirmDo(text, ok) { env.confirm = ok; },
    call(...args) {
      return new Promise((resolve, reject) => env.requests.push({ args, resolve, reject }));
    },
  };
  vm.runInNewContext(source.slice(source.indexOf("  function paintSubscription"),
    source.indexOf('  if (DESKTOP) window.addEventListener("focus"', source.indexOf("  function paintSubscription"))), env);
  return env;
}

test("subscription waits for confirmation, ignores duplicate clicks and confirms removal", async () => {
  const f = fixture();
  const page = f.sh;
  const pending = f.toggleSubscription(page);
  f.toggleSubscription(page);
  assert.equal(f.requests.length, 1);
  assert.deepEqual(f.requests[0].args, ["ytSubscription", "artist", 3, "channel", true]);
  assert.equal(f.button.disabled, true);
  assert.equal(page.subscription.subscribed, false);
  f.requests[0].resolve({ ...page.subscription, subscribed: true, subs: "20 B" });
  await pending;
  assert.equal(f.refreshed, "artists");
  assert.equal(f.button.textContent, "Abone olundu 20 B");
  f.toggleSubscription(page);
  assert.equal(f.requests.length, 1);
  f.confirm();
  assert.deepEqual(f.requests[1].args, ["ytSubscription", "artist", 3, "channel", false]);
  f.requests[1].resolve({ ...page.subscription, subscribed: false, subs: "19 B" });
  await new Promise(setImmediate);
  assert.equal(f.button.textContent, "Abone ol 19 B");
});

test("unknown outcome requires a read before another write", async () => {
  const f = fixture();
  const pending = f.toggleSubscription(f.sh);
  f.requests[0].reject(new Error("offline"));
  await pending;
  assert.equal(f.button.disabled, false);
  assert.equal(f.sh.subscription, null);
  const check = f.toggleSubscription(f.sh);
  assert.deepEqual(f.requests[1].args, ["ytSubscription", "artist", 3]);
  f.requests[1].resolve({ revision: 3, channel: "channel", subscribed: true });
  await check;
  assert.equal(f.button.textContent, "Abone olundu");
});

test("account changes discard stale responses and pending confirmations", async () => {
  const f = fixture();
  const old = f.toggleSubscription(f.sh);
  f.arev++;
  const current = f.syncSubscription(f.sh);
  f.requests[1].resolve({ revision: 4, channel: "channel", subscribed: true });
  await current;
  f.requests[0].resolve({ revision: 3, channel: "channel", subscribed: true });
  await old;
  assert.equal(f.sh.subscription.revision, 4);
  f.toggleSubscription(f.sh);
  f.acct.loggedIn = false;
  await f.syncSubscription(f.sh);
  f.confirm();
  assert.equal(f.requests.length, 2);
  assert.equal(f.sh.subscription, null);
});
