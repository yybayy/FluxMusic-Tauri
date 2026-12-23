const { test } = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const app = require("node:fs").readFileSync(require.resolve("../web/app.js"), "utf8");

test("local exclusions persist independently across reloads and leave the source untouched", () => {
  const prefs = {};
  const load = () => vm.runInNewContext(
    app.slice(app.indexOf("  const hiddenRecs"), app.indexOf("  // Yeni ayarlar eski")) +
    app.slice(app.indexOf("  function toggleRecommendation"), app.indexOf("  function openSongMenu")) +
    "({ hiddenSongs, hiddenArtists, artistKey, recommendable, toggleRecommendation })", {
      prefs, J: value => JSON.parse(value || "{}"),
      FM: { setPref(key, value) { assert.equal(key, "hiddenRecommendations"); prefs[key] = value; } },
      renderHiddenRecommendations() {}, renderHome() {}, renderSideSimilar() {},
      renderQueueSugg() {}, renderQs() {}, toast() {}, sh: null, sideSim: {}, qSugg: { items: [] },
    });
  const songs = Object.freeze([
    Object.freeze({ id: "yt:1", artist: "İKİ" }),
    Object.freeze({ id: "sc:1", artist: "Bir" }),
    Object.freeze({ id: "yt:2", artist: " İki " }),
  ]);
  let ui = load();
  ui.toggleRecommendation(ui.hiddenSongs, "yt:1", "A");
  assert.deepEqual(songs.filter(ui.recommendable), songs.slice(1));
  const key = ui.artistKey("iki");
  ui.toggleRecommendation(ui.hiddenArtists, key, "İki");
  ui = load();
  assert.deepEqual(songs.filter(ui.recommendable), [songs[1]]);
  ui.toggleRecommendation(ui.hiddenSongs, "yt:1", "A");
  assert.deepEqual(songs.filter(ui.recommendable), [songs[1]]);
  ui.toggleRecommendation(ui.hiddenArtists, key, "İki");
  assert.deepEqual(songs.filter(load().recommendable), songs);
});
