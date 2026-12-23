const { test } = require("node:test");
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const app = require("node:fs").readFileSync(require.resolve("../web/app.js"), "utf8");
const bounds = app.slice(app.indexOf("  function calendarBounds"), app.indexOf("  let listenPeriod"));

test("local Monday, month, year and chart boundaries survive UTC rollover and DST", () => {
  for (const [TZ, day, midnight, monday, hours] of [
    ["Europe/Istanbul", "2024-01-01", "2023-12-31T21:00Z", "2024-01-01", 24],
    ["America/New_York", "2024-03-10", "2024-03-10T05:00Z", "2024-03-04", 23],
    ["America/New_York", "2024-11-03", "2024-11-03T04:00Z", "2024-10-28", 25],
    ["Asia/Tokyo", "2024-03-01", "2024-02-29T15:00Z", "2024-02-26", 24],
  ]) {
    const code = bounds + `console.log(JSON.stringify(calendarBounds(new Date("${day}T12:00:00"))))`;
    const b = JSON.parse(execFileSync(process.execPath, ["-e", code], {env: {...process.env, TZ}}));
    const offset = Date.parse(midnight) - Date.parse(day);
    assert.equal(b[6], Date.parse(midnight));
    assert.equal(b[7] - b[6], hours * 3600000);
    assert.equal(b[8], Date.parse(day.slice(0, 7) + "-01") + offset);
    assert.equal(b[9], Date.parse("2024-01-01") + (TZ === "America/New_York" ? 5 * 3600000 : offset));
    assert.equal(b[10], Date.parse(monday) + offset);
  }
});
