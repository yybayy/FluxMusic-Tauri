/* Telefon: SoundCloud ve ortak ekranlar için SVG ikon seti (YouTube katmanına
 * dokunmaz). ytm.js ile aynı çizgi dili: 24x24 kutu, 1.7 kalınlık,
 * currentColor. Masaüstünde hiçbir şey yapmaz.
 */
(function () {
  "use strict";
  if (window.FM_DESKTOP) return;
  // Two static waveforms. Playback changes only the clipping layer width.
  window.fmDrawWave = function (canvas, wave) {
    const w = canvas.clientWidth, h = canvas.clientHeight;
    if (!w || !h) return;
    const dpr = window.devicePixelRatio || 1;
    let clip = document.getElementById("sc-wave-fill");
    if (!clip) {
      clip = document.createElement("div");
      clip.id = "sc-wave-fill";
      clip.setAttribute("aria-hidden", "true");
      clip.appendChild(document.createElement("canvas"));
      canvas.after(clip);
    }
    const css = getComputedStyle(document.documentElement);
    const count = wave?.length || 120, step = w / count;
    const base = h * .68;
    function draw(el, color) {
      el.width = Math.round(w * dpr);
      el.height = Math.round(h * dpr);
      const ctx = el.getContext("2d");
      ctx.scale(dpr, dpr);
      ctx.fillStyle = color;
      for (let i = 0; i < count; ++i) {
        const v = wave?.length ? Math.max(.04, wave[i]) : .06;
        ctx.fillRect(i * step, base * (1 - v), Math.max(1, step - 1), base * v);
        ctx.globalAlpha = .35;
        ctx.fillRect(i * step, base + 1, Math.max(1, step - 1), v * (h - base - 1));
        ctx.globalAlpha = 1;
      }
    }
    clip.style.height = h + "px";
    clip.firstChild.style.width = w + "px";
    draw(canvas, css.getPropertyValue("--wave-rest").trim() || css.getPropertyValue("--text-3").trim() || "#888");
    draw(clip.firstChild, css.getPropertyValue("--wave-played").trim() || css.getPropertyValue("--text").trim() || "#fff");
  };

  window.fmFadeBackdrop = function (player) {
    if (!player || !player.animate || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    var old = document.createElement("div");
    old.className = "previous-bg";
    old.style.background = getComputedStyle(player).backgroundImage;
    player.prepend(old);
    var fade = old.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 200 });
    fade.onfinish = fade.oncancel = function () { old.remove(); };
  };

  // Only assign src while a cover is near a visible scroll window.
  const queued = new Set(), active = new Set();
  const imageSelector = "img[data-cover]";
  function pumpCovers() {
    if (document.hidden) return;
    while (queued.size && active.size < 6) {
      const img = queued.values().next().value;
      queued.delete(img);
      if (!img.isConnected || !img.dataset.cover) continue;
      active.add(img);
      img.src = img.dataset.cover;
    }
  }
  function cancelCover(img) {
    queued.delete(img);
    if (active.delete(img)) {
      img.dataset.cover = img.getAttribute("src") || img.dataset.cover;
      img.removeAttribute("src");
    }
  }
  const near = new IntersectionObserver(entries => {
    for (const entry of entries) {
      const img = entry.target;
      if (!img.isConnected || !entry.isIntersecting) cancelCover(img);
      else if (!active.has(img)) queued.add(img);
    }
    pumpCovers();
  }, {rootMargin: "180px 100px"});
  function finishCover(img) {
    if (!active.delete(img)) return;
    near.unobserve(img);
    img.removeAttribute("data-cover");
    pumpCovers();
  }
  document.addEventListener("load", e => {
    const img = e.target;
    if (img.tagName !== "IMG") return;
    if (img.parentElement?.classList.contains("art")) {
      img.parentElement.classList.remove("is-loading");
      img.parentElement.classList.add("has-img");
    }
    finishCover(img);
  }, true);
  document.addEventListener("visibilitychange", pumpCovers);
  function coversIn(node, fn) {
    if (node.nodeType !== 1) return;
    if (node.matches(imageSelector)) fn(node);
    else if (node.firstElementChild) node.querySelectorAll(imageSelector).forEach(fn);
  }
  function watchCover(img) { near.observe(img); }
  function unwatchCover(img) {
    if (img.isConnected) return;
    near.unobserve(img);
    cancelCover(img);
  }
  new MutationObserver(records => {
    for (const r of records) {
      r.removedNodes.forEach(n => coversIn(n, unwatchCover));
      r.addedNodes.forEach(n => coversIn(n, watchCover));
    }
    pumpCovers();
  }).observe(document.body, {childList: true, subtree: true});
  document.querySelectorAll(imageSelector).forEach(watchCover);

  var I = {
    home: '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><path d="M4 10.6 12 4l8 6.6V20a1 1 0 0 1-1 1h-4.6v-6.2H9.6V21H5a1 1 0 0 1-1-1z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/></svg>',
    feed: '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><path d="M4 7.5h11M4 12h16M4 16.5h9" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/><circle cx="18.4" cy="7.5" r="1.9" fill="none" stroke="currentColor" stroke-width="1.5"/></svg>',
    search: '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><circle cx="11" cy="11" r="6.4" fill="none" stroke="currentColor" stroke-width="1.8"/><path d="m16 16 4 4" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/></svg>',
    lib: '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><rect x="4" y="4" width="12" height="16" rx="1.4" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="M19 5v14M16.2 5v14" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/><path d="M10 13.4V8.2l-2 .9" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/></svg>',
    gear: '<svg viewBox="0 0 24 24" width="21" height="21" aria-hidden="true"><circle cx="12" cy="12" r="3.1" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="M12 3.6v2M12 18.4v2M4.6 12h2M17.4 12h2M6.7 6.7l1.4 1.4M15.9 15.9l1.4 1.4M17.3 6.7l-1.4 1.4M8.1 15.9l-1.4 1.4" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg>',
    sun: '<svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true"><circle cx="12" cy="12" r="4.2" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="M12 3v2.2M12 18.8V21M3 12h2.2M18.8 12H21M5.6 5.6l1.6 1.6M16.8 16.8l1.6 1.6M18.4 5.6l-1.6 1.6M7.2 16.8l-1.6 1.6" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/></svg>',
    moon: '<svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true"><path d="M20.2 14.5A8.5 8.5 0 0 1 9.5 3.8a8.5 8.5 0 1 0 10.7 10.7z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/></svg>'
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

  function updateThemeBtn(btn) {
    if (!btn) return;
    var isLight = document.documentElement.dataset.theme === "light";
    btn.innerHTML = isLight ? I.moon : I.sun;
    btn.title = isLight ? "Koyu tema" : "Açık tema";
    btn.setAttribute("aria-label", btn.title);
  }

  function setupTopbar() {
    var topbar = document.querySelector(".topbar");
    var gear = topbar && topbar.querySelector(".gear");
    if (!topbar || !gear) return;
    if (!topbar.querySelector(".mob-top-search")) {
      var sBtn = document.createElement("button");
      sBtn.type = "button";
      sBtn.className = "mob-top-btn mob-top-search";
      sBtn.title = "Ara";
      sBtn.setAttribute("aria-label", "Ara");
      sBtn.innerHTML = I.search;
      sBtn.addEventListener("click", function () {
        var navSearch = document.querySelector('.bnav button[data-tab="search"]');
        if (navSearch) navSearch.click();
        setTimeout(function () {
          var sq = document.getElementById("s-q");
          if (sq) sq.focus();
        }, 60);
      });
      topbar.insertBefore(sBtn, gear);
    }
    var tBtn = topbar.querySelector(".mob-top-theme");
    if (!tBtn) {
      tBtn = document.createElement("button");
      tBtn.type = "button";
      tBtn.className = "mob-top-btn mob-top-theme";
      tBtn.addEventListener("click", function () {
        var cur = document.documentElement.dataset.theme || "midnight";
        var target = cur === "light" ? (tBtn.dataset.lastDark || "midnight") : "light";
        if (cur !== "light") tBtn.dataset.lastDark = cur;
        var b = document.querySelector('[data-pref="theme"] button[data-v="' + target + '"]');
        if (b) b.click();
        else {
          document.documentElement.dataset.theme = target;
          if (window.FM && window.FM.setPref) window.FM.setPref("theme", target);
        }
        updateThemeBtn(tBtn);
      });
      topbar.insertBefore(tBtn, gear);
    }
    updateThemeBtn(tBtn);
    var meArt = document.getElementById("me-art");
    if (meArt && !meArt.querySelector("img") && !meArt.querySelector("svg")) {
      meArt.innerHTML = '<svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true">' + SET.acct + "</svg>";
    }
  }

  /* YTM Android Material Symbols Rounded (resmi viewBox 0 -960 960 960) ikon seti */
  var I_YT_OUT = {
    home: '<svg viewBox="0 -960 960 960" width="26" height="26" aria-hidden="true"><path d="M240-200h120v-200q0-17 11.5-28.5T400-440h160q17 0 28.5 11.5T600-400v200h120v-360L480-740 240-560v360Zm-80 0v-360q0-19 8.5-36t23.5-28l240-180q21-16 48-16t48 16l240 180q15 11 23.5 28t8.5 36v360q0 33-23.5 56.5T720-120H560q-17 0-28.5-11.5T520-160v-200h-80v200q0 17-11.5 28.5T400-120H240q-33 0-56.5-23.5T160-200Zm320-270Z" fill="currentColor"/></svg>',
    search: '<svg viewBox="0 -960 960 960" width="26" height="26" aria-hidden="true"><path d="M380-320q-109 0-184.5-75.5T120-580q0-109 75.5-184.5T380-840q109 0 184.5 75.5T640-580q0 44-14 83t-38 69l224 224q11 11 11 28t-11 28q-11 11-28 11t-28-11L532-372q-30 24-69 38t-83 14Zm0-80q75 0 127.5-52.5T560-580q0-75-52.5-127.5T380-760q-75 0-127.5 52.5T200-580q0 75 52.5 127.5T380-400Z" fill="currentColor"/></svg>',
    lib: '<svg viewBox="0 -960 960 960" width="26" height="26" aria-hidden="true"><path d="M500-360q42 0 71-29t29-71v-220h80q17 0 28.5-11.5T720-720q0-17-11.5-28.5T680-760H560q-17 0-28.5 11.5T520-720v202q-5-2-10-2t-10 0q-42 0-71 29t-29 71q0 42 29 71t71 29Zm-180 120q-33 0-56.5-23.5T240-320v-480q0-33 23.5-56.5T320-880h480q33 0 56.5 23.5T880-800v480q0 33-23.5 56.5T800-240H320Zm0-80h480v-480H320v480ZM160-80q-33 0-56.5-23.5T80-160v-520q0-17 11.5-28.5T120-720q17 0 28.5 11.5T160-680v520h520q17 0 28.5 11.5T720-120q0 17-11.5 28.5T680-80H160Zm160-720v480-480Z" fill="currentColor"/></svg>',
    extra: '<svg viewBox="0 -960 960 960" width="26" height="26" aria-hidden="true"><path d="M433-80q-27 0-46.5-18T363-142l-9-66q-13-5-24.5-12T307-235l-62 26q-25 11-50 2t-39-32l-47-82q-14-23-8-49t27-43l53-40q-1-7-1-13.5v-27q0-6.5 1-13.5l-53-40q-21-17-27-43t8-49l47-82q14-23 39-32t50 2l62 26q11-8 23-15t24-12l9-66q4-26 23.5-44t46.5-18h94q27 0 46.5 18t23.5 44l9 66q13 5 24.5 12t22.5 15l62-26q25-11 50-2t39 32l47 82q14 23 8 49t-27 43l-53 40q1 7 1 13.5v27q0 6.5-2 13.5l53 40q21 17 27 43t-8 49l-48 82q-14 23-39 32t-50-2l-60-26q-11 8-23 15t-24 12l-9 66q-4 26-23.5 44T527-80h-94Zm49-260q58 0 99-41t41-99q0-58-41-99t-99-41q-59 0-99.5 41T342-480q0 58 40.5 99t99.5 41Zm0-80q-25 0-42.5-17.5T422-480q0-25 17.5-42.5T482-540q25 0 42.5 17.5T542-480q0 25-17.5 42.5T482-420Zm-2-60Z" fill="currentColor"/></svg>'
  };
  var I_YT_FILL = {
    home: '<svg viewBox="0 -960 960 960" width="26" height="26" aria-hidden="true"><path d="M160-200v-360q0-19 8.5-36t23.5-28l240-180q21-16 48-16t48 16l240 180q15 11 23.5 28t8.5 36v360q0 33-23.5 56.5T720-120H600q-17 0-28.5-11.5T560-160v-200q0-17-11.5-28.5T520-400h-80q-17 0-28.5 11.5T400-360v200q0 17-11.5 28.5T360-120H240q-33 0-56.5-23.5T160-200Z" fill="currentColor"/></svg>',
    search: '<svg viewBox="0 -960 960 960" width="26" height="26" aria-hidden="true"><path d="M380-320q-109 0-184.5-75.5T120-580q0-109 75.5-184.5T380-840q109 0 184.5 75.5T640-580q0 44-14 83t-38 69l224 224q11 11 11 28t-11 28q-11 11-28 11t-28-11L532-372q-30 24-69 38t-83 14Zm0-80q75 0 127.5-52.5T560-580q0-75-52.5-127.5T380-760q-75 0-127.5 52.5T200-580q0 75 52.5 127.5T380-400Z" fill="currentColor"/></svg>',
    lib: '<svg viewBox="0 -960 960 960" width="26" height="26" aria-hidden="true"><path d="M500-360q42 0 71-29t29-71v-220h80q17 0 28.5-11.5T720-720q0-17-11.5-28.5T680-760H560q-17 0-28.5 11.5T520-720v202q-5-2-10-2t-10 0q-42 0-71 29t-29 71q0 42 29 71t71 29Zm-180 120q-33 0-56.5-23.5T240-320v-480q0-33 23.5-56.5T320-880h480q33 0 56.5 23.5T880-800v480q0 33-23.5 56.5T800-240H320ZM160-80q-33 0-56.5-23.5T80-160v-520q0-17 11.5-28.5T120-720q17 0 28.5 11.5T160-680v520h520q17 0 28.5 11.5T720-120q0 17-11.5 28.5T680-80H160Z" fill="currentColor"/></svg>',
    extra: '<svg viewBox="0 -960 960 960" width="26" height="26" aria-hidden="true"><path d="M433-80q-27 0-46.5-18T363-142l-9-66q-13-5-24.5-12T307-235l-62 26q-25 11-50 2t-39-32l-47-82q-14-23-8-49t27-43l53-40q-1-7-1-13.5v-27q0-6.5 1-13.5l-53-40q-21-17-27-43t8-49l47-82q14-23 39-32t50 2l62 26q11-8 23-15t24-12l9-66q4-26 23.5-44t46.5-18h94q27 0 46.5 18t23.5 44l9 66q13 5 24.5 12t22.5 15l62-26q25-11 50-2t39 32l47 82q14 23 8 49t-27 43l-53 40q1 7 1 13.5v27q0 6.5-2 13.5l53 40q21 17 27 43t-8 49l-48 82q-14 23-39 32t-50-2l-60-26q-11 8-23 15t-24 12l-9 66q-4 26-23.5 44T527-80h-94Zm49-260q58 0 99-41t41-99q0-58-41-99t-99-41q-59 0-99.5 41T342-480q0 58 40.5 99t99.5 41Z" fill="currentColor"/></svg>'
  };

  function ensureYtExtraTab(bnav) {
    if (!bnav || bnav.querySelector(".bn-yt-extra")) return;
    var btn = document.createElement("button");
    btn.type = "button";
    btn.className = "bn-yt-extra";
    btn.setAttribute("aria-label", "Ayarlar");
    btn.innerHTML = '<span class="g">' + I_YT_OUT.extra + "</span><span class=\"lbl\">Ayarlar</span>";
    btn.addEventListener("click", function () {
      var gear = document.querySelector(".topbar .gear");
      if (gear) gear.click();
    });
    var sideExtra = bnav.querySelector(".side-extra");
    if (sideExtra) bnav.insertBefore(btn, sideExtra);
    else bnav.appendChild(btn);
  }

  function setBtnLabel(b, txt) {
    var nodes = b.childNodes;
    for (var i = nodes.length - 1; i >= 0; i--) {
      if (nodes[i].nodeType === 3 && nodes[i].nodeValue.trim()) {
        if (nodes[i].nodeValue.trim() !== txt) nodes[i].nodeValue = txt;
        return;
      }
    }
  }

  /* --- 3. Arama ekranı (YTM Android: yuvarlak kutu, 3 kısayol kartı, öneri satırları) --- */
  function buildYtSearchExtras() {
    var view = document.querySelector('.view[data-view="search"] .page');
    var filter = document.getElementById("s-filter");
    var sq = document.getElementById("s-q");
    var list = document.getElementById("s-list");
    if (!view || !filter || !sq || !list) return;
    var box = view.querySelector(".ytm-search-home");
    if (!box) {
      box = document.createElement("div");
      box.className = "ytm-search-home";
      box.innerHTML =
        '<div class="ytm-s-cards">' +
          '<button type="button" class="ytm-s-card" data-sq="yeni çıkan şarkılar">' +
            '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><path d="M12 3v10.55A4 4 0 1 0 14 17V7h4V3h-6z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/></svg>' +
            '<span>Yeni<br>çıkanlar</span>' +
          '</button>' +
          '<button type="button" class="ytm-s-card" data-sq="top 50 türkiye">' +
            '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><path d="m3 17 6-6 4 4 8-8M16 7h5v5" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>' +
            '<span>Popüler<br>listeler</span>' +
          '</button>' +
          '<button type="button" class="ytm-s-card" data-go-mood="1">' +
            '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><circle cx="12" cy="12" r="9" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="M8.5 14.5c1 1.5 2.2 2.2 3.5 2.2s2.5-.7 3.5-2.2" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/><circle cx="9" cy="10" r="1.1" fill="currentColor"/><circle cx="15" cy="10" r="1.1" fill="currentColor"/></svg>' +
            '<span>Ruh hali ve<br>türler</span>' +
          '</button>' +
        '</div>' +
        '<div class="ytm-s-sug"></div>';
      filter.parentNode.insertBefore(box, filter.nextSibling);
      box.addEventListener("click", function (e) {
        var card = e.target.closest(".ytm-s-card");
        if (card) {
          if (card.dataset.goMood) {
            var hb = document.querySelector('.bnav button[data-tab="home"]');
            if (hb) hb.click();
            return;
          }
          if (card.dataset.sq) {
            sq.value = card.dataset.sq;
            var f = document.getElementById("s-form");
            if (f) f.dispatchEvent(new Event("submit", { cancelable: true, bubbles: true }));
          }
          return;
        }
        var fill = e.target.closest(".ytm-sug-fill");
        var row = e.target.closest(".ytm-sug-row");
        if (row && row.dataset.q) {
          sq.value = row.dataset.q;
          if (fill) { sq.focus(); return; }
          var f2 = document.getElementById("s-form");
          if (f2) f2.dispatchEvent(new Event("submit", { cancelable: true, bubbles: true }));
        }
      });
      sq.addEventListener("input", syncYtSearchExtras);
    }
    syncYtSearchExtras();
  }

  function syncYtSearchExtras() {
    var isYt = (document.documentElement.dataset.mode || "yt") === "yt";
    var box = document.querySelector(".ytm-search-home");
    var sq = document.getElementById("s-q");
    var list = document.getElementById("s-list");
    if (!box || !sq || !list) return;
    if (isYt && sq.placeholder !== "Aramak için yaz") sq.placeholder = "Aramak için yaz";
    var hasQuery = !!sq.value.trim();
    var hasResults = !!list.querySelector(".row, .card, .tile, .ytm-s-res");
    box.hidden = !isYt || hasQuery || hasResults;
    if (box.hidden) return;
    var sug = box.querySelector(".ytm-s-sug");
    if (!sug || !sq.closest(".view.is-active") || sug._historyPending) return;
    if (sug._historyAt && Date.now() - sug._historyAt < 30000) return;
    sug._historyPending = true;
    window.__FM_MOB_PLAYER.idle(function () {
      sug._historyPending = false;
      if (box.hidden || !sq.closest(".view.is-active")) return;
      sug._historyAt = Date.now();
      fillHistory(sug);
    });
  }
  function fillHistory(sug) {
    var items = [];
    try {
      if (window.FM && typeof window.FM.history === "function") {
        var raw = JSON.parse(window.FM.history() || "[]");
        var seen = {};
        raw.forEach(function (it) {
          var q = (it && (it.artist || it.title || "")).trim();
          var k = q.toLocaleLowerCase("tr");
          if (q && !seen[k] && items.length < 6) { seen[k] = 1; items.push(q); }
        });
      }
    } catch (e) {}
    if (!items.length) { sug.innerHTML = ""; return; }
    sug.innerHTML = '<div class="ytm-s-sug-head">Bunlar da ilgini çekebilir</div>' +
      items.map(function (q) {
        var esc = q.replace(/[&<>"']/g, function (c) { return { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]; });
        return '<div class="ytm-sug-row" data-q="' + esc + '">' +
          '<svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true"><circle cx="11" cy="11" r="6.4" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="m16 16 4 4" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/></svg>' +
          '<span class="t">' + esc + '</span>' +
          '<button type="button" class="ytm-sug-fill" aria-label="Yaz">↖</button>' +
        '</div>';
      }).join("");
  }

  /* --- 4. Kitaplık (YTM Android: filtre çipleri, sabit Beğenilen Müzikler, + Yeni FAB) --- */
  var LIB_MODE_CHIPS = [
    ["LİSTELER", "Listeler"],
    ["BEĞENİLENLER", "Beğenilenler"],
    ["GEÇMİŞ", "Geçmiş"],
    ["İNDİRİLENLER", "İndirilenler"]
  ];

  function switchLibMode(target) {
    var modeBtn = document.getElementById("lib-mode");
    var modeLbl = document.getElementById("lib-mode-name");
    if (!modeBtn || !modeLbl) return;
    for (var i = 0; i < 6; i++) {
      if ((modeLbl.textContent || "").trim().toLocaleUpperCase("tr") === target) break;
      modeBtn.click();
    }
    syncYtLib();
  }

  function buildYtLibExtras() {
    var view = document.querySelector('.view[data-view="lib"] .page');
    var libTop = view && view.querySelector(".lib-top");
    var libList = document.getElementById("lib-list");
    if (!view || !libTop || !libList) return;
    if (!view.querySelector(".ytm-lib-chips")) {
      var chips = document.createElement("div");
      chips.className = "ytm-lib-chips";
      chips.innerHTML = LIB_MODE_CHIPS.map(function (c) {
        return '<button type="button" data-lmode="' + c[0] + '">' + c[1] + "</button>";
      }).join("");
      chips.addEventListener("click", function (e) {
        var b = e.target.closest("button[data-lmode]");
        if (b) switchLibMode(b.dataset.lmode);
      });
      libTop.parentNode.insertBefore(chips, libTop);
    }
    if (!view.querySelector(".ytm-liked-pin")) {
      var pin = document.createElement("button");
      pin.type = "button";
      pin.className = "ytm-liked-pin";
      pin.innerHTML =
        '<span class="ytm-liked-art"><svg viewBox="0 0 24 24" width="24" height="24" aria-hidden="true"><path d="M2 20h3V10H2v10zm18.9-9.1A2 2 0 0 0 19.3 10h-5.6l.9-4.1.03-.3c0-.4-.16-.8-.44-1.06L13.1 3.5 7.6 9.04A1.99 1.99 0 0 0 7 10.45V18a2 2 0 0 0 2 2h7.6c.8 0 1.5-.5 1.8-1.2l2.6-6.1c.1-.2.1-.5.1-.7v-1.1z" fill="currentColor"/></svg></span>' +
        '<span class="ytm-liked-txt"><span class="nm">Beğenilen Müzikler</span><span class="ar">📌 Otomatik liste</span></span>';
      pin.addEventListener("click", function () { switchLibMode("BEĞENİLENLER"); });
      libList.parentNode.insertBefore(pin, libList);
    }
    var libView = document.querySelector('.view[data-view="lib"]');
    if (libView && !libView.querySelector(".ytm-lib-fab")) {
      var fab = document.createElement("button");
      fab.type = "button";
      fab.className = "ytm-lib-fab";
      fab.setAttribute("aria-label", "Yeni liste oluştur");
      fab.innerHTML = '<svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true"><path d="M12 5v14M5 12h14" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"/></svg><span>Yeni</span>';
      fab.addEventListener("click", function () {
        var nb = document.getElementById("lib-new");
        if (nb) nb.click();
      });
      libView.appendChild(fab);
    }
    syncYtLib();
  }

  function syncYtLib() {
    var isYt = (document.documentElement.dataset.mode || "yt") === "yt";
    var modeLbl = document.getElementById("lib-mode-name");
    var cur = ((modeLbl && modeLbl.textContent) || "LİSTELER").trim().toLocaleUpperCase("tr");
    var chips = document.querySelector(".ytm-lib-chips");
    if (chips) {
      chips.hidden = !isYt;
      Array.prototype.forEach.call(chips.querySelectorAll("button[data-lmode]"), function (b) {
        b.setAttribute("aria-pressed", String(b.dataset.lmode === cur));
      });
    }
    var pin = document.querySelector(".ytm-liked-pin");
    if (pin) pin.hidden = !isYt || cur !== "LİSTELER";
    var fab = document.querySelector(".ytm-lib-fab");
    if (fab) fab.hidden = !isYt;
  }

  /* ---- kapak hata yönetimi: yedek URL ve tek tekrar dene ---- */
  window.__fmImgErr = function (img) {
    if (!img || !img.hasAttribute("src")) return;
    var fb = img.getAttribute("data-fb");
    if (fb && img.getAttribute("data-fb-used") !== "1") {
      img.setAttribute("data-fb-used", "1");
      img.src = fb;
      return;
    }
    if (img.getAttribute("data-retried") !== "1") {
      img.setAttribute("data-retried", "1");
      var s = img.getAttribute("src") || "";
      if (s && s.indexOf("https://") === 0) {
        img.src = s + (s.indexOf("?") === -1 ? "?" : "&") + "fm_r=1";
        return;
      }
    }
    if (img.parentNode) img.parentNode.classList.remove("is-loading", "has-img");
    finishCover(img);
    img.remove();
  };

  /* ---- Material Symbols Rounded 24px (inline SVG, internetsiz) ---- */
  var MS = {
    back: '<svg viewBox="0 0 24 24" width="24" height="24" aria-hidden="true"><path d="M19 11H7.83l4.88-4.88a1 1 0 1 0-1.42-1.42l-6.59 6.59a1 1 0 0 0 0 1.41l6.59 6.59a1 1 0 0 0 1.42-1.41L7.83 13H19a1 1 0 0 0 0-2z" fill="currentColor"/></svg>',
    down: '<svg viewBox="0 0 24 24" width="26" height="26" aria-hidden="true"><path d="M7.41 8.59a1 1 0 0 0 0 1.41l3.88 3.88a1 1 0 0 0 1.42 0l3.88-3.88a1 1 0 1 0-1.42-1.41L12 11.76 8.83 8.59a1 1 0 0 0-1.42 0z" fill="currentColor"/></svg>',
    more: '<svg viewBox="0 0 24 24" width="24" height="24" aria-hidden="true"><circle cx="12" cy="5.5" r="1.8" fill="currentColor"/><circle cx="12" cy="12" r="1.8" fill="currentColor"/><circle cx="12" cy="18.5" r="1.8" fill="currentColor"/></svg>',
    play: '<svg viewBox="0 0 24 24" width="26" height="26" aria-hidden="true"><path d="M8 6.82v10.36c0 .79.87 1.27 1.54.84l8.14-5.18a1 1 0 0 0 0-1.69L9.54 5.98A.998.998 0 0 0 8 6.82z" fill="currentColor"/></svg>',
    shuffle: '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><path d="M10.59 9.17 5.41 4 4 5.41l5.17 5.17 1.42-1.41zM14.5 4l2.04 2.04L4 18.59 5.41 20 17.96 7.46 20 9.5V4h-5.5zm.33 9.41-1.41 1.41 3.13 3.13L14.5 20H20v-5.5l-2.04 2.04-3.13-3.13z" fill="currentColor"/></svg>',
    add: '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><path d="M18 13h-5v5a1 1 0 0 1-2 0v-5H6a1 1 0 0 1 0-2h5V6a1 1 0 0 1 2 0v5h5a1 1 0 0 1 0 2z" fill="currentColor"/></svg>',
    dl: '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><path d="M16.59 9H15V4a1 1 0 0 0-1-1h-4a1 1 0 0 0-1 1v5H7.41a1 1 0 0 0-.71 1.71l4.59 4.59a1 1 0 0 0 1.41 0l4.59-4.59a1 1 0 0 0-.7-1.71zM5 19a1 1 0 0 0 1 1h12a1 1 0 0 0 0-2H6a1 1 0 0 0-1 1z" fill="currentColor"/></svg>'
  };

  function trSentence(s) {
    var t = String(s || "").trim();
    if (!t) return t;
    // Yalnızca tümü büyük harf ise cümle düzenine çevir.
    if (t === t.toLocaleUpperCase("tr") && t.length > 2) {
      var low = t.toLocaleLowerCase("tr");
      return low.charAt(0).toLocaleUpperCase("tr") + low.slice(1)
        .replace(/\bep'ler\b/g, "EP'ler")
        .replace(/\bep’ler\b/g, "EP’ler")
        .replace(/\bsingle'lar\b/g, "Singlelar")
        .replace(/\bsingle’lar\b/g, "Singlelar");
    }
    return t;
  }

  /* ---- üst çubuk: rAF kısıtlı, pasif kaydırma dinleyicisi ---- */
  function bindTopbarAutoHide() {
    var lastY = 0, ticking = false, pendingSc = null;
    document.addEventListener("scroll", function (e) {
      if ((document.documentElement.dataset.mode || "yt") !== "yt") return;
      var sc = e.target;
      if (!sc || !("scrollTop" in sc)) return;
      if (sc.closest && sc.closest("#sheet, #player, .psheet, .hscroll, .hs-rows, .hs-cards")) return;
      pendingSc = sc;
      if (ticking) return;
      ticking = true;
      requestAnimationFrame(function () {
        ticking = false;
        var y = (pendingSc && pendingSc.scrollTop) || 0;
        if (Math.abs(y - lastY) < 10) return;
        var tb = document.querySelector(".topbar");
        if (tb) tb.classList.toggle("is-hidden", y > lastY && y > 48);
        lastY = y;
      });
    }, { capture: true, passive: true });
  }
  bindTopbarAutoHide();

  /* --- YTM İnce Cila: ⋮ menü, SES · temizleme, ♪ temizleme, boş avatar, scroll başlık --- */
  var KEBAB_SVG = MS.more;

  function refineYtPolish() {
    if ((document.documentElement.dataset.mode || "yt") !== "yt") return;
    // 1. Dikey üç nokta (⋮)
    Array.prototype.forEach.call(document.querySelectorAll(".row .more"), function (b) {
      if (b.dataset.ytKebab === "1") return;
      b.dataset.ytKebab = "1";
      b.innerHTML = KEBAB_SVG;
    });
    // 2. "SES · " önekini metin düğümlerinden kaldır
    Array.prototype.forEach.call(document.querySelectorAll(".row .ar"), function (ar) {
      if (ar.dataset.ytClean === "1") return;
      var tag = ar.querySelector(".aud-tag");
      if (tag) {
        var next = tag.nextSibling;
        if (next && next.nodeType === 3) {
          next.nodeValue = next.nodeValue.replace(/^\s*·\s*/, "");
        }
        ar.dataset.ytClean = "1";
      }
    });
    // 3. ".sec" içinde kırmızı ♪ ve "· 0 indirili" sadeleştirme + cümle düzeni
    Array.prototype.forEach.call(document.querySelectorAll("#lib-sec, #sheet-sec, #s-sec, #sheet .sec"), function (el) {
      if (!el.textContent || el.querySelector("button")) return;
      var raw = el.textContent.replace(/♪\s*/g, "").replace(/≡\s*/g, "").replace(/\s*·\s*0\s*indirili/gi, "").replace(/\s*·\s*/g, " • ").trim();
      var txt = trSentence(raw);
      if (txt !== el.textContent.trim()) el.textContent = txt;
    });
    // 3b. Sanatçı/raf başlıkları cümle düzeni
    Array.prototype.forEach.call(document.querySelectorAll("#sheet.is-artist h2, #sheet.is-artist .hs-head h2"), function (h) {
      var fixed = trSentence(h.textContent);
      if (fixed !== h.textContent) h.textContent = fixed;
    });
    // 4. Üst çubuk sade, boş avatar gizli
    var me = document.getElementById("me");
    var meArt = document.getElementById("me-art");
    if (me && meArt) me.classList.toggle("is-no-img", !meArt.querySelector("img"));
    // 5. Arama boş durum sınıfı
    var sView = document.querySelector('.view[data-view="search"]');
    var sq = document.getElementById("s-q");
    var sList = document.getElementById("s-list");
    if (sView && sq && sList) {
      var hasQ = !!sq.value.trim();
      var hasR = !!sList.querySelector(".row, .card, .tile, .ytm-s-res");
      sView.classList.toggle("is-empty-q", !hasQ && !hasR);
    }
    // 6. Sanatçı sayfası üst çubuk kaydırma (şeffaf → opak siyah)
    var sheet = document.getElementById("sheet");
    var sBody = document.getElementById("sheet-body");
    if (sheet && sBody && !sBody.dataset.ytScrollBound) {
      sBody.dataset.ytScrollBound = "1";
      sBody.addEventListener("scroll", function () {
        if (sBody._scrollFrame) return;
        sBody._scrollFrame = requestAnimationFrame(function () {
          sBody._scrollFrame = 0;
          sheet.classList.toggle("is-scrolled", sBody.scrollTop > 120);
        });
      }, { passive: true });
    }
    // 6b. Sheet üst çubuk ve hero ikonları (Material Rounded)
    var shBack = document.getElementById("sheet-back");
    if (shBack && shBack.dataset.ytMs !== "1") { shBack.dataset.ytMs = "1"; shBack.innerHTML = MS.back; }
    var shMore = document.getElementById("sheet-more");
    if (shMore && shMore.dataset.ytMs !== "1") { shMore.dataset.ytMs = "1"; shMore.innerHTML = MS.more; }
    var plClose = document.getElementById("player-close");
    if (plClose && plClose.dataset.ytMs !== "1") { plClose.dataset.ytMs = "1"; plClose.innerHTML = MS.down; }
    var plMore = document.getElementById("player-more");
    if (plMore && plMore.dataset.ytMs !== "1") { plMore.dataset.ytMs = "1"; plMore.innerHTML = MS.more; }
    // 6c. Sanatçı hero butonları (56px oynat + 44px karıştır)
    var heroPlay = document.querySelector('#sheet.is-artist [data-hero="play"]');
    if (heroPlay && heroPlay.dataset.ytMs !== "1") { heroPlay.dataset.ytMs = "1"; heroPlay.innerHTML = MS.play; }
    var heroShuf = document.querySelector('#sheet.is-artist [data-hero="shuffle"]');
    if (heroShuf && heroShuf.dataset.ytMs !== "1") { heroShuf.dataset.ytMs = "1"; heroShuf.innerHTML = MS.shuffle; }
    // 7. Playlist / Albüm eylem çubuğu ikonları (karıştır, sıraya ekle, indir, oynat)
    var shPlay = document.getElementById("sh-play");
    if (shPlay && shPlay.dataset.ytMs !== "1") { shPlay.dataset.ytMs = "1"; shPlay.innerHTML = MS.play; }
    var shShuf = document.getElementById("sh-shuf");
    if (shShuf && shShuf.dataset.ytMs !== "1") { shShuf.dataset.ytMs = "1"; shShuf.innerHTML = MS.shuffle; }
    var shAdd = document.getElementById("sh-add");
    if (shAdd && shAdd.dataset.ytMs !== "1") { shAdd.dataset.ytMs = "1"; shAdd.innerHTML = MS.add; }
    var shDl = document.getElementById("sh-dl");
    if (shDl && shDl.dataset.ytMs !== "1") { shDl.dataset.ytMs = "1"; shDl.innerHTML = MS.dl; }
    // 8. Tam ekran oynatıcı: üst Sözler hapını gizle (yalnızca alt sekme kalsın), cümle düzeni
    var lyrPill = document.querySelector('.mob-act-pill[data-act="lyrics"]');
    if (lyrPill) lyrPill.hidden = true;
    Array.prototype.forEach.call(document.querySelectorAll(".mob-player-tabs button"), function (b) {
      var k = b.dataset.mobTab;
      if (k === "queue" && b.textContent !== "Sıradaki") b.textContent = "Sıradaki";
      if (k === "lyrics" && b.textContent !== "Şarkı sözleri") b.textContent = "Şarkı sözleri";
      if (k === "related" && b.textContent !== "İlgili") b.textContent = "İlgili";
    });
  }

  function syncYtLabels() {
    if ((document.documentElement.dataset.mode || "yt") !== "yt") return;
    Array.prototype.forEach.call(document.querySelectorAll(".hs-play"), function (b) {
      if (b.textContent.trim() === "▶ Çal") b.textContent = "Tümünü çal";
    });
    buildYtSearchExtras();
    buildYtLibExtras();
    refineYtPolish();
  }

  function paint() {
    var gear0 = document.querySelector(".topbar .gear");
    if (gear0 && !gear0.dataset.mob) { gear0.dataset.mob = "1"; gear0.innerHTML = I.gear; }
    setupTopbar();
    var bnav = document.querySelector(".bnav");
    if (bnav) {
      var isYt = (document.documentElement.dataset.mode || "yt") === "yt";
      ensureYtExtraTab(bnav);
      Array.prototype.forEach.call(bnav.querySelectorAll("button[data-tab]"), function (b) {
        var tab = b.dataset.tab;
        var g = b.querySelector(".g");
        if (!g) return;
        if (isYt && I_YT_OUT[tab]) {
          var sel = b.getAttribute("aria-selected") === "true";
          var key = "yt:" + tab + ":" + (sel ? "1" : "0");
          if (g.dataset.mob !== key) {
            g.dataset.mob = key;
            g.innerHTML = sel ? I_YT_FILL[tab] : I_YT_OUT[tab];
          }
          if (tab === "home") setBtnLabel(b, "Ana Sayfa");
          if (tab === "search") setBtnLabel(b, "Ara");
          if (tab === "lib") setBtnLabel(b, "Kitaplık");
        } else if (I[tab]) {
          if (g.dataset.mob !== tab) {
            g.dataset.mob = tab;
            g.innerHTML = I[tab];
          }
          if (tab === "search") setBtnLabel(b, "Keşfet");
        }
      });
    }
    syncYtLabels();
    settingsIcons();
  }

  function watch() {
    paint();
    try {
      new MutationObserver(paint).observe(document.documentElement, {
        attributes: true, attributeFilter: ["data-mode", "data-theme"]
      });
      var bnav = document.querySelector(".bnav");
      if (bnav) new MutationObserver(paint).observe(bnav, {
        childList: true, subtree: true, attributes: true, attributeFilter: ["aria-selected"]
      });
      var views = document.querySelector(".views") || document.body;
      function frameObserver(fn) {
        var frame = 0;
        return new MutationObserver(function (records) {
          if (frame || records.every(function (r) {
            return r.target.closest && r.target.closest(".art, .more, .previous-bg");
          })) return;
          frame = requestAnimationFrame(function () { frame = 0; fn(); });
        });
      }
      frameObserver(syncYtLabels).observe(views, { childList: true, subtree: true });
      var sheetEl = document.getElementById("sheet");
      if (sheetEl) frameObserver(refineYtPolish).observe(sheetEl, { childList: true, subtree: true, attributes: true, attributeFilter: ["class", "hidden"] });
    } catch (e) { /* gözlemci yoksa tek seferlik yeter */ }
  }

  /* ---- dokunma anında ısıtma: hemen başla, kaydırınca iptal etme (çözüm sürsün) ---- */
  var wT = 0, wId = null, wx = 0, wy = 0;
  function warm(id) {
    if (!id || !window.FM) return;
    try { window.FM.warm(null, id); } catch (e) { /* masaüstünde yok */ }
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
    if (wId) {
      const id = wId;
      wT = setTimeout(function () { wT = 0; warm(id); }, 80);
    }
  }, { passive: true });
  document.addEventListener("pointermove", function (e) {
    if (!wT) return;
    if (Math.hypot(e.clientX - wx, e.clientY - wy) > 8) { clearTimeout(wT); wT = 0; }
  }, { passive: true });
  document.addEventListener("pointerup", function () { clearTimeout(wT); wT = 0; }, { passive: true });
  /* Masaüstünde üzerine gelince ısıt: tıklamadan önce çözüm bitsin. */
  document.addEventListener("mouseover", function (e) {
    if (e.pointerType === "touch" || e.sourceCapabilities?.firesTouchEvents) return;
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

  /* ---- tam ekran çalar: aksiyon hapları, 3'lü alt sekme, alt sayfa ---- */
  var pl = document.getElementById("player");
  var np = document.getElementById("np");
  var page = document.getElementById("now-page");

  function openSheet(sideTab) {
    if (sideTab === "lyrics" && window.__FM_MOB_PLAYER) {
      closeSheet();
      window.__FM_MOB_PLAYER.setNowView("lyrics");
      return;
    }
    if (sideTab && window.__FM_MOB_PLAYER && window.__FM_MOB_PLAYER.setSideView) {
      window.__FM_MOB_PLAYER.setSideView(sideTab);
    }
    document.body.classList.add("sheet-open");
  }
  function closeSheet() { document.body.classList.remove("sheet-open"); }

  var ACT_ICO = {
    heart: '<svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><path d="M12 20.2s-7-4.5-9.2-8.4C1.2 9 2.7 5.5 6.2 4.8c2-.4 4 .5 5.8 2.4 1.8-1.9 3.8-2.8 5.8-2.4 3.5.7 5 4.2 3.4 7-2.2 3.9-9.2 8.4-9.2 8.4z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/></svg>',
    heartOn: '<svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><path d="M12 20.2s-7-4.5-9.2-8.4C1.2 9 2.7 5.5 6.2 4.8c2-.4 4 .5 5.8 2.4 1.8-1.9 3.8-2.8 5.8-2.4 3.5.7 5 4.2 3.4 7-2.2 3.9-9.2 8.4-9.2 8.4z" fill="currentColor"/></svg>',
    add: '<svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><path d="M12 5v14M5 12h14" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/></svg>',
    lyrics: '<svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">' + SET.lyrics + '</svg>',
    share: '<svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><path d="M4 12v7a1 1 0 0 0 1 1h14a1 1 0 0 0 1-1v-7M16 6l-4-4-4 4M12 2v13" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/></svg>',
    dl: '<svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">' + SET.dl + '</svg>',
    check: '<svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><path d="M5 12.5 9.5 17 19 7" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/></svg>'
  };

  function buildPlayer() {
    if (!pl || !np || !page || np.dataset.mob === "1") return;
    np.dataset.mob = "1";

    // Alt sayfa: kuyruk, sözler ve ilgili panelleri buraya taşı.
    var sh = document.createElement("div");
    sh.className = "psheet";
    var grab = document.createElement("div");
    grab.className = "pgrab";
    sh.appendChild(grab);
    document.body.appendChild(sh);
    Array.prototype.slice.call(page.children).forEach(function (c) {
      if (c.classList && c.classList.contains("panel") && c.id !== "np") sh.appendChild(c);
    });
    // Mobil alt sayfada 3 sekme: İLGİLİ etiketi kısa kalır (BENZER sekmesi CSS ile gizli).
    var relTab = sh.querySelector('.np-side-tabs [data-side-view="related"]');
    if (relTab) relTab.textContent = "İLGİLİ";
    var scrim = document.createElement("div");
    scrim.className = "pscrim";
    document.body.appendChild(scrim);
    scrim.addEventListener("click", closeSheet);
    sh.addEventListener("click", function (e) {
      if (e.target.closest("#sheet-close, .q-close")) closeSheet();
    });

    // Aşağı çekerek alt sayfayı kapat (tutamak veya en üstteyken).
    var gy0 = 0, down = false;
    sh.addEventListener("touchstart", function (e) {
      if (e.touches.length !== 1) return;
      if (e.target.closest(".pgrab") || sh.scrollTop <= 2) {
        gy0 = e.touches[0].clientY;
        down = true;
      }
    }, { passive: true });
    sh.addEventListener("touchmove", function (e) {
      if (!down || e.touches.length !== 1) return;
      if (e.touches[0].clientY - gy0 > 56 && sh.scrollTop <= 2) {
        down = false;
        requestAnimationFrame(function () { if (!sh.hidden) closeSheet(); });
      }
    }, { passive: true });
    sh.addEventListener("touchend", function () { down = false; }, { passive: true });

    // Aşağı çekerek tam ekran çaları kapat (üst bar ve kapak alanı).
    var py0 = 0, px0 = 0, pDown = false;
    pl.addEventListener("touchstart", function (e) {
      if (e.touches.length !== 1 || document.body.classList.contains("sheet-open")) return;
      if (e.target.closest(".over-head, .np-cover, .sc-art")) {
        px0 = e.touches[0].clientX;
        py0 = e.touches[0].clientY;
        pDown = true;
      }
    }, { passive: true });
    pl.addEventListener("touchmove", function (e) {
      if (!pDown || e.touches.length !== 1) return;
      var dy = e.touches[0].clientY - py0;
      var dx = e.touches[0].clientX - px0;
      if (dy > 68 && dy > Math.abs(dx) * 1.4) {
        pDown = false;
        var closeBtn = document.getElementById("player-close");
        if (closeBtn) requestAnimationFrame(function () { if (!pl.hidden) closeBtn.click(); });
      }
    }, { passive: true });
    pl.addEventListener("touchend", function () { pDown = false; }, { passive: true });

    // Yatay kaydırılabilir aksiyon hapları: Beğen, Kaydet, Sözler, Paylaş, İndir.
    var npTrack = np.querySelector(".np-track") || np;
    var seek = document.getElementById("np-seek");
    function placeSeekTime() {
      if (np.classList.contains("lyric-mode")) {
        seek.parentElement.style.setProperty("--seek-x", (100 * seek.valueAsNumber / Number(seek.max)) + "%");
      }
    }
    seek.addEventListener("input", placeSeekTime);
    seek.addEventListener("pointerdown", placeSeekTime, {passive: true});
    npTrack.addEventListener("click", function (e) {
      if (np.classList.contains("lyric-mode") && e.target.closest(".np-cover, #np-title")) {
        window.__FM_MOB_PLAYER.setNowView("track");
      }
    });
    var actsRow = document.createElement("div");
    actsRow.className = "mob-np-acts";
    var actDefs = [
      ["like", ACT_ICO.heart, "Beğen", function () {
        if (window.__FM_MOB_PLAYER) window.__FM_MOB_PLAYER.like();
        else { var b = document.getElementById("np-fav"); if (b) b.click(); }
      }],
      ["add", ACT_ICO.add, "Kaydet", function () {
        if (window.__FM_MOB_PLAYER) window.__FM_MOB_PLAYER.addToList();
      }],
      ["lyrics", ACT_ICO.lyrics, "Sözler", function () {
        if (window.__FM_MOB_PLAYER) {
          var next = window.__FM_MOB_PLAYER.getNowView() === "lyrics" ? "track" : "lyrics";
          window.__FM_MOB_PLAYER.setNowView(next);
        }
      }],
      ["share", ACT_ICO.share, "Paylaş", function () {
        if (window.__FM_MOB_PLAYER) window.__FM_MOB_PLAYER.share();
      }],
      ["dl", ACT_ICO.dl, "İndir", function () {
        if (window.__FM_MOB_PLAYER) window.__FM_MOB_PLAYER.download();
      }]
    ];
    var actBtns = {};
    actDefs.forEach(function (d) {
      var b = document.createElement("button");
      b.type = "button";
      b.className = "mob-act-pill";
      b.dataset.act = d[0];
      b.innerHTML = '<span class="ico">' + d[1] + '</span><span class="lbl">' + d[2] + "</span>";
      b.addEventListener("click", function () {
        d[3]();
        setTimeout(syncPlayerUi, 60);
      });
      actsRow.appendChild(b);
      actBtns[d[0]] = b;
    });
    var npMeta = npTrack.querySelector(".np-meta");
    if (npMeta && npMeta.parentNode) npMeta.parentNode.insertBefore(actsRow, npMeta.nextSibling);
    else npTrack.appendChild(actsRow);

    // Altta 3 sekmeli sabit çubuk: SIRADAKİ | ŞARKI SÖZLERİ | İLGİLİ.
    var tabsBar = document.createElement("div");
    tabsBar.className = "mob-player-tabs";
    tabsBar.setAttribute("role", "tablist");
    [
      ["queue", "SIRADAKİ"],
      ["lyrics", "ŞARKI SÖZLERİ"],
      ["related", "İLGİLİ"]
    ].forEach(function (t) {
      var b = document.createElement("button");
      b.type = "button";
      b.dataset.mobTab = t[0];
      b.textContent = t[1];
      b.addEventListener("click", function () { openSheet(t[0]); });
      tabsBar.appendChild(b);
    });
    npTrack.appendChild(tabsBar);

    function syncPlayerUi() {
      var fav = document.getElementById("np-fav");
      var liked = !!(fav && fav.classList.contains("is-on"));
      if (document.hidden || pl.hidden) return;
      if (actBtns.like && actBtns.like._liked !== liked) {
        actBtns.like._liked = liked;
        actBtns.like.classList.toggle("is-on", liked);
        actBtns.like.setAttribute("aria-pressed", String(liked));
        var lIco = actBtns.like.querySelector(".ico");
        var lLbl = actBtns.like.querySelector(".lbl");
        if (lIco) lIco.innerHTML = liked ? ACT_ICO.heartOn : ACT_ICO.heart;
        if (lLbl) lLbl.textContent = liked ? "Beğenildi" : "Beğen";
      }
      var lyrOpen = np.classList.contains("lyric-mode");
      if (actBtns.lyrics) {
        actBtns.lyrics.classList.toggle("is-on", lyrOpen);
        actBtns.lyrics.setAttribute("aria-pressed", String(lyrOpen));
      }
      var cur = window.__FM_MOB_PLAYER && window.__FM_MOB_PLAYER.cur();
      var key = [cur?.id, cur?.dl, cur?.local, window.__FM_MOB_PLAYER?.downloadRevision()].join("|");
      if (actBtns.dl && actBtns.dl._revision !== key) {
        actBtns.dl._revision = key;
        actBtns.dl.hidden = !!(cur && cur.local);
        var isDl = !!(cur && cur.dl);
        var dlJob = null;
        if (!isDl && cur && window.FM && typeof window.FM.downloads === "function") {
          try {
            var jobs = JSON.parse(window.FM.downloads() || "[]");
            dlJob = jobs.find(function (j) { return j.id === cur.id && (j.state === "wait" || j.state === "run"); }) || null;
          } catch (e) {}
        }
        actBtns.dl.classList.toggle("is-on", isDl);
        var dIco = actBtns.dl.querySelector(".ico");
        var dLbl = actBtns.dl.querySelector(".lbl");
        if (dIco) dIco.innerHTML = isDl ? ACT_ICO.check : ACT_ICO.dl;
        if (dLbl) dLbl.textContent = isDl ? "İndirildi" : (dlJob ? (dlJob.state === "run" ? "%" + Math.round((dlJob.progress || 0) * 100) : "Bekliyor") : "İndir");
      }
    }

    try {
      new MutationObserver(syncPlayerUi).observe(np, { attributes: true, attributeFilter: ["class"] });
      var favEl = document.getElementById("np-fav");
      if (favEl) new MutationObserver(syncPlayerUi).observe(favEl, { attributes: true, attributeFilter: ["class"] });
    } catch (e) { /* gözlemci yoksa aralık günceller */ }

    new MutationObserver(syncPlayerUi).observe(pl, {attributes: true, attributeFilter: ["hidden"]});
    window.addEventListener("fm-player-state", syncPlayerUi);
    document.addEventListener("visibilitychange", syncPlayerUi);
    syncPlayerUi();
  }

  // Android geri tuşu: önce açık alt sayfayı kapat.
  var prevOnBack = window.onBack;
  window.addEventListener("DOMContentLoaded", function () {
    var appBack = window.onBack;
    if (typeof appBack === "function" && appBack !== prevOnBack) {
      window.onBack = function () {
        if (document.body.classList.contains("sheet-open")) {
          closeSheet();
          return true;
        }
        return appBack();
      };
    }
  });

  function setupMiniGestures() {
    var mini = document.getElementById("mini");
    if (!mini || mini.dataset.mobGest === "1") return;
    mini.dataset.mobGest = "1";
    var sx = 0, sy = 0, st = 0, moved = false;
    mini.addEventListener("touchstart", function (e) {
      if (e.touches.length !== 1) return;
      sx = e.touches[0].clientX;
      sy = e.touches[0].clientY;
      st = Date.now();
      moved = false;
    }, { passive: true });
    mini.addEventListener("touchmove", function (e) {
      if (!st || e.touches.length !== 1) return;
      if (Math.hypot(e.touches[0].clientX - sx, e.touches[0].clientY - sy) > 12) moved = true;
    }, { passive: true });
    mini.addEventListener("touchend", function (e) {
      if (!st) return;
      var t = e.changedTouches[0];
      var dx = t.clientX - sx;
      var dy = t.clientY - sy;
      var dt = Date.now() - st;
      st = 0;
      if (!moved || dt > 600) return;
      if (Math.abs(dx) > 48 && Math.abs(dx) > Math.abs(dy) * 1.35) {
        if (navigator.vibrate) navigator.vibrate(8);
        if (window.FM) {
          if (dx < 0 && window.FM.next) window.FM.next();
          else if (dx > 0 && window.FM.prev) window.FM.prev();
        }
      } else if (dy < -32 && Math.abs(dy) > Math.abs(dx) * 1.35) {
        var openBtn = document.getElementById("pb-open");
        if (openBtn) openBtn.click();
        else mini.click();
      }
    }, { passive: true });
  }

  function watchPlayer() {
    buildPlayer();
    setupMiniGestures();
  }

  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", watch);
  else watch();
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", watchPlayer);
  else watchPlayer();
  document.addEventListener("click", function (e) {
    if (e.target.closest("#player-close")) { closeSheet(); }
  });
})();

(function () {
  if (window.FM_DESKTOP) return;
  let banner, batch = "", timer, started = false;
  window.fmPlaybackStatus = function (s) {
    document.documentElement.classList.toggle("fm-wait", !!s.want && s.state === 2);
    if (s.state !== 5 || !s.cur) {
      if (banner) banner.hidden = true;
    } else {
      if (!banner) {
        banner = document.createElement("div");
        banner.id = "fm-retry";
        banner.setAttribute("role", "alert");
        banner.innerHTML = "<span></span><button type='button'>Tekrar dene</button>";
        banner.lastChild.onclick = () => { banner.hidden = true; window.FM.play(); };
        document.body.append(banner);
      }
      banner.firstChild.textContent = s.streamError || (!navigator.onLine || !s.online
        ? "İnternet bağlantısı yok" : "Ses akışı açılamadı");
      banner.hidden = false;
    }
    if (!started) { started = true; schedule(); }
  };
  function scan() {
    const ids = new Set();
    if (!document.hidden && navigator.onLine) {
      for (const el of document.querySelectorAll('[data-sid]:not(.is-list):not(.is-cur)')) {
        const id = el.dataset.sid.replace(/^yt:/, "");
        if (!/^[\w-]{11}$/.test(id)) continue;
        const r = el.getBoundingClientRect();
        const x = Math.min(innerWidth - 1, Math.max(0, r.x + r.width / 2));
        const y = Math.min(innerHeight - 1, Math.max(0, r.y + r.height / 2));
        if (r.width && r.height && el.contains(document.elementFromPoint(x, y))) ids.add(id);
        if (ids.size === 6) break;
      }
    }
    const next = [...ids].join(",");
    if (next !== batch && window.FM?.warm) {
      window.FM.warm(null, "visible:" + next);
      batch = next;
    }
  }
  function schedule() {
    clearTimeout(timer);
    timer = setTimeout(scan, 400);
  }
  document.addEventListener("scroll", schedule, {capture:true, passive:true});
  document.addEventListener("click", schedule, true);
  document.addEventListener("visibilitychange", schedule);
  window.addEventListener("online", schedule);
  window.addEventListener("offline", schedule);
  new MutationObserver(records => {
    if (records.some(r => [...r.addedNodes, ...r.removedNodes].some(n =>
      n.nodeType === 1 && (n.matches("[data-sid]") || n.querySelector("[data-sid]"))))) schedule();
  }).observe(document.documentElement, {childList:true, subtree:true});
})();
