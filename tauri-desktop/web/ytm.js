/* YouTube Music arayüz eki (telefon + masaüstü YT modu).
 * Mobil: alt sekme adları/ikonları, üstte arama düğmesi, tam ekran çaların alt sekmeleri.
 * Masaüstü YT: üst barda menü düğmesi + YouTube Music logosu, kenar çubuğu SVG ikonları.
 * Masaüstü SoundCloud modunda hiçbir şey yapmaz.
 */
(function () {
  "use strict";

  var ICONS = {
    home: '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><path d="M4 10.6 12 4l8 6.6V20a1 1 0 0 1-1 1h-4.6v-6.2H9.6V21H5a1 1 0 0 1-1-1z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/></svg>',
    explore: '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><circle cx="12" cy="12" r="8.4" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="m15.2 8.8-1.7 4.7-4.7 1.7 1.7-4.7z" fill="currentColor"/></svg>',
    lib: '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><rect x="4" y="4" width="12" height="16" rx="1.4" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="M19 5v14M16.2 5v14" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/><path d="M10 13.4V8.2l-2 .9" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/></svg>',
    search: '<svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true"><circle cx="11" cy="11" r="6.4" fill="none" stroke="currentColor" stroke-width="1.8"/><path d="m16 16 4 4" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/></svg>',
    menu: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 7h16M4 12h16M4 17h16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/></svg>',
    logo: '<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="12" fill="#ff0033"/><path d="M9.6 7.9v8.2l7-4.1z" fill="#fff"/></svg>'
  };

  var LABELS = { home: "Ana Sayfa", search: "Keşfet", lib: "Kitaplık" };

  /* -------------------- Masaüstü: yalnızca YT modu -------------------- */
  function deskYtm() {
    return window.FM_DESKTOP && document.documentElement.dataset.mode === "yt";
  }

  function deskHeader() {
    if (!deskYtm()) return;
    var top = document.querySelector(".topbar");
    if (!top) return;
    if (!top.querySelector(".ytm-menu")) {
      var menu = document.createElement("button");
      menu.type = "button";
      menu.className = "ytm-menu";
      menu.id = "ytm-menu";
      menu.setAttribute("aria-label", "menü");
      menu.title = "menü";
      menu.innerHTML = ICONS.menu;
      var brand = document.createElement("span");
      brand.className = "ytm-brand";
      brand.innerHTML = ICONS.logo + "<span>Music</span>";
      top.insertBefore(brand, top.firstChild);
      top.insertBefore(menu, brand);
      menu.addEventListener("click", function () {
        document.documentElement.classList.toggle("ytm-side-off");
      });
    }
    // Kenar çubuğu ikonları
    var bnav = document.querySelector(".bnav");
    if (!bnav) return;
    Array.prototype.forEach.call(bnav.querySelectorAll("button[data-tab]"), function (b) {
      var t = b.dataset.tab;
      if (!(t in LABELS)) return;
      var g = b.querySelector(".g");
      if (g && g.dataset.ytm !== "d" + t) {
        g.dataset.ytm = "d" + t;
        g.innerHTML = ICONS[t === "search" ? "explore" : t];
      }
    });
  }

  /* -------------------- Mobil: yalnızca YT modu -------------------- */
  function isYtm() {
    return !window.FM_DESKTOP && document.documentElement.dataset.mode === "yt";
  }

  /** Alt menü: YouTube Music'teki üç sekme, kendi ikonlarımızla. */
  function nav() {
    var bnav = document.querySelector(".bnav");
    if (!bnav) return;
    Array.prototype.forEach.call(bnav.querySelectorAll("button[data-tab]"), function (b) {
      var t = b.dataset.tab;
      if (!(t in LABELS)) return;
      var g = b.querySelector(".g");
      if (g && g.dataset.ytm !== t) {
        g.dataset.ytm = t;
        g.innerHTML = ICONS[t === "search" ? "explore" : t];
      }
      var node = Array.prototype.slice.call(b.childNodes).filter(function (n) { return n.nodeType === 3; })[0];
      if (node && node.nodeValue.trim() !== LABELS[t]) node.nodeValue = LABELS[t];
    });
  }

  /** Tam ekran çaların alt sekmeleri: Sıradakiler / Şarkı sözleri / İlgili. */
  function playerTabs() {
    var pl = document.getElementById("player");
    if (!pl || document.getElementById("ytm-ptabs")) return;
    var bar = document.createElement("div");
    bar.id = "ytm-ptabs";
    bar.className = "ytm-ptabs";
    bar.setAttribute("role", "tablist");
    bar.setAttribute("aria-label", "Çalar sekmeleri");
    bar.innerHTML = [["queue", "Sıradakiler"], ["lyrics", "Şarkı sözleri"], ["related", "İlgili"]]
      .map(function (x, i) {
        return '<button type="button" role="tab" data-t="' + x[0] + '" aria-selected="' + (i === 0) + '">' + x[1] + "<i></i></button>";
      }).join("");
    bar.addEventListener("click", function (e) {
      var b = e.target.closest("[data-t]");
      if (!b) return;
      select(b.dataset.t);
    });
    pl.appendChild(bar);
  }

  function select(t) {
    var bar = document.getElementById("ytm-ptabs");
    if (bar) {
      Array.prototype.forEach.call(bar.querySelectorAll("[data-t]"), function (b) {
        b.setAttribute("aria-selected", String(b.dataset.t === t));
      });
    }
    var npTrack = document.querySelector('#np [data-now-view="track"]');
    var npLyrics = document.querySelector('#np [data-now-view="lyrics"]');
    var page = document.getElementById("now-page");
    if (t === "lyrics") {
      if (npLyrics) npLyrics.click();
      if (page) page.scrollTo({ top: 0, behavior: "smooth" });
      return;
    }
    if (npTrack) npTrack.click();
    var target = t === "queue" ? document.getElementById("queue") : document.getElementById("qs-panel");
    if (target && page) {
      var top = target.getBoundingClientRect().top - page.getBoundingClientRect().top + page.scrollTop - 12;
      page.scrollTo({ top: Math.max(0, top), behavior: "smooth" });
    }
  }

  function apply() {
    if (window.FM_DESKTOP) { deskHeader(); return; }
    if (!isYtm()) return;
    nav();
    playerTabs();
  }

  function watch() {
    apply();
    try {
      new MutationObserver(apply).observe(document.documentElement, {
        attributes: true, attributeFilter: ["data-mode", "class"]
      });
      var pl = document.getElementById("player");
      if (pl) new MutationObserver(apply).observe(pl, { attributes: true, attributeFilter: ["hidden"] });
      var home = document.getElementById("home");
      if (home) new MutationObserver(apply).observe(home, { childList: true });
    } catch (e) { /* gözlemci yoksa tek seferlik de yeter */ }
  }

  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", watch);
  else watch();
})();
