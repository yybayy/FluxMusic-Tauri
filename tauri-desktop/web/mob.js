/* Telefon: SoundCloud ve ortak ekranlar için SVG ikon seti (YouTube katmanına
 * dokunmaz). ytm.js ile aynı çizgi dili: 24x24 kutu, 1.7 kalınlık,
 * currentColor. Masaüstünde hiçbir şey yapmaz.
 */
(function () {
  "use strict";
  if (window.FM_DESKTOP) return;

  var I = {
    home: '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><path d="M4 10.6 12 4l8 6.6V20a1 1 0 0 1-1 1h-4.6v-6.2H9.6V21H5a1 1 0 0 1-1-1z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/></svg>',
    feed: '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><path d="M4 7.5h11M4 12h16M4 16.5h9" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/><circle cx="18.4" cy="7.5" r="1.9" fill="none" stroke="currentColor" stroke-width="1.5"/></svg>',
    search: '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><circle cx="11" cy="11" r="6.4" fill="none" stroke="currentColor" stroke-width="1.8"/><path d="m16 16 4 4" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/></svg>',
    lib: '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><rect x="4" y="4" width="12" height="16" rx="1.4" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="M19 5v14M16.2 5v14" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/><path d="M10 13.4V8.2l-2 .9" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/></svg>',
    gear: '<svg viewBox="0 0 24 24" width="21" height="21" aria-hidden="true"><circle cx="12" cy="12" r="3.1" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="M12 3.6v2M12 18.4v2M4.6 12h2M17.4 12h2M6.7 6.7l1.4 1.4M15.9 15.9l1.4 1.4M17.3 6.7l-1.4 1.4M8.1 15.9l-1.4 1.4" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg>'
  };

  /* Ayar menüsü ikonları: aynı çizgi dili (24x24, 1.7 stroke). */
  var SET = {
    acct: '<circle cx="12" cy="12" r="8.4" fill="none" stroke="currentColor" stroke-width="1.7"/><circle cx="12" cy="10" r="2.6" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="M7.4 17.6a4.9 4.9 0 0 1 9.2 0" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>',
    lyrics: '<path d="M9 17.4V6.6l9-1.8v10.8" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/><circle cx="6.6" cy="17.6" r="2.4" fill="none" stroke="currentColor" stroke-width="1.6"/><circle cx="15.6" cy="15.6" r="2.4" fill="none" stroke="currentColor" stroke-width="1.6"/>',
    play: '<path d="M8.6 5.8 18 12l-9.4 6.2z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/>',
    look: '<circle cx="12" cy="12" r="8.4" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="M12 3.6a8.4 8.4 0 0 1 0 16.8z" fill="currentColor"/>',
    dl: '<path d="M12 4v10m0 0 3.6-3.6M12 14l-3.6-3.6M5 18.4h14" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>',
    local: '<path d="M12 4.6 20 9v6l-8 4.4L4 15V9z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/>',
    anim: '<path d="M4 9.5c2.6-3 5.4-3 8 0s5.4 3 8 0M4 15c2.6-3 5.4-3 8 0s5.4 3 8 0" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/>',
    upd: '<path d="M12 19V5m0 0 5 5m-5-5-5 5" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>',
    how: '<circle cx="12" cy="12" r="8.4" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="M9.8 9.6a2.3 2.3 0 1 1 3.2 2.1c-.7.3-1 .9-1 1.6v.4" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/><circle cx="12" cy="16.6" r="0.9" fill="currentColor"/>',
    log: '<path d="M5 6.4 9 12l-4 5.6M12.4 17.6H19" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>'
  };

  function settingsIcons() {
    var menu = document.getElementById("set-menu");
    if (!menu) return;
    Array.prototype.forEach.call(menu.querySelectorAll("button[data-open]"), function (b) {
      var g = b.querySelector(".g");
      var k = b.dataset.open;
      if (!g || g.dataset.mob === k || !SET[k]) return;
      g.dataset.mob = k;
      g.innerHTML = '<svg viewBox="0 0 24 24" width="21" height="21" aria-hidden="true">' + SET[k] + "</svg>";
    });
  }

  function isSc() {
    return !window.FM_DESKTOP && document.documentElement.dataset.mode === "sc";
  }

  function paint() {
    // Üst çubuktaki dişli iki modda da aynı simge olsun (ekran.png düzeni).
    var gear0 = document.querySelector(".topbar .gear");
    if (gear0 && !gear0.dataset.mob) { gear0.dataset.mob = "1"; gear0.innerHTML = I.gear; }
    if (!isSc()) return;
    var bnav = document.querySelector(".bnav");
    if (bnav) {
      Array.prototype.forEach.call(bnav.querySelectorAll("button[data-tab]"), function (b) {
        var g = b.querySelector(".g");
        if (!g || g.dataset.mob === b.dataset.tab || !I[b.dataset.tab]) return;
        g.dataset.mob = b.dataset.tab;
        g.innerHTML = I[b.dataset.tab];
      });
    }
    var gear = document.querySelector(".topbar .gear");
    if (gear && !gear.dataset.mob) {
      gear.dataset.mob = "1";
      gear.innerHTML = I.gear;
    }
    settingsIcons();
  }

  function watch() {
    paint();
    try {
      new MutationObserver(paint).observe(document.documentElement, {
        attributes: true, attributeFilter: ["data-mode"]
      });
      var bnav = document.querySelector(".bnav");
      if (bnav) new MutationObserver(paint).observe(bnav, { childList: true, subtree: true });
    } catch (e) { /* gözlemci yoksa tek seferlik yeter */ }
  }

  /* ---- dokunma anında ısıtma: hemen başla, kaydırınca iptal etme (çözüm sürsün) ---- */
  var wT = 0, wId = null, wx = 0, wy = 0;
  function warm(id) {
    if (!id || !window.FM) return;
    try { window.FM.warm(id); } catch (e) { /* masaüstünde yok */ }
  }
  document.addEventListener("pointerdown", function (e) {
    var row = e.target.closest("[data-sid],[data-h],[data-k]");
    if (!row) return;
    wId = row.getAttribute("data-sid");
    if (!wId) {
      var items = window.__homeItems;
      var h = row.getAttribute("data-h");
      if (items && h != null && items[Number(h)]) wId = items[Number(h)].id;
    }
    wx = e.clientX; wy = e.clientY;
    clearTimeout(wT);
    if (wId) warm(wId);
  }, { passive: true });
  document.addEventListener("pointermove", function (e) {
    if (!wT) return;
    if (Math.hypot(e.clientX - wx, e.clientY - wy) > 8) { clearTimeout(wT); wT = 0; }
  }, { passive: true });
  document.addEventListener("pointerup", function () { clearTimeout(wT); wT = 0; }, { passive: true });
  /* Masaüstünde üzerine gelince ısıt: tıklamadan önce çözüm bitsin. */
  document.addEventListener("mouseover", function (e) {
    if (e.pointerType === "touch") return;
    var row = e.target.closest("[data-sid]");
    if (!row) return;
    warm(row.getAttribute("data-sid"));
  }, { passive: true });

  /* ---- kaynak geçişi: boş alanda yatay kaydırma (yön kilidi) ---- */
  var gx = 0, gy = 0, gT = 0, gLock = null, gOn = false;
  var SKIP = ".hscroll,.chips-row,.ytm-chips,.modesw,#player,.over,.sheet,.menu,.scrim,.mini,.bnav,.seek,input,button,a,.sc-wave";
  document.addEventListener("touchstart", function (e) {
    if (e.touches.length !== 1) { gOn = false; return; }
    var t = e.touches[0];
    // Kenardan başlayan hareket Android geri hareketine aittir.
    if (t.clientX < 24 || t.clientX > window.innerWidth - 24) { gOn = false; return; }
    if (e.target.closest(SKIP)) { gOn = false; return; }
    gx = t.clientX; gy = t.clientY; gT = Date.now(); gLock = null; gOn = true;
  }, { passive: true });
  document.addEventListener("touchmove", function (e) {
    if (!gOn) return;
    var t = e.touches[0], dx = t.clientX - gx, dy = t.clientY - gy;
    if (!gLock && (Math.abs(dx) > 16 || Math.abs(dy) > 16)) {
      gLock = Math.abs(dx) > Math.abs(dy) * 1.6 ? "x" : "y";
    }
    if (gLock === "y") gOn = false;
  }, { passive: true });
  document.addEventListener("touchend", function (e) {
    if (!gOn || gLock !== "x") { gOn = false; return; }
    gOn = false;
    var t = e.changedTouches[0], dx = t.clientX - gx, dy = t.clientY - gy, dt = Date.now() - gT;
    if (dt > 700 || Math.abs(dx) < 72 || Math.abs(dx) < Math.abs(dy) * 1.6) return;
    var cur = document.documentElement.dataset.mode || "yt";
    var want = dx < 0 ? "sc" : "yt";
    if (want === cur) return;
    if (navigator.vibrate) navigator.vibrate(8);
    var b = document.querySelector('#modesw [data-mode="' + want + '"]');
    if (b) b.click();
  }, { passive: true });

  /* ---- tam ekran çalar: ikincil satır, "Sıradaki" hapı, alt sayfa ---- */
  var pl = document.getElementById("player");
  var np = document.getElementById("np");
  var page = document.getElementById("now-page");

  function openSheet() { document.body.classList.add("sheet-open"); }
  function closeSheet() { document.body.classList.remove("sheet-open"); }

  function buildPlayer() {
    if (!pl || !np || !page || np.dataset.mob === "1") return;
    np.dataset.mob = "1";

    // Alt sayfa: kuyruk ve önerilen panelleri buraya taşı (mobilde alttan açılır).
    var sh = document.createElement("div");
    sh.className = "psheet";
    var grab = document.createElement("div");
    grab.className = "pgrab";
    sh.appendChild(grab);
    // Gövdeye ekle: çalar sayfasının overflow/transform kırpması dışında kalsın.
    document.body.appendChild(sh);
    Array.prototype.slice.call(page.children).forEach(function (c) {
      if (c.classList && c.classList.contains("panel") && c.id !== "np") sh.appendChild(c);
    });
    var scrim = document.createElement("div");
    scrim.className = "pscrim";
    document.body.appendChild(scrim);
    scrim.addEventListener("click", closeSheet);
    sh.addEventListener("click", function (e) {
      if (e.target.closest("#sheet-close, .q-close")) closeSheet();
    });
    // Aşağı çekerek kapat.
    var gy0 = 0, down = false;
    grab.addEventListener("touchstart", function (e) { gy0 = e.touches[0].clientY; down = true; }, { passive: true });
    grab.addEventListener("touchmove", function (e) {
      if (!down) return;
      if (e.touches[0].clientY - gy0 > 40) { down = false; closeSheet(); }
    }, { passive: true });
    grab.addEventListener("touchend", function () { down = false; }, { passive: true });

    // İkincil işlemler: tek hafif satır.
    var sec = document.createElement("div");
    sec.className = "msec";
    var acts = [
      ["⤮", "Karıştır", function () { var b = document.getElementById("c-shuf"); if (b) b.click(); }],
      ["↻", "Tekrar", function () { var b = document.getElementById("c-rep"); if (b) b.click(); }],
      ["♡", "Beğen", function () { var b = document.getElementById("pb-like"); if (b) b.click(); }],
      ["♫", "Sözler", function () { var b = document.querySelector('[data-now-view="lyrics"]'); if (b) b.click(); }]
    ];
    acts.forEach(function (a) {
      var b = document.createElement("button");
      b.type = "button"; b.textContent = a[0]; b.title = a[1]; b.setAttribute("aria-label", a[1]);
      b.addEventListener("click", a[2]);
      sec.appendChild(b);
    });
    var ctl = np.querySelector(".ctl");
    if (ctl && ctl.parentNode) ctl.parentNode.insertBefore(sec, ctl.nextSibling);
    else np.appendChild(sec);

    // "Sıradaki: …" hapı.
    var pill = document.createElement("button");
    pill.type = "button"; pill.className = "mnext";
    // pointerdown: WebView'de kaydırma alanı üstünde click kaçabiliyor.
    pill.addEventListener("pointerdown", function (e) { e.preventDefault(); openSheet(); });
    pill.addEventListener("click", openSheet);
    var anchor = np.querySelector(".np-seek");
    if (anchor && anchor.parentNode) anchor.parentNode.insertBefore(pill, anchor.nextSibling);
    else np.appendChild(pill);

    function tick() {
      var cur = document.querySelector("#queue .row.is-cur");
      var nxt = cur ? cur.nextElementSibling : document.querySelector("#queue .row");
      var nm = nxt && nxt.querySelector(".nm");
      pill.innerHTML = "Sıradaki: <b>" + (nm ? nm.textContent : "—") + "</b>";
      var rep = document.getElementById("c-rep");
      if (sec.children[1]) sec.children[1].setAttribute("aria-pressed", rep && rep.getAttribute("aria-pressed") === "true" ? "true" : "false");
      var lk = document.getElementById("pb-like");
      if (sec.children[2] && lk) sec.children[2].setAttribute("aria-pressed", lk.getAttribute("aria-pressed") === "true" ? "true" : "false");
    }
    // Dokunma, hapın kutusunun içine düştüyse aç: üstte kalan görünmez katman
    // click'i yutsa bile çalışır.
    document.addEventListener("pointerdown", function (e) {
      if (!document.body.classList.contains("sheet-open")) {
        var r = pill.getBoundingClientRect();
        if (r.height && e.clientY >= r.top && e.clientY <= r.bottom && e.clientX >= r.left && e.clientX <= r.right) {
          openSheet();
        }
      }
    }, true);
    setInterval(tick, 1200);
    tick();
  }

  function watchPlayer() {
    buildPlayer();
  }

  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", watch);
  else watch();
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", watchPlayer);
  else watchPlayer();
  document.addEventListener("click", function (e) {
    if (e.target.closest("#player-close")) { closeSheet(); }
  });
})();
