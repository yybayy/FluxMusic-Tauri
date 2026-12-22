const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const app = fs.readFileSync(require.resolve("../web/app.js"), "utf8");
const navWidth = vm.runInNewContext(app.slice(app.indexOf("  function navWidth("),
  app.indexOf("  function setupNavResize(")) + "\nnavWidth");

test("sidebar leaves at least 70% for content and caps wide layouts", () => {
  for (const [viewport, max] of [[900, 270], [1101, 330], [1280, 384], [1920, 400]]) {
    assert.equal(navWidth(0, viewport).width, 210);
    assert.equal(navWidth(9999, viewport).width, max);
    assert.equal(navWidth(232.8, viewport).width, 233);
    assert.equal(navWidth(250, viewport).max, max);
  }
});
