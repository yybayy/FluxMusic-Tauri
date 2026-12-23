const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const app = fs.readFileSync(require.resolve("../web/app.js"), "utf8");
function setup() {
  const prefs = {lyricsProviders:'[{"id":"lrclib"},{"id":"better","enabled":false}]'};
  const saved = {};
  const context = {prefs, FM:{setPref:(key,value)=>saved[key]=value}, J:JSON.parse};
  vm.runInNewContext(app.slice(app.indexOf("  const LYRIC_PROVIDERS"), app.indexOf('  $$(".lyrics-source")')) +
    app.slice(app.indexOf("  function lyricProviderPrefs"),app.indexOf("  function saveLyricProviderPrefs")),context);
  return {...context,saved};
}
test("song selection persists, resets and stays separate by service",()=>{
  const {prefs,saved,songSource,saveSongSource}=setup();
  saveSongSource("yt:7","lrcred");
  saveSongSource("sc:7","kugou");
  prefs.songLyricSources=saved.songLyricSources;
  assert.equal(songSource("yt:7"),"lrcred");
  assert.equal(songSource("sc:7"),"kugou");
  saveSongSource("yt:7","");
  assert.deepEqual(JSON.parse(saved.songLyricSources),{"sc:7":"kugou"});
  assert.equal(songSource("yt:7"),"");
  saveSongSource("sc:7","youtube");
  assert.equal(songSource("sc:7"),"");
  assert.equal(saved.lyricsProviders,undefined);
});
test("new providers are opt-in without reordering existing preferences",()=>{
  const items=setup().lyricProviderPrefs();
  assert.deepEqual(Array.from(items,x=>x.id),["lrclib","better","unison","youtube","lrcred","kugou"]);
  assert.deepEqual(Array.from(items,x=>x.enabled),[true,false,true,true,false,false]);
});
