const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const app = fs.readFileSync(require.resolve("../web/app.js"), "utf8");
const source = app.slice(app.indexOf("  const rowWindows ="), app.indexOf("  function songRow("));

test("short lists and Android use the original unwrapped row markup", () => {
  for (const [desktop, count] of [[true, 100], [false, 2000]]) {
    const render = vm.runInNewContext(source + "\nrenderRows", { DESKTOP: desktop, document: {} });
    const el = {};
    const items = Array.from({ length: count }, (_, i) => i);
    render(el, rows => rows(items, (id, i) => id + ":" + i + ","));
    assert.equal(el.innerHTML, items.map(i => i + ":" + i + ",").join(""));
  }
});

test("scrolling keeps absolute order, focused neighbours and a captured drag", () => {
  const children = [];
  const box = {
    children, dataset: {}, style: {}, clientHeight: 555, scrollTop: 0,
    getBoundingClientRect: () => ({ top: -box.scrollTop }),
    insertBefore(row, next) { children.splice(next ? children.indexOf(next) : children.length, 0, row); },
    addEventListener() {}, removeEventListener() {},
  };
  const scroller = box.parentElement = {
    clientHeight: 555, getBoundingClientRect: () => ({ top: 0 }),
    addEventListener() {}, removeEventListener() {},
  };
  const document = {
    createElement: () => ({
      set innerHTML(id) {
        const row = {
          id, dataset: {}, style: {}, classList: { contains: () => row.drag },
          closest: () => row, remove: () => children.splice(children.indexOf(row), 1)
        };
        this.content = { firstElementChild: row };
      }
    })
  };
  const mount = vm.runInNewContext(source + "\nrowWindow", {
    document, getComputedStyle: el => ({ overflowY: el === scroller ? "auto" : "visible", height: "55.5px" }),
    ResizeObserver: class { observe() {} disconnect() {} }, cancelAnimationFrame() {},
  });
  const items = Array.from({ length: 2000 }, (_, id) => ({ id }));
  const view = mount(box, items, item => item.id);
  assert.equal(box.style.height, "111000px");
  const focused = document.activeElement = children[5];
  const drag = children[9];
  drag.drag = true;
  box.scrollTop = 110445;
  view.update();
  assert.equal(children.at(-1).id, 1999);
  assert.equal(children.at(-1).style.top, "110944.5px");
  assert.ok(children.includes(focused) && children.includes(drag));
  assert.deepEqual(children.slice(1, 4).map(r => r.id), [4, 5, 6]);
  document.activeElement = null;
  drag.drag = false;
  box.scrollTop = 55500;
  view.update();
  assert.ok(children.length < 40 && !children.includes(focused) && !children.includes(drag));
  assert.ok(children.every((row, i) => !i || children[i - 1].id < row.id));
  view.dispose();
});

test("playlist removal sends the selected occurrence and rejects stale rows", () => {
  const source = app.slice(app.indexOf("  function openSongMenu("), app.indexOf("  function pickList("));
  for (const result of [0, 1]) {
    let args, items, error, reloads = 0;
    const open = vm.runInNewContext(source + "\nopenSongMenu", {
      DESKTOP: true, arev: 1, likedNow: () => false, lib: [{ id: "yt:v", title: "track" }],
      hiddenSongs: new Map(), artistKey: () => "",
      menu: data => { items = data.items; },
      FM: { plRemove: (...a) => { args = a; return result; } },
      reloadSheet: () => reloads++, toast: (_, failed) => { error = !!failed; }
    });
    open({ id: "yt:v", playlistIndex: 3, setVideoId: "second" }, { kind: "pl", pid: "p", k: 1 });
    items.find(item => item.danger).fn();
    assert.deepEqual(args, ["p", 3, "yt:v", "second"]);
    assert.equal(reloads, 1);
    assert.equal(error, !result);
  }
});
