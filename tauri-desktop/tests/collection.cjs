const { test } = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const src = require("node:fs").readFileSync(require.resolve("../web/app.js"), "utf8");

function fixture() {
  const context = {
    DESKTOP: true, arev: 3, acct: { loggedIn: true }, sh: null, tab: "other",
    lib: [{ id: "yt:local", liked: true }, { id: "yt:one", liked: false, dl: true }],
    scPage: {}, toast() {}, requests: [],
    call(...args) {
      return new Promise((resolve, reject) => context.requests.push({args, resolve, reject}));
    }
  };
  const section = (start, end) => src.slice(src.indexOf(start), src.indexOf(end, src.indexOf(start)));
  vm.runInNewContext(section("  const collections =", "  function renderCollection(") +
    section("  function likedNow(", "  function toggleLike(") +
    "refreshHearts = () => {}; this.reset = () => { collections.clear(); arev++; };", context);
  return context;
}

test("LM follows continuations, merges by video, and filters collaborations by channel ID", async () => {
  const f = fixture();
  const pending = f.loadCollection("likes");
  const one = { id: "yt:one", artist: "Name", artistIds: ["UC1", "UC2"] };
  f.requests[0].resolve({ items: [one], next: "p2" });
  await new Promise(setImmediate);
  assert.deepEqual(f.requests[1].args, ["ytCollection", 3, "likes", "p2"]);
  f.requests[1].resolve({ items: [one, { id: "yt:two", artist: "Name", artistIds: ["UC3"] }] });
  await pending;
  assert.equal(f.accountSongs("UC2").length, 1);
  assert.equal(f.accountSongs("UC1")[0].dl, true);
  assert.equal(f.likedNow(f.lib[0]), false);
  assert.equal(f.likedNow(f.lib[1]), true);
  f.reset();
  assert.equal(f.likedNow(one), false);
  f.acct.loggedIn = false;
  assert.equal(f.likedNow(f.lib[0]), true);
});

test("history keeps repeated plays, continues date groups and ignores old account pages", async () => {
  const f = fixture();
  const load = f.loadCollection("ytHistory");
  f.requests[0].resolve({ items: [{ id: "yt:one", date: "Dün" }], next: "more" });
  await load;
  const next = f.loadCollection("ytHistory");
  f.requests[1].resolve({ items: [{ id: "yt:one" }], next: "end" });
  await next;
  assert.equal(f.collection("ytHistory").items[1].date, "Dün");
  const stale = f.loadCollection("ytHistory");
  f.reset();
  f.requests[2].resolve({ items: [{ id: "yt:old" }] });
  await stale;
  assert.equal(f.collection("ytHistory").items.length, 0);
});

test("a confirmed account write updates every copy without changing local likes", async () => {
  const f = fixture();
  f.collection("likes").done = true;
  const song = { id: "yt:one", artistIds: ["UC1"] };
  const pending = f.rateAccountSong(song);
  await f.rateAccountSong(song);
  assert.equal(f.requests.length, 1);
  assert.deepEqual(f.requests[0].args, ["ytRate", 3, song.id, true]);
  f.requests[0].resolve({ ok: true });
  await pending;
  assert.equal(f.likedNow(f.lib[1]), true);
  assert.equal(f.lib[1].liked, false);
  assert.equal(f.accountSongs("UC1").length, 1);
  const failed = f.rateAccountSong(song);
  f.requests[1].reject(new Error("offline"));
  await failed;
  assert.equal(f.likedNow(song), true);
  const stale = f.rateAccountSong(song);
  f.reset();
  f.requests[2].resolve({ ok: true });
  await stale;
  assert.equal(f.collection("likes").items.length, 0);
});

test("artist refresh discards an in-flight page and a repeated token stops pagination", async () => {
  const f = fixture();
  const pending = f.loadCollection("artists");
  f.refreshCollection("artists");
  f.requests[0].resolve({items: [{id: "UC1"}]});
  await pending;
  assert.equal(f.collection("artists").items.length, 0);
  const likes = f.loadCollection("likes");
  f.requests[1].resolve({items: [], next: "loop"});
  await new Promise(setImmediate);
  f.requests[2].resolve({items: [], next: "loop"});
  await likes;
  assert.ok(f.collection("likes").error);
  assert.equal(f.requests.length, 3);
});
