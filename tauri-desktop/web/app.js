/* FLUX::MUSIC arayüzü.
 *
 * `window.FM` Kotlin tarafındaki köprü (MainActivity.Bridge). Tarayıcıda
 * açılırsa (geliştirme) sahte bir köprü devreye giriyor.
 *
 * Kural: hiçbir dokunuş mevcut sırayı sessizce silmez. Sırayı değiştiren tek
 * şeyler açıkça "ÇAL / KARIŞIK / TEMİZLE" diyen düğmeler.
 */
(function () {
  "use strict";

  const $ = (s, r) => (r || document).querySelector(s);
  const $$ = (s, r) => Array.from((r || document).querySelectorAll(s));
  const FM = window.FM || mockBridge();
  // Masaüstü (yerel sunucu + mpv): telefona özgü yazılar/ayarlar gizlenir, geniş ekran düzeni.
  const DESKTOP = !!window.FM_DESKTOP;
  // SoundCloud: masaüstünde ve onu destekleyen Android sürümünde (köprüde scAccount var).
  const HAS_SC = DESKTOP || !!(window.FM && window.FM.scAccount);
  if (DESKTOP) {
    document.documentElement.classList.add("desktop");
  }
  const DEV = DESKTOP ? "bilgisayar" : "telefon";
  const DEV_UP = DESKTOP ? "BİLGİSAYAR" : "TELEFON";
  // Teşhis: Kotlin "başladı / hazır" ve dokunuş sayısını görsün (arayüz açılmazsa teşhis penceresi).
  try { if (FM.boot) FM.boot("start"); } catch (e) { /* yok */ }
  if (!DESKTOP) document.addEventListener("pointerdown", () => { try { if (FM.touch) FM.touch(); } catch (e) { /* yok */ } }, true);
  /* Masaüstü: üzerine gelince akış adresini ısıt (tıklamadan önce çözüm bitsin). */
  if (DESKTOP) document.addEventListener("mouseover", (e) => {
    const row = e.target.closest("[data-sid]");
    if (row) { try { FM.warm(row.dataset.sid); } catch (err) { /* yok */ } }
  }, { passive: true });

  // --- JS hatası: ekranda kırmızı şerit + OLAYLAR'a kayıt (telefonda hata ayıklamak için) ---------
  function showErr(msg) {
    try { if (FM.jsError) FM.jsError(String(msg)); } catch (e) { /* yok */ }
    const el = document.getElementById("jserr");
    if (!el) return;
    el.hidden = false;
    el.textContent = "HATA: " + msg + "\n(kapatmak için dokun · AYAR → OLAYLAR'da da var)";
  }
  window.addEventListener("error", (e) => showErr((e.message || "hata") + " @" + (e.lineno || "?") + ":" + (e.colno || "?")));
  window.addEventListener("unhandledrejection", (e) => showErr("promise: " + ((e.reason && e.reason.message) || e.reason)));
  document.getElementById("jserr").addEventListener("click", (e) => { e.currentTarget.hidden = true; });

  // --- Kotlin'e uzun işler: FM.x(req, …) → FMcb(req, sonuç) -------------------------

  let reqN = 0;
  const waiting = new Map();
  window.FMcb = (id, json) => {
    const cb = waiting.get(id);
    waiting.delete(id);
    if (!cb) return;
    if (!DESKTOP && json?.length > 65536) {
      mobileJSON(json).then(r => {
        if (r.ok) cb.res(r.data); else cb.rej(new Error(r.error || "hata"));
      }, cb.rej);
      return;
    }
    let r;
    try { r = JSON.parse(json); } catch (e) { cb.rej(e); return; }
    if (r.ok) cb.res(r.data); else cb.rej(new Error(r.error || "hata"));
  };
  function idleTask(fn) {
    if (window.requestIdleCallback) requestIdleCallback(fn, {timeout: 500});
    else setTimeout(fn, 16);
  }
  // Large native responses are parsed off the UI thread. Transfer long
  // arrays in small messages, retaining the original order.
  function mobileJSON(raw) {
    if (!raw || raw.length < 65536 || !window.Worker)
      return Promise.resolve().then(() => JSON.parse(raw));
    return new Promise((resolve, reject) => {
      let worker, url;
      const rows = [];
      function close() {
        worker?.terminate();
        if (url) URL.revokeObjectURL(url);
      }
      function fallback() {
        close();
        idleTask(() => {
          try { resolve(JSON.parse(raw)); } catch (err) { reject(err); }
        });
      }
      try {
        url = URL.createObjectURL(new Blob([`
          onmessage = ({data}) => {
            const value = JSON.parse(data);
            if (Array.isArray(value)) {
              for (let i = 0; i < value.length; i += 128)
                postMessage({part: value.slice(i, i + 128)});
              postMessage({done: true});
            } else postMessage({value});
          };`], {type: "text/javascript"}));
        worker = new Worker(url);
        worker.onerror = fallback;
        worker.onmessage = ({data}) => {
          if (data.part) { rows.push(...data.part); return; }
          close();
          resolve(data.done ? rows : data.value);
        };
        worker.postMessage(raw);
      } catch (_) { fallback(); }
    });
  }

  const backgroundCalls = [];
  let busyCalls = 0;
  function drainBackground() {
    while (busyCalls < 3 && backgroundCalls.length) {
      busyCalls++;
      const {name, args, res, rej} = backgroundCalls.shift();
      invokeCall(name, args).then(res, rej).finally(() => {
        busyCalls--;
        drainBackground();
      });
    }
  }
  function call(name, ...args) {
    if (!DESKTOP && ["home", "playHistory", "similar", "syncAccount", "listenStats"].includes(name)) {
      return new Promise((res, rej) => {
        backgroundCalls.push({name, args, res, rej});
        idleTask(drainBackground);
      });
    }
    return invokeCall(name, args);
  }
  function invokeCall(name, args) {
    return new Promise((res, rej) => {
      const id = ++reqN;
      waiting.set(id, { res, rej });
      try { FM[name](id, ...args); } catch (e) { waiting.delete(id); rej(e); }
    });
  }
  const J = (s, d) => { try { return JSON.parse(s); } catch (e) { return d; } };
  // Kapaklar: Android "https://fm.art/" isteğini yakalıyor; masaüstünde yerel sunucu (window.FM_ART).
  const ART = window.FM_ART || "https://fm.art/";
  /** Köprü çağrısı hata verirse arayüz çökmesin: hatayı kaydet, varsayılanı dön. */
  const safe = (fn, d) => {
    try { return fn(); } catch (e) { showErr((e && e.message) || e); return d; }
  };

  // --- yardımcılar ------------------------------------------------------------------

  const esc = (s) => String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
  const pad = (n) => String(n).padStart(2, "0");
  function fmt(sec) {
    sec = Math.max(0, Math.floor(sec || 0));
    const h = Math.floor(sec / 3600), m = Math.floor((sec % 3600) / 60), s = sec % 60;
    return h ? h + ":" + pad(m) + ":" + pad(s) : m + ":" + pad(s);
  }
  function bytes(n) {
    if (n > 1 << 30) return (n / (1 << 30)).toFixed(2) + " GB";
    return Math.round(n / (1 << 20)) + " MB";
  }
  /** Türkçe büyük/küçük ve aksan farkı gözetmeyen arama anahtarı. */
  const norm = (s) => String(s || "").toLocaleLowerCase("tr").replace(/ı/g, "i").normalize("NFD").replace(/[̀-ͯ]/g, "");

  /**
   * Kapak: kitaplıktaki şarkılar telefondaki kopyadan (https://fm.art/…, Kotlin
   * yakalıyor; yoksa bir kez indirip saklıyor). Arama sonuçları doğrudan uzaktan.
   */
  function deskArt(src, fallback, px) {
    if (!src) return '<div class="art"></div>';
    const target = Math.round(px * Math.min(2, window.devicePixelRatio || 1));
    const sized = /^https:\/\/[^/]+\.googleusercontent\.com\//.test(src)
      ? src.replace(/=w(\d+)-h(\d+)/, (match, w, h) => w === h && Number(w) > target ? "=w" + target + "-h" + target : match)
      : src;
    const retry = sized !== src ? src : fallback !== src ? fallback : "";
    return '<div class="art"><img loading="lazy" decoding="async" src="' + esc(sized) + '"' +
      (retry ? ' data-art-retry="' + esc(retry) + '"' : "") + ' alt=""></div>';
  }
  if (DESKTOP) document.addEventListener("error", (e) => {
    const img = e.target;
    if (!(img instanceof HTMLImageElement) || !img.closest(".art") || img.hasAttribute("onerror")) return;
    const retry = img.dataset.artRetry;
    if (retry) {
      delete img.dataset.artRetry;
      img.src = retry;
    } else if (/^https:\/\/i\.ytimg\.com\/vi\/[\w-]+\/(?:maxresdefault|hq720)\./.test(img.src)) {
      img.src = img.src.replace(/\/(?:maxresdefault|hq720)\..*$/, "/hqdefault.jpg");
    } else img.remove();
  }, true);

  function artworkKey(song) {
    return JSON.stringify([song.id, song.av || "", song.thumb || ""]);
  }

  function artHtml(song, remote, px = 120) {
    let src = "";
    const fb = (song && song.thumb) ? String(song.thumb) : "";
    if (song) src = remote ? fb : ART + encodeURIComponent(song.id) + (song.av ? "?v=" + song.av : "");
    if (!src && song && song.id) src = ART + encodeURIComponent(song.id) + (song.av ? "?v=" + song.av : "");
    if (!DESKTOP) {
      const sz = (u, px) => String(u || "").replace(/=w\d+-h\d+([^&]*)/, "=w" + px + "-h" + px + "$1").replace(/=s\d+([^&]*)/, "=s" + px + "$1");
      const srcSized = src ? sz(src, px) : "";
      const fbSized = fb ? sz(fb, px) : "";
      const safeFb = fbSized && fbSized !== srcSized ? esc(fbSized) : "";
      return '<div class="art' + (srcSized ? " is-loading" : "") + '">' + (srcSized ? '<img loading="lazy" decoding="async" data-cover="' + esc(srcSized) + '"' + (safeFb ? ' data-fb="' + safeFb + '"' : "") + ' onload="this.parentNode&&this.parentNode.classList.add(\'has-img\')" onerror="window.__fmImgErr?window.__fmImgErr(this):this.remove()" alt="">' : "") + "</div>";
    }
    return deskArt(src, fb, px);
  }

  /**
   * Kapak renginden buton rengi: aynı renk tonu, ama okunur bir parlaklık ve
   * doygunluk. Renk neredeyse griyse boş döner; CSS varsayılan mavi kalır.
   */
  function vividAccent(color) {
    const m = /rgb\((\d+)[ ,]+(\d+)[ ,]+(\d+)\)/.exec(color || "");
    if (!m) return "";
    const r = +m[1] / 255, g = +m[2] / 255, b = +m[3] / 255;
    const max = Math.max(r, g, b), min = Math.min(r, g, b), d = max - min;
    const l0 = (max + min) / 2;
    let h = 0;
    const s0 = d ? (l0 > 0.5 ? d / (2 - max - min) : d / (max + min)) : 0;
    if (d) {
      if (max === r) h = ((g - b) / d + (g < b ? 6 : 0));
      else if (max === g) h = (b - r) / d + 2;
      else h = (r - g) / d + 4;
      h *= 60;
    }
    if (s0 < 0.12) return "";
    const s = Math.max(0.5, Math.min(1, s0));
    const l = Math.max(0.44, Math.min(0.54, l0));
    const c = (1 - Math.abs(2 * l - 1)) * s, x = c * (1 - Math.abs(((h / 60) % 2) - 1)), m2 = l - c / 2;
    let rr, gg, bb;
    if (h < 60) { rr = c; gg = x; bb = 0; }
    else if (h < 120) { rr = x; gg = c; bb = 0; }
    else if (h < 180) { rr = 0; gg = c; bb = x; }
    else if (h < 240) { rr = 0; gg = x; bb = c; }
    else if (h < 300) { rr = x; gg = 0; bb = c; }
    else { rr = c; gg = 0; bb = x; }
    return `rgb(${Math.round((rr + m2) * 255)} ${Math.round((gg + m2) * 255)} ${Math.round((bb + m2) * 255)})`;
  }

  /** Aksan rengini mini çalara ve tam ekran çalara birlikte yaz (degrade arka plan için). */
  function setAccent(color) {
    if (setAccent.last === color) return;
    if (!DESKTOP) {
      if (playerOpen && !document.hidden && setAccent.last && color)
        window.fmFadeBackdrop?.($("#player"));
    }
    setAccent.last = color;
    const strong = vividAccent(color);
    ["#mini", "#player"].forEach((sel) => {
      const el = $(sel);
      if (!el) return;
      if (color) el.style.setProperty("--player-accent", color);
      else el.style.removeProperty("--player-accent");
      if (strong) el.style.setProperty("--player-accent-strong", strong);
      else el.style.removeProperty("--player-accent-strong");
    });
  }

  /** Oynatıcı aksanını yalnızca yeni parçada, aynı kaynaklı kapağın 16×16 örneğinden hesapla. */
  function applyPlayerAccent(song) {
    const mini = $("#mini");
    mini.dataset.accentMode = prefs.playerAccent || "cover";
    if (mini.dataset.accentMode !== "cover" || !song?.id) {
      coverAccentId = pendingAccentId = null;
      coverAccent = "";
      applyPlayerAccent.pendingImage = null;
      setAccent("");
      return;
    }
    const key = DESKTOP ? artworkKey(song) : song.id;
    if (coverAccentId === key && coverAccent) return;
    const img = $(playerOpen && (!DESKTOP || mini.hidden) ? "#np-art img" : "#mini-art img");
    if (pendingAccentId === key && applyPlayerAccent.pendingImage === img) return;
    coverAccentId = key;
    coverAccent = coverAccentCache.get(key) || "";
    pendingAccentId = null;
    applyPlayerAccent.pendingImage = null;
    if (coverAccent || DESKTOP) setAccent(coverAccent);
    if (coverAccent || !img) return;
    pendingAccentId = key;
    applyPlayerAccent.pendingImage = img;
    const read = () => {
      if (coverAccentId !== key || applyPlayerAccent.pendingImage !== img || !img.naturalWidth) return;
      // Remember failed desktop reads too (e.g. cross-origin fallback) until the image changes.
      if (!DESKTOP) pendingAccentId = null;
      try {
        const canvas = document.createElement("canvas");
        canvas.width = canvas.height = 16;
        const ctx = canvas.getContext("2d", { willReadFrequently: true });
        ctx.drawImage(img, 0, 0, 16, 16);
        const pixels = ctx.getImageData(0, 0, 16, 16).data;
        let rr = 0, gg = 0, bb = 0, total = 0;
        for (let i = 0; i < pixels.length; i += 4) {
          const r = pixels[i], g = pixels[i + 1], b = pixels[i + 2];
          const hi = Math.max(r, g, b), lo = Math.min(r, g, b);
          const sat = hi ? (hi - lo) / hi : 0;
          const lum = (r * 0.2126 + g * 0.7152 + b * 0.0722) / 255;
          const weight = (0.18 + sat) * Math.max(0.18, 1 - Math.abs(lum - 0.52));
          rr += r * weight; gg += g * weight; bb += b * weight; total += weight;
        }
        if (!total) return;
        const color = `rgb(${Math.round(rr / total)} ${Math.round(gg / total)} ${Math.round(bb / total)})`;
        coverAccent = color;
        coverAccentCache.set(key, color);
        if (coverAccentCache.size > 96) coverAccentCache.delete(coverAccentCache.keys().next().value);
        setAccent(color);
      } catch (_) { /* kapak okunamıyorsa sabit tema aksanı kullanılır */ }
    };
    if (img.complete && (DESKTOP || img.naturalWidth)) read();
    else {
      img.addEventListener("load", read, { once: true });
      if (!DESKTOP) img.addEventListener("error", () => { if (applyPlayerAccent.pendingImage === img) pendingAccentId = null; }, { once: true });
    }
  }

  /** Bir <img>'in 16×16 örneğinden ortalama vurgu rengi (okunamazsa ""). */
  function accentFromImg(img) {
    try {
      const canvas = document.createElement("canvas");
      canvas.width = canvas.height = 16;
      const ctx = canvas.getContext("2d", { willReadFrequently: true });
      ctx.drawImage(img, 0, 0, 16, 16);
      const pixels = ctx.getImageData(0, 0, 16, 16).data;
      let rr = 0, gg = 0, bb = 0, total = 0;
      for (let i = 0; i < pixels.length; i += 4) {
        const r = pixels[i], g = pixels[i + 1], b = pixels[i + 2];
        const hi = Math.max(r, g, b), lo = Math.min(r, g, b);
        const sat = hi ? (hi - lo) / hi : 0;
        const lum = (r * 0.2126 + g * 0.7152 + b * 0.0722) / 255;
        const weight = (0.18 + sat) * Math.max(0.18, 1 - Math.abs(lum - 0.52));
        rr += r * weight; gg += g * weight; bb += b * weight; total += weight;
      }
      if (!total) return "";
      return `rgb(${Math.round(rr / total)} ${Math.round(gg / total)} ${Math.round(bb / total)})`;
    } catch (_) { return ""; }
  }

  const sheetAccentCache = new Map();
  function clearSheetAccent() {
    const el = $("#sheet");
    if (!el) return;
    el.style.removeProperty("--sheet-accent");
    el.style.removeProperty("--sheet-accent-strong");
  }
  /** Liste sayfası arka planı: kapağın renkleri (çalar arka planı gibi). */
  function applySheetAccent() {
    const el = $("#sheet");
    if (!el) return;
    const img = $("#sheet-hero .art img");
    if (!sh || !(sh.kind === "pl" || sh.kind === "virt" || sh.kind === "yt") || !img) { clearSheetAccent(); return; }
    const key = img.getAttribute("src") || (!DESKTOP && img.dataset.cover) || "";
    if (!key) { clearSheetAccent(); return; }
    const set = (color) => {
      if (!color) { clearSheetAccent(); return; }
      el.style.setProperty("--sheet-accent", color);
      el.style.setProperty("--sheet-accent-strong", vividAccent(color) || color);
    };
    if (sheetAccentCache.has(key)) { set(sheetAccentCache.get(key)); return; }
    const cur = sh;
    const read = () => {
      if (sh !== cur || !img.isConnected) return;
      if (!img.naturalWidth) { clearSheetAccent(); return; }
      const color = accentFromImg(img);
      if (color) sheetAccentCache.set(key, color);
      set(color);
    };
    if (img.complete && (DESKTOP || img.naturalWidth)) read();
    else {
      img.addEventListener("load", read, { once: true });
      img.addEventListener("error", read, { once: true });
    }
  }

  /** Şarkı kaynağı: "sc" (SoundCloud) ya da "yt" (YouTube Music); yerel/boş → "". */
  function srcOf(s) {
    if (!s) return "";
    if (s.sc || String(s.id || "").startsWith("sc:")) return "sc";
    if (String(s.id || "").startsWith("yt:")) return "yt";
    return "";
  }

  /** Kaynak pill'i: yalnızca çalan sırada satır alt bilgisinde marka etiketi. */
  function srcChip(s) {
    const k = srcOf(s);
    return k ? '<span class="src-chip ' + k + '">' + (k === "sc" ? "SoundCloud" : "YouTube Music") + "</span>" : "";
  }

  /** Liste kapağı (kendi resmin / YT kapağı / ilk şarkı): Kotlin "pl:<id>" isteğini çözüyor. */
  function coverUrl(p) {
    return ART + encodeURIComponent("pl:" + p.id) + "?v=" + (p.coverV || 0);
  }
  function coverHtml(p) {
    const src = coverUrl(p);
    if (!DESKTOP) {
      const fb = (p && (p.thumb || (p.songs && p.songs[0] && p.songs[0].thumb))) || "";
      const fbSized = fb ? String(fb).replace(/=w\d+-h\d+([^&]*)/, "=w240-h240$1").replace(/=s\d+([^&]*)/, "=s240$1") : "";
      const safeFb = fbSized && fbSized !== src ? esc(fbSized) : "";
      return '<div class="art' + (src ? " is-loading" : "") + '"><img loading="lazy" decoding="async" data-cover="' + esc(src) + '"' + (safeFb ? ' data-fb="' + safeFb + '"' : "") + ' onload="this.parentNode&&this.parentNode.classList.add(\'has-img\')" onerror="window.__fmImgErr?window.__fmImgErr(this):this.remove()" alt=""></div>';
    }
    return '<div class="art"><img loading="lazy" decoding="async" src="' + esc(src) + '" onerror="this.remove()" alt=""></div>';
  }

  let toastTimer = 0;
  function toast(text, bad) {
    const t = $("#toast");
    t.textContent = text;
    t.className = "toast is-on" + (bad ? " is-bad" : "");
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { t.className = "toast"; }, 1900);
  }

  // --- durum ------------------------------------------------------------------------

  let S = { ready: false };
  let sleepTimer = null;
  let queue = [];
  let sideView = "queue";
  let desktopLists = [];
  let qrev = -1, lrev = -1, drev = -1, lastIndex = -2;
  let lib = [];
  let prefs = J(safe(() => FM.prefs(), "{}"), {});
  const hiddenRecs = J(prefs.hiddenRecommendations, {}) || {};
  const hiddenSongs = new Map(Object.entries(hiddenRecs.songs || {}));
  const hiddenArtists = new Map(Object.entries(hiddenRecs.artists || {}));
  const artistKey = name => (name || "").trim().toLowerCase().replace(/i\u0307|ı/g, "i");
  function recommendable(song) {
    return !hiddenSongs.has(song.id) && !hiddenArtists.has(artistKey(song.artist));
  }

  // Yeni ayarlar eski prefs.json'da olmayabilir; varsayılanları frontend'de de koru.
  if (prefs.smartShuffle === undefined) prefs.smartShuffle = "true";
  if (prefs.normalize === undefined) prefs.normalize = "off";
  if (prefs.crossfadeSecs === undefined) prefs.crossfadeSecs = "0";
  if (prefs.gapless === undefined) prefs.gapless = "true";
  const PLAYER_SIZES = ["large", "compact", "thin"];
  const readPlayerPref = (key, fallback) => { try { return localStorage.getItem("fm." + key) || fallback; } catch (_) { return fallback; } };
  const savePlayerPref = (key, value) => { try { localStorage.setItem("fm." + key, value); } catch (_) { /* yerel saklama kapalıysa yalnız bu oturumda geçerli */ } };
  prefs.playerSize = PLAYER_SIZES.includes(readPlayerPref("playerSize", prefs.playerSize))
    ? readPlayerPref("playerSize", prefs.playerSize) : "compact";
  prefs.playerAccent = readPlayerPref("playerAccent", prefs.playerAccent) === "fixed" ? "fixed" : "cover";
  // Tema ve görünüm ayrıca tarayıcıda saklanır: ayar dosyası yazılamazsa
  // (ör. Android'de eksik klasör) seçim yine korunur.
  const themeMirror = readPlayerPref("theme", "");
  const styleMirror = readPlayerPref("style", "");
  if (!prefs.theme && themeMirror) prefs.theme = themeMirror;
  if (!prefs.style && styleMirror) prefs.style = styleMirror;
  let coverAccentId = null;
  let coverAccent = "";
  let pendingAccentId = null;
  const coverAccentCache = new Map();
  let lyricsData = null, lyricsSongId = null, lyricsRequest = 0, lyricTab = "track";
  // Masaüstü arayüz modu: "yt" (YouTube Music) ya da "sc" (SoundCloud). Arama, ana sayfa,
  // menü ve çalan sayfası moda göre değişir; kitaplık ve sıra ortak.
  // Açılış: ayarda seçili uygulama (ya da en son kullanılan).
  const START = prefs.startMode === "yt" || prefs.startMode === "sc" ? prefs.startMode : prefs.mode;
  let MODE = HAS_SC && START === "sc" ? "sc" : "yt";
  if (HAS_SC && prefs.mode !== MODE) { prefs.mode = MODE; FM.setPref("mode", MODE); }
  document.documentElement.dataset.mode = MODE;
  document.documentElement.dataset.theme = prefs.theme || "midnight";
  document.documentElement.dataset.style = prefs.style || "glass";
  /** Şarkı bu modun kaynağından mı (yerel/YouTube → yt, SoundCloud → sc)? */
  const inMode = (x) => (MODE === "sc" ? !!(x.sc || String(x.id || "").startsWith("sc:")) : !(x.sc || String(x.id || "").startsWith("sc:")));
  let tab = "home";
  let playerOpen = false;
  let settingsOpen = false;

  try { $("#ver").textContent = "v" + FM.version(); } catch (e) { /* yok */ }

  // --- ikonlar (SVG; yazı karakterleri küçük ve bulanık görünüyordu) ---
  // FluxMusic için çizilen gezinme simgeleri. Harici paket veya font kullanılmaz.
  const outline = (d) => '<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="' + d + '"/>';
  const ICO = {
    miniWindow: '<rect x="3" y="5" width="18" height="14" rx="2" fill="none" stroke="currentColor" stroke-width="2"/><rect x="11" y="11" width="8" height="6" rx="1" fill="currentColor"/>',
    fullscreen: '<path d="M9 4H4v5m11-5h5v5M4 15v5h5m6 0h5v-5" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>',
    restore: '<path d="M4 9h5V4m6 0v5h5M4 15h5v5m6 0v-5h5" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>',
    home: outline("M3 10l9-7 9 7v11h-6v-7H9v7H3z"),
    feed: outline("M3 10v4m4-8v12m5-15v18m5-14v10m4-7v4"),
    search: outline("M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0M16 8l-2.5 5.5L8 16l2.5-5.5z"),
    lib: outline("M4 4v16M9 4v16M14 5l4-1 3 15-4 1z"),
    add: outline("M5 12h14M12 5v14"),
    playlist: outline("M3 5h12M3 10h8M3 15h5M16 17V8l5 2m-5 7a3 3 0 1 1-6 0 3 3 0 1 1 6 0"),
    panel: outline("M3 4h18v16H3zM9 4v16"),
    find: outline("M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0m-2 5 6 6"),
    settings: outline("M3 7h4m4 0h10M3 17h10m4 0h4M7 4h4v6H7zM13 14h4v6h-4z"),
    play: '<path d="M7 4.6v14.8c0 .8.9 1.3 1.6.8l11.3-7.4c.6-.4.6-1.3 0-1.7L8.6 3.8C7.9 3.3 7 3.8 7 4.6z" fill="currentColor"/>',
    pause: '<rect x="6" y="4.5" width="4.2" height="15" rx="1" fill="currentColor"/><rect x="13.8" y="4.5" width="4.2" height="15" rx="1" fill="currentColor"/>',
    prev: '<rect x="5" y="5" width="2.6" height="14" rx="1" fill="currentColor"/><path d="M19 6.1v11.8c0 .8-.9 1.3-1.6.8L9.6 13.1a1.3 1.3 0 0 1 0-2.2l7.8-5.6c.7-.5 1.6 0 1.6.8z" fill="currentColor"/>',
    next: '<rect x="16.4" y="5" width="2.6" height="14" rx="1" fill="currentColor"/><path d="M5 6.1v11.8c0 .8.9 1.3 1.6.8l7.8-5.6a1.3 1.3 0 0 0 0-2.2L6.6 5.3C5.9 4.8 5 5.3 5 6.1z" fill="currentColor"/>',
    mix: '<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="12" cy="12" r="2" fill="currentColor"/><path d="M7.8 7.8a6 6 0 0 0 0 8.4m8.4-8.4a6 6 0 0 1 0 8.4M5 5a10 10 0 0 0 0 14M19 5a10 10 0 0 1 0 14"/></g>',
    shuffle: '<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 7h3.5c2 0 3.2.9 4.3 2.6l2.4 4.8c1.1 1.7 2.3 2.6 4.3 2.6H21"/><path d="M3 17h3.5c1.5 0 2.5-.5 3.4-1.5M14.1 8.5C15 7.5 16 7 17.5 7H21"/><path d="M18 4l3 3-3 3M18 14l3 3-3 3"/></g>',
    repeat: '<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M17 2.5l3 3-3 3"/><path d="M4 11.5V10a4.5 4.5 0 0 1 4.5-4.5H20"/><path d="M7 21.5l-3-3 3-3"/><path d="M20 12.5V14a4.5 4.5 0 0 1-4.5 4.5H4"/></g>',
    repeat1: '<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M17 2.5l3 3-3 3"/><path d="M4 11.5V10a4.5 4.5 0 0 1 4.5-4.5H20"/><path d="M7 21.5l-3-3 3-3"/><path d="M20 12.5V14a4.5 4.5 0 0 1-4.5 4.5H4"/></g><path d="M11 10.2l1.6-1.2h1v6" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>',
    heart: '<path d="M12 20s-7.5-4.6-7.5-10.2A4.3 4.3 0 0 1 12 7.2a4.3 4.3 0 0 1 7.5 2.6C19.5 15.4 12 20 12 20z" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"/>',
    heartOn: '<path d="M12 20s-7.5-4.6-7.5-10.2A4.3 4.3 0 0 1 12 7.2a4.3 4.3 0 0 1 7.5 2.6C19.5 15.4 12 20 12 20z" fill="currentColor" stroke="currentColor" stroke-width="2" stroke-linejoin="round"/>',
    more: '<circle cx="5" cy="12" r="1.9" fill="currentColor"/><circle cx="12" cy="12" r="1.9" fill="currentColor"/><circle cx="19" cy="12" r="1.9" fill="currentColor"/>',
    down: '<path d="M5 9l7 7 7-7" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/>',
    up: '<path d="M5 15l7-7 7 7" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/>',
    vol: '<path d="M4 9.5v5h3.5L12 19V5L7.5 9.5z" fill="currentColor"/><path d="M15.5 8.5a5 5 0 0 1 0 7M18 6a8.5 8.5 0 0 1 0 12" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>',
    back: '<path d="M19 12H5.5M11 5.5L4.5 12l6.5 6.5" fill="none" stroke="currentColor" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round"/>',
    fwd: '<path d="M5 12h13.5M13 5.5l6.5 6.5-6.5 6.5" fill="none" stroke="currentColor" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round"/>',
    close: '<path d="M6 6l12 12M18 6L6 18" fill="none" stroke="currentColor" stroke-width="2.3" stroke-linecap="round"/>',
    mute: '<path d="M4 9.5v5h3.5L12 19V5L7.5 9.5z" fill="currentColor"/><path d="M16 9.5l5 5M21 9.5l-5 5" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>',
  };
  const ico = (n) => '<svg class="ico" viewBox="0 0 24 24" aria-hidden="true">' + ICO[n] + "</svg>";
  /** Düğmenin ikonunu değiştir (aynıysa dokunma; her tikte DOM yenilenmesin). */
  function setIco(el, n) {
    if (!el || el.dataset.ic === n) return;
    el.dataset.ic = n;
    el.innerHTML = ico(n);
  }
  [["#c-shuf", "shuffle"], ["#c-prev", "prev"], ["#c-play", "play"], ["#c-next", "next"], ["#c-rep", "repeat"],
    ["#pb-prev", "prev"], ["#pb-play", "play"], ["#pb-next", "next"], ["#pb-like", "heart"], ["#pb-more", "more"],
    ["#np-fav", "heart"],
    ["#pb-mute", "vol"], ["#pb-rep", "repeat"], ["#pb-shuf", "shuffle"], ["#pb-open", "up"],
    ["#player-close", "down"], ["#player-more", "more"], ["#sheet-more", "more"], ["#sc-play", "play"],
    ["#mini-play", "play"], ["#mini-next", "next"], ["#nav-back", "back"], ["#nav-fwd", "fwd"],
    ["#settings-close", "back"], ["#sheet-back", "back"], ["#lib-q-x", "close"], ["#sc-more", "more"]].forEach(([s, n]) => setIco($(s), n));

  function navWidth(preferred, viewport) {
    const max = Math.min(400, Math.floor(viewport * 0.30));
    const width = Math.min(max, Math.max(210, Math.round(preferred)));
    return { width, max };
  }

  function setupNavResize(nav) {
    const grip = document.createElement("div");
    grip.className = "nav-resize";
    grip.tabIndex = 0;
    grip.title = "Sol menü genişliği · Sürükle veya sol/sağ okları kullan";
    grip.setAttribute("role", "separator");
    grip.setAttribute("aria-label", "Sol menü genişliği");
    grip.setAttribute("aria-orientation", "vertical");
    grip.setAttribute("aria-controls", nav.id);
    grip.setAttribute("aria-valuemin", "210");
    nav.after(grip);

    const saved = Number(readPlayerPref("navWidth", ""));
    let preferred = Number.isFinite(saved) && saved > 0 ? saved : null;
    let drag = null;
    function update() {
      if (innerWidth < 900) return;
      const { width, max } = navWidth(preferred ?? nav.offsetWidth, innerWidth);
      if (preferred !== null) document.documentElement.style.setProperty("--nav-width", width + "px");
      grip.setAttribute("aria-valuemax", max);
      grip.setAttribute("aria-valuenow", width);
      grip.setAttribute("aria-valuetext", width + " piksel");
    }
    function resize(value) {
      preferred = navWidth(value, innerWidth).width;
      update();
    }
    grip.addEventListener("keydown", (e) => {
      if (e.altKey || e.ctrlKey || e.metaKey) return;
      const step = e.shiftKey ? 1 : 10;
      const values = { Home: 210, End: 400, ArrowLeft: nav.offsetWidth - step, ArrowRight: nav.offsetWidth + step };
      if (!Object.hasOwn(values, e.key)) return;
      e.preventDefault();
      resize(values[e.key]);
      savePlayerPref("navWidth", String(preferred));
    });
    grip.addEventListener("pointerdown", (e) => {
      if (e.button !== 0 || drag) return;
      grip.setPointerCapture(e.pointerId);
      drag = { id: e.pointerId, offset: nav.offsetWidth - e.clientX };
    });
    grip.addEventListener("pointermove", (e) => {
      if (drag?.id === e.pointerId) resize(e.clientX + drag.offset);
    });
    grip.addEventListener("lostpointercapture", (e) => {
      if (drag?.id !== e.pointerId) return;
      drag = null;
      if (preferred !== null) savePlayerPref("navWidth", String(preferred));
    });
    window.addEventListener("resize", update);
    new ResizeObserver(update).observe(nav);
    update();
  }

  function setupDesktopNav() {
    const nav = $(".bnav");
    nav.id = "desktop-nav";
    nav.setAttribute("aria-label", "Ana gezinme");
    for (const button of $$(".bnav button[data-tab]")) {
      const label = button.lastChild.textContent.trim();
      button.title = label;
      button.setAttribute("aria-label", label);
      setIco(button.querySelector(".g"), button.dataset.tab);
      const text = document.createElement("span");
      text.textContent = label;
      button.lastChild.replaceWith(text);
    }
    const create = $("#side-new");
    create.title = "Yeni oynatma listesi";
    create.setAttribute("aria-label", create.title);
    create.innerHTML = ico("add") + "<span>Yeni oynatma listesi</span>";
    setIco($("#gear"), "settings");
    setIco($("#s-form .ic"), "find");
    setIco($("#s-form .s-go"), "find");
    for (const b of $$(".topbar button")) {
      if (!b.title) b.title = b.getAttribute("aria-label") || b.textContent.trim();
      if (!b.hasAttribute("aria-label") && b.title) b.setAttribute("aria-label", b.title);
    }
    $(".topbar").insertAdjacentHTML("afterbegin",
      '<button type="button" id="ytm-menu" class="ytm-menu" aria-controls="desktop-nav">' + ico("panel") + '</button>' +
      '<span class="ytm-brand"><svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="12" fill="#ff0033"/><path d="M9.6 7.9v8.2l7-4.1z" fill="#fff"/></svg><span>Music</span></span>');
    const menu = $("#ytm-menu");
    function collapse(compact) {
      document.documentElement.classList.toggle("nav-compact", compact);
      menu.setAttribute("aria-expanded", String(!compact));
      menu.title = compact ? "Sol menüyü genişlet" : "Sol menüyü daralt";
      menu.setAttribute("aria-label", menu.title);
    }
    setupNavResize(nav);
    collapse(readPlayerPref("compactNav", "0") === "1");
    menu.addEventListener("click", () => {
      const compact = menu.getAttribute("aria-expanded") === "true";
      collapse(compact);
      savePlayerPref("compactNav", compact ? "1" : "0");
    });
  }

  // --- sekmeler ----------------------------------------------------------------------

  function go(t) {
    if (t === tab) {
      // Aynı sekmeye tekrar dokun: başa kaydır.
      const pg = $(".view.is-active .page");
      if (pg) pg.scrollTo({ top: 0, behavior: reducedMotion?.matches ? "instant" : "smooth" });
    }
    tab = t;
    $$(".bnav button[data-tab], #topnav button").forEach((b) => b.setAttribute("aria-selected", String(b.dataset.tab === t)));
    if (t === "feed" && HAS_SC) renderFeed();
    $$(".view").forEach((v) => v.classList.toggle("is-active", v.dataset.view === t));
    if (t === "lib") {
      if (DESKTOP && libMode === "history") mobHist = null;
      renderLib();
    }
    if (t === "search") {
      renderSearchState();
      if (DESKTOP && !sLastQ) renderSearch();
    }
    if (t === "home") renderHome();
    renderMini();
  }
  $$(".bnav button[data-tab], #topnav button").forEach((b) => b.addEventListener("click", () => {
    // Alt menü her yerde: açık sayfaları kapatıp sekmeye git.
    closeMenu(); closePlayer(); closeSettings();
    closeSheetAll();
    if (DESKTOP && MODE === "yt" && b.dataset.tab === "search") {
      $("#s-q").value = "";
      resetDeskSearch();
    }
    go(b.dataset.tab);
  }));
  document.addEventListener("click", (e) => {
    const g = e.target.closest("[data-go]");
    if (g) { closePlayer(); closeSettings(); closeSheetAll(); go(g.dataset.go); }
  });

  // --- animasyonlar (ayarlardan: her biri aç/kapa + hız) ------------------------------------

  const ANIMS = [
    { k: "tab", n: "Sekme geçişi", d: "ANA SAYFA · ARA · KİTAPLIK arasında", base: 200 },
    { k: "over", n: "Sayfalar", d: "çalar, ayarlar, liste / sanatçı sayfaları, ayar alt sayfaları", base: 260 },
    { k: "menu", n: "Alt menüler", d: "⋯ menüleri, profil menüsü", base: 220 },
    { k: "modal", n: "Pencereler", d: "isim sorma, onay pencereleri", base: 170 },
    { k: "toast", n: "Bildirimler", d: "alttaki kısa mesajlar", base: 180 },
  ];
  const ANIM_KEY = "fm.anim";
  let anim = {};
  function animDefaults() { const o = {}; ANIMS.forEach((x) => { o[x.k] = { on: true, speed: 1 }; }); return o; }
  try { anim = Object.assign(animDefaults(), JSON.parse(localStorage.getItem(ANIM_KEY) || "{}")); } catch (e) { anim = animDefaults(); }
  /** Bu animasyonun şu anki süresi (ms); kapalıysa 0. */
  const reducedMotion = DESKTOP ? window.matchMedia("(prefers-reduced-motion: reduce)") : null;
  function ams(k) {
    if (reducedMotion?.matches && (k === "tab" || k === "over")) return 0;
    const d = ANIMS.find((x) => x.k === k);
    const c = anim[k] || { on: true, speed: 1 };
    return c.on && d ? Math.round(d.base / (Number(c.speed) || 1)) : 0;
  }
  function applyAnim() {
    ANIMS.forEach((x) => document.documentElement.style.setProperty("--t-" + x.k, ams(x.k) + "ms"));
    try { localStorage.setItem(ANIM_KEY, JSON.stringify(anim)); } catch (e) { /* yok */ }
  }
  applyAnim();
  reducedMotion?.addEventListener("change", applyAnim);

  /** Sınıfı kaldırıp yeniden ekle: animasyon baştan oynasın. */
  function replay(el, cls) { el.classList.remove(cls); void el.offsetWidth; el.classList.add(cls); }
  function showOver(el) {
    el._tok = (el._tok || 0) + 1;
    el.hidden = false;
    el.classList.remove("a-out");
    replay(el, "a-in");
  }
  function hideOver(el, instant) {
    const tok = (el._tok = (el._tok || 0) + 1);
    el.classList.remove("a-in");
    const t = instant ? 0 : ams("over");
    if (!t) { el.hidden = true; return; }
    el.classList.add("a-out");
    setTimeout(() => { if (el._tok !== tok) return; el.hidden = true; el.classList.remove("a-out"); }, t);
  }

  /** Tam ekran sayfalar alt menünün (ve mini çaların) üstünde bitsin. */
  const wide = () => DESKTOP && window.matchMedia("(min-width: 900px)").matches;
  // Video katmanı: büyük oynatıcıdaki kapak alanı mpv video penceresine verilir.
  let videoRectKey = "";
  let videoRectRaf = 0;
  function syncVideoRect() {
    if (MODE !== "yt" || !window.FM || typeof window.FM.videoRect !== "function") return;
    const el = $(".np-cover");
    const np = $("#np");
    const pl = $("#player");
    let show = false, r = null;
    if (!quickSearch?.open && !floatingPlayer?.open && playerOpen && S.cur && S.cur.wide && el && np && pl && !pl.hidden && !np.classList.contains("lyric-mode")) {
      r = el.getBoundingClientRect();
      show = r.width >= 2 && r.height >= 2 && r.bottom > 0 && r.right > 0 && r.top < window.innerHeight && r.left < window.innerWidth;
    }
    const dpr = window.devicePixelRatio || 1;
    // Video penceresi kapak alaninin tamamini kaplar; boylece arkada thumbnail
    // gorunmez. Oynat/duraklat ve kalite secici kapak alaninin disinda,
    // videonun ustundedir ve her zaman tiklanabilir.
    const vx = show ? Math.round(r.left) : 0;
    const vy = show ? Math.round(r.top) : 0;
    const vw = show ? Math.round(r.width) : 0;
    const vh = show ? Math.round(r.height) : 0;
    const key = show ? [vx, vy, vw, vh, dpr].join(",") : "off";
    if (key === videoRectKey) return;
    videoRectKey = key;
    try {
      if (show) window.FM.videoRect(1, vx, vy, vw, vh, dpr);
      else window.FM.videoRect(0, 0, 0, 0, 0, 0);
    } catch (_) { videoRectKey = ""; }
  }
  function scheduleVideoRect() {
    if (MODE !== "yt") return;
    if (!videoRectRaf) videoRectRaf = requestAnimationFrame(() => { videoRectRaf = 0; syncVideoRect(); });
    // Açılış/kapanış geçişi bittikten sonra son konumu uygula.
    setTimeout(syncVideoRect, 300);
  }
  function layoutChrome() {
    const mini = $("#mini");
    if (wide()) {
      // Masaüstü: menü solda; sayfalar üst çubuk ile alttaki çalar arasında.
      const r = document.documentElement.style;
      r.setProperty("--chrome", (!mini.hidden ? Math.round(window.innerHeight - mini.getBoundingClientRect().top) : 0) + "px");
      r.setProperty("--top", Math.round($(".topbar").getBoundingClientRect().bottom) + "px");
      r.removeProperty("--side"); // CSS belirler (SC modunda 0); ölçmek modlar arasında 0'da takılıyordu
      scheduleVideoRect();
      return;
    }
    const top = !mini.hidden ? mini.getBoundingClientRect().top : $(".bnav").getBoundingClientRect().top;
    document.documentElement.style.setProperty("--chrome", Math.max(0, Math.round(window.innerHeight - top)) + "px");
  }
  if (DESKTOP) {
    window.matchMedia("(min-width: 900px)").addEventListener("change", () => {
      renderMini();
      layoutChrome();
    });
  }
  window.addEventListener("resize", layoutChrome);
  window.addEventListener("resize", scheduleVideoRect);
  const nowPageEl = $("#now-page");
  if (nowPageEl) nowPageEl.addEventListener("scroll", scheduleVideoRect, { passive: true });
  if (window.ResizeObserver) { const ro = new ResizeObserver(() => layoutChrome()); ro.observe($("#mini")); ro.observe($(".topbar")); const cover = $(".np-cover"); if (cover) ro.observe(cover); }

  // --- tam ekran: çalar ve ayarlar -------------------------------------------------------

  /** "page": şarkının sayfası (SoundCloud parçasıysa SC parça sayfası); "queue": kapak + sıra. */
  let playerView = "page";
  function openPlayer(view) {
    playerView = view || (HAS_SC && MODE === "sc" ? "page" : "queue");
    if (playerOpen) { renderScPage(); renderMini(); return; }
    playerOpen = true;
    // Masaüstü YT Music'te ana alan her zaman parça görünümüdür; şarkı sözleri
    // sağ paneldeki sekmede açılır. Otomatik söz görünümü mobil/SC için kalır.
    if (DESKTOP && MODE === "yt") {
      if (lyricTab === "lyrics") setNowView("track");
    } else if (prefs.lyricsAutoOpen === "true" && prefs.lyricsEnabled !== "false") {
      setNowView("lyrics");
    }
    showOver($("#player"));
    if (!DESKTOP) renderNow();
    if (HAS_SC) renderScPage();
    renderMini();
    $("#now-page").scrollTop = 0;
    scheduleVideoRect();
  }
  let floatingPlayer, quickSearch;
  function renderFloatingPlayer() {
    if (!floatingPlayer?.open) return;
    const cur = S.cur;
    const key = JSON.stringify([cur?.id, cur?.av, cur?.title, cur?.artist]);
    if (floatingPlayer.dataset.track !== key) {
      floatingPlayer.dataset.track = key;
      $("#float-art").innerHTML = artHtml(cur, false, 80);
      $("#float-title").textContent = cur?.title || "Sıra boş";
      $("#float-artist").textContent = cur?.artist || "";
      floatingPlayer.querySelectorAll("[data-control]").forEach(b => b.disabled = !cur);
    }
    const playing = S.want && S.state !== 4;
    const play = $("#float-play");
    const label = playing ? "Duraklat" : "Oynat";
    if (play.title !== label) {
      play.title = label;
      play.setAttribute("aria-label", label);
      play.innerHTML = ico(playing ? "pause" : "play");
    }
  }

  function setFloatingPlayer(enabled) {
    if (enabled && playerFullscreen && !setPlayerFullscreen(false)) return;
    try {
      if (!window.FM.playerMini(enabled)) throw new Error();
    } catch (_) {
      if (enabled) toast("Mini oynatıcı açılamadı", true);
      else $("#float-back").title = "Ana pencereye dönülemedi, yeniden dene";
      return;
    }
    if (enabled) {
      floatingPlayer.showModal();
      renderFloatingPlayer();
      paintProgress(S.pos || 0);
    } else {
      floatingPlayer.close();
      $("#player-mini").focus();
    }
    syncVideoRect();
    scheduleVideoRect();
  }

  if (DESKTOP && window.FM_WINDOWS) {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "btn btn-ghost";
    button.id = "player-mini";
    button.title = "Mini oynatıcı (her zaman üstte)";
    button.setAttribute("aria-label", button.title);
    button.innerHTML = ico("miniWindow");
    $("#player-more").before(button);
    button.addEventListener("click", () => setFloatingPlayer(true));

    floatingPlayer = document.createElement("dialog");
    floatingPlayer.id = "floating-player";
    floatingPlayer.setAttribute("aria-label", "Mini oynatıcı");
    floatingPlayer.innerHTML = `
      <div id="float-art"></div>
      <div class="float-info"><strong id="float-title"></strong><span id="float-artist"></span></div>
      <button type="button" id="float-back" title="Ana pencereye dön (Esc)" aria-label="Ana pencereye dön (Esc)">${ico("fullscreen")}</button>
      <div class="float-controls">
        <button type="button" data-control="prev" title="Önceki" aria-label="Önceki">${ico("prev")}</button>
        <button type="button" data-control="play" id="float-play" autofocus></button>
        <button type="button" data-control="next" title="Sonraki" aria-label="Sonraki">${ico("next")}</button>
      </div>
      <div id="float-progress"></div>`;
    document.body.append(floatingPlayer);
    $("#float-back").addEventListener("click", () => setFloatingPlayer(false));
    floatingPlayer.addEventListener("click", e => {
      const control = e.target.closest("[data-control]");
      if (control) $("#c-" + control.dataset.control).click();
    });
    floatingPlayer.addEventListener("cancel", e => {
      e.preventDefault();
      setFloatingPlayer(false);
    });
    window.addEventListener("keydown", e => {
      if (!floatingPlayer.open) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopImmediatePropagation();
        setFloatingPlayer(false);
      } else if (e.altKey || e.ctrlKey || e.metaKey) {
        e.stopPropagation();
      }
    }, true);
  }

  let playerFullscreen = false;
  let fullscreenButton;
  function renderFullscreenButton() {
    const label = playerFullscreen ? "Tam ekrandan çık (Esc)" : "Tam ekran";
    fullscreenButton.title = label;
    fullscreenButton.setAttribute("aria-label", label);
    fullscreenButton.innerHTML = ico(playerFullscreen ? "restore" : "fullscreen");
  }
  function setPlayerFullscreen(enabled) {
    if (enabled === playerFullscreen) return true;
    try {
      if (window.FM.playerFullscreen(enabled)) {
        playerFullscreen = enabled;
        renderFullscreenButton();
        scheduleVideoRect();
        return true;
      }
    } catch (_) {}
    toast("Tam ekran değiştirilemedi", true);
    return false;
  }
  if (DESKTOP && window.FM_WINDOWS) {
    fullscreenButton = document.createElement("button");
    fullscreenButton.type = "button";
    fullscreenButton.className = "btn btn-ghost";
    fullscreenButton.id = "player-fullscreen";
    renderFullscreenButton();
    $("#player-more").before(fullscreenButton);
    fullscreenButton.addEventListener("click", () => setPlayerFullscreen(!playerFullscreen));
    window.addEventListener("keydown", e => {
      if (quickSearch?.open || e.key !== "Escape" || !playerFullscreen || e.target?.closest?.(".at-pointer")) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      setPlayerFullscreen(false);
    }, true);
  }
  function closePlayer(instant) {
    if (!playerOpen) return;
    if (playerFullscreen && !setPlayerFullscreen(false)) return;
    playerOpen = false;
    hideOver($("#player"), instant === true);
    renderMini();
    scheduleVideoRect();
  }

  let setPage = null;
  function openSettings() {
    settingsOpen = true;
    showOver($("#settings"));
    showSetMenu(false);
    renderPrefs(); renderDownloads(); renderStats(); renderAccount(); renderAnim(); renderLyricProviders();
  }
  function closeSettings() {
    if (!settingsOpen) return;
    settingsOpen = false;
    hideOver($("#settings"));
  }
  /** Ayarlar: her işlemin kendi sayfası. */
  function openSub(k) {
    setPage = k;
    const t = $('#set-menu [data-open="' + k + '"] b');
    $("#settings-title").textContent = t ? t.textContent.toLocaleUpperCase("tr") : "AYARLAR";
    $("#set-menu").hidden = true;
    $$("#settings .sp").forEach((p) => { p.hidden = p.dataset.sp !== k; });
    const p = $('#settings .sp[data-sp="' + k + '"]');
    if (p) replay(p, "a-in");
    $("#settings .page").scrollTop = 0;
    if (k === "log") pollLogs();
    if (k === "dl") { renderDownloads(); renderStats(); renderDirs(); }
    if (k === "local") renderDirs();
    if (k === "acct") { renderAccount(); renderSc(); }
    if (k === "anim") renderAnim();
    if (k === "lyrics") renderLyricProviders();
    if (k === "stats") renderListenStats();
    if (k === "play") renderHiddenRecommendations();
  }
  function showSetMenu(animate) {
    setPage = null;
    $("#settings-title").textContent = "AYARLAR";
    $$("#settings .sp").forEach((p) => { p.hidden = true; });
    const m = $("#set-menu");
    m.hidden = false;
    if (animate) replay(m, "a-in");
  }
  $("#set-menu").addEventListener("click", (e) => {
    const t = e.target.closest("[data-open]");
    if (t) openSub(t.dataset.open);
  });
  $("#player-close").addEventListener("click", () => closePlayer());
  $("#settings-close").addEventListener("click", () => { if (setPage) showSetMenu(true); else closeSettings(); });
  $("#gear").addEventListener("click", openSettings);

  // Çaları aşağı çekerek kapat (sayfa en üstteyken); sayfa kaymışsa elle kaydır.
  (function pullToClose() {
    const pl = $("#player");
    const page = $("#now-page");
    let st = null;
    pl.addEventListener("pointerdown", (e) => {
      if (!e.target.closest(".over-head, .np") || e.target.closest("input, button")) return;
      st = { x: e.clientX, y: e.clientY, dy: 0, mode: null, s0: page.scrollTop, head: !!e.target.closest(".over-head") };
    });
    pl.addEventListener("pointermove", (e) => {
      if (!st) return;
      const dx = e.clientX - st.x, dy = e.clientY - st.y;
      if (!st.mode) {
        if (Math.abs(dy) < 10 || Math.abs(dy) < Math.abs(dx)) { if (Math.abs(dx) > 14) st = null; return; }
        // Başlıktan çekmek her zaman kapatır; kapaktan çekmek sadece sayfa en üstteyken.
        st.mode = st.head ? (dy > 0 ? "pull" : "none") : (st.s0 > 0 || dy < 0 ? "scroll" : "pull");
        if (st.mode === "none") { st = null; return; }
        if (st.mode === "pull") pl.classList.add("is-pull");
      }
      if (st.mode === "scroll") { page.scrollTop = st.s0 - dy; return; }
      st.dy = Math.max(0, dy);
      pl.style.transform = "translateY(" + st.dy + "px)";
      // Kendi kutusunun dışına (alttaki çalar çubuğunun üstüne) taşmasın.
      pl.style.clipPath = "inset(0 0 " + st.dy + "px 0)";
    });
    const end = () => {
      if (!st) return;
      const s0 = st;
      st = null;
      if (s0.mode !== "pull") return;
      pl.classList.remove("is-pull");
      pl.classList.add("pull-back");
      if (s0.dy > 110) {
        pl.style.transform = "translateY(100%)";
        pl.style.clipPath = "inset(0 0 100% 0)";
        setTimeout(() => { pl.classList.remove("pull-back"); pl.style.transform = ""; pl.style.clipPath = ""; closePlayer(true); }, 200);
      } else {
        pl.style.transform = "";
        pl.style.clipPath = "";
        setTimeout(() => pl.classList.remove("pull-back"), 220);
      }
    };
    pl.addEventListener("pointerup", end);
    pl.addEventListener("pointercancel", end);
  })();
  function openSleepTimerMenu() {
    const remaining = sleepTimer ? fmt(Math.ceil((sleepTimer.deadline - Date.now()) / 1000)) : "";
    const items = [15, 30, 45, 60].map((minutes) => ({
      g: "◷", t: minutes + " dakika sonra duraklat", fn: () => setSleepTimer(minutes),
    }));
    items.push({
      g: "⏹", t: sleepTimer && sleepTimer.endOfTrack ? "Bu şarkı bitince durdur (açık)" : "Bu şarkı bitince durdur",
      fn: () => setSleepTimer(0, true),
    });
    if (sleepTimer) items.unshift({
      g: "×", t: "Zamanlayıcıyı iptal et (" + (sleepTimer.endOfTrack ? "şarkı sonu" : remaining + " kaldı") + ")", danger: true, fn: cancelSleepTimer,
    });
    menu({
      title: "UYKU ZAMANLAYICISI",
      sub: sleepTimer
        ? (sleepTimer.endOfTrack ? "mevcut şarkı bitince duraklatılacak" : remaining + " kaldı · yeni süre mevcut sayacı değiştirir")
        : "Seçtiğin süre sonunda müzik duraklatılır.",
      items,
    });
  }
  function setSleepTimer(minutes, endOfTrack) {
    if (sleepTimer) clearTimeout(sleepTimer.timeout);
    const token = {};
    if (endOfTrack) {
      sleepTimer = { deadline: Infinity, timeout: 0, token, endOfTrack: true };
      toast("Bu şarkı bitince müzik duraklatılacak");
      return;
    }
    const deadline = Date.now() + minutes * 60_000;
    const timeout = setTimeout(() => {
      if (!sleepTimer || sleepTimer.token !== token) return;
      sleepTimer = null;
      FM.pause();
      setTimeout(() => { try { poll(); } catch (e) { showErr(e.message); } }, 100);
      toast("Uyku zamanlayıcısı müziği duraklattı");
    }, minutes * 60_000);
    sleepTimer = { deadline, timeout, token, endOfTrack: false };
    toast(minutes + " dakika sonra müzik duraklatılacak");
  }
  // Süre dolmuşsa (uygulama arka plandayken setTimeout gecikse de) poll()duraklatır.
  function checkSleepTimer() {
    if (sleepTimer && !sleepTimer.endOfTrack && Date.now() >= sleepTimer.deadline) {
      clearTimeout(sleepTimer.timeout);
      sleepTimer = null;
      FM.pause();
      toast("Uyku zamanlayıcısı müziği duraklattı");
      return true;
    }
    if (sleepTimer && sleepTimer.endOfTrack && S.state === 4) {
      sleepTimer = null;
      FM.pause();
      toast("Uyku zamanlayıcısı müziği duraklattı");
      return true;
    }
    return false;
  }
  function cancelSleepTimer() {
    if (!sleepTimer) return;
    clearTimeout(sleepTimer.timeout);
    sleepTimer = null;
    toast("Uyku zamanlayıcısı iptal edildi");
  }
  $("#player-more").addEventListener("click", () => menu({
    title: "SIRA",
    sub: queue.length + " şarkı",
    items: [
      { g: "＋", t: "Playlist'e ekle", fn: () => { if (S.cur) pickList([S.cur]); else toast("çalan şarkı yok", true); } },
      { g: "⤮", t: S.shuffled ? "Karıştırmayı kapat" : "Sıradakileri karıştır", fn: () => $("#c-shuf").click() },
      { g: "◷", t: "Uyku zamanlayıcısı" + (sleepTimer ? " · " + fmt(Math.ceil((sleepTimer.deadline - Date.now()) / 1000)) : ""), fn: openSleepTimerMenu },
      { g: "≡", t: "Sırayı liste olarak kaydet", fn: () => $("#q-save").click() },
      { g: "✕", t: "Sırayı temizle", danger: true, fn: () => $("#q-clear").click() },
    ],
  }));

  // Android geri tuşu: önce açık pencere, sonra ana sekme; en son uygulama arka plana.
  window.onBack = () => {
    if ($(".modal:not(.a-out)")) { closeModal($(".modal:not(.a-out)")); return true; }
    if ($(".scrim:not(.a-out)")) { closeMenu(); return true; }
    if (playerOpen) { closePlayer(); return true; }
    if (!$("#sheet").hidden) { closeSheet(); return true; }
    if (settingsOpen && setPage) { showSetMenu(true); return true; }
    if (settingsOpen) { closeSettings(); return true; }
    if (tab !== "home") { go("home"); return true; }
    return false;
  };

  // --- sıraya ekleme ---------------------------------------------------------------

  const MODE_TOAST = {
    now: "▶ çalıyor",
    next: "↳ sıradaki",
    end: "＋ sıraya eklendi",
    replace: "▶ sıra yenilendi",
    shuffle: "⤮ karışık çalıyor",
  };
  function enqueue(songs, mode, start) {
    if (!songs || !songs.length) return;
    const n = FM.enqueue(JSON.stringify(songs), mode, start || 0);
    const what = songs.length > 1 ? n + " şarkı " : "";
    toast((mode === "end" || mode === "next") && songs.length > 1 ? what + MODE_TOAST[mode] : MODE_TOAST[mode]);
    setTimeout(poll, 120);
  }
  function tapSong(song, ctx) {
    // İyimser arayüz: ağ beklemeden mini çalar ve başlık hemen görünür.
    pendingRead?.abort();
    tapAt = performance.now();
    tapId = song.id;
    console.info("[FLUX] dokunma → " + song.title);
    if (!S.cur || S.cur.id !== song.id) {
      S.cur = song;
      // İyimser sıfırlama: çubuk eski parçanın konumunu göstermesin.
      S.pos = 0;
      S.dur = (song.dur || 0) * 1000;
      S.playing = false;
      renderMini();
      renderNow();
    } else {
      S.pos = 0;
      renderMini();
      renderNow();
    }
    // Şarkıya tıklanınca geniş oynatıcı kendiliğinden açılır; açıksa açık kalır
    // ve yeni şarkının bilgileri güncellenir.
    if (wide() && !playerOpen) openPlayer();
    // Ana sayfa ve aramada: sıra tamamen o şarkı olur (öneriler açıksa arkası kendiliğinden gelir).
    if (ctx && (ctx.kind === "home" || ctx.kind === "search")) { enqueue([song], "replace"); return; }
    // Sıra hâlâ bu listeyse (sırası değişmemiş): sırada o şarkıya geç.
    const list = ctx && (ctx.list || ctx.items);
    if (list && list.length && queue.length === list.length && ctx.k >= 0 && ctx.k < list.length &&
        list[ctx.k] && list[ctx.k].id === song.id && queue.every((q, i) => q.id === (list[i] || {}).id)) {
      S.pos = 0;
      S.dur = (song.dur || 0) * 1000;
      renderMini();
      renderNow();
      FM.jump(ctx.k);
      setTimeout(poll, 100);
      return;
    }
    // Liste içinden (çalma listesi, albüm, YouTube listesi) tek şarkı açıldı:
    // tüm liste sıraya girer ve seçilen şarkıdan başlar. Böylece "sıradaki"
    // düğmesi o listede ilerler.
    if (list && list.length > 1 && (ctx.pid || ctx.kind === "yt" || ctx.kind === "artist")) {
      const pool = list.filter((x) => x && x.id && (x.kind === "song" || !x.kind));
      const at = pool.findIndex((x) => x.id === song.id);
      if (at >= 0) { enqueue(pool, "replace", at); return; }
    }
    enqueue([song], prefs.tap || "now");
  }

  // --- şarkı satırları (kitaplık, arama, liste) -----------------------------------------------

  // Uniform desktop rows only. Keep the full data and the original event indices.
  const rowWindows = new WeakMap();
  function clearWindows(el) {
    for (const view of rowWindows.get(el) || []) view.dispose();
    rowWindows.delete(el);
  }

  function rowScroller(el) {
    for (let p = el; p; p = p.parentElement) {
      if (/^(auto|scroll)$/.test(getComputedStyle(p).overflowY)) return p;
    }
    return document.scrollingElement;
  }

  function rowWindow(box, items, draw) {
    const count = items.length;
    box.dataset.count = count;
    const mounted = new Map();
    const template = document.createElement("template");
    let scroller, height = 56, frame = 0;
    function insert(i, before) {
      template.innerHTML = draw(items[i], i);
      const row = template.content.firstElementChild;
      row.dataset.slot = i;
      row.dataset.key = items[i].id;
      row.style.top = i * height + "px";
      box.insertBefore(row, before);
      mounted.set(i, row);
      return row;
    }

    // Keep a real row for measuring fractional CSS sizes after resize/show.
    const first = insert(0, null);
    function update() {
      const rect = scroller.getBoundingClientRect();
      const top = rect.top - box.getBoundingClientRect().top;
      const start = Math.max(0, Math.floor(top / height) - 8);
      const end = Math.min(count, Math.ceil((top + scroller.clientHeight) / height) + 8);
      const focused = document.activeElement?.closest(".row");
      const keep = new Set([0]);
      for (let i = start; i < end; ++i) keep.add(i);
      for (const [i, row] of mounted) {
        if (row.classList.contains("is-drag")) keep.add(i);
        // Native Tab and Shift+Tab must reach the logical neighbours even
        // after the mouse wheel has moved focus outside the viewport.
        if (row === focused) {
          for (let j = Math.max(0, i - 1); j <= Math.min(count - 1, i + 1); ++j) keep.add(j);
        }
      }
      for (const [i, row] of mounted) {
        if (!keep.has(i)) { row.remove(); mounted.delete(i); }
      }
      let next = null;
      for (const i of [...keep].sort((a, b) => b - a)) next = mounted.get(i) || insert(i, next);
    }
    function schedule() {
      if (!frame) frame = requestAnimationFrame(() => { frame = 0; update(); });
    }
    function measure() {
      const parent = rowScroller(box);
      if (parent !== scroller) {
        scroller?.removeEventListener("scroll", schedule);
        scroller = parent;
        scroller.addEventListener("scroll", schedule, { passive: true });
      }
      height = parseFloat(getComputedStyle(first).height) || height;
      box.style.height = count * height + "px";
      for (const [i, row] of mounted) row.style.top = i * height + "px";
      update();
    }
    const observer = new ResizeObserver(measure);
    observer.observe(first);
    observer.observe(box.parentElement);
    observer.observe(document.documentElement);
    box.addEventListener("focusin", update);
    measure();
    function restoreFocus({ index, key, button }) {
      if (items[index]?.id !== key) index = items.findIndex(item => item.id === key);
      if (index < 0 || button < 0) return;
      const next = [...box.children].find(row => Number(row.dataset.slot) > index);
      const row = mounted.get(index) || insert(index, next || null);
      $$("button", row)[button]?.focus({ preventScroll: true });
    }
    return { update, restoreFocus, dispose() {
      observer.disconnect();
      cancelAnimationFrame(frame);
      scroller.removeEventListener("scroll", schedule);
      box.removeEventListener("focusin", update);
    } };
  }

  // Allow fixed headers, multiple groups and suggestions outside the window.
  function renderRows(el, build) {
    const blocks = [];
    const active = document.activeElement;
    const slot = DESKTOP && active?.closest(".row-window > .row");
    const restore = slot && el.contains(slot) && {
      group: $$(".row-window", el).indexOf(slot.parentElement),
      index: Number(slot.dataset.slot), key: slot.dataset.key,
      button: $$("button", slot).indexOf(active)
    };
    const html = build((items, draw) => {
      if (!DESKTOP || items.length <= 100) return items.map(draw).join("");
      blocks.push({ items, draw });
      return '<div class="row-window" style="height:' + items.length * 56 + 'px"></div>';
    });
    // The provisional height can temporarily clamp scrollTop near the end.
    const parent = blocks.length && rowScroller(el);
    const scroll = parent && parent.scrollTop;
    el.innerHTML = html;
    if (!blocks.length) return;
    const boxes = $$(".row-window", el);
    const views = blocks.map(({ items, draw }, i) => rowWindow(boxes[i], items, draw));
    rowWindows.set(el, views);
    if (parent.scrollTop !== scroll) {
      parent.scrollTop = scroll;
      views.forEach(view => view.update());
    }
    if (restore) views[restore.group]?.restoreFocus(restore);
  }


  /**
   * opts: { remote, handle, ctx:{ kind, pid } }
   * Satırlar liste öğesine bağlanan dizideki sıra numarasını (data-k) taşıyor.
   */
  function songRow(s, k, opts) {
    const o = opts || {};
    const off = !S.online && !s.dl;
    const meta = [];
    if (s.dl) meta.push(s.local ? '<span class="dl">◆</span>' : '<span class="dl">↓</span>');
    meta.push(s.video ? '<span class="vid-tag">VİDEO</span>' : '<span class="aud-tag">SES</span>');
    if (DESKTOP && s.id?.startsWith("yt:") ? likedNow(s) : s.liked) meta.push('<span class="lk">♥</span>');
    if (o.sub) meta.push(esc(o.sub));
    else {
      const arN = cleanArt(s.artist);
      meta.push(arN ? '<button class="ar-link" type="button" data-artist="' + esc(arN) + '">' + esc(arN) + "</button>" : esc("—"));
      if (s.views) meta.push(esc(s.views));
      if (s.album) meta.push(esc(cleanArt(s.album)));
      if (s.dur && !(DESKTOP && MODE === "yt")) meta.push(fmt(s.dur));
    }
    return '<div class="row' + (!DESKTOP && s.id && s.id === S.cur?.id ? " is-cur" : "") + (off ? " is-nope" : "") + '" data-k="' + k + '" data-sid="' + esc(s.id || "") + '">' +
      (o.handle ? '<span class="handle">≡</span>' : "") +
      artHtml(s, o.remote) +
      '<div class="t"><div class="nm">' + esc(s.title) + '</div><div class="ar">' + meta.join(" · ") + "</div></div>" +
      (DESKTOP && s.dur ? '<span class="pl-dur">' + esc(fmt(s.dur)) + "</span>" : "") +
      '<button class="add" type="button" data-act="add" aria-label="sıraya ekle">＋</button>' +
      '<button class="more" type="button" data-act="more" aria-label="menü">⋯</button>' +
      "</div>";
  }

  /** Bir listeye satır davranışı: dokun / ＋ / ⋯ / uzun bas. */
  function bindSongList(el, getItems, getCtx, sel, attr) {
    sel = sel || ".row";
    attr = attr || "k";
    if (DESKTOP) bindContext(el, sel, row => {
      const k = Number(row.dataset[attr]), items = getItems();
      const it = items[k];
      if (!it) return;
      if (it.kind === "pl") return openListMenu(it.id);
      if (["artist", "album", "list"].includes(it.kind)) {
        return menu({ title: it.title, items: [{ g: "→", t: "Aç", fn: () => row.click() }] });
      }
      const ctx = { k, items, ...getCtx?.() };
      if (ctx.kind === "pl" && k >= ctx.list.length) ctx.kind = "qsugg";
      if (ctx.kind === "home" || ctx.kind === "qsugg") delete ctx.items;
      openSongMenu(it, ctx);
    });
    let lp = null, lpFired = false;
    el.addEventListener("pointerdown", (e) => {
      const row = e.target.closest(sel);
      if (e.button !== 0 || !row || e.target.closest(".handle, [data-act]")) return;
      lpFired = false;
      const x = e.clientX, y = e.clientY;
      lp = { x, y, t: setTimeout(() => {
        lpFired = true;
        const it = getItems()[Number(row.dataset[attr])];
        if (it && it.kind === "pl") { openListMenu(it.id); return; }
        if (it && it.kind === "song" || it && !it.kind) openSongMenu(it, Object.assign({ k: Number(row.dataset[attr]), items: getItems() }, getCtx ? getCtx() : {}));
      }, 520) };
    });
    const cancel = (e) => {
      if (!lp) return;
      if (e.type === "pointermove" && Math.hypot(e.clientX - lp.x, e.clientY - lp.y) < 10) return;
      clearTimeout(lp.t); lp = null;
    };
    el.addEventListener("pointermove", cancel);
    el.addEventListener("pointerup", cancel);
    el.addEventListener("pointercancel", cancel);
    el.addEventListener("contextmenu", (e) => e.preventDefault());
    attachSwipe(el, "＋ SIRAYA", (row) => {
      const it = getItems()[Number(row.dataset[attr])];
      if (it && (it.kind === "song" || !it.kind)) enqueue([it], "end");
    });
    el.addEventListener("click", (e) => {
      if (lpFired) { lpFired = false; return; }
      if (Date.now() - (el._swipeAt || 0) < 350) return;
      const row = e.target.closest(sel);
      if (!row || e.target.closest(".handle")) return;
      const k = Number(row.dataset[attr]);
      const items = getItems();
      const arl = e.target.closest("[data-artist]");
      if (arl && !e.target.closest("[data-act]")) { e.stopPropagation(); const ri = items[k]; openArtistByName(arl.dataset.artist, ri ? srcOf(ri) : ""); return; }
      const it = items[k];
      if (!it) return;
      const ctx = Object.assign({ k, items }, getCtx ? getCtx() : {});
      if (it.kind === "list" || it.kind === "album") { openYtList(it.list || it.url, it.title, it.thumb); return; }
      if (it.kind === "artist") { openArtist(it.artist, it.title, it.thumb); return; }
      if (it.kind === "pl") { openPlaylist(it.id); return; }
      const act = e.target.closest("[data-act]")?.dataset.act;
      if (act === "add") { if (ctx.onAdd) ctx.onAdd(it, k); else enqueue([it], "end"); }
      else if (act === "more") openSongMenu(it, ctx);
      else tapSong(it, ctx);
    });
  }

  /**
   * Satırı soldan sağa kaydır → onGo(row). Dikey kaydırma bozulmasın diye
   * sadece belirgin yatay harekette devreye girer. Yatay kayan rafların içinde kapalı.
   */
  function attachSwipe(listEl, label, onGo) {
    let st = null;
    listEl.addEventListener("pointerdown", (e) => {
      const row = e.target.closest(".row");
      if (e.button !== 0 || !row || row.closest(".hscroll") || e.target.closest(".handle, input")) return;
      st = { row, x: e.clientX, y: e.clientY, dx: 0, on: false };
    });
    listEl.addEventListener("pointermove", (e) => {
      if (!st) return;
      const dx = e.clientX - st.x, dy = e.clientY - st.y;
      if (!st.on) {
        if (Math.abs(dy) > 12 && Math.abs(dy) > Math.abs(dx)) { st = null; return; }
        if (dx < 14 || dx < Math.abs(dy) * 1.4) return;
        st.on = true;
        st.hint = document.createElement("div");
        st.hint.className = "swipe-hint";
        st.hint.textContent = label;
        st.row.prepend(st.hint);
        st.row.classList.add("is-swiping");
        listEl._swipeAt = Date.now();
      }
      st.dx = Math.max(0, dx);
      const w = st.row.offsetWidth;
      const shown = st.dx < 90 ? st.dx : 90 + (st.dx - 90) * 0.35;
      [...st.row.children].forEach((c) => { if (c !== st.hint) c.style.transform = "translateX(" + Math.min(shown, w * 0.6) + "px)"; });
      st.hint.classList.toggle("is-go", st.dx >= 90);
    });
    const end = () => {
      if (!st) return;
      const s0 = st;
      st = null;
      if (!s0.on) return;
      listEl._swipeAt = Date.now();
      const kids = [...s0.row.children].filter((c) => c !== s0.hint);
      kids.forEach((c) => { c.style.transition = "transform 0.18s ease-out"; c.style.transform = ""; });
      setTimeout(() => {
        kids.forEach((c) => { c.style.transition = ""; });
        if (s0.hint) s0.hint.remove();
        s0.row.classList.remove("is-swiping");
      }, 190);
      if (s0.dx >= 90) onGo(s0.row);
    };
    listEl.addEventListener("pointerup", end);
    listEl.addEventListener("pointercancel", end);
  }

  /** ≡ tutamacından sürükleyerek sıralama. onMove(from, to). */
  function makeDraggable(listEl, onMove) {
    listEl.addEventListener("pointerdown", (e) => {
      const h = e.target.closest(".handle");
      if (e.button !== 0 || !h) return;
      const row = h.closest(".row");
      const box = row.closest(".row-window");
      const rows = () => $$(".row", box || listEl);
      const from = box ? Number(row.dataset.slot) : rows().indexOf(row);
      const count = box ? Number(box.dataset.count) : rows().length;
      if (from < 0) return;
      e.preventDefault();
      const H = DESKTOP ? row.getBoundingClientRect().height : row.offsetHeight;
      const scroller = DESKTOP ? rowScroller(listEl) : listEl.closest(".page, .sheet-body") || document.scrollingElement;
      const y0 = e.clientY, s0 = scroller.scrollTop;
      let to = from, lastY = y0, raf = 0;
      listEl.classList.add("is-dragging");
      row.classList.add("is-drag");
      try { h.setPointerCapture(e.pointerId); } catch (err) { /* yok */ }

      const layout = () => {
        const dy = lastY - y0 + (scroller.scrollTop - s0);
        row.style.transform = "translateY(" + dy + "px)";
        to = Math.max(0, Math.min(count - 1, from + Math.round(dy / H)));
        if (box) rowWindows.get(listEl)?.forEach(view => view.update());
        rows().forEach((r, index) => {
          const i = box ? Number(r.dataset.slot) : index;
          if (r === row) return;
          let sh = 0;
          if (from < to && i > from && i <= to) sh = -H;
          if (from > to && i < from && i >= to) sh = H;
          r.style.transform = sh ? "translateY(" + sh + "px)" : "";
        });
      };
      // Kenara yaklaşınca kendiliğinden kaydır.
      const auto = () => {
        if (!row.isConnected) { up({ type: "cancel" }); return; }
        const r = scroller.getBoundingClientRect();
        const edge = 56;
        let v = 0;
        if (lastY < r.top + edge) v = -Math.ceil((r.top + edge - lastY) / 6);
        else if (lastY > r.bottom - edge) v = Math.ceil((lastY - (r.bottom - edge)) / 6);
        if (v) { scroller.scrollTop += v; layout(); }
        raf = requestAnimationFrame(auto);
      };
      raf = requestAnimationFrame(auto);
      const move = (ev) => { lastY = ev.clientY; layout(); };
      const up = (event) => {
        cancelAnimationFrame(raf);
        h.removeEventListener("pointermove", move);
        h.removeEventListener("pointerup", up);
        h.removeEventListener("pointercancel", up);
        rows().forEach((r) => { r.style.transform = ""; });
        row.classList.remove("is-drag");
        listEl.classList.remove("is-dragging");
        if (to !== from && event.type === "pointerup" && row.isConnected) onMove(from, to);
      };
      h.addEventListener("pointermove", move);
      h.addEventListener("pointerup", up);
      h.addEventListener("pointercancel", up);
    });
  }

  // --- ÇALAN ---------------------------------------------------------------------------------

  let seeking = false;
  let npId = null;
  // Hız ölçümü: dokunma → ilk ses (FLUX etiketli log).
  let tapAt = 0, tapId = null, lastPlaying = false;

  /**
   * Sanatçı adından sanatçı sayfası. Kaynak, tıklanan şarkının kaynağıdır:
   * yt şarkısında YT profili, sc şarkısında SC profili açılır. Kaynak
   * bilinmiyorsa aktif moda (MODE) düşülür. Bulunamazsa diğer platforma
   * geçilmez — hata bildirilir.
   */
  function openArtistByName(name, src) {
    const first = String(name || "").split(/,| & | ve | x | feat\.? | ft\.? /i)[0].trim();
    if (!first || first === "—") return;
    if (!S.online) { toast("internet yok", true); return; }
    const from = (src === "sc" || src === "yt") ? src : (MODE === "sc" ? "sc" : "yt");
    toast("⌕ " + first);
    call("search", first, "artists", from).then((arr) => {
      const list = (arr || []).filter((x) => x.kind === "artist" && x.artist &&
        (from === "sc" ? String(x.artist).startsWith("sc:") : !String(x.artist).startsWith("sc:")));
      if (!list.length) { toast("sanatçı bulunamadı", true); return; }
      const want = norm(first);
      const hit = list.find((x) => norm(x.title) === want) || list[0];
      closePlayer(true);
      openArtist(hit.artist, hit.title, hit.thumb);
    }).catch((e) => toast("sanatçı açılamadı: " + e.message, true));
  }
  $("#np-artist").addEventListener("click", () => {
    if (!S.cur || S.cur.local) return;
    let a = S.cur.artist || "";
    if (/görüntüleme|izlenme|dinlenme|views?|plays?/i.test(a)) a = String(S.cur.sub || "").split(" • ")[0].trim() || "";
    if (a) openArtistByName(a, srcOf(S.cur));
  });

  /** Baştaki ayraç işaretlerini ("· ", "• ") temizle. */
  function cleanArt(s) { return String(s || "").replace(/^\s*[·•]\s*/, "").trim(); }

  /** YT video kartlarında sanatçı yerine izlenme sayısı yazılmış eski kayıtları düzelt. */
  function artistViews(c) {
    let artist = c ? cleanArt(c.artist) : "";
    let views = c ? (c.views || "") : "";
    if (c && /görüntüleme|izlenme|dinlenme|views?|plays?/i.test(artist)) {
      if (!views) views = artist;
      const parts = String(c.sub || "").split(" • ").map((x) => x.trim()).filter(Boolean);
      const a = parts.find((p) => p && !/görüntüleme|izlenme|dinlenme|views?|plays?/i.test(p));
      artist = a || "—";
    }
    return { artist, views };
  }

  function renderNow() {
    const c = S.cur;
    const np = $("#np");
    np.classList.toggle("is-on", !!S.playing);
    const npKey = c ? (DESKTOP ? artworkKey(c) + "|" + !!c.wide : [c.id, c.wide ? 1 : 0, c.thumb || "", c.artist].join("|")) : null;
    if (npKey !== npId) {
      npId = npKey;
      const npArt = $("#np-art");
      if (npArt) npArt.outerHTML = artHtml(c, false, 600).replace(/<div class="art([^"]*)"/, '<div class="art$1" id="np-art"');
      const npTitle = $("#np-title");
      if (npTitle) npTitle.textContent = c ? c.title : "sıra boş";
      const av = artistViews(c);
      const npArtist = $("#np-artist");
      if (npArtist) npArtist.textContent = c ? (av.artist || "—") : "";
      const vw = $("#np-views");
      if (vw) {
        vw.hidden = !(c && av.views);
        vw.textContent = c ? (av.views || "") : "";
      }
      const alb = $("#np-album");
      if (alb) {
        alb.hidden = !(c && c.album);
        alb.textContent = c ? (c.album || "") : "";
      }
      $("#np-artist").classList.toggle("is-link", !!(c && !c.local && av.artist));
      const isWide = !DESKTOP ? !!c?.wide : !!(c && (c.wide || /maxresdefault|hqdefault|hq720/.test(c.thumb || "")));
      np.classList.toggle("is-wide", isWide);
      const covEl = np.querySelector(".np-cover");
      if (covEl) covEl.classList.toggle("is-wide", isWide);
      lyricsSongId = null;
      lyricsData = null;
      $$(".lyrics-view").forEach((v) => { v._lastActive = -1; });
      if (c && prefs.lyricsEnabled !== "false") {
        if (prefs.lyricsAutoOpen === "true" && !(DESKTOP && MODE === "yt")) setNowView("lyrics");
        fetchLyrics(c);
      } else showLyricsMessage(c ? "Sözler kapalı" : "Bir şarkı çalmaya başlayınca sözler aranır.");
    }
    const badges = [];
    if (c) {
      if (c.local) badges.push('<span class="badge">YEREL</span>');
      else if (c.dl) badges.push('<span class="badge">↓ İNDİRİLDİ</span>');
      else if (!S.online) badges.push('<span class="badge red">ÇEVRİMİÇİ GEREK</span>');
      else if (c.wide) badges.push('<span class="badge is-video">▶ VİDEO</span>');
      else badges.push('<span class="badge">♪ SES</span>');
      if (S.state === 2 && S.want) badges.push('<span class="badge red">YÜKLENİYOR…</span>');
      if (likedNow(c)) badges.push('<span class="badge red">♥</span>');
    }
    const bh = badges.join("");
    if ($("#np-badges").innerHTML !== bh) $("#np-badges").innerHTML = bh;

    // Kalp her zaman gerçek beğeni durumunu göstersin (şarkı değişince de).
    const favOn = likedNow(c);
    setIco($("#np-fav"), favOn ? "heartOn" : "heart");
    $("#np-fav").classList.toggle("is-on", favOn);
    $("#np-fav").setAttribute("aria-pressed", String(favOn));

    const playing = S.want && S.state !== 4 && S.count > 0;
    const pb = $("#c-play");
    setIco(pb, playing ? "pause" : "play");
    pb.classList.toggle("is-on", !!S.playing);
    // Video overlay'i: yalniz video parcasinda ve gorsel bolumde gorunur.
    const vt = $("#np-vtext");
    if (vt) {
      const onVid = !!(c && c.wide) && !np.classList.contains("lyric-mode");
      vt.hidden = !onVid;
      const vp = $("#np-vplay");
      if (vp) setIco(vp, playing ? "pause" : "play");
    }

    paintAbMarkers();
    const dur = (S.dur || 0) / 1000, pos = (S.pos || 0) / 1000;
    if (!seeking && (DESKTOP || (playerOpen && !document.hidden))) {
      const v = dur > 0 ? Math.round((pos / dur) * 1000) : 0;
      const sk = $("#np-seek");
      sk.value = v;
      sk.style.setProperty("--p", v / 10 + "%");
      $("#np-pos").textContent = fmt(pos);
    }
    if (DESKTOP || (playerOpen && !document.hidden)) $("#np-dur").textContent = fmt(dur || (c && c.dur) || 0);

    renderShuffle();
    const rep = $("#c-rep");
    rep.setAttribute("aria-pressed", String(S.repeat > 0));
    setIco(rep, S.repeat === 1 ? "repeat1" : "repeat");
    renderLyricsPlayback();
    if (playerOpen && sideView === "benzer" && S.cur) loadSideSimilar();
    renderQueueSugg();
    scheduleVideoRect();
  }

  let viewSwitchTimer = 0, viewSwitchEl = null;
  function setNowView(view) {
    const next = view === "lyrics" ? "lyrics" : "track";
    const np = $("#np");
    if (!np) return;
    // Masaüstü YT Music: sözler ana alanın yerine geçmez, sağ panel sekmesinde açılır.
    if (DESKTOP && MODE === "yt" && next === "lyrics") { setSideView("lyrics"); return; }
    // Yarım kalan geçiş varsa bitir (hızlı dokunuşlarda takılmasın).
    if (viewSwitchTimer) {
      clearTimeout(viewSwitchTimer);
      viewSwitchTimer = 0;
      if (viewSwitchEl) { viewSwitchEl.classList.remove("np-fade-out"); viewSwitchEl = null; }
    }
    const paint = () => {
      lyricTab = next;
      $("#player").classList.toggle("lyrics-open", lyricTab === "lyrics");
      np.classList.toggle("lyric-mode", lyricTab === "lyrics");
      if (!DESKTOP) $("#np-vtext").hidden = !S.cur?.wide || lyricTab === "lyrics";
      $("#np-lyrics").hidden = lyricTab !== "lyrics";
      $$('[data-now-view]').forEach((b) => b.setAttribute("aria-selected", String(b.dataset.nowView === lyricTab)));
      if (lyricTab === "lyrics" && S.cur && lyricsSongId !== S.cur.id) fetchLyrics(S.cur);
      renderLyricsPlayback();
      scheduleVideoRect();
    };
    const reduce = window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    if (DESKTOP || !playerOpen || lyricTab === next || reduce) { paint(); return; }
    // Yumuşak geçiş: önce eski görünüm kısa sürede söner, sonra yenisi kayarak gelir.
    const outEl = lyricTab === "lyrics" ? $("#np-lyrics") : $(".np-track");
    if (!outEl) { paint(); return; }
    outEl.classList.add("np-fade-out");
    viewSwitchEl = outEl;
    viewSwitchTimer = setTimeout(() => {
      viewSwitchTimer = 0;
      viewSwitchEl = null;
      outEl.classList.remove("np-fade-out");
      paint();
      const inEl = next === "lyrics" ? $("#np-lyrics") : $(".np-track");
      if (!inEl) return;
      const cls = next === "lyrics" ? "np-in-right" : "np-in-left";
      inEl.classList.remove("np-in-right", "np-in-left");
      void inEl.offsetWidth;
      inEl.classList.add(cls);
      setTimeout(() => inEl.classList.remove(cls), 400);
    }, 120);
  }
  $$('[data-now-view]').forEach((b) => b.addEventListener("click", () => setNowView(b.dataset.nowView)));

  // Masaustu yan panel sekmeleri: SONRAKİ / ŞARKI SÖZLERİ / İLGİLİ AKIŞ / BENZER
  // Yalnızca sağ panelin içeriği değişir; ana oynatıcıya (kapak/video/başlık/
  // kontroller) ve playback'e dokunulmaz.
  let sideSim = { key: null, items: [], loading: false, req: 0 };
  let sideRel = { key: null, loading: false };
  function syncSideRelated() {
    const src = $("#qs-list-side");
    const dst = $("#qs-list");
    if (!src || !dst) return;
    const c = S.cur;
    if (c && sideRel.key !== c.id) sideRel = { key: null, loading: false };
    if (src.innerHTML !== dst.innerHTML) src.innerHTML = dst.innerHTML;
    // Dinlenen sarkinin sirasinda sonraki parca yoksa yerel oneri listesi bos
    // kalir; bu durumda YouTube Music'in radyo ("RDAMVM") parcalarini getir.
    if (!qs.items.length && c && String(c.id || "").startsWith("yt:") && S.online) loadSideRelated();
  }
  function loadSideRelated() {
    const c = S.cur;
    if (!c || !String(c.id || "").startsWith("yt:") || !S.online) return;
    const key = c.id;
    if (sideRel.loading && sideRel.key === key) return;
    sideRel = { key, loading: true };
    const el = $("#qs-list-side");
    if (el) el.innerHTML = '<div class="empty-box">öneriler aranıyor…</div>';
    call("similar", key.slice(3)).then((d) => {
      if (!S.cur || S.cur.id !== key || sideRel.key !== key) return;
      sideRel.loading = false;
      const songs = ((d && d.songs) || [])
        .map((x) => Object.assign({ kind: "song" }, x))
        .filter((x) => x && x.id && x.id !== key);
      if (!songs.some(recommendable)) {
        const e2 = $("#qs-list-side");
        if (e2) e2.innerHTML = '<div class="empty-box">öneri yok</div>';
        return;
      }
      qs.items = songs;
      if (qs.rev !== S.srev) qs.rev = S.srev;
      renderQs();
    }).catch(() => {
      if (sideRel.key !== key) return;
      sideRel.loading = false;
      const e2 = $("#qs-list-side");
      if (e2) e2.innerHTML = '<div class="empty-box">öneriler alınamadı</div>';
    });
  }
  function renderSideSimilar() {
    const listEl = $("#side-similar-list");
    if (!listEl) return;
    if (!sideSim.items.length) {
      listEl.innerHTML = '<div class="empty-box">' + (sideSim.loading ? "benzer şarkılar aranıyor…" : "benzer şarkı bulunamadı") + "</div>";
      return;
    }
    listEl.innerHTML = sideSim.items.map((s, k) => songRow(s, k, { remote: !s.dl })).join("");
  }
  function loadSideSimilar(force) {
    const c = S.cur;
    const note = $("#side-similar-note");
    const listEl = $("#side-similar-list");
    if (!listEl) return;
    if (!c) {
      sideSim.key = null;
      sideSim.source = sideSim.items = [];
      if (note) note.textContent = "";
      renderSideSimilar();
      return;
    }
    if (!force && sideSim.key === c.id && (sideSim.loading || sideSim.items.length)) {
      if (!sideSim.loading) renderSideSimilar();
      return;
    }
    const key = c.id;
    const rid = ++sideSim.req;
    sideSim.key = key;
    sideSim.source = sideSim.items = [];
    sideSim.loading = true;
    if (!String(c.id).startsWith("yt:")) {
      sideSim.loading = false;
      if (note) note.textContent = "";
      listEl.innerHTML = '<div class="empty-box">benzer şarkılar için YouTube parçası gerekli</div>';
      return;
    }
    if (note) note.textContent = "benzer şarkılar aranıyor…";
    listEl.innerHTML = '<div class="empty-box">benzer şarkılar aranıyor…</div>';
    if (!S.online) {
      sideSim.loading = false;
      if (note) note.textContent = "";
      listEl.innerHTML = '<div class="empty-box">internet yok</div>';
      return;
    }
    // Yeni şarkı başlarken liste yenilenir; sonuç yalnızca hâlâ aynı şarkı içinse yazılır.
    Promise.resolve(suggest([c], queue.map((q) => q.id), 20, [])).then((items) => {
      if (rid !== sideSim.req || sideSim.key !== key) return;
      if (!S.cur || S.cur.id !== key) return;
      sideSim.loading = false;
      sideSim.source = (items || []).filter((x) => x && x.id && x.id !== key);
      sideSim.items = sideSim.source.filter(recommendable);
      if (note) note.textContent = sideSim.items.length ? "şarkıya benzer parçalar" : "";
      renderSideSimilar();
    }).catch(() => {
      if (rid !== sideSim.req || sideSim.key !== key) return;
      sideSim.loading = false;
      if (note) note.textContent = "";
      listEl.innerHTML = '<div class="empty-box">benzer şarkılar alınamadı</div>';
    });
  }
  function setSideView(view) {
    const tabs = $$("[data-side-view]");
    if (!tabs.length) return;
    if (!["queue", "lyrics", "related", "benzer"].includes(view)) view = "queue";
    sideView = view;
    if (!DESKTOP && view === "lyrics") {
      document.body.classList.remove("sheet-open");
      setNowView("lyrics");
      return;
    }
    const ytDesk = (DESKTOP && MODE === "yt") || !DESKTOP;
    tabs.forEach((b) => {
      const on = b.dataset.sideView === view;
      b.setAttribute("aria-selected", String(on));
      b.tabIndex = on ? 0 : -1;
    });
    const qp = $("#queue-panel");
    if (qp) {
      qp.classList.toggle("show-lyrics", view === "lyrics");
      qp.classList.toggle("show-related", view === "related");
      qp.classList.toggle("show-similar", view === "benzer");
    }
    const rel = $("#np-related");
    const flt = $("#q-filter");
    const cur = $("#q-current");
    const sideLyr = $("#side-lyrics");
    const sim = $("#side-similar");
    if (ytDesk) {
      // Sağ panel içi görünümler
      if (sideLyr) {
        sideLyr.hidden = view !== "lyrics";
        if (view === "lyrics") {
          if (S.cur && lyricsSongId !== S.cur.id) fetchLyrics(S.cur);
          renderLyricsPlayback();
        }
      }
      if (sim) sim.hidden = view !== "benzer";
      if (view === "lyrics") {
        if (rel) rel.hidden = true;
        if (flt) flt.hidden = true;
        if (cur) cur.hidden = true;
      } else if (view === "related") {
        syncSideRelated();
        if (rel) rel.hidden = false;
        const chips = $("#qs-chips");
        if (flt && chips) { flt.innerHTML = chips.innerHTML; flt.hidden = !chips.children.length; }
        if (cur) cur.hidden = false;
        const ct = $("#np-title"), ca = $("#np-artist");
        const qt = $("#q-current-title"), qa = $("#q-current-artist");
        if (qt && ct) qt.textContent = ct.textContent;
        if (qa && ca) qa.textContent = ca.textContent;
      } else if (view === "benzer") {
        if (rel) rel.hidden = true;
        if (flt) flt.hidden = true;
        if (cur) cur.hidden = true;
        loadSideSimilar();
      } else {
        if (rel) rel.hidden = true;
        const chips = $("#qs-chips");
        if (flt && chips) { flt.innerHTML = chips.innerHTML; flt.hidden = !chips.children.length; }
        else if (flt) flt.hidden = true;
        if (cur) cur.hidden = false;
        const ct = $("#np-title"), ca = $("#np-artist");
        const qt = $("#q-current-title"), qa = $("#q-current-artist");
        if (qt && ct) qt.textContent = ct.textContent;
        if (qa && ca) qa.textContent = ca.textContent;
      }
      renderQueueSugg();
      return;
    }
    // Masaüstü dışı / SC: eski davranış
    if (sideLyr) sideLyr.hidden = true;
    if (sim) sim.hidden = true;
    if (view === "lyrics") {
      setNowView("lyrics");
      if (rel) rel.hidden = true;
      if (flt) flt.hidden = true;
      if (cur) cur.hidden = true;
    } else {
      setNowView("track");
      if (view === "related" || view === "benzer") {
        syncSideRelated();
        if (rel) rel.hidden = false;
      } else if (rel) rel.hidden = true;
      const chips = $("#qs-chips");
      if (flt && chips) { flt.innerHTML = chips.innerHTML; flt.hidden = !chips.children.length; }
      else if (flt) flt.hidden = true;
      if (cur) cur.hidden = false;
    }
  }
  $$("[data-side-view]").forEach((b) => {
    b.addEventListener("click", () => setSideView(b.dataset.sideView));
    b.addEventListener("keydown", (e) => {
      if (e.key !== "ArrowLeft" && e.key !== "ArrowRight" && e.key !== "Home" && e.key !== "End") return;
      const list = $$("[data-side-view]").filter((x) => !x.disabled && x.offsetParent !== null);
      const i = list.indexOf(b);
      if (i < 0) return;
      e.preventDefault();
      let n = i;
      if (e.key === "ArrowLeft") n = (i - 1 + list.length) % list.length;
      else if (e.key === "ArrowRight") n = (i + 1) % list.length;
      else if (e.key === "Home") n = 0;
      else if (e.key === "End") n = list.length - 1;
      list[n].focus();
      setSideView(list[n].dataset.sideView);
    });
  });
  const sideSimList = $("#side-similar-list");
  if (sideSimList) bindSongList(sideSimList, () => sideSim.items, () => ({ kind: "side-sim" }));
  const sideSimRefresh = $("#side-similar-refresh");
  if (sideSimRefresh) sideSimRefresh.addEventListener("click", () => loadSideSimilar(true));
  if (!DESKTOP) {
    window.__FM_MOB_PLAYER = {
      cur: () => S.cur,
      downloadRevision: () => S.drev,
      idle: idleTask,
      like: () => { if (S.cur) toggleLike(S.cur); },
      addToList: () => { if (S.cur) pickList([S.cur]); else toast("çalan şarkı yok", true); },
      download: () => {
        if (!S.cur) return;
        if (S.cur.dl && !S.cur.local) { FM.deleteDownload(S.cur.id); toast("indirme silindi"); }
        else if (!S.cur.local) { const n = FM.download(JSON.stringify([S.cur])); toast(n ? "↓ indiriliyor" : "zaten indiriliyor"); }
      },
      share: () => {
        if (!S.cur) return;
        const id = String(S.cur.id || "");
        const url = S.cur.url || (id.startsWith("yt:") ? "https://music.youtube.com/watch?v=" + id.slice(3) : "");
        if (!url) { toast("paylaşılacak bağlantı yok", true); return; }
        if (navigator.share) {
          navigator.share({ title: S.cur.title || "FluxMusic", text: (S.cur.artist ? S.cur.artist + " - " : "") + (S.cur.title || ""), url }).catch(() => {});
        } else if (navigator.clipboard && navigator.clipboard.writeText) {
          navigator.clipboard.writeText(url).then(() => toast("Bağlantı kopyalandı"), () => toast("Kopyalanamadı", true));
        }
      },
      setSideView: (v) => setSideView(v),
      setNowView: (v) => setNowView(v),
      getNowView: () => lyricTab,
      getSideView: () => sideView,
    };
  }
  // q-filter haplari, qs-chips ile ayni islevi yapar (secili duruma gore yenile)
  const qf = $("#q-filter");
  if (qf) qf.addEventListener("click", (e) => {
    const b = e.target.closest("[data-chip-i]");
    if (!b) return;
    const src = $("[data-chip-i='" + b.dataset.chipI + "']", $("#qs-chips"));
    if (src) src.click();
    qf.querySelectorAll("[data-chip-i]").forEach((x) => x.setAttribute("aria-pressed", String(x === b)));
  });
  // Ilgili akis satiri: ana oneri listesiyle ayni davranis (cal / ekle / menu).
  const qss = $("#qs-list-side");
  if (qss) qss.addEventListener("click", (e) => {
    const row = e.target.closest(".row[data-k]");
    if (!row) return;
    const k = Number(row.dataset.k);
    const it = qs.items[k];
    if (!it) return;
    const arl = e.target.closest("[data-artist]");
    if (arl && !e.target.closest("[data-act]")) { e.stopPropagation(); openArtistByName(arl.dataset.artist, srcOf(it)); return; }
    const ctx = { kind: "qsugg", k, items: qs.items };
    const act = e.target.closest("[data-act]")?.dataset.act;
    if (act === "add") { enqueue([it], "end"); qs.items = qs.items.filter((x) => x.id !== it.id); renderQs(); }
    else if (act === "more") openSongMenu(it, ctx);
    else tapSong(it, ctx);
  });

  // Yatay kaydırma: sağa → Parça, sola → Şarkı sözleri.
  (function swipeNowView() {
    const pl = $("#player");
    let sw = null;
    pl.addEventListener("pointerdown", (e) => {
      if (pl.classList.contains("is-sc")) return;
      if (e.target.closest("input, .np-tabs, .sc-wave")) return;
      sw = { x: e.clientX, y: e.clientY, id: e.pointerId, dx: 0 };
    });
    pl.addEventListener("pointermove", (e) => {
      if (!sw || e.pointerId !== sw.id) return;
      sw.dx = e.clientX - sw.x;
      // Dikey hareket ağır basarsa kaydırma sayılmaz (sayfa/söz kaydırma bozulmaz).
      if (Math.abs(e.clientY - sw.y) > Math.abs(sw.dx) * 1.2) sw = null;
    });
    const end = (e) => {
      if (!sw || e.pointerId !== sw.id) { sw = null; return; }
      const dx = e.clientX - sw.x, dy = e.clientY - sw.y;
      sw = null;
      if (Math.abs(dx) < 55 || Math.abs(dx) < Math.abs(dy) * 1.3) return;
      if (dx > 0) { if (lyricTab === "lyrics") setNowView("track"); }
      else if (lyricTab !== "lyrics") setNowView("lyrics");
    };
    pl.addEventListener("pointerup", end);
    pl.addEventListener("pointercancel", () => { sw = null; });
  })();

  // Söz görünümleri: #np-lyrics (mobil / SC / ana alan) ve #side-lyrics (masaüstü YT sağ panel).
  // İkisi de aynı veriyi ve satır vurgusunu paylaşır.
  const LYRIC_PROVIDERS = [
    { id: "better", name: "Better Lyrics", site: "https://betterlyrics.org" },
    { id: "unison", name: "Unison", site: "https://unison.betterlyrics.org" },
    { id: "lrclib", name: "LRCLIB", site: "https://lrclib.net" },
    { id: "youtube", name: "YouTube captions", site: "https://music.youtube.com" },
    { id: "lrcred", name: "lrc.red", site: "https://lrc.red", optIn: true },
    { id: "kugou", name: "KuGou", site: "https://www.kugou.com", optIn: true },
  ];
  function songSource(id) {
    const source = J(prefs.songLyricSources || "{}", {})?.[id];
    return LYRIC_PROVIDERS.some(p => p.id === source && (source !== "youtube" || id.startsWith("yt:"))) ? source : "";
  }
  function saveSongSource(id, source) {
    const choices = Object.assign(Object.create(null), J(prefs.songLyricSources || "{}", {}));
    if (source) choices[id] = source;
    else delete choices[id];
    prefs.songLyricSources = JSON.stringify(choices);
    FM.setPref("songLyricSources", prefs.songLyricSources);
  }
  $$(".lyrics-source").forEach(select => {
    select.innerHTML = '<option value="">Otomatik</option>' + LYRIC_PROVIDERS.map(p =>
      '<option value="' + p.id + '">' + esc(p.name) + '</option>').join("");
    select.addEventListener("change", () => {
      if (!S.cur || prefs.lyricsEnabled === "false") return;
      saveSongSource(S.cur.id, select.value);
      fetchLyrics(S.cur, true);
    });
  });
  function showLyricsMessage(message) {
    $$(".lyrics-source").forEach(select => {
      select.disabled = !S.cur || prefs.lyricsEnabled === "false";
      select.querySelector('[value="youtube"]').disabled = !S.cur?.id?.startsWith("yt:");
      select.value = S.cur ? songSource(S.cur.id) : "";
    });
    $$(".lyrics-view").forEach((view) => {
      const pv = view.querySelector(".lyrics-provider");
      view._lastActive = -1;
      if (pv) pv.textContent = message;
      const ls = view.querySelector(".lyrics-lines");
      if (ls) ls.innerHTML = '<div class="lyric-empty">' + esc(message) + "</div>";
      const cr = view.querySelector(".lyrics-credit");
      if (cr) cr.textContent = "";
    });
  }
  function fetchLyrics(song, force) {
    if (!song || prefs.lyricsEnabled === "false") { showLyricsMessage("Sözler kapalı"); return; }
    if (!force && lyricsSongId === song.id) return;
    lyricsSongId = song.id;
    const rid = ++lyricsRequest;
    lyricsData = null;
    showLyricsMessage("Sözler aranıyor…");
    call("lyrics", song.id, song.title || "", song.artist || "", Number(S.dur || (song.dur || 0) * 1000), songSource(song.id), !!force).then((data) => {
      if (rid !== lyricsRequest || !S.cur || S.cur.id !== song.id) return;
      lyricsData = data || null;
      const lines = data && Array.isArray(data.lines) ? data.lines : [];
      if (!lines.length) { showLyricsMessage("Bu şarkı için söz bulunamadı"); return; }
      const providerText = (data.providerName || "Sözler") + (data.synced ? " · senkron" : " · zaman bilgisi yok");
      const linesHtml = lines.map((line) => {
        const words = Array.isArray(line.words) ? line.words : [];
        // Sağlayıcı kelimeleri boşluksuz veriyor; kelimeler arasına boşluk koy.
        const text = words.length ? words.map((w) => {
          const wt = String(w.text || "");
          const gap = /\s$/.test(wt) ? "" : " ";
          return '<span class="lyric-word" data-start="' + Number(w.start) + '" data-end="' + Number(w.end) + '">' + esc(wt) + "</span>" + gap;
        }).join("") : esc(line.text || "");
        const reading = line.reading ? '<span class="lyric-reading">' + esc(line.reading) + '</span>' : "";
        return '<div class="lyric-line" data-start="' + Number(line.start == null ? -1 : line.start) + '" data-end="' + Number(line.end == null ? -1 : line.end) + '">' + text + reading + "</div>";
      }).join("");
      let credit = "";
      if (data.provider === "unison") {
        credit = '<a href="' + esc(data.creditUrl || "https://unison.betterlyrics.org") + '" target="_blank" rel="noreferrer">Lyrics from Unison</a>';
        if (data.creditName) credit += ' · ' + (data.creditCurator ? '<a href="' + esc(data.creditCurator) + '" target="_blank" rel="noreferrer">' + esc(data.creditName) + '</a>' : esc(data.creditName));
      }
      $$(".lyrics-view").forEach((view) => {
        const pv = view.querySelector(".lyrics-provider");
        if (pv) pv.textContent = providerText;
        const ls = view.querySelector(".lyrics-lines");
        if (ls) ls.innerHTML = linesHtml;
        const cr = view.querySelector(".lyrics-credit");
        if (cr) cr.innerHTML = credit;
        view._lastActive = -1;
      });
      renderLyricsPlayback();
    }).catch((err) => {
      if (rid !== lyricsRequest) return;
      showLyricsMessage("Sözler alınamadı");
    });
  }
  function updateLyricWords(line, pos) {
    for (const word of line.children) {
      const start = Number(word.dataset.start), end = Number(word.dataset.end);
      const timed = pos != null && start >= 0 && end > start;
      word.classList.toggle("is-singing", timed && start <= pos && pos < end);
      word.classList.toggle("is-sung", timed && pos >= end);
    }
  }
  function renderLyricsPlayback(estPos) {
    if (DESKTOP && (!playerOpen || document.hidden)) return;
    const sideOpen = (!DESKTOP || MODE === "yt") && sideView === "lyrics";
    if (lyricTab !== "lyrics" && !sideOpen) return;
    if (!lyricsData || !Array.isArray(lyricsData.lines)) return;
    const pos = Number(estPos != null ? estPos : estimatedPos(performance.now()));
    const highlight = prefs.lyricsHighlight || "progress";
    $$(".lyrics-view").forEach((view) => {
      const viewVisible = !view.hidden && view.offsetParent !== null;
      if (!viewVisible) return;
      const box = view.querySelector(".lyrics-lines");
      if (!box) return;
      const lines = box.children;
      let active = -1, end = 0;
      for (let i = lines.length - 1; i >= 0; --i) {
        const start = Number(lines[i].dataset.start);
        if (start < 0 || start > pos) continue;
        const next = Number(lines[i+1]?.dataset.start);
        const explicit = Number(lines[i].dataset.end);
        end = next > start ? next : explicit > start ? explicit : start + 5000;
        if (pos < end) { active = i; break; }
      }
      const prev = view._lastActive ?? -1;
      if (box.dataset.highlight !== highlight) box.dataset.highlight = highlight;
      if (active !== prev) {
        if (lines[prev]) {
          lines[prev].classList.remove("is-current");
          updateLyricWords(lines[prev], null);
          lines[prev].style.removeProperty("--line-progress");
        }
        view._lastActive = active;
        if (active >= 0) {
          lines[active].classList.add("is-current");
          lines[active].scrollIntoView({ block: "center", behavior: "smooth" });
        }
      }
      const line = lines[active];
      if (line && highlight === "progress") {
        const start = Number(line.dataset.start);
        line.style.setProperty("--line-progress", (pos - start) / (end - start) * 100 + "%");
      } else if (line) line.style.removeProperty("--line-progress");
      if (line) updateLyricWords(line, highlight === "textfill" ? pos : null);
    });
  }
  $$(".lyrics-refresh").forEach((b) => b.addEventListener("click", () => fetchLyrics(S.cur, true)));
  // Zaman damgalı söz satırına tıkla: o satırın başına sar.
  document.addEventListener("click", (e) => {
    const line = e.target.closest(".lyrics-view .lyric-line");
    if (!line) return;
    const st = Number(line.dataset.start);
    if (!(st >= 0)) return;
    FM.seek(st);
    setTimeout(() => renderLyricsPlayback(), 140);
  });
  $("#sc-lyrics").addEventListener("click", () => setNowView("lyrics"));
  // Kalp hem mobilde hem masaüstünde çalışır (önceden yalnız masaüstü dalında bağlıydı).
  $("#np-fav").addEventListener("click", () => { if (S.cur) toggleLike(S.cur); });

  $("#np-seek").addEventListener("input", (e) => {
    seeking = true;
    const v = Number(e.target.value);
    e.target.style.setProperty("--p", v / 10 + "%");
    $("#np-pos").textContent = fmt(((S.dur || 0) / 1000) * (v / 1000));
  });
  $("#np-seek").addEventListener("change", (e) => {
    FM.seek(((S.dur || 0) * Number(e.target.value)) / 1000);
    setTimeout(() => { seeking = false; }, 300);
  });
  const abState = () => ({ a: (S.abA != null ? S.abA : -1), b: (S.abB != null ? S.abB : -1) });
  function paintAbMarkers() {
    const { a, b } = abState();
    const dur = S.dur || 0;
    const wrap = $("#np-ab");
    if (!wrap) return;
    const show = a >= 0 && b > a && dur > 0;
    wrap.hidden = !show;
    if (show) {
      $("#np-ab-a").style.left = (a / dur * 100).toFixed(2) + "%";
      $("#np-ab-b").style.left = (b / dur * 100).toFixed(2) + "%";
    }
    const note = $("#ab-note");
    if (note) {
      if (a >= 0 && b <= a) {
        note.hidden = false;
        note.textContent = "A: " + fmt(a / 1000) + " · B bekleniyor";
      } else if (!show) note.hidden = true;
      else {
        note.hidden = false;
        note.textContent = "A " + fmt(a / 1000) + " → B " + fmt(b / 1000);
      }
    }
  }
  $("#ab-set-a").addEventListener("click", () => {
    const pos = Math.round(estimatedPos(performance.now()));
    FM.setAb("a", pos);
    toast("A noktası: " + fmt(pos / 1000));
    setTimeout(poll, 120);
  });
  $("#ab-set-b").addEventListener("click", () => {
    const pos = Math.round(estimatedPos(performance.now()));
    const { a } = abState();
    if (a >= 0 && pos <= a) { toast("B, A'dan sonra olmalı", true); return; }
    FM.setAb("b", pos);
    toast("B noktası: " + fmt(pos / 1000));
    setTimeout(poll, 120);
  });
  $("#ab-clear").addEventListener("click", () => {
    FM.setAb("clear", 0);
    toast("A-B tekrarı kapatıldı");
    setTimeout(poll, 120);
  });
  $("#c-play").addEventListener("click", () => { FM.toggle(); setTimeout(poll, 100); });
  $("#c-next").addEventListener("click", () => { FM.next(); setTimeout(poll, 100); });
  $("#c-prev").addEventListener("click", () => { FM.prev(); setTimeout(poll, 100); });
  $("#c-rep").addEventListener("click", () => {
    FM.repeat();
    const nxt = { 0: "tekrar: tüm sıra", 2: "tekrar: tek şarkı", 1: "tekrar: kapalı" }[S.repeat || 0];
    toast(nxt);
    setTimeout(poll, 100);
  });
  function renderShuffle() {
    for (const id of ["#c-shuf", "#pb-shuf"]) {
      const button = $(id);
      button.setAttribute("aria-pressed", String(!!S.shuffled));
      button.setAttribute("aria-label", "Karıştır");
      button.title = S.shuffled ? "Karıştırmayı kapat ve özgün sıraya dön" : "Sıradakileri karıştır";
    }
  }

  function toggleShuffle() {
    if (!S.shuffled && queue.length - (S.index + 1) < 2) {
      toast("karıştıracak kadar şarkı yok");
      return;
    }
    FM.shuffleUpcoming();
    toast(S.shuffled ? "özgün sıraya dönüldü" : "⤮ sıradakiler karıştırıldı");
    setTimeout(poll, 100);
  }
  $("#c-shuf").addEventListener("click", toggleShuffle);

  // --- SIRA ------------------------------------------------------------------------------------

  function renderQueue() {
    const el = $("#queue");
    clearWindows(el);
    $("#q-count").textContent = queue.length + " şarkı";
    if (!queue.length) {
      el.innerHTML = '<div class="empty-box">sıra boş</div>';
      lastIndex = -2;
      return;
    }
    renderRows(el, rows => rows(queue, (s, i) => {
      const cur = S.index;
      const off = !S.online && !s.dl;
      const cls = "row" + (i === cur ? " is-cur" : DESKTOP && i < cur ? " is-past" : "") + (off ? " is-nope" : "");
      const meta = [];
      if (srcOf(s) && !(DESKTOP && MODE === "yt")) meta.push(srcChip(s));
      if (s.auto) meta.push('<span class="auto-tag">Otomatik</span>');
      if (s.dl) meta.push(s.local ? '<span class="dl">◆</span>' : '<span class="dl">↓</span>');
      if (DESKTOP && s.id?.startsWith("yt:") && likedNow(s)) meta.push('<span class="lk">♥</span>');
      const arQ = cleanArt(s.artist);
      meta.push(arQ ? '<button class="ar-link" type="button" data-artist="' + esc(arQ) + '">' + esc(arQ) + "</button>" : esc("—"));
      if (s.dur && !(DESKTOP && MODE === "yt")) meta.push(fmt(s.dur));
      return '<div class="' + cls + '" data-i="' + i + '">' +
        '<span class="handle">≡</span>' +
        '<span class="num">' + (i === cur ? "▶" : pad(i + 1)) + "</span>" +
        artHtml(s, false) +
        '<div class="t"><div class="nm">' + esc(s.title) + '</div><div class="ar">' + meta.join(" · ") + "</div></div>" +
        (DESKTOP && s.dur ? '<span class="pl-dur">' + esc(fmt(s.dur)) + "</span>" : "") +
        '<button class="rm" type="button" data-act="rm" aria-label="çıkar">✕</button></div>';
    }));
    lastIndex = S.index;
    renderQueueSugg();
  }

  // Sıradakiler paneli: kuyrukta çalacak sonraki parça yokken YT radyo önerileri
  // (otomatik oynat) listelenir; satıra tıklayınca sıraya eklenir.
  let qSugg = { key: null, items: [], loading: false };
  function qNeedsSugg() {
    if (!(S.online && (!DESKTOP || MODE === "yt"))) return false;
    if (prefs.radio === "false") return false;
    const c = S.cur;
    if (!c || !String(c.id || "").startsWith("yt:")) return false;
    if (sideView !== "queue") return false;
    return !queue.length || S.index >= queue.length - 1;
  }
  function loadQueueSugg() {
    const c = S.cur;
    if (!c) return;
    const key = c.id;
    if (qSugg.key === key && (qSugg.loading || qSugg.items.length)) return;
    qSugg = { key, items: [], loading: true };
    renderQueueSugg();
    call("similar", String(key).slice(3)).then((d) => {
      if (!S.cur || S.cur.id !== key || qSugg.key !== key) return;
      qSugg.loading = false;
      qSugg.items = ((d && d.songs) || [])
        .map((x) => Object.assign({ kind: "song" }, x))
        .filter((x) => x && x.id && x.id !== key);
      renderQueueSugg();
    }).catch(() => {
      if (qSugg.key !== key) return;
      qSugg.loading = false;
      renderQueueSugg();
    });
  }
  function renderQueueSugg() {
    const el = $("#queue-sugg");
    if (!el) return;
    {
      const signature = [qNeedsSugg(), S.cur?.id, qrev, qSugg.loading].join("|");
      if (el._sig === signature && el._source === qSugg.items) return;
      el._sig = signature;
      el._source = qSugg.items;
    }
    if (!qNeedsSugg()) { if (!qSugg.loading && !qSugg.items.length) qSugg.key = null; el.hidden = true; el.innerHTML = ""; el._items = []; return; }
    el.hidden = false;
    const c = S.cur;
    if (c && qSugg.key !== c.id) {
      loadQueueSugg();
      return;
    }
    const have = new Set(queue.map((x) => x.id));
    const list = qSugg.items.filter((x) => recommendable(x) && !have.has(x.id)).slice(0, 20);
    el._items = list;
    if (!list.length) {
      el.innerHTML = '<div class="qs-head">Otomatik oynat</div><div class="empty-box">' + (qSugg.loading ? "öneriler aranıyor…" : "öneri yok") + "</div>";
      return;
    }
    el.innerHTML = '<div class="qs-head">Otomatik oynat</div>' + list.map((s, k) =>
      '<div class="row qs-row" data-qk="' + k + '" data-sid="' + esc(s.id || "") + '">' + artHtml(s, !s.dl) +
      '<div class="t"><div class="nm">' + esc(s.title) + '</div><div class="ar">' + esc(cleanArt(s.artist) || "—") + "</div></div>" +
      '<button class="more" type="button" data-act="more" aria-label="Şarkı menüsü">⋯</button>' +
      '<button class="add" type="button" data-act="add" aria-label="sıraya ekle">＋</button></div>').join("");
  }
  const qSuggEl = $("#queue-sugg");
  if (qSuggEl) qSuggEl.addEventListener("click", (e) => {
    const row = e.target.closest(".qs-row");
    if (!row) return;
    const it = (qSuggEl._items || [])[Number(row.dataset.qk)];
    if (!it) return;
    if (e.target.closest('[data-act="more"]')) { openSongMenu(it, { kind: "qsugg" }); return; }
    enqueue([it], "end");
    qSugg.items = qSugg.items.filter((x) => x.id !== it.id);
    renderQueueSugg();
  });

  /** Sadece çalan şarkı değiştiyse: listeyi baştan çizmeden sınıfları güncelle. */
  function markQueue() {
    if (lastIndex === S.index) return;
    if (!DESKTOP) {
      const rows = $("#queue").children;
      for (const i of [lastIndex, S.index]) {
        const row = rows[i];
        if (!row || !row.hasAttribute("data-i")) continue;
        row.classList.toggle("is-cur", i === S.index);
        $(".num", row).textContent = i === S.index ? String.fromCharCode(9654) : pad(i + 1);
      }
      lastIndex = S.index;
      return;
    }
    for (const row of $$("#queue .row[data-i]")) {
      const i = Number(row.dataset.i);
      if (i < Math.min(lastIndex, S.index) || i > Math.max(lastIndex, S.index)) continue;
      row.classList.toggle("is-cur", i === S.index);
      row.classList.toggle("is-past", i < S.index);
      if (i === lastIndex || i === S.index) $(".num", row).textContent = i === S.index ? "▶" : pad(i + 1);
    }
    lastIndex = S.index;
  }

  attachSwipe($("#queue"), "↳ SIRADAKİ YAP", (row) => {
    const i = Number(row.dataset.i);
    const to = S.index + 1;
    if (i === S.index || i === to) { toast("zaten sırada"); return; }
    FM.move(i, i < S.index ? S.index : to);
    queue.splice(i < S.index ? S.index : to, 0, queue.splice(i, 1)[0]);
    if (i < S.index) S.index--;
    renderQueue();
    toast("↳ sıradaki");
  });
  $("#queue").addEventListener("click", (e) => {
    if (Date.now() - ($("#queue")._swipeAt || 0) < 350) return;
    const qar = e.target.closest("[data-artist]");
    if (qar) { e.stopPropagation(); const qi = Number(qar.closest("[data-i]")?.dataset.i); openArtistByName(qar.dataset.artist, qi >= 0 && queue[qi] ? srcOf(queue[qi]) : ""); return; }
    const row = e.target.closest(".row");
    if (!row || e.target.closest(".handle")) return;
    const i = Number(row.dataset.i);
    if (e.target.closest("[data-act=rm]")) {
      const s = queue[i];
      FM.remove(i);
      queue.splice(i, 1);
      if (i < S.index) S.index--;
      renderQueue();
      toast("✕ çıkarıldı: " + (s ? s.title : ""));
      return;
    }
    if (i === S.index) { FM.toggle(); return; }
    FM.jump(i);
    setTimeout(poll, 100);
  });
  makeDraggable($("#queue"), (from, to) => {
    FM.move(from, to);
    // İyimser: hemen yerinde göster, sonra Kotlin'den gelen ile tazelenir.
    queue.splice(to, 0, queue.splice(from, 1)[0]);
    if (S.index === from) S.index = to;
    else if (from < S.index && to >= S.index) S.index--;
    else if (from > S.index && to <= S.index) S.index++;
    renderQueue();
  });

  $("#q-clear").addEventListener("click", () => {
    if (!queue.length) return;
    const upcoming = queue.length - (S.index + 1);
    menu({
      title: "SIRAYI TEMİZLE",
      items: [
        upcoming > 0 && { g: "⇣", t: "Sadece sıradakileri sil", sub: upcoming + " şarkı", fn: () => { FM.clearUpcoming(); toast("sıradakiler silindi"); } },
        { g: "✕", t: "Tüm sırayı sil", danger: true, fn: () => { FM.clearQueue(); toast("sıra temizlendi"); } },
      ],
    });
  });
  $("#q-save").addEventListener("click", () => {
    if (!queue.length) { toast("sıra boş"); return; }
    ask("SIRAYI LİSTE OLARAK KAYDET", "sıra " + new Date().toLocaleDateString("tr-TR"), (name) => {
      FM.saveQueue(name);
      toast("≡ kaydedildi: " + name);
    });
  });

  // --- mini çalar -------------------------------------------------------------------------------

  let miniId = null;
  function syncMiniOverflow() {
    const titleEl = $("#mini-title");
    if (titleEl) titleEl.classList.toggle("is-overflow", titleEl.scrollWidth > titleEl.clientWidth + 4);
  }
  function renderMini() {
    const m = $("#mini");
    const c = S.cur;
    const wasHidden = m.hidden;
    // Masaüstünde çalar çubuğu "şu an çalıyor" açıkken de görünür (kontroller elinin altında).
    m.hidden = (playerOpen && !wide()) || !c;
    m.classList.toggle("is-open", playerOpen);
    if (m.hidden !== wasHidden || !renderMini.laid) { renderMini.laid = true; layoutChrome(); }
    if (m.hidden) { if (DESKTOP || playerOpen) applyPlayerAccent(c); return; }
    m.dataset.playerSize = prefs.playerSize || "compact";
    m.dataset.pageHidden = String(document.hidden);
    m.classList.toggle("is-playing", !!S.playing);
    if (!DESKTOP && c.id === miniId && c.artist && $("#mini-artist")?.textContent !== c.artist) {
      const artist = $("#mini-artist");
      if (artist) artist.textContent = c.artist;
    }
    const key = DESKTOP ? artworkKey(c) : c.id;
    if (key !== miniId) {
      miniId = key;
      pbSeekDrag = false;
      const sb = $("#pb-seek");
      if (sb) { sb.value = 0; sb.style.setProperty("--p", "0%"); }
      const bbl = $("#pb-bubble");
      if (bbl) bbl.hidden = true;
      const miniArt = $("#mini-art");
      if (miniArt) miniArt.outerHTML = artHtml(c, false).replace(/<div class="art([^"]*)"/, '<div class="art$1" id="mini-art"');
      const miniTitle = $("#mini-title-text");
      if (miniTitle) miniTitle.textContent = c.title;
      const miniArtist = $("#mini-artist");
      if (miniArtist) miniArtist.textContent = c.artist || "—";
      const miniTitleWrap = $("#mini-title");
      if (miniTitleWrap) miniTitleWrap.classList.remove("is-overflow");
      requestAnimationFrame(() => { if (miniId === key) syncMiniOverflow(); });
    }
    applyPlayerAccent(c);
    m.style.setProperty("--player-progress", S.dur ? ((S.pos || 0) / S.dur * 100).toFixed(2) + "%" : "0%");
    $("#pb-size").setAttribute("aria-label", "oynatıcı boyutu: " + ({ large: "büyük", compact: "kompakt", thin: "ince" }[m.dataset.playerSize] || "kompakt"));
    const playing = S.want && S.state !== 4;
    const b = $("#mini-play");
    if (b) { setIco(b, playing ? "pause" : "play"); b.classList.toggle("is-on", !!S.playing); }
    const mp = $("#mini-prog");
    if (mp) mp.style.width = S.dur ? ((S.pos / S.dur) * 100).toFixed(2) + "%" : "0";
    if (DESKTOP) renderBar(c, playing);
  }
  $("#mini").addEventListener("click", (e) => {
    if (e.target.closest("#mini-artist") && S.cur && !S.cur.local) {
      e.stopPropagation();
      openArtistByName(S.cur.artist, srcOf(S.cur));
      return;
    }
    if (e.target.closest("#mini-play")) { FM.toggle(); setTimeout(poll, 100); return; }
    if (e.target.closest("#mini-next")) { FM.next(); setTimeout(poll, 100); return; }
    // Masaüstü çalar çubuğu: düğmeler kendi işini yapar; şarkı adı/kapak → şarkının sayfası
    // (SC parçası → SC parça sayfası), boş bir yer → sıra. Açık olan görünüme tekrar dokun → kapat.
    if (DESKTOP && wide()) {
      if (e.target.closest("button, input, .pb-top, .pb-ctl, .pb-seek, .pb-vol")) return;
      const view = e.target.closest("#mini-art, .t .nm, .t .ar") ? "page" : "queue";
      if (playerOpen && playerView === view) closePlayer(); else openPlayer(view);
      return;
    }
    if (playerOpen) closePlayer(); else openPlayer();
  });

  // --- ANA SAYFA -------------------------------------------------------------------------------------

  const store = {
    get(k) { try { return localStorage.getItem(k); } catch (e) { return null; } },
    set(k, v) { try { localStorage.setItem(k, v); } catch (e) { /* yok */ } },
  };
  // Moda göre ana sayfa önbelleği: {at, acct, data:[{title, strap, rows, items}]}
  let initialLibrary = null, initialQueue = null;
  const homes = !DESKTOP ? {yt: null, sc: null} : { yt: J(store.get("fm.home"), null), sc: J(store.get("fm.home.sc"), null) };
  let homeBusy = false;
  let homeItems = [];
  window.__homeItems = homeItems;
  let homeSecs = [];

  /** YT Music ana sayfası (girişliyse sana özel). 20 dk'da bir tazelenir. */
  /** YT ruh hali düğmesi (Enerjik, Antrenman…): {params, data}; null = normal ana sayfa. */
  let homeChip = null;
  // Ruh hali düğmeleri telefonda da çalışsın: eskiden dinleyici yalnız
  // DESKTOP iken bağlanıyordu, mobilde düğmeler sessizce ölü kalıyordu.
  $("#home").addEventListener("click", (e) => {
    const b = e.target.closest("[data-mood]");
    if (!b) return;
    e.stopPropagation();
    e.preventDefault();
    const p = b.dataset.mood;
    if (homeChip && homeChip.params === p) { homeChip = null; renderHome(); return; }
    homeChip = { params: p, data: null };
    renderHome();
    spinner($("#home-spin"), true);
    call("home", "yt", p).then((d) => { if (homeChip && homeChip.params === p) { homeChip.data = d || []; renderHome(); } })
      .catch((er) => { toast("açılamadı: " + er.message, true); homeChip = null; renderHome(); })
      .finally(() => spinner($("#home-spin"), false));
  }, true);

  /** Ana sayfayı tazele (YT Music'teki aşağı çekme / yenile akışı). */
  function refreshHome() {
    if (!S.online) { toast("internet yok", true); return; }
    if (homeBusy) return;
    // Ruh hali seçiliyse onun akışını tazele; değilse normal ana sayfayı.
    if (MODE === "yt" && homeChip) {
      const p = homeChip.params;
      homeChip = { params: p, data: null };
      spinner($("#home-spin"), true);
      call("home", "yt", p).then((d) => { if (homeChip && homeChip.params === p) { homeChip.data = d || []; renderHome(); } })
        .catch((er) => toast("açılamadı: " + er.message, true))
        .finally(() => spinner($("#home-spin"), false));
      return;
    }
    spinner($("#home-spin"), true);
    loadHome(true);
  }

  function loadHome(force) {
    if (!S.online || homeBusy) return;
    if (!force && document.hidden) return;
    const m = MODE;
    const logged = !!(m === "sc" ? sc.loggedIn : acct.loggedIn);
    const h0 = homes[m];
    const fresh = h0 && Date.now() - h0.at < 20 * 60e3 && h0.acct === logged;
    if (!force && fresh) return;
    // Oturum geri yüklenmesi bitmeden girişsiz ana sayfa çekip kişisel önbelleği ezmeyi önle.
    if (!force && m === "yt" && !logged && S.ytReady === false) return;
    homeBusy = true;
    if (!h0 || force) spinner($("#home-spin"), true);
    call("home", m, "").then((d) => {
      homes[m] = { at: Date.now(), acct: logged, data: d || [] };
      store.set(m === "sc" ? "fm.home.sc" : "fm.home", JSON.stringify(homes[m]));
      if (tab === "home" && MODE === m) renderHome();
    }).catch((e) => {
      if (DESKTOP && MODE !== m) return;
      if (force) toast("ana sayfa alınamadı: " + e.message, true);
      // Hata durumunda kullanıcıya yeniden deneme seçeneği sun.
      const el = $("#home");
      if (el && !(homes[MODE] && homes[MODE].data && homes[MODE].data.length)) {
        el.innerHTML = '<div class="panel home-empty"><div class="panel-head"><h2>ANA SAYFA YÜKLENEMEDİ</h2></div>' +
          '<p class="panel-desc">' + esc(e && e.message ? e.message : "bağlantı hatası") + '</p>' +
          '<div class="row-btns"><button class="btn btn-solid" type="button" id="he-retry">↻ YENİDEN DENE</button></div></div>';
        const rb = $("#he-retry");
        if (rb) rb.addEventListener("click", () => { homeBusy = false; loadHome(true); });
      }
    }).finally(() => {
      homeBusy = false;
      spinner($("#home-spin"), false);
      if (DESKTOP && MODE !== m) loadHome(false);
    });
  }

  function itemArt(it, targetPx = 240) {
    let src = "";
    const fb = (it && it.thumb) ? String(it.thumb) : "";
    if (it.kind === "pl") src = coverUrl(it);
    else if (it.kind === "list" || it.kind === "album") src = fb;
    else src = it.known ? ART + encodeURIComponent(it.id) + (it.av ? "?v=" + it.av : "") : fb;
    if (!DESKTOP) {
      const sz = (u, px) => String(u || "").replace(/=w\d+-h\d+([^&]*)/, "=w" + px + "-h" + px + "$1").replace(/=s\d+([^&]*)/, "=s" + px + "$1");
      const useSrc = src ? sz(src, targetPx) : (fb ? sz(fb, targetPx) : "");
      const fbSized = fb ? sz(fb, targetPx) : "";
      const safeFb = fbSized && fbSized !== useSrc ? esc(fbSized) : "";
      return '<div class="art' + (useSrc ? " is-loading" : "") + '">' + (useSrc ? '<img loading="lazy" decoding="async" data-cover="' + esc(useSrc) + '"' + (safeFb ? ' data-fb="' + safeFb + '"' : "") + ' onload="this.parentNode&&this.parentNode.classList.add(\'has-img\')" onerror="window.__fmImgErr?window.__fmImgErr(this):this.remove()" alt="">' : "") + "</div>";
    }
    return deskArt(src, fb, targetPx);
  }

  function renderHome() {
    const el = $("#home");
    const byId = new Map(lib.map((x) => [x.id, x]));
    const known = (x) => {
      if (!byId.has(x.id)) return x;
      const l = byId.get(x.id);
      const bad = /görüntüleme|izlenme|dinlenme|views?|plays?/i.test(l.artist || "");
      const o = Object.assign({}, x, l);
      if (!DESKTOP && typeof x.musicVideo === "boolean") o.musicVideo = x.musicVideo;
      if (bad && x.artist) {
        o.artist = x.artist;
        o.views = x.views || l.artist;
        if (!o.album) o.album = x.album || "";
      }
      return Object.assign(o, { kind: "song", known: true });
    };
    const now = Date.now();
    const mlib = HAS_SC ? lib.filter(inMode) : lib;
    const played = mlib.filter((x) => x.playedAt > 0);
    const recent = played.slice().sort((a, b) => b.playedAt - a.playedAt).slice(0, 20);
    const top = played.filter(recommendable).sort((a, b) => (b.plays || 0) - (a.plays || 0) || b.playedAt - a.playedAt).slice(0, 27);
    const forgotten = mlib.filter((x) => recommendable(x) && ((DESKTOP && acct.loggedIn && x.id.startsWith("yt:") ? likedNow(x) : x.liked) || (x.plays || 0) >= 3) && (!x.playedAt || now - x.playedAt > 14 * 864e5))
      .sort((a, b) => (b.plays || 0) - (a.plays || 0)).slice(0, 20);
    const fresh = mlib.slice().sort((a, b) => b.addedAt - a.addedAt).slice(0, 20);
    const pls = (DESKTOP ? desktopLists : J(FM.playlists(), [])).filter((p) => !HAS_SC || (MODE === "sc" ? p.sc : !p.sc));
    const hm = homes[MODE];
    // YT: ruh hali düğmesi seçiliyse onun süzdüğü ana sayfa; ilk öğe düğmelerin kendisi.
    const raw = (S.online && (MODE === "yt" && homeChip && homeChip.data ? homeChip.data : hm && hm.data)) || [];
    const moods = (((hm && hm.data) || []).find((x) => x.chips) || {}).chips || [];
    const yt = raw.filter(x => !x.chips).map(sec => ({
      ...sec, items: sec.items.map(x => x.kind === "song" ? known(x) : x).filter(x =>
        x.kind === "song" ? recommendable(x) : x.kind !== "artist" || !hiddenArtists.has(artistKey(x.title)))
    })).filter(sec => sec.items.length);
    const SRC = MODE === "sc" ? "SC" : "YT";
    const mine = (arr) => arr.map((x) => Object.assign({}, x, { kind: "song", known: true }));

    const secs = [];
    if (!yt.length && top.length) secs.push({ title: "Hızlı seçim", strap: "en çok dinlediklerin", style: DESKTOP ? "cards" : "grid", items: mine(top), src: DEV_UP });
    yt.forEach((sec, i) => secs.push({
      title: sec.title, strap: sec.strap, avatar: sec.avatar, all: sec.all,
      style: sec.rows ? "rows" : (i === 0 && sec.items.length >= 6 && !DESKTOP && MODE !== "sc" ? "grid" : "cards"),
      items: sec.items, src: SRC,
    }));
    if (recent.length) secs.push({ title: "Son dinlenenler", strap: "bu " + DEV + "da", style: "cards", items: mine(recent), src: DEV_UP });
    if (forgotten.length) secs.push({ title: "Unutulan favoriler", strap: "bir süredir çalmadın", style: "cards", items: mine(forgotten), src: DEV_UP });
    if (pls.length) secs.push({
      title: "Listelerin", style: "cards", src: DEV_UP,
      items: pls.map((p) => ({ kind: "pl", id: p.id, title: p.name, artist: p.count + " şarkı" + (p.yt ? (p.sc ? " · SC" : " · YT") : ""), coverV: p.coverV })),
    });
    if (yt.length && top.length) secs.push({ title: "Çok dinlediklerin", style: DESKTOP ? "cards" : "grid", items: mine(top), src: DEV_UP });
    if (fresh.length) secs.push({ title: "Yeni eklenenler", style: "cards", items: mine(fresh), src: DEV_UP });

    // Masaüstü YT: hesabın ana sayfası geldiyse sadece o (music.youtube.com'daki gibi), kendi bölümlerimizi katma.
    // "Kitaplığından": kullanıcının gerçek YT çalma listeleri (referanstaki gibi 5. sıraya).
    if (MODE === "yt" && yt.length) {
      const ytSecs = secs.filter((x) => x.src === "YT");
      if (DESKTOP && pls.length && !(homeChip && homeChip.params)) {
        const libSec = {
          title: "Kitaplığından", style: "cards", src: "YTLIB",
          items: pls.map((p) => ({ kind: "pl", id: p.id, title: p.name, artist: p.count + " parça", coverV: p.coverV })),
        };
        ytSecs.splice(Math.min(5, ytSecs.length), 0, libSec);
      }
      secs.splice(0, secs.length, ...ytSecs);
    }
    document.documentElement.classList.toggle("ytm-home", !!(MODE === "yt" && moods.length));

    // Yeniden çizerken kaydırma yerleri kaybolmasın.
    const keep = {};
    $$(".hscroll", el).forEach((h) => { keep[h.dataset.sec] = h.scrollLeft; });

    homeItems = [];
    window.__homeItems = homeItems;
    if (!secs.length) {
      el.innerHTML = '<div class="panel home-empty"><div class="panel-head"><h2>HOŞ GELDİN</h2></div>' +
        '<p class="panel-desc">Henüz dinlediğin bir şey yok. YouTube Music hesabınla giriş yaparsan sana özel ana sayfa ve listelerin gelir; ' +
        "ya da ARA'dan şarkı bul, " + DEV + "daki müzikleri tara.</p>" +
        '<div class="row-btns"><button class="btn btn-solid" type="button" id="he-login">◉ GİRİŞ YAP</button>' +
        '<button class="btn" type="button" data-go="search">⌕ ARA</button>' +
        '<button class="btn btn-ghost" type="button" id="he-scan">◆ ' + (DESKTOP ? "MÜZİK KLASÖRÜ SEÇ" : "TELEFONU TARA") + "</button></div></div>";
      const lg = $("#he-login");
      if (acct.loggedIn) lg.remove(); else lg.addEventListener("click", () => $("#acct-login").click());
      $("#he-scan").addEventListener("click", () => (DESKTOP ? $("#local-pick") : $("#scan")).click());
      return;
    }
    const cur = S.cur && S.cur.id;
    const moodOrder = ["Uykulu","Uyku","Hüzünlü","Enerjik","Keyifli","Odaklanma","Romantik","Canlandırma","Parti","Antrenman","İşe gidip gelme"];
    const moodsOrdered = DESKTOP && MODE === "yt" ? moodOrder.map((t) => moods.find((c) => (c.title || "").toLocaleLowerCase("tr") === t.toLocaleLowerCase("tr"))).filter(Boolean).concat(moods.filter((c) => !moodOrder.some((t) => t.toLocaleLowerCase("tr") === (c.title || "").toLocaleLowerCase("tr")))) : moods;
    const moodRow = MODE === "yt" && moods.length && S.online ? '<div class="ytm-chips">' + moodsOrdered.map((c) =>
      '<button type="button" data-mood="' + esc(c.params) + '"' + (homeChip && homeChip.params === c.params ? ' aria-pressed="true"' : "") + ">" + esc(c.title) + "</button>").join("") + "</div>" : "";
    homeSecs = secs;
    el.innerHTML = moodRow + secs.map((sec, si) => {
      const key = sec.src + ":" + sec.title;
      // Masaüstü YT: bölüm başlığında ▶ Çal (music.youtube.com'da da var).
      const secSongs = sec.items.filter((x) => x.kind === "song" || !x.kind);
      const playAll = MODE === "yt" && secSongs.length > 2
        ? '<button type="button" class="hs-play" data-playall="' + si + '">' + (DESKTOP && MODE === "yt" ? "Tümünü oynat" : "▶ Çal") + '</button>' : "";
      const secWideForce = DESKTOP && sec.style === "cards" && /programlar|canlı performanslar|müzik videoları|Özetler/i.test(sec.title || "");
      const wideCount = sec.items.filter((x) => x.wide).length;
      const secWide = secWideForce || wideCount * 2 > sec.items.length;
      if (secWideForce) sec.items.forEach((x) => { x.wide = true; });
      else if (!secWide) sec.items.forEach((x) => { x.wide = false; });
      const cells = sec.items.map((it) => {
        const h = homeItems.push(it) - 1;
        const nope = it.kind === "song" && !S.online && !it.dl ? " is-nope" : "";
        const isCur = it.kind === "song" && it.id === cur ? " is-cur" : "";
        if (sec.style === "rows") return songRow(it, h, { remote: !it.known }).replace('data-k="', 'data-h="');
        if (sec.style === "grid") {
          return '<button type="button" class="tile' + nope + isCur + '" data-h="' + h + '"' + (!DESKTOP ? ' data-sid="' + esc(it.id || "") + '"' : '') + '>' + itemArt(it, 120) +
            '<span class="lbl">' + heartPrefix(it) + esc(it.title) + (it.wide && !(DESKTOP && MODE === "yt") ? ' <span class="vid-tag">▶ VİDEO</span>' : '') + "</span></button>";
        }
        return '<button type="button" class="card' + (it.kind !== "song" ? " is-list" : "") + (it.kind === "artist" ? " is-artist" : "") + (it.wide ? " is-wide" : "") + nope + isCur + '" data-h="' + h + '" data-sid="' + esc(it.id || "") + '">' + itemArt(it) +
          '<div class="nm">' + heartPrefix(it) + esc(it.title) + '</div><div class="ar">' + esc(it.sub || it.artist || "") + (it.wide && !(DESKTOP && MODE === "yt") ? ' · <span class="vid-tag">▶ VİDEO</span>' : "") + "</div></button>";
      }).join("");
      return '<section class="hs"><div class="hs-head">' + (sec.avatar ? '<img class="hs-av" src="' + esc(sec.avatar) + '" alt="">' : "") +
        '<div class="tt">' + (sec.strap ? '<div class="st">' + esc(sec.strap) + "</div>" : "") +
        "<h2>" + esc(sec.title) + "</h2></div>" +
        (DESKTOP ? '<div class="hs-nav"><button type="button" class="hs-more">Diğer</button>' +
          '<button type="button" class="hs-arrow hs-prev" data-dir="-1">‹</button><button type="button" class="hs-arrow" data-dir="1">›</button></div>' : "") +
        playAll +
        '<span class="src">' + sec.src + "</span></div>" +
        '<div class="hscroll hs-' + sec.style + (sec.style === "cards" && secWide ? " is-wide" : "") + '" data-sec="' + esc(key) + '" data-all="' + esc(sec.all || "") + '" data-allp="' + esc(sec.allParams || "") + '" data-alllists="' + esc(sec.allLists || "") + '">' + cells + "</div></section>";
    }).join("");
    $$(".hscroll", el).forEach((h) => { if (keep[h.dataset.sec]) h.scrollLeft = keep[h.dataset.sec]; });
  }
  bindSongList($("#home"), () => homeItems, () => ({ kind: "home" }), "[data-h]", "h");

  // Bölümdeki "▶ Çal" hapı: bölümün tüm şarkılarını sıraya alır (YT Music'teki Play all).
  $("#home").addEventListener("click", (e) => {
    const b = e.target.closest("[data-playall]");
    if (!b) return;
    e.stopPropagation();
    e.preventDefault();
    const sec = homeSecs[Number(b.dataset.playall)];
    if (!sec) return;
    const songs = sec.items.filter((x) => x.kind === "song" || !x.kind);
    if (songs.length) enqueue(songs, "replace"); else toast("şarkı yok", true);
  }, true);

  // Telefonda aşağı çekerek yenile (YT Music mobil akışı): sayfa başındayken
  // parmağı aşağı sürüklemek ana sayfayı tazeler.
  (function pullToRefresh() {
    const page = $("#home-page");
    if (!page) return;
    let st = null;
    page.addEventListener("touchstart", (e) => {
      st = (!DESKTOP && page.scrollTop <= 0 && e.touches.length === 1) ? { y: e.touches[0].clientY, on: false } : null;
    }, { passive: true });
    page.addEventListener("touchmove", (e) => {
      if (!st || st.on) return;
      if (page.scrollTop > 0) { st = null; return; }
      if (e.touches[0].clientY - st.y > 72) {
        st.on = true;
        toast("↻ yenileniyor…");
        refreshHome();
      }
    }, { passive: true });
    page.addEventListener("touchend", () => { st = null; }, { passive: true });
  })();

  $("#chips").addEventListener("click", (e) => {
    const b = e.target.closest("[data-chip]");
    if (!b) return;
    const c = b.dataset.chip;
    if (c === "shuffle") {
      const pool = S.online ? lib : lib.filter((x) => x.dl);
      if (pool.length) enqueue(pool, "shuffle"); else toast("kitaplık boş — ARA'dan şarkı ekle");
    } else if (c === "dl") {
      libMode = "dl"; libLimit = LIB_LIMIT; go("lib");
    } else if (c === "liked") {
      if (DESKTOP) { $("#lib-q").value = ""; libMode = "liked"; go("lib"); return; }
      const lm = J(FM.playlists(), []).find((p) => p.src === "yt:LM");
      if (lm) { openPlaylist(lm.id); return; }
      const liked = lib.filter((x) => x.liked);
      if (liked.length) openSheet({ kind: "virt", name: "Beğenilenler", songs: liked }); else toast("beğenilen yok");
    } else if (c === "local") {
      const loc = lib.filter((x) => x.local);
      if (loc.length) enqueue(loc, "shuffle"); else toast("yerel şarkı yok");
    } else if (c === "refresh") {
      refreshHome();
    }
  });

  // --- KİTAPLIK ------------------------------------------------------------------------------------

  // YouTube collections live only for the current account revision.
  const collections = new Map();
  function collection(kind) {
    if (!collections.has(kind)) collections.set(kind, {
      items: [], ids: new Set(), tokens: new Set(), writes: new Set(), next: "", busy: false, error: "", done: false
    });
    return collections.get(kind);
  }

  function heartPrefix(song) {
    return DESKTOP && song?.id?.startsWith("yt:") && likedNow(song) ? "♥ " : "";
  }

  function refreshHearts() {
    renderNow();
    renderMini();
    renderQueue();
    if (tab === "lib") renderLib();
    if (tab === "home") renderHome();
    if (tab === "search" && sResults.length) renderSearch();
    if (sh && !sh.loading) renderSheet();
    if (sideSim.items.length) renderSideSimilar();
    if (qs.items.length) renderQs();
  }

  async function loadCollection(kind) {
    const page = collection(kind);
    if (!acct.loggedIn || arev < 0 || page.busy || page.done) return;
    const revision = arev;
    page.busy = true;
    page.error = "";
    try {
      do {
        const result = await call("ytCollection", revision, kind, page.next);
        if (collections.get(kind) !== page || revision !== arev) return;
        if (!Array.isArray(result?.items) || (result.next && page.tokens.has(result.next)))
          throw new Error("Sonraki sayfa okunamadı");
        let date = page.items.at(-1)?.date;
        for (const item of result.items) {
          if (kind === "ytHistory") item.date = date = item.date || date || "Tarih belirtilmedi";
          else if (page.ids.has(item.id)) continue;
          page.ids.add(item.id);
          page.items.push(item);
        }
        page.next = result.next;
        page.done = !page.next;
        if (page.next) page.tokens.add(page.next);
      } while (kind === "likes" && !page.done);
    } catch (error) {
      page.error = error.message || "Kitaplık yüklenemedi";
    } finally {
      page.busy = false;
      if (collections.get(kind) === page && revision === arev) {
        if (kind === "likes") refreshHearts();
        else if (tab === "lib" && libMode === kind) renderLib();
      }
    }
  }

  function refreshCollection(kind) {
    collections.delete(kind);
    if (tab === "lib" && libMode === kind) renderLib();
  }

  function accountSongs(artistId, top = []) {
    const known = new Map(lib.map(s => [s.id, s]));
    const items = collection("likes").items;
    return items.filter(s => !artistId || s.artistIds?.includes(artistId) ||
      (!s.artistIds?.length && top.some(track => track.id === s.id)))
      .map(s => ({ ...s, dl: !!known.get(s.id)?.dl }));
  }

  async function rateAccountSong(song) {
    const page = collection("likes");
    if (page.writes.has(song.id)) return;
    if (!page.done) {
      if (!page.busy) loadCollection("likes");
      toast("Beğeniler yükleniyor, tekrar dene");
      return;
    }
    const on = !page.ids.has(song.id);
    page.writes.add(song.id);
    try {
      const response = await call("ytRate", arev, song.id, on);
      if (collections.get("likes") !== page) return;
      if (!response?.ok) throw new Error("Beğeni doğrulanamadı");
      if (on) {
        const artistIds = song.artistIds || (sh?.shelves && sh.songs.some(s => s.id === song.id) ? [sh.artistId] : []);
        page.items.unshift({ ...song, artistIds });
        page.ids.add(song.id);
      } else {
        page.items = page.items.filter(s => s.id !== song.id);
        page.ids.delete(song.id);
      }
      refreshHearts();
      toast(on ? "♥ Beğenilenler'e eklendi" : "Beğeni kaldırıldı");
    } catch (error) {
      if (collections.get("likes") === page) toast(error.message, true);
    } finally { page.writes.delete(song.id); }
  }

  function renderCollection(el, kind) {
    $("#lib-bar").hidden = true;
    $("#lib-sec").textContent = kind === "artists" ? "Abone olduğun sanatçılar" :
      kind === "albums" ? "Kaydettiğin albümler" : "YouTube Music · Hesap geçmişi";
    libShown = [];
    if (!acct.loggedIn) {
      el.innerHTML = '<div class="empty-box">Bu bölüm için YouTube Music hesabına giriş yap.</div>';
      return;
    }
    const page = collection(kind);
    if (!page.done && !page.busy && !page.error && !page.next) loadCollection(kind);
    const q = norm($("#lib-q").value.trim());
    const visible = page.items.filter(s => !q || norm([s.title, s.artist, s.sub, s.date].join(" ")).includes(q));
    const more = page.busy ? "Yükleniyor…" : page.error ? "Tekrar dene" : page.done ? "Yenile" : "Daha fazla göster";
    const footer = (page.error ? '<div class="empty-box">' + esc(page.error) + '</div>' : "") +
      '<button type="button" class="btn btn-ghost" data-collection-more ' + (page.busy ? "disabled" : "") + '>' + more + '</button>';
    if (!visible.length) {
      el.innerHTML = (!page.busy && !page.error ? '<div class="empty-box">' + (q ? "Eşleşme yok" : "Henüz kayıt yok") + '</div>' : "") + footer;
      return;
    }
    if (kind === "ytHistory") {
      const known = new Map(lib.map(s => [s.id, s]));
      libShown = visible.map(s => known.get(s.id) || s);
      const groups = [];
      visible.forEach((s, i) => {
        if (groups.at(-1)?.date !== s.date) groups.push({ date: s.date, start: i, songs: [] });
        groups.at(-1).songs.push(libShown[i]);
      });
      renderRows(el, rows => groups.map(g => '<div class="lib-grp mono">' + esc(g.date) + '</div>' +
        rows(g.songs, (s, i) => songRow(s, g.start + i, { remote: !s.dl }))).join("") + footer);
    } else {
      renderRows(el, rows => rows(visible, item =>
        '<button type="button" class="row pl-row' + (kind === "artists" ? " is-artist" : "") + '" data-collection-id="' + esc(item.id) + '">' +
        artHtml(item, true) + '<span class="t"><span class="nm">' + esc(item.title) +
        '</span><span class="ar">' + esc(item.sub) + '</span></span></button>') + footer);
    }
  }

  const LIB_MODES = [["lists", "LİSTELER"], ["dl", "İNDİRİLENLER"], ["liked", "BEĞENİLENLER"], ["history", "YEREL GEÇMİŞ"], ["ytHistory", "YT GEÇMİŞİ"], ["artists", "SANATÇILAR"], ["albums", "ALBÜMLER"]];
  // Telefon: kitaplık görünümleri Listeler → Beğenilenler → Geçmiş → İndirilenler.
  const MOB_LIB_MODES = [["lists", "LİSTELER"], ["liked", "BEĞENİLENLER"], ["history", "GEÇMİŞ"], ["dl", "İNDİRİLENLER"]];
  const dlOpen = new Set();
  let libMode = "lists";
  let libShown = [];
  let lists = [];
  const LIB_LIMIT = 400;
  let libLimit = LIB_LIMIT;

  // Mobil: bu oturumdaki beğeni değişiklikleri (YT LM listesi eşitlenene kadar görünümü taze tutar).
  const mobLikeOv = new Map();
  /** Mobil BEĞENİLENLER kaynağı: YouTube "Beğendiğim müzikler" (yt:LM) listesi + yerel beğeniler. */
  function mobLikedSongs() {
    if (DESKTOP && acct.loggedIn) return accountSongs().concat(lib.filter(s => !s.id.startsWith("yt:") && s.liked));
    if (!DESKTOP && MODE === "yt") {
      const lm = J(FM.playlists(), []).find((p) => p.src === "yt:LM");
      if (lm) {
        const p = J(FM.playlist(lm.id), null);
        if (p && Array.isArray(p.songs) && p.songs.length) {
          const byId = new Map(lib.map((x) => [x.id, x]));
          const seen = new Set();
          const out = [];
          for (const r of p.songs) {
            seen.add(r.id);
            if (mobLikeOv.get(r.id) === false) continue;
            const k = byId.get(r.id);
            out.push(k || Object.assign({ liked: true }, r));
          }
          for (const s of lib) {
            if (s.liked && !seen.has(s.id)) out.push(s);
          }
          return out;
        }
      }
    }
    return lib.filter((s) => s.liked);
  }

  function libFiltered() {
    const q = norm($("#lib-q").value.trim());
    let arr = lib;
    if (libMode === "dl") arr = arr.filter((s) => s.dl);
    else if (libMode === "liked") arr = mobLikedSongs();
    if (q) arr = arr.filter((s) => norm(s.title + " " + s.artist).includes(q));
    return arr;
  }

  /** İndirilenler: her liste ayrı grup (hangi listeden indirildiği), en altta tümü. */
  function renderDlGroups(el) {
    const pls = DESKTOP ? desktopLists : J(FM.playlists(), []);
    const all = lib.filter((s) => s.dl);
    const byId = new Map(all.map((s) => [s.id, s]));
    const groups = pls.map((p) => ({ key: p.id, p, songs: (p.ids || []).map((id) => byId.get(id)).filter(Boolean) }))
      .filter((g) => g.songs.length);
    groups.push({ key: "__all", all: true, songs: all });
    $("#lib-sec").innerHTML = "<b>↓</b> " + all.length + " şarkı · " + (groups.length - 1) + " liste";
    if (!all.length) { el.innerHTML = '<div class="empty-box">indirilen yok</div>'; libShown = []; return; }
    libShown = [];
    libGroups = groups;
    renderRows(el, block => groups.map((g, gi) => {
      const open = dlOpen.has(g.key);
      const start = libShown.length;
      if (open) libShown.push(...g.songs);
      const head = '<button type="button" class="dl-head" data-g="' + gi + '">' +
        (g.all ? '<div class="art"></div>' : coverHtml(g.p)) +
        '<div class="t"><div class="nm">' + (g.all ? "TÜM İNDİRİLENLER" : esc(g.p.name)) + '</div><div class="ar">' +
        (g.all ? g.songs.length + " şarkı" : "<b>" + g.songs.length + "</b> / " + g.p.count + " indirili") + "</div></div>" +
        '<span class="pl" data-gplay="' + gi + '">▶</span><span class="chev">›</span></button>';
      const rows = open ? '<div class="dl-songs">' + block(g.songs, (s, i) => songRow(s, start + i)) + "</div>" : "";
      return '<div class="dl-group' + (open ? " is-open" : "") + (g.all ? " is-all" : "") + '">' + head + rows + "</div>";
    }).join(""));
  }
  let libGroups = [];
  let mobHist = null, mobHistBusy = false;
  function renderMobHistory(el) {
    if (mobHist === null) {
      $("#lib-sec").innerHTML = "<b>↺</b> geçmiş yükleniyor…";
      el.innerHTML = '<div class="empty-box">geçmiş yükleniyor…</div>';
      if (!mobHistBusy) {
        mobHistBusy = true;
        call("playHistory").then((recs) => {
          mobHist = Array.isArray(recs) ? recs : [];
          mobHistBusy = false;
          if (tab === "lib" && libMode === "history") renderLib();
        }).catch(() => {
          mobHist = [];
          mobHistBusy = false;
          if (tab === "lib" && libMode === "history") renderLib();
        });
      }
      return;
    }
    const q = norm($("#lib-q").value.trim());
    const recs = mobHist.filter((r) => !q || norm((r.title || "") + " " + (r.artist || "")).includes(q));
    $("#lib-sec").innerHTML = "<b>↺</b> " + recs.length + " çalınan şarkı";
    const historySongs = DESKTOP ? new Map(lib.map(song => [song.id, song])) : null;
    libShown = recs.map(r => historySongs?.get(r.id) ||
      { id: r.id, title: r.title, artist: r.artist, kind: "song", known: true });
    if (!recs.length) {
      el.innerHTML = '<div class="empty-box">' + (q ? "eşleşen şarkı yok" : "henüz çalınan şarkı yok") + "</div>";
      return;
    }
    const agoTxt = (at) => {
      const d = Date.now() - (at || 0), m = Math.floor(d / 60000);
      if (d < 60000) return "az önce";
      if (m < 60) return m + " dk önce";
      if (m < 1440) return Math.floor(m / 60) + " sa önce";
      const dt = new Date(at);
      return dt.toLocaleDateString("tr-TR", { day: "numeric", month: "short" });
    };
    renderRows(el, rows => rows(DESKTOP ? recs : recs.slice(0, libLimit), (r, k) => {
      const sub = [cleanArt(r.artist || ""), agoTxt(r.at)].filter(Boolean).join(" · ");
      return songRow(libShown[k], k, { sub: sub || undefined });
    }));
  }

  function renderLib() {
    clearWindows($("#lib-list"));
    const scLibOn = HAS_SC && MODE === "sc";
    $('[data-view="lib"] .page').classList.toggle("is-sclib", scLibOn);
    $("#sclib").hidden = !scLibOn;
    if (scLibOn) { renderScLib(); return; }
    const LMODES = DESKTOP ? LIB_MODES : MOB_LIB_MODES;
    $("#lib-mode-name").textContent = (LMODES.find((m) => m[0] === libMode) || LMODES[0])[1];
    const isLists = libMode === "lists";
    $("#lib-bar").hidden = isLists || (DESKTOP && libMode === "history") || (libMode === "dl" && !$("#lib-q").value.trim());
    $("#lib-q").placeholder = isLists ? "listelerde ara" : libMode === "history" ? "geçmişte ara" : "şarkı ara (internetsiz çalışır)";
    const el = $("#lib-list");

    if (DESKTOP) $("#lib-view").hidden = !isLists;
    if (DESKTOP && ["artists", "albums", "ytHistory"].includes(libMode)) {
      $("#lib-q").placeholder = "bu bölümde ara";
      return renderCollection(el, libMode);
    }
    if (isLists) {
      lists = DESKTOP ? desktopLists : J(FM.playlists(), []);
      const q = norm($("#lib-q").value.trim());
      const shown = q ? lists.filter((p) => norm(p.name).includes(q)) : lists;
      $("#lib-sec").innerHTML = "<b>≡</b> " + lists.length + " liste";
      if (!shown.length) {
        el.innerHTML = '<div class="empty-box">' + (lists.length ? "eşleşen liste yok" : DESKTOP ? "Henüz liste yok. Yeni bir liste oluşturmak için + düğmesini kullanın." : "liste yok") + "</div>";
        return;
      }
      const dlTxt = (p) => (p.dl === p.count && p.count ? '<span class="dl">↓ hepsi indirili</span>' : p.dl + " indirili");
      const row = (p) =>
        '<div class="row pl-row" data-pl="' + esc(p.id) + '">' +
        coverHtml(p) +
        '<div class="t"><div class="nm">' + esc(p.name) + '</div><div class="ar">' + (p.yt ? '<span class="yt-tag">' + (p.sc ? "SC" : "YT") + "</span> · " : "") + p.count + " şarkı · " +
        dlTxt(p) + "</div></div>" +
        '<button class="more" type="button" data-act="plmore">⋯</button></div>';
      const card = (p) =>
        '<div class="pl-card" data-pl="' + esc(p.id) + '">' + coverHtml(p) +
        '<button class="more" type="button" data-act="plmore">⋯</button>' +
        '<div class="nm">' + esc(p.name) + '</div><div class="ar">' + srcTag(p) + " " + p.count + " şarkı · " + dlTxt(p) + "</div></div>";
      if (!DESKTOP) { el.innerHTML = shown.map(row).join(""); return; }
      // Masaüstü: önce YouTube (ve kendi listelerin), çizgi, sonra SoundCloud; liste ya da kart görünümü.
      const draw = libView === "grid" ? card : row;
      const wrap = (arr, rows) => '<div class="' + (libView === "grid" ? "pl-grid" : "pl-rows") + '">' + (libView === "grid" ? arr.map(draw).join("") : rows(arr, draw)) + "</div>";
      const [yt, scl] = splitLists(shown);
      renderRows(el, rows => (yt.length ? '<div class="lib-grp mono">YOUTUBE MUSIC · ' + yt.length + "</div>" + wrap(yt, rows) : "") +
        (scl.length ? '<div class="lib-grp mono is-sc">SOUNDCLOUD · ' + scl.length + "</div>" + wrap(scl, rows) : ""));
      return;
    }

    if (libMode === "history") { renderMobHistory(el); return; }
    if (libMode === "dl" && !$("#lib-q").value.trim()) { renderDlGroups(el); return; }
    libShown = libFiltered();
    if (DESKTOP) $("#lib-bar").hidden = !libShown.length;
    const dl = lib.filter((s) => s.dl).length;
    $("#lib-sec").innerHTML = "<b>♪</b> " + libShown.length + " şarkı" + (libMode === "all" ? " · " + dl + " internetsiz çalar" : "");
    if (DESKTOP && libMode === "liked" && acct.loggedIn && !collection("likes").done) {
      const page = collection("likes");
      el.innerHTML = '<div class="empty-box">' + (page.error ? esc(page.error) +
        ' <button class="btn btn-ghost" type="button" data-likes-retry>Tekrar dene</button>' : "Beğeniler yükleniyor…") + '</div>';
      return;
    }
    if (!libShown.length) {
      const msg = $("#lib-q").value ? "eşleşen şarkı yok" : {
        dl: "indirilen yok",
        all: "kitaplık boş",
        liked: "beğenilen yok",
      }[libMode];
      el.innerHTML = '<div class="empty-box">' + msg + "</div>";
      return;
    }
    if (DESKTOP) { renderRows(el, rows => rows(libShown, (s, k) => songRow(s, k))); return; }
    const part = libShown.slice(0, libLimit);
    el.innerHTML = part.map((s, k) => songRow(s, k)).join("") +
      (libShown.length > part.length ? '<button class="btn btn-ghost" style="margin:1rem auto" type="button" id="lib-more">+ ' + (libShown.length - part.length) + " DAHA</button>" : "");
  }

  // Masaüstü: liste / kart görünümü ve boyut (sağ üst), tarayıcıda hatırlanır.
  let libView = "list";
  if (DESKTOP) {
    try { libView = localStorage.getItem("fm.libView") || "list"; } catch (e) {}
    let size = 1;
    try { size = Number(localStorage.getItem("fm.libSize")) || 1; } catch (e) {}
    const applyView = () => {
      $("#lib-list").style.setProperty("--lsz", String(size));
      $("#lib-size").value = size;
      $("#lib-size").style.setProperty("--p", (((size - 0.7) / 1.1) * 100).toFixed(1) + "%");
      $$("#lib-view [data-v]").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.v === libView)));
    };
    applyView();
    $("#lib-size").addEventListener("input", (e) => {
      size = Number(e.target.value) || 1;
      try { localStorage.setItem("fm.libSize", String(size)); } catch (er) {}
      applyView();
    });
    $("#lib-view").addEventListener("click", (e) => {
      const b = e.target.closest("[data-v]");
      if (!b) return;
      libView = b.dataset.v;
      try { localStorage.setItem("fm.libView", libView); } catch (er) {}
      applyView();
      if (libMode === "lists") renderLib();
    });
  }

  // Görünüm düğmesi: dokun → sonraki (LİSTELER → İNDİRİLENLER → BEĞENİLENLER → TÜM ŞARKILAR).
  $("#lib-mode").addEventListener("click", () => {
    const modes = DESKTOP ? LIB_MODES : MOB_LIB_MODES;
    const i = modes.findIndex((m) => m[0] === libMode);
    libMode = modes[(i + 1) % modes.length][0];
    if (DESKTOP) $("#lib-q").value = "";
    if (libMode === "history") mobHist = null;
    libLimit = LIB_LIMIT;
    if (DESKTOP) $('[data-view="lib"] .page').scrollTop = 0;
    $("#lib-list").scrollTop = 0;
    replay($("#lib-list"), "a-sw");
    renderLib();
  });
  $("#lib-find").addEventListener("click", () => {
    const box = $("#lib-search");
    box.hidden = !box.hidden;
    $("#lib-find").setAttribute("aria-pressed", String(!box.hidden));
    if (box.hidden) { $("#lib-q").value = ""; renderLib(); } else $("#lib-q").focus();
  });
  $("#lib-new").addEventListener("click", () => menu({
    title: "EKLE",
    items: [
      { g: "≡", t: "Yeni liste", fn: () => ask("YENİ LİSTE", "", (name) => { FM.createPlaylist(name, "[]"); toast("≡ oluşturuldu: " + name); libMode = "lists"; renderLib(); }) },
      { g: "⇣", t: "YouTube linkinden al", fn: () => ask("YOUTUBE / YT MUSIC LİNKİ", "", (url) => importLink(url), { placeholder: "https://music.youtube.com/playlist?list=…", ok: "AL" }) },
      acct.loggedIn && { g: "↻", t: "YouTube kitaplığını eşitle", fn: syncAccount },
      sc.loggedIn && { g: "↻", t: "SoundCloud kitaplığını eşitle", fn: scSync },
      { g: "◆", t: DESKTOP ? "Müzik klasörü seç" : "Telefondaki müzikleri tara", fn: () => (DESKTOP ? $("#local-pick") : $("#scan")).click() },
    ],
  }));
  $("#lib-q").addEventListener("input", () => { libLimit = LIB_LIMIT; renderLib(); });
  $("#lib-q-x").addEventListener("click", (e) => { e.preventDefault(); $("#lib-find").click(); });
  bindSongList($("#lib-list"), () => libShown, () => ({ kind: "lib" }));
  $("#lib-list").addEventListener("click", (e) => {
    if (e.target.closest("[data-likes-retry]")) { loadCollection("likes"); renderLib(); return; }
    if (e.target.closest("[data-collection-more]")) {
      if (collection(libMode).done) refreshCollection(libMode);
      else { loadCollection(libMode); renderLib(); }
      return;
    }
    const card = e.target.closest("[data-collection-id]");
    if (card) {
      const item = collection(libMode).items.find(s => s.id === card.dataset.collectionId);
      if (item) (libMode === "artists" ? openArtist : openYtList)(item.id, item.title, item.thumb);
      return;
    }
    if (e.target.closest("#lib-more")) { libLimit += LIB_LIMIT; renderLib(); return; }
    const gp = e.target.closest("[data-gplay]");
    if (gp) { const g = libGroups[Number(gp.dataset.gplay)]; if (g) enqueue(g.songs, "replace"); return; }
    const gh = e.target.closest("[data-g]");
    if (gh) {
      const g = libGroups[Number(gh.dataset.g)];
      if (!g) return;
      if (dlOpen.has(g.key)) dlOpen.delete(g.key); else dlOpen.add(g.key);
      renderLib();
      return;
    }
    const pl = e.target.closest("[data-pl]");
    if (!pl) return;
    if (e.target.closest("[data-act=plmore]")) { openListMenu(pl.dataset.pl); return; }
    openPlaylist(pl.dataset.pl);
  });
  $("#lib-play").addEventListener("click", () => { if (libShown.length) enqueue(libShown, "replace"); else toast("liste boş"); });
  $("#lib-shuf").addEventListener("click", () => { if (libShown.length) enqueue(libShown, "shuffle"); else toast("liste boş"); });
  $("#lib-add").addEventListener("click", () => { if (libShown.length) enqueue(libShown, "end"); else toast("liste boş"); });
  // --- liste ayrıntısı (sheet) ---------------------------------------------------------------------

  /** sh = { kind: "pl" | "yt", id?, url?, name, songs } */
  let sh = null;

  /** Açık sayfanın altındakiler: albümden geri dönünce sanatçı sayfasına dön. */
  const shStack = [];
  const fwdStack = [];
  function openSheet(data, fromFwd) {
    if (!fromFwd) fwdStack.length = 0;
    const open = !$("#sheet").hidden && !$("#sheet").classList.contains("a-out");
    if (DESKTOP && sh?.loading) { spinner($("#sheet-spin"), false); sh = null; }
    if (open && sh) { sh._scroll = $("#sheet-body").scrollTop; shStack.push(sh); } else if (!open) shStack.length = 0;
    sh = data;
    if (!open) showOver($("#sheet")); else replay($("#sheet-body"), "a-sw");
    $("#sheet-body").scrollTop = 0;
    renderSheet();
    if (DESKTOP && fromFwd) {
      $("#sheet-body").scrollTop = sh._scroll || 0;
      syncSubscription(sh);
    }
  }
  /** Geri: önceki sayfa varsa ona dön, yoksa kapat. */
  function closeSheet() {
    spinner($("#sheet-spin"), false);
    if (DESKTOP && sh) sh._scroll = $("#sheet-body").scrollTop;
    if (shStack.length) {
      if (sh && !(DESKTOP && sh.loading)) fwdStack.push(sh);
      sh = shStack.pop();
      replay($("#sheet-body"), "a-sw");
      renderSheet();
      $("#sheet-body").scrollTop = sh._scroll || 0;
      syncSubscription(sh);
      return;
    }
    if (sh && !(DESKTOP && sh.loading)) fwdStack.push(sh);
    hideOver($("#sheet"));
    sh = null;
  }
  /** Alt menü vb.: tüm sayfa geçmişiyle birlikte kapat. */
  function closeSheetAll() {
    shStack.length = 0;
    if (!$("#sheet").hidden) { hideOver($("#sheet")); sh = null; spinner($("#sheet-spin"), false); }
  }
  function renderSheet() {
    if (!sh) return;
    if (sh.likedArtist) sh.songs = acct.loggedIn ? accountSongs(sh.likedArtist, sh.artistTop) : [];
    if (sh.suggSource) sh.sugg = sh.suggSource.filter(recommendable);
    clearWindows($("#sheet-list"));
    $("#sheet-title").textContent = sh.kind === "artist" ? "SANATÇI"
      : (!DESKTOP ? (sh.kind === "yt" && /^MPRE/.test(String(sh.id || sh.url || "")) ? "ALBÜM" : "ÇALMA LİSTESİ") : "LİSTE");
    $("#sheet").classList.toggle("is-artist", sh.kind === "artist");
    // SoundCloud profili telefonda da; YT raflı sanatçı sayfası sadece masaüstünde.
    const desk = sh.kind === "artist" && !sh.loading;
    $("#sheet").classList.toggle("is-artist-desk", !!(desk && ((DESKTOP && sh.shelves) || sh.sca)));
    $("#sheet").classList.toggle("is-sc-artist", !!(desk && sh.sca));
    if (desk && sh.sca) { clearSheetAccent(); renderScArtistDesk(); return; }
    if (desk && DESKTOP && sh.shelves) { clearSheetAccent(); renderArtistDesk(); return; }
    $("#sheet-hero").className = "sheet-hero";
    const songs = sh.songs || [];
    const hero = $("#sheet-hero");
    if (sh.loading && !sh.name) {
      hero.innerHTML = '<div class="skel skel-cover"></div><div class="skel-lines"><i class="skel"></i><i class="skel"></i></div>';
    } else {
      const firstCover = DESKTOP && !sh.thumb ? songs.find(song => song.thumb)?.thumb : "";
      const img = sh.kind === "pl" ? coverHtml(sh)
        : DESKTOP && (sh.thumb || firstCover) ? deskArt(sh.thumb || firstCover, "", 320)
        : !DESKTOP && sh.thumb ? artHtml(sh, true, 600)
        : '<div class="art' + (sh.thumb ? " is-loading" : "") + '">' + (sh.thumb ? '<img decoding="async" src="' + esc(sh.thumb) + '" onload="this.parentNode&&this.parentNode.classList.add(\'has-img\')" onerror="window.__fmImgErr?window.__fmImgErr(this):this.remove()" alt="">' : "") + "</div>";
      const sub = sh.kind === "artist"
        ? (sh.monthly || sh.subs || "sanatçı")
        : sh.kind === "pl" ? (sh.yt ? (sh.sc ? "SoundCloud" : "YouTube") : "liste") : sh.kind === "virt" ? "beğenilenler" : "YouTube";
      const btns = (!DESKTOP && MODE === "yt")
        ? (sh.kind === "artist" && songs.length ? '<button class="btn btn-ghost" type="button" data-hero="shuffle" aria-label="Karışık"></button><button class="btn btn-solid" type="button" data-hero="play" aria-label="Oynat"></button>' : "")
        : ((sh.kind === "pl" ? '<button class="btn btn-ghost" type="button" data-hero="cover">▣ KAPAK</button>' : "") +
          (sh.kind === "artist" && songs.length ? '<button class="btn btn-solid" type="button" data-hero="play">▶ Çal</button><button class="btn btn-ghost" type="button" data-hero="shuffle">⤮ Karışık</button>' : "") +
          (sh.kind === "artist" && sh.allId ? '<button class="btn btn-ghost" type="button" data-hero="all">TÜMÜ →</button>' : ""));
      const totSec = songs.reduce((a, x) => a + (Number(x.dur) || 0), 0);
      const totTxt = totSec >= 3600 ? Math.floor(totSec / 3600) + " sa " + Math.round((totSec % 3600) / 60) + " dk" : totSec >= 60 ? Math.round(totSec / 60) + " dk" : totSec > 0 ? totSec + " sn" : "";
      const isAlbMob = !DESKTOP && sh.kind === "yt" && /^MPRE/.test(String(sh.id || sh.url || ""));
      const metaLine1 = sh.kind === "pl" ? "Oynatma listesi" : sh.kind === "virt" ? "Otomatik oynatma listesi" : sh.kind === "artist" ? esc(sub) : (isAlbMob ? "Albüm" : "Oynatma listesi");
      const metaLine2 = [esc(sh.views || ""), songs.length + " parça", totTxt].filter(Boolean).join(" • ");
      const heroMeta = '<span class="pl-kind">' + metaLine1 + '</span>' + (metaLine2 ? '<span class="pl-count">' + metaLine2 + "</span>" : "");
      const metaParts = [esc(sub), songs.length + " parça", totTxt].filter(Boolean).join(" • ");
      const ownerInit = (sh.ownerName || sub || "?").trim().charAt(0).toUpperCase() || "?";
      const ownerLine = '<span class="pl-owner" aria-hidden="true">' + esc(ownerInit) + '</span>' +
        (sh.ownerName ? '<span class="pl-owner-name">' + esc(sh.ownerName) + "</span>" : "") +
        '<span class="pl-meta">' + metaParts + "</span>";
      const mobLine = '<span class="pl-mob-line">' + esc(sub) + "</span>";
      const ownerHtml = sh.kind === "pl" || sh.kind === "virt"
        ? '<span class="pl-owner-line"><span class="pl-owner" aria-hidden="true">' + esc(ownerInit) + '</span>' + (sh.ownerName ? '<span class="pl-owner-name">' + esc(sh.ownerName) + "</span>" : "") + "</span>"
        : ownerLine;
      // YT Music web liste başlığı: "YouTube • 24 parça • 52 dk" + "Oynatma listesi".
      if (DESKTOP && MODE === "yt" && (sh.kind === "pl" || sh.kind === "virt" || sh.kind === "yt")) {
        const owner = sh.ownerName || (sh.sc ? "SoundCloud" : "YouTube");
        const line1 = [esc(owner), songs.length + " parça", totTxt].filter(Boolean).join(" • ");
        const isAlb = /^MPRE/.test(String(sh.id || sh.url || ""));
        const kindLbl = sh.kind === "virt" ? "Otomatik oynatma listesi" : isAlb ? "Albüm" : "Oynatma listesi";
        hero.innerHTML = img + '<div class="t"><div class="nm">' + esc(sh.name || "") + '</div><div class="ar"><span class="pl-meta">' + line1 + '</span><span class="pl-kind">' + kindLbl + '</span></div>' + btns + "</div>";
      } else {
        hero.innerHTML = img + '<div class="t"><div class="nm">' + esc(sh.name || "") + '</div><div class="ar">' + ownerHtml + heroMeta + mobLine + "</div>" + btns + "</div>";
      }
    }
    applySheetAccent();
    const dl = songs.filter((s) => s.dl).length;
    $("#sheet-sec").innerHTML = sh.loading ? "" : "<b>♪</b> " + songs.length + " şarkı · " + dl + " indirili" + (sh.kind === "yt" ? " · YouTube'dan" : "");
    $("#sheet-bar").hidden = !!sh.loading || !!sh.err;
    const el = $("#sheet-list");
    if (sh.loading) {
      el.innerHTML = Array.from({ length: 6 }, () =>
        '<div class="skel-row"><i class="skel skel-sq"></i><span class="skel-lines"><i class="skel"></i><i class="skel skel-short"></i></span></div>').join("");
      return;
    }
    if (sh.err) {
      el.innerHTML = '<div class="state-box"><div class="g">!</div><p>' + esc(sh.err) + '</p><button class="btn btn-solid" type="button" data-retry="1">Yeniden dene</button></div>';
      return;
    }
    if (!songs.length) {
      if (!(sh.lists || []).length) {
        el.innerHTML = '<div class="state-box"><div class="g">♪</div><p>' + (sh.kind === "artist" ? "Bu sanatçıda şarkı yok" : sh.kind === "pl" ? "Liste boş" : "Şarkı bulunamadı") + "</p></div>";
        return;
      }
    }
    const ls = sh.lists || [];
    const up = (t, d) => esc((t || d).toLocaleUpperCase("tr"));
    // Mobil sanatçı: albüm/single grupları (shelf) ayrı başlıklarla; gruplama yoksa tek blok.
    const discoHtml = (() => {
      if (!ls.length) return "";
      const groups = [];
      let cur = null;
      ls.forEach((r, i) => {
        const t = r.shelf || sh.listsTitle || "Albümler · Tekliler";
        if (!cur || cur.t !== t) { cur = { t, rows: "" }; groups.push(cur); }
        cur.rows += '<div class="row pl-row" data-k="' + (songs.length + i) + '">' + artHtml(r, true) +
          '<div class="t"><div class="nm">' + esc(r.title) + '</div><div class="ar">' + esc(r.artist || "") + "</div></div>" +
          '<span class="more">→</span></div>';
      });
      return groups.map((g) => '<div class="sec" style="padding:1.2rem 0 .3rem"><b>≡</b> ' + up(g.t, "Albümler · Tekliler") + "</div>" + g.rows).join("");
    })();
    const playlist = sh.kind === "pl";
    renderRows(el, rows => (sh.kind === "artist" && songs.length ? '<div class="sec" style="padding:.4rem 0 .3rem"><b>♪</b> ' + up(sh.songsTitle, "Popüler şarkılar") + "</div>" : "") +
      rows(songs, (s, k) => songRow(s, k, { handle: playlist, remote: !playlist && !s.dl })) +
      discoHtml +
      (sh.kind === "pl" && S.online ? '<div class="sugg-head"><div class="sec"><b>≈</b> ÖNERİLEN</div><button class="btn btn-ghost" type="button" data-sugg="more">↻</button></div>' +
        '<div class="sugg">' + (sh.sugg || []).map((s, i) => songRow(s, songs.length + ls.length + i, { remote: !s.dl })).join("") +
        (sh.sugg && !sh.sugg.length ? '<div class="empty-box">öneri yok</div>' : "") + "</div>" : ""));
    if (sh.kind === "pl" && S.online && !sh.sugg && !sh.suggBusy) loadPlSugg();
  }
  /** Listenin şarkılarından rastgele birkaçına benzer şarkılar. */
  function loadPlSugg() {
    const cur = sh;
    if (!cur) return;
    cur.suggBusy = true;
    const pool = cur.songs.slice();
    for (let i = pool.length - 1; i > 0; i--) { const j = (Math.random() * (i + 1)) | 0; [pool[i], pool[j]] = [pool[j], pool[i]]; }
    suggest(pool, cur.songs.map((s) => s.id).concat((cur.sugg || []).map((s) => s.id)), 20, cur.songs.concat(cur.sugg || [])).then((items) => {
      cur.suggSource = items;
      cur.sugg = items.filter(recommendable);
      if (sh === cur) renderSheet();
    }).catch(() => {
      if (sh === cur) toast("Öneriler alınamadı", true);
    }).finally(() => { cur.suggBusy = false; });
  }
  $("#sheet-list").addEventListener("click", (e) => {
    if (DESKTOP && e.target.closest("button[data-retry]") && sh?.retry) {
      const retry = sh.retry;
      sh = null;
      retry();
      return;
    }
    if (e.target.closest("[data-retry]") && sh && sh.artistId) {
      e.stopPropagation(); e.preventDefault();
      openArtist(sh.artistId, sh.name, sh.thumb);
      return;
    }
    if (!e.target.closest("[data-sugg]") || !sh) return;
    if (!S.online) { toast("internet yok", true); return; }
    sh.suggSource = sh.sugg = null;
    renderSheet();
  });
  function openPlaylist(id) {
    const p = J(FM.playlist(id), null);
    if (!p) { toast("liste bulunamadı", true); return; }
    openSheet({ kind: "pl", id: p.id, name: p.name, songs: p.songs, coverV: p.coverV, yt: p.yt, sc: p.sc });
  }
  function reloadSheet() {
    if (sh && sh.kind === "pl") {
      const p = J(FM.playlist(sh.id), null);
      if (!p) { closeSheetAll(); return; }
      sh.name = p.name; sh.songs = p.songs; sh.coverV = p.coverV;
      renderSheet();
    } else if (sh && sh.kind !== "pl" && sh.songs) {
      // İndirme durumu değişmiş olabilir.
      const byId = new Map(lib.map((s) => [s.id, s]));
      sh.songs = sh.songs.map((s) => byId.get(s.id) || s);
      renderSheet();
    }
  }
  /** YouTube listesi / albüm / karışık: kimlik (PL…, OLAK…, RD…) ya da adres. */
  function openArtist(id, name, thumb) {
    if (!S.online) { toast("internet yok", true); return; }
    const ref = "artist:" + id;
    openSheet({ kind: "artist", url: ref, artistId: id, name: name || "", thumb: thumb || "", loading: true, songs: [], lists: [] });
    const pendingSheet = sh;
    spinner($("#sheet-spin"), true);
    console.info("[FLUX] sanatçı aç → " + (name || id));
    call("artist", id).then((d) => {
      if ((DESKTOP && pendingSheet !== sh) || !sh || sh.url !== ref) return;
      spinner($("#sheet-spin"), false);
      Object.assign(sh, { loading: false, err: null, name: d.name || name, thumb: d.thumb || thumb, songs: d.songs || [], lists: d.lists || [], allId: d.all || null, songsTitle: d.songsTitle || "", listsTitle: d.listsTitle || "", subs: d.subs || sh.subs || "", monthly: d.monthly || sh.monthly || "" });
      console.info("[FLUX] sanatçı hazır: " + sh.name + " · " + (sh.songs || []).length + " şarkı");
      // Masaüstü (YouTube): raflar; tıklanabilir öğeler sh.lists'te (şarkılardan sonra) sırayla durur.
      // Masaüstü (SoundCloud): profil sayfası; tıklanabilir öğeleri çizim sırasında sh.lists'e dizer.
      if (HAS_SC && d.sc) Object.assign(sh, { sca: d.sc, scaTab: "all", songs: [], lists: [] });
      else if (DESKTOP && Array.isArray(d.shelves)) {
        Object.assign(sh, { subscription: d.subscription, shelves: d.shelves, banner: d.banner || "", monthly: d.monthly || "", subs: d.subs || "", radio: d.radio || "", shuffle: d.shuffle || "" });
        sh.lists = [].concat(...d.shelves.map((x) => x.items));
      }
      renderSheet();
      if (sh.shelves && acct.loggedIn && sh.subscription?.revision !== arev) syncSubscription(sh);
    }).catch((e) => {
      if (DESKTOP && pendingSheet !== sh) return;
      spinner($("#sheet-spin"), false);
      if (DESKTOP) sh.retry = () => openArtist(id, name, thumb);
      console.warn("[FLUX] sanatçı hatası: " + e.message);
      if (sh && sh.url === ref) { sh.loading = false; sh.err = e.message || "açılamadı"; renderSheet(); }
      toast("sanatçı açılamadı: " + e.message, true);
    });
  }

  function openYtList(ref, name, thumb, params, extraLists) {
    if (!S.online) { toast("internet yok", true); return; }
    const m = /[?&]list=([\w-]+)/.exec(ref || "");
    const id = m ? m[1] : (/^[\w-]+$/.test(ref || "") ? ref : null);
    openSheet({ kind: "yt", url: ref, name: name || "LİSTE", thumb: thumb || "", loading: true, songs: [] });
    const pendingSheet = sh;
    spinner($("#sheet-spin"), true);
    (id ? call("openYt", id, params || "", extraLists || "", name || "") : call("openList", ref)).then((d) => {
      if ((DESKTOP && pendingSheet !== sh) || !sh || sh.url !== ref) return;
      spinner($("#sheet-spin"), false);
      sh.loading = false; sh.name = name || d.name; sh.songs = d.songs || [];
      renderSheet();
    }).catch((e) => {
      if (DESKTOP && pendingSheet !== sh) return;
      spinner($("#sheet-spin"), false);
      if (sh && sh.url === ref) {
        sh.loading = false;
        if (DESKTOP) {
          sh.err = "Liste yüklenemedi.";
          sh.retry = () => openYtList(ref, name, thumb, params, extraLists);
        }
        renderSheet();
      }
      toast("liste açılamadı: " + e.message, true);
    });
  }
  function importLink(url) {
    url = (url || "").trim();
    if (!url) return;
    if (!S.online) { toast("internet yok", true); return; }
    openSheet({ kind: "yt", url, name: "YÜKLENİYOR", loading: true, songs: [] });
    const pendingSheet = sh;
    spinner($("#sheet-spin"), true);
    call("importLink", url).then((d) => {
      if (DESKTOP && pendingSheet !== sh) return;
      spinner($("#sheet-spin"), false);
      if (!sh || sh.url !== url) return;
      sh.loading = false; sh.name = d.name; sh.songs = d.songs || [];
      renderSheet();
    }).catch((e) => {
      if (DESKTOP && pendingSheet !== sh) return;
      spinner($("#sheet-spin"), false);
      closeSheet();
      toast("link açılamadı: " + e.message, true);
    });
  }

  $("#sheet-back").addEventListener("click", closeSheet);
  bindSongList($("#sheet-list"), () => (sh ? sh.songs.concat(sh.lists || [], sh.sugg || []) : []), () => (sh ? {
    kind: sh.kind, pid: sh.id, list: sh.songs,
    onAdd: (it) => {
      // Öneriden ＋ → bu listeye ekle; listedeki şarkıda ＋ → sıraya.
      if (sh.kind === "pl" && sh.sugg && sh.sugg.includes(it)) {
        FM.addToPlaylist(sh.id, JSON.stringify([it]));
        sh.suggSource = sh.sugg.filter((x) => x !== it);
        sh.sugg = sh.suggSource;
        toast("≡ listeye eklendi");
        reloadSheet();
      } else enqueue([it], "end");
    },
  } : {}), ".row, .card, .scs-tr, .scl-card, .sca-rel, .sca-fans .art");
  $("#sheet-hero").addEventListener("click", (e) => {
    const b = e.target.closest("[data-hero]");
    if (!b || !sh) return;
    if (b.dataset.hero === "artist-likes") {
      const page = collection("likes");
      if (!acct.loggedIn) return;
      if (!page.done) { loadCollection("likes"); renderArtistDesk(); return; }
      openSheet({ kind: "virt", likedArtist: sh.artistId, artistTop: sh.songs, name: sh.name + " · Beğendiğim parçalar", thumb: sh.thumb, songs: [] });
      return;
    }
    if (b.dataset.hero === "subscription") return toggleSubscription(sh);
    if (b.dataset.hero === "artist-menu") $("#sheet-more").click();
    if (b.dataset.hero === "cover") coverMenu(sh.id);
    if (b.dataset.hero === "all") openYtList(sh.allId, sh.name + " · tüm şarkılar");
    if (b.dataset.hero === "play") { if (sh.songs && sh.songs.length) enqueue(sh.songs, "replace"); else toast("şarkı yok", true); }
    if (b.dataset.hero === "shuffle" || b.dataset.hero === "radio") {
      const pl = b.dataset.hero === "shuffle" ? sh.shuffle : sh.radio;
      if (!pl) { if (sh.songs.length) enqueue(sh.songs, "shuffle"); return; }
      toast(b.dataset.hero === "shuffle" ? "⤮ karıştırılıyor…" : "◉ mix hazırlanıyor…");
      call("openYt", pl).then((d) => { if (d.songs && d.songs.length) enqueue(d.songs, b.dataset.hero === "shuffle" ? "shuffle" : "replace"); })
        .catch((er) => toast("açılamadı: " + er.message, true));
    }
  });
  $("#sheet-list").addEventListener("click", (e) => {
    if (e.target.closest("[data-hero-all]") && sh && sh.allId) {
      e.stopPropagation();
      openYtList(sh.allId, sh.name + " · tüm şarkılar", sh.thumb);
    }
  }, true);
  makeDraggable($("#sheet-list"), (from, to) => {
    if (!sh || sh.kind !== "pl") return;
    FM.plMove(sh.id, sh.songs[from].playlistIndex ?? from, sh.songs[to].playlistIndex ?? to);
    reloadSheet();
  });
  $("#sh-play").addEventListener("click", () => sh && enqueue(sh.songs, "replace"));
  $("#sh-shuf").addEventListener("click", () => sh && enqueue(sh.songs, "shuffle"));
  $("#sh-add").addEventListener("click", () => sh && enqueue(sh.songs, "end"));
  $("#sh-dl").addEventListener("click", () => {
    if (!sh) return;
    const n = FM.download(JSON.stringify(sh.songs.filter((s) => !s.dl)));
    toast(n ? "↓ " + n + " şarkı indiriliyor" : "hepsi zaten indirili");
  });
  $("#sheet-more").addEventListener("click", () => {
    if (!sh) return;
    if (sh.kind === "pl") { openListMenu(sh.id); return; }
    menu({
      title: sh.name,
      items: [
        { g: "≡", t: "Liste olarak kaydet", fn: () => saveYtList() },
        { g: "↓", t: "Kaydet ve hepsini indir", fn: () => saveYtList(true) },
      ],
    });
  });
  function saveYtList(download) {
    if (!sh || !sh.songs.length) return;
    const id = FM.createPlaylist(sh.name || "liste", JSON.stringify(sh.songs));
    if (download) FM.download(JSON.stringify(sh.songs));
    toast("≡ kaydedildi" + (download ? " · indiriliyor" : ""));
    openPlaylist(id);
  }

  function coverMenu(pid) {
    const p = J(FM.playlist(pid), null);
    if (!p) return;
    menu({
      title: "KAPAK", sub: p.name,
      items: [
        { g: "▣", t: "Galeriden resim seç", fn: () => { FM.pickCover(pid); toast("resim seç"); } },
        p.custom && { g: "✕", t: "Kendi kapağımı kaldır", fn: () => { FM.removeCover(pid); toast("kapak kaldırıldı"); } },
      ],
    });
  }

  function openListMenu(pid) {
    const p = J(FM.playlist(pid), null);
    if (!p) return;
    menu({
      title: p.name,
      sub: p.songs.length + " şarkı",
      items: [
        { g: "▶", t: "Çal", fn: () => enqueue(p.songs, "replace") },
        { g: "⤮", t: "Karışık çal", fn: () => enqueue(p.songs, "shuffle") },
        { g: "↳", t: "Sıradaki olarak ekle", fn: () => enqueue(p.songs, "next") },
        { g: "＋", t: "Sıranın sonuna ekle", fn: () => enqueue(p.songs, "end") },
        { g: "↓", t: "Hepsini indir", fn: () => { const n = FM.download(JSON.stringify(p.songs)); toast(n ? "↓ " + n + " şarkı indiriliyor" : "hepsi zaten indirili"); } },
        p.yt && { g: "↻", t: (p.sc ? "SoundCloud" : "YouTube") + "'dan tazele", fn: () => {
          if (!S.online) { toast("internet yok", true); return; }
          toast("↻ tazeleniyor…");
          call("syncList", pid).then((d) => { toast("↻ " + d.songs + " şarkı"); reloadSheet(); }).catch((e) => toast(e.message, true));
        } },
        { g: "▣", t: "Kapak resmi", fn: () => coverMenu(pid) },
        { g: "✎", t: "Yeniden adlandır", fn: () => ask("LİSTEYİ YENİDEN ADLANDIR", p.name, (name) => { FM.plRename(pid, name); reloadSheet(); renderLib(); }) },
        { g: "✕", t: "Listeyi sil", danger: true, fn: () => confirmDo("“" + p.name + "” silinsin mi? Şarkılar kitaplıkta kalır.", () => { FM.plDelete(pid); if (sh && sh.id === pid) closeSheetAll(); renderLib(); toast("liste silindi"); }) },
      ],
    });
  }

  // --- ARA ---------------------------------------------------------------------------------------

  let sFilter = DESKTOP ? "all" : "songs";
  let sResults = [];
  let sAll = null; // masaüstü "TÜMÜ" araması: {top, items} (YT) ya da {users, items} (SC)
  let sLastQ = "";
  let searchGeneration = 0;
  function seekFraction(clientX, rect) {
    return rect.width > 0 ? Math.min(1, Math.max(0, (clientX - rect.left) / rect.width)) : 0;
  }

  function quickResults(data) {
    const top = data.top;
    const items = [top?.song || top, ...(top?.songs || []), ...(data.users || []), ...(data.items || [])];
    return items.filter(Boolean);
  }

  function setupQuickSearch() {
    const dialog = document.createElement("dialog");
    quickSearch = dialog;
    dialog.id = "quick-search";
    dialog.setAttribute("aria-label", "Hızlı arama");
    dialog.innerHTML = `
      <header><input type="text" role="combobox" aria-label="Şarkı, sanatçı, liste veya komut ara"
        aria-expanded="true" aria-controls="quick-options" aria-autocomplete="list"
        autocomplete="off" spellcheck="false" placeholder="Şarkı, sanatçı, liste veya komut ara" autofocus>
        <button type="button" aria-label="Kapat">Esc</button></header>
      <div id="quick-options" role="listbox" aria-label="Sonuçlar"></div>
      <footer><span role="status"></span><span>↑ ↓ Seç · Enter Aç · &gt; Komutlar</span></footer>`;
    document.body.append(dialog);
    const input = dialog.querySelector("input");
    const list = dialog.querySelector("#quick-options");
    const status = dialog.querySelector("[role=status]");
    let rows = [], index = -1, timer, generation = 0;
    const fold = value => String(value || "").toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "").replaceAll("ı", "i");
    function select(i) {
      list.children[index]?.setAttribute("aria-selected", "false");
      index = i;
      const el = list.children[i];
      if (!el) return input.removeAttribute("aria-activedescendant");
      el.setAttribute("aria-selected", "true");
      input.setAttribute("aria-activedescendant", el.id);
      el.scrollIntoView({ block: "nearest" });
    }
    function render(message) {
      list.innerHTML = rows.map(({ title, label }, i) =>
        `<div role="option" id="quick-${i}" data-index="${i}"><span>${esc(title)}</span><small>${esc(label)}</small></div>`).join("");
      select(rows.length ? Math.max(0, index) : -1);
      status.textContent = message || (rows.length ? rows.length + " sonuç" : "Sonuç yok");
    }
    function dismiss() {
      clearTimeout(timer);
      generation++;
      dialog.close();
      rows = [];
      list.replaceChildren();
      input.value = "";
      scheduleVideoRect();
    }
    function activate(i) {
      const row = rows[i];
      if (!row) return;
      dismiss();
      if (row.navigate) { closePlayer(true); closeSettings(); closeSheetAll(); }
      row.run();
    }
    function search() {
      clearTimeout(timer);
      const request = ++generation;
      const mode = MODE;
      const raw = input.value.trim();
      const commandsOnly = raw.startsWith(">");
      const q = fold(commandsOnly ? raw.slice(1).trim() : raw);
      const matches = title => fold(title).includes(q);
      rows = [];
      index = -1;
      function command(title, run, navigate = false) {
        if (matches(title)) rows.push({ title, label: "Komut", run, navigate });
      }
      if (S.cur) {
        command("Oynat / duraklat", () => $("#pb-play").click());
        command("Sonraki şarkı", () => $("#pb-next").click());
        command("Önceki şarkı", () => $("#pb-prev").click());
      }
      command("Ana sayfa", () => go("home"), true);
      command("Kitaplık", () => go("lib"), true);
      command("Ayarlar", openSettings, true);
      if (!q || commandsOnly) return render();
      const seen = new Set();
      function add(item) {
        const { kind, title, thumb, id, artist } = item;
        if (!title) return;
        let key, label, run, navigate = true;
        if (kind === "artist" && (artist || id)) {
          key = "artist:" + (artist || id);
          label = "Sanatçı";
          run = () => openArtist(artist || id, title, thumb);
        } else if (kind === "pl") {
          key = "pl:" + id;
          label = "Listen";
          run = () => openPlaylist(id);
        } else if ((kind === "list" || kind === "album") && (item.list || item.url)) {
          const ref = item.list || item.url;
          key = "list:" + ref;
          label = kind === "album" ? "Albüm" : "Liste";
          run = () => openYtList(ref, title, thumb);
        } else if ((!kind || kind === "song" || kind === "video") && id) {
          key = "song:" + id;
          label = artist || "Şarkı";
          navigate = false;
          run = () => enqueue([item], "now");
        } else return;
        if (seen.has(key)) return;
        seen.add(key);
        rows.push({ title, label, run, navigate });
      }
      for (const p of desktopLists) {
        if ((!HAS_SC || !!p.sc === (mode === "sc")) && matches(p.name)) add({ kind: "pl", title: p.name, id: p.id });
        if (rows.length >= 10) break;
      }
      for (const song of lib) {
        if ((!srcOf(song) || srcOf(song) === mode) && (matches(song.title) || matches(song.artist))) add(song);
        if (rows.length >= 20) break;
      }
      if (!S.online || raw.length < 2) return render(!rows.length && S.online ? "En az iki karakter yazın" : "");
      render("Aranıyor…");
      const current = () => dialog.open && request === generation && mode === MODE;
      timer = setTimeout(async () => {
        try {
          const data = await call("searchAll", raw, mode);
          if (!current()) return;
          quickResults(data || {}).forEach(add);
          render();
        } catch {
          if (current()) render("Çevrimiçi arama başarısız");
        }
      }, 300);
    }
    dialog.querySelector("button").onclick = dismiss;
    dialog.oncancel = e => { e.preventDefault(); dismiss(); };
    input.oninput = search;
    list.onclick = e => {
      const option = e.target.closest("[role=option]");
      if (option) activate(Number(option.dataset.index));
    };
    window.addEventListener("keydown", e => {
      if (e.isComposing) return;
      if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "p") {
        e.preventDefault();
        e.stopImmediatePropagation();
        if (!dialog.open) {
          dialog.showModal();
          scheduleVideoRect();
          search();
        }
        input.select();
      } else if (dialog.open) {
        e.stopImmediatePropagation();
        if (e.key === "Escape") { e.preventDefault(); dismiss(); }
        else if (e.target === input && e.key === "Enter") { e.preventDefault(); activate(index); }
        else if (e.target === input && ["ArrowUp", "ArrowDown"].includes(e.key)) {
          e.preventDefault();
          if (rows.length) select((index + (e.key === "ArrowUp" ? -1 : 1) + rows.length) % rows.length);
        }
      }
    }, true);
  }


  let hints, exploreGeneration = 0;
  function recentQueries(raw, query) {
    const values = J(raw, []);
    const previous = Array.isArray(values) ? values.filter(v => typeof v === "string" && v) : [];
    return [...new Set(query ? [query, ...previous] : previous)].slice(0, 10);
  }

  function submitQuery(value) {
    clearTimeout(sTimer);
    $("#s-q").value = value;
    doSearch(false, true);
  }

  function setupHints() {
    const input = $("#s-q");
    const panel = document.createElement("div");
    panel.id = "query-hints";
    panel.hidden = true;
    document.body.append(panel);
    input.setAttribute("aria-controls", panel.id);
    input.setAttribute("aria-expanded", "false");
    let timer, version = 0, choices = [], active = -1;
    const enabled = () => readPlayerPref("recentEnabled", "") === "1";
    const key = () => "queries." + MODE;
    const recent = q => recentQueries(readPlayerPref(key(), "[]"), q);
    function hide() {
      clearTimeout(timer);
      version++;
      panel.hidden = true;
      panel.replaceChildren();
      choices = [];
      active = -1;
      input.setAttribute("aria-expanded", "false");
      input.removeAttribute("aria-activedescendant");
    }
    const link = /^(https?:|www\.|(?:[\w-]+\.)?(?:youtube\.com|youtu\.be)\/)/i;
    function show() {
      hide();
      const q = input.value.trim(), mode = MODE, request = version;
      if (document.activeElement !== input || link.test(q)) return;
      function draw(values) {
        choices = values;
        const rect = $("#s-form").getBoundingClientRect();
        panel.style.left = rect.left + "px";
        panel.style.top = rect.bottom + 5 + "px";
        panel.style.width = rect.width + "px";
        panel.innerHTML = values.map((value, i) =>
          '<div><button id="hint-' + i + '" data-pick="' + i + '">' + esc(value) + '</button>' +
          (q ? "" : '<button data-remove="' + i + '" aria-label="Aramayı sil">×</button>') + '</div>').join("") +
          (q ? "" : '<div><button data-toggle aria-pressed="' + enabled() + '">Son aramaları bu cihazda sakla · ' +
            (enabled() ? "Açık" : "Kapalı") + '</button>' + (values.length ? '<button data-clear>Tümünü sil</button>' : "") + '</div>');
        panel.hidden = false;
        input.setAttribute("aria-expanded", "true");
      }
      if (!q) return draw(enabled() ? recent() : []);
      if (mode !== "yt" || q.length < 2 || !S.online) return;
      timer = setTimeout(async () => {
        try {
          const rows = await call("ytSuggest", q);
          if (request === version && MODE === mode && input.value.trim() === q && rows?.length) draw(rows);
        } catch { /* Tam arama bağımsız çalışır. */ }
      }, 180);
    }
    panel.addEventListener("mousedown", e => e.preventDefault());
    panel.addEventListener("click", e => {
      const b = e.target.closest("button");
      if (!b) return;
      if (b.hasAttribute("data-pick")) return submitQuery(choices[b.dataset.pick]);
      if (b.hasAttribute("data-toggle")) {
        savePlayerPref("recentEnabled", enabled() ? "0" : "1");
        if (!enabled()) for (const mode of ["yt", "sc"]) savePlayerPref("queries." + mode, "[]");
      } else {
        const remaining = b.hasAttribute("data-clear") ? [] : choices.filter((_, i) => i !== Number(b.dataset.remove));
        savePlayerPref(key(), JSON.stringify(remaining));
      }
      show();
    });
    input.addEventListener("focus", show);
    input.addEventListener("input", show);
    input.addEventListener("blur", () => { clearTimeout(sTimer); hide(); });
    window.addEventListener("resize", hide);
    input.addEventListener("keydown", e => {
      if (panel.hidden || e.isComposing) return;
      if (e.key === "Escape") { e.preventDefault(); hide(); return; }
      if (!choices.length) return;
      if (e.key === "Enter" && active >= 0) {
        e.preventDefault();
        submitQuery(choices[active]);
      } else if (["ArrowDown", "ArrowUp"].includes(e.key)) {
        e.preventDefault();
        const step = e.key === "ArrowDown" ? 1 : -1;
        active = active < 0 ? (step > 0 ? 0 : choices.length - 1) : (active + step + choices.length) % choices.length;
        input.setAttribute("aria-activedescendant", "hint-" + active);
        $$("[data-pick]", panel).forEach((b, i) => b.classList.toggle("active", i === active));
        $("#hint-" + active).scrollIntoView({ block: "nearest" });
      }
    });
    return { hide, remember(q) {
      if (enabled() && !link.test(q)) savePlayerPref(key(), JSON.stringify(recent(q)));
    } };
  }

  const explorePages = { charts: "Popülerlik listeleri", moods: "Türler ve ruh halleri", new: "Yeni çıkanlar" };
  async function explore(page, category) {
    const request = ++exploreGeneration;
    const el = $("#explore");
    el.innerHTML = '<h2>Keşfet</h2><div class="explore-nav">' + Object.entries(explorePages).map(([id, label]) =>
      '<button class="btn btn-ghost" data-page="' + id + '" aria-pressed="' + (page === id || (page === "category" && id === "moods")) + '">' + label + '</button>').join("") +
      '</div><div class="explore-body" aria-live="polite">Yükleniyor…</div>';
    const body = $(".explore-body", el);
    el.onclick = e => {
      const button = e.target.closest("[data-page]");
      if (button) explore(button.dataset.page);
    };
    try {
      const groups = await call("ytExplore", page, category?.params || "");
      if (request !== exploreGeneration || MODE !== "yt") return;
      if (!groups?.length) { body.textContent = "Bu sayfada içerik bulunamadı."; return; }
      const items = [];
      body.innerHTML = (category ? '<h2>' + esc(category.title) + '</h2>' : "") + groups.map(group =>
        (group.title ? '<h3>' + esc(group.title) + '</h3>' : "") + '<div class="explore-grid">' +
        group.items.map((it, i) => {
          const k = items.push(it) - 1;
          const mood = it.kind === "mood";
          return '<button class="explore-card" data-entry="' + k + '">' + (mood ? "" : itemArt(it)) +
            '<strong>' + (page === "charts" && it.kind === "song" ? (i + 1) + ". " : "") + esc(it.title) +
            '</strong><small>' + esc(it.sub || (it.kind === "artist" ? "" : it.artist) || "") + '</small></button>';
        }).join("") + '</div>').join("");
      body.onclick = e => {
        const button = e.target.closest("[data-entry]");
        if (!button) return;
        const it = items[button.dataset.entry];
        if (it.kind === "mood") explore("category", it);
        else if (it.kind === "artist") openArtist(it.artist || it.id, it.title, it.thumb);
        else if (it.kind === "song") enqueue([it], "now");
        else openYtList(it.list, it.title, it.thumb);
      };
      bindContext(body, "[data-entry]", row => {
        const it = items[row.dataset.entry];
        if (it.kind === "song") openSongMenu(it, { kind: "search" });
        else menu({ title: it.title, items: [{ g: "→", t: "Aç", fn: () => row.click() }] });
      });
    } catch {
      if (request === exploreGeneration) body.textContent = "Yüklenemedi. Yeniden denemek için sayfayı tekrar seçin.";
    }
  }

  function resetDeskSearch() {
    clearTimeout(sTimer);
    searchGeneration++;
    spinner($("#s-spin"), false);
    sResults = []; sAll = null; sLastQ = ""; sLastF = "";
    renderSearch();
  }

  function renderSearchState() {
    $("#s-offline").hidden = !!S.online;
  }
  function subs(n) {
    if (n >= 1e6) return (n / 1e6).toFixed(n >= 1e7 ? 0 : 1).replace(".", ",") + " Mn";
    if (n >= 1e3) return Math.round(n / 1e3) + " B";
    return String(n);
  }
  function renderSearch() {
    const el = $("#s-list");
    if (DESKTOP) {
      const browse = MODE === "yt" && !sLastQ && !$("#s-q").value.trim();
      $("#s-filter").hidden = browse;
      $("#explore").hidden = !browse;
      if (!browse) { exploreGeneration++; $("#explore").replaceChildren(); }
      else if (tab === "search" && !$("#explore").childElementCount) explore("charts");
      if (browse) { el.replaceChildren(); $("#s-sec").replaceChildren(); return; }
    }
    if (DESKTOP && !sLastQ) {
      $("#s-sec").replaceChildren();
      el.innerHTML = '<div class="empty-box">Şarkı, sanatçı veya albüm aramak için yukarıdaki kutuya yazın.</div>';
      return;
    }
    if ((DESKTOP && sAll) || (MODE === "sc" && (sAll || sResults.length))) { renderSearchDesk(el); return; }
    $("#s-sec").innerHTML = sLastQ ? "<b>&gt;</b> “" + esc(sLastQ) + "” · " + sResults.length + " sonuç" : "";

    if (!sResults.length) { el.innerHTML = sLastQ ? '<div class="empty-box">sonuç yok</div>' : ""; return; }
    const byId = new Map(lib.map((s) => [s.id, s]));
    el.innerHTML = sResults.map((r, k) => {
      if (r.kind === "artist") {
        return '<div class="row pl-row" data-k="' + k + '">' + artHtml(r, true) +
          '<div class="t"><div class="nm">' + esc(r.title) + '</div><div class="ar">sanatçı' + (r.subs > 0 ? " · " + subs(r.subs) + " abone" : "") + "</div></div>" +
          '<span class="more">→</span></div>';
      }
      if (r.kind === "list") {
        return '<div class="row pl-row" data-k="' + k + '">' + artHtml(r, true) +
          '<div class="t"><div class="nm">' + esc(r.title) + '</div><div class="ar">' + esc(r.artist || "") + (r.count > 0 ? " · " + r.count + " şarkı" : "") + "</div></div>" +
          '<span class="more">→</span></div>';
      }
      const known = byId.get(r.id);
      return songRow(known ? Object.assign({}, r, { dl: known.dl, liked: known.liked }) : r, k, { remote: true });
    }).join("");
  }
  function doSearch(auto, remember = false) {
    const q = $("#s-q").value.trim();
    if (!q) { if (DESKTOP) resetDeskSearch(); return; }
    if (auto && q === sLastQ && sFilter === sLastF) return;
    if (!auto) $("#s-q").blur();
    if (/^(https?:\/\/)?([\w-]+\.)?(youtube\.com|youtu\.be)\//i.test(q)) { importLink(q); return; }
    if (DESKTOP) {
      if (remember) hints.remember(q);
      // Liste / sanatçı / çalar / ayarlar açıkken aranınca onları kapatıp sonuçlara geç.
      closePlayer(true); closeSettings(); closeSheetAll();
      if (tab !== "search") go("search");
    }
    if (!S.online) { renderSearchState(); toast("internet yok", true); return; }
    const generation = ++searchGeneration;
    sLastQ = q;
    const f = sFilter;
    sLastF = f;
    sResults = [];
    sAll = null;
    renderSearch();
    $("#s-sec").innerHTML = "";
    if (DESKTOP) $("#s-list").replaceChildren();
    spinner($("#s-spin"), true);
    const mode = MODE;
    const all = f === "all" && (DESKTOP || mode === "sc");
    (all ? call("searchAll", q, mode) : call("search", q, f, mode)).then((arr) => {
      if (DESKTOP && generation !== searchGeneration) return;
      if (q !== sLastQ || f !== sFilter || mode !== MODE) return;
      if (all) {
        sAll = arr || {};
        // Tıklanabilir öğeler tek dizide: (YT) üst sonuç + onun şarkıları + diğerleri, (SC) kişiler + parçalar/listeler.
        sResults = mode === "sc" ? (sAll.users || []).slice(0, 1).concat(sAll.items || [])
          : (sAll.top ? [sAll.top].concat(sAll.top.songs || []) : []).concat(sAll.items || []);
      } else sResults = arr || [];
      spinner($("#s-spin"), false);
      renderSearch();
    }).catch((e) => {
      if (DESKTOP && generation !== searchGeneration) return;
      spinner($("#s-spin"), false);
      if (DESKTOP) {
        $("#s-list").innerHTML = '<div class="empty-box">Arama yapılamadı. Yeniden denemek için Enter’a basın.</div>';
        sLastF = "";
        return;
      }
      toast("arama başarısız: " + e.message, true);
      renderSearch();
    });
  }
  $("#s-form").addEventListener("submit", (e) => { e.preventDefault(); clearTimeout(sTimer); doSearch(false, true); });
  let sTimer = 0, sLastF = "";
  $("#s-q").addEventListener("input", () => {
    clearTimeout(sTimer);
    const q = $("#s-q").value.trim();
    if (DESKTOP && (q !== sLastQ || !q)) resetDeskSearch();
    // Link yapıştırılınca beklemeden aç; yazarken 0,6 sn durunca ara.
    if (/^(https?:\/\/)?([\w-]+\.)?(youtube\.com|youtu\.be)\//i.test(q)) return;
    if (q.length < 2) return;
    sTimer = setTimeout(() => doSearch(true), 600);
  });
  $$("#s-filter button").forEach((b) => b.addEventListener("click", () => {
    if (DESKTOP) clearTimeout(sTimer);
    sFilter = b.dataset.f;
    $$("#s-filter button").forEach((x) => x.setAttribute("aria-pressed", String(x === b)));
    if ($("#s-q").value.trim()) doSearch();
  }));
  bindSongList($("#s-list"), () => sResults, () => ({ kind: "search" }), ".row, .scs-tr, .scs-user");

  // --- şarkı menüsü --------------------------------------------------------------------------------

  function menuPosition(x, y, width, height, vw, vh) {
    const fit = (pos, size, limit) => Math.max(6, Math.min(pos, limit - size - 6));
    return [fit(x, width, vw), fit(y, height, vh)];
  }

  function bindContext(host, selector, show) {
    function open(e) {
      const row = e.target.closest(selector);
      if (!row || e.target.closest("input,textarea,select,[contenteditable=true]")) return;
      e.preventDefault();
      e.stopPropagation();
      show(row);
      const sc = $(".scrim:not(.a-out)");
      if (!sc) return;
      const box = sc.firstElementChild;
      sc.classList.add("at-pointer");
      box.setAttribute("role", "menu");
      const buttons = [...box.querySelectorAll("button.it")];
      buttons.forEach(b => b.setAttribute("role", "menuitem"));
      const rect = row.getBoundingClientRect();
      const mouse = e.type === "contextmenu" && e.button === 2;
      const [x, y] = menuPosition(mouse ? e.clientX : rect.left, mouse ? e.clientY : rect.bottom,
        box.offsetWidth, box.offsetHeight, innerWidth, innerHeight);
      box.style.left = x + "px";
      box.style.top = y + "px";
      const origin = document.activeElement;
      sc.addEventListener("keydown", event => {
        const i = buttons.indexOf(document.activeElement);
        const key = event.key;
        event.stopPropagation();
        if (key === "Escape" || key === "Tab") {
          event.preventDefault();
          closeMenu();
          origin?.focus({ preventScroll: true });
        } else if (["ArrowUp", "ArrowDown", "Home", "End"].includes(key)) {
          event.preventDefault();
          const next = key === "Home" ? 0 : key === "End" ? buttons.length - 1 :
            (i + (key === "ArrowUp" ? -1 : 1) + buttons.length) % buttons.length;
          buttons[next].focus();
        }
      });
      buttons[0]?.focus({ preventScroll: true });
    }
    host.addEventListener("contextmenu", open);
    host.addEventListener("keydown", e => {
      if (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) open(e);
    });
  }

  function closeMenu() {
    $$(".scrim:not(.a-out)").forEach((m) => {
      const t = ams("menu");
      if (!t) { m.remove(); return; }
      m.classList.add("a-out");
      setTimeout(() => m.remove(), t);
    });
  }
  function closeModal(m) {
    if (!m || m.classList.contains("a-out")) return;
    const t = ams("modal");
    if (!t) { m.remove(); return; }
    m.classList.add("a-out");
    setTimeout(() => m.remove(), t);
  }

  /** m = { title, sub, song, items:[{g, t, sub, danger, fn}] } */
  function menu(m) {
    closeMenu();
    const sc = document.createElement("div");
    sc.className = "scrim";
    const items = m.items.filter(Boolean);
    sc.innerHTML = '<div class="menu">' +
      '<div class="menu-head">' + (m.song ? artHtml(m.song, m.remote) : "") +
      '<div class="t"><div class="nm">' + esc(m.title) + '</div><div class="ar">' + esc(m.sub || "") + "</div></div></div>" +
      items.map((it, i) => '<button class="it' + (it.danger ? " danger" : "") + '" type="button" data-i="' + i + '"><span class="g">' + it.g + "</span>" + esc(it.t) + (it.sub ? "<small>" + esc(it.sub) + "</small>" : "") + "</button>").join("") +
      "</div>";
    sc.addEventListener("click", (e) => {
      const b = e.target.closest("button.it");
      if (b) { closeMenu(); items[Number(b.dataset.i)].fn(); setTimeout(poll, 120); return; }
      if (e.target === sc) closeMenu();
    });
    document.body.appendChild(sc);
  }

  function renderHiddenRecommendations() {
    const host = $("#hidden-list");
    const rows = [];
    for (const map of [hiddenSongs, hiddenArtists]) {
      for (const [key, label] of map) {
        const row = document.createElement("div");
        row.className = "opt";
        row.innerHTML = '<div class="txt"><div class="n">' + esc(label) + '</div></div>' +
          '<button type="button" class="btn btn-ghost">Geri al</button>';
        const button = row.querySelector("button");
        button.setAttribute("aria-label", (map === hiddenSongs ? "Şarkı" : "Sanatçı") + " · " + label + " · Geri al");
        button.onclick = () => toggleRecommendation(map, key, label);
        rows.push(row);
      }
    }
    host.replaceChildren(...rows);
    $("#hidden-recommendations").hidden = !rows.length;
  }

  function toggleRecommendation(map, key, label) {
    const restore = map.has(key);
    const old = map.get(key);
    if (restore) map.delete(key);
    else map.set(key, label);
    const value = JSON.stringify({ songs: Object.fromEntries(hiddenSongs), artists: Object.fromEntries(hiddenArtists) });
    try {
      FM.setPref("hiddenRecommendations", value);
      prefs.hiddenRecommendations = value;
    } catch (_) {
      if (restore) map.set(key, old);
      else map.delete(key);
      toast("Tercih kaydedilemedi", true);
      return;
    }
    renderHiddenRecommendations();
    renderHome();
    if (sh && (sh.sugg || sh.sca || sh.shelves)) renderSheet();
    sideSim.items = (sideSim.source || []).filter(recommendable);
    renderSideSimilar();
    qSugg.items = qSugg.items.slice();
    renderQueueSugg();
    renderQs();
    toast(restore ? "Önerilerde tekrar gösterilebilir" : "Önerilerden gizlendi · Ayarlar → Çalma’dan geri alabilirsin");
  }

  function openSongMenu(s, ctx) {
    const known = lib.find((x) => x.id === s.id);
    const song = known ? Object.assign({}, s, known) : s;
    const items = [
      { g: "▶", t: "Şimdi çal", fn: () => enqueue([song], "now") },
      { g: "↳", t: "Sıradaki", fn: () => enqueue([song], "next") },
      { g: "＋", t: "Sıranın sonuna ekle", fn: () => enqueue([song], "end") },
    ];
    if (ctx?.kind === "queue") {
      const current = () => ctx.rev === qrev && queue[ctx.k] === s;
      items[0].fn = () => { if (current()) FM.jump(ctx.k); };
      items.push({ g: "−", t: "Sıradan çıkar", danger: true, fn: () => {
        if (current()) FM.remove(ctx.k);
      } });
    }
    if (ctx && ctx.items && ctx.items.length > 1 && ctx.kind !== "search") {
      items.push({ g: "⏵", t: "Buradan itibaren çal", fn: () => enqueue(ctx.items, "replace", ctx.k) });
    }
    if (!song.local) {
      if (song.dl) items.push({ g: "✕", t: "İndirmeyi sil", fn: () => { FM.deleteDownload(song.id); toast("indirme silindi"); } });
      else items.push({ g: "↓", t: "İndir", fn: () => { const n = FM.download(JSON.stringify([song])); toast(n ? "↓ indiriliyor" : "zaten indiriliyor"); } });
    }
    const heart = DESKTOP && song.id?.startsWith("yt:") ? likedNow(song) : song.liked;
    const revision = arev;
    items.push({ g: heart ? "♡" : "♥", t: heart ? "Beğeniyi kaldır" : "Beğen", fn: () => {
      if (DESKTOP && song.id?.startsWith("yt:")) {
        if (revision === arev && heart === likedNow(song)) toggleLike(song);
        return;
      }
      const want = !heart;
      FM.remember(JSON.stringify([song]));
      FM.like(song.id, want);
      mobLikeOv.set(song.id, want);
      toast(want ? "♥ beğenildi" : "beğeni kaldırıldı");
    } });
    items.push({ g: "≡", t: "Listeye ekle", fn: () => pickList([song]) });
    if (song.id) items.push({ g: "−", t: hiddenSongs.has(song.id) ? "Şarkıyı önerilerde tekrar göster" : "Şarkıyı önerilerden gizle",
      fn: () => toggleRecommendation(hiddenSongs, song.id, [song.title || song.id, song.artist].filter(Boolean).join(" · ")) });
    const artist = artistKey(song.artist);
    if (artist) items.push({ g: "−", t: hiddenArtists.has(artist) ? "Sanatçıyı önerilerde tekrar göster" : "Sanatçıyı önerilerden gizle",
      fn: () => toggleRecommendation(hiddenArtists, artist, song.artist.trim()) });
    if (ctx && ctx.kind === "pl" && ctx.pid) {
      items.push({ g: "−", t: "Listeden çıkar", danger: true, fn: () => {
        const removed = FM.plRemove(ctx.pid, song.playlistIndex ?? ctx.k, song.id, song.setVideoId || "");
        reloadSheet();
        if (removed) toast("listeden çıkarıldı");
        else toast("Satır doğrulanamadı. Listeyi eşitleyip tekrar dene.", true);
      } });
    }
    if (known && ctx && ctx.kind === "lib") {
      items.push({ g: "✕", t: "Kitaplıktan sil", danger: true, fn: () => confirmDo("“" + song.title + "” kitaplıktan, listelerden ve indirmelerden silinsin mi?", () => { FM.forget(song.id); toast("silindi"); }) });
    }
    menu({ title: song.title, sub: song.artist, song, remote: ctx && ctx.kind === "search" && !song.dl, items });
  }

  function pickList(songs) {
    const ls = DESKTOP ? desktopLists : J(FM.playlists(), []);
    menu({
      title: "LİSTEYE EKLE",
      sub: songs.length > 1 ? songs.length + " şarkı" : songs[0].title,
      items: [
        { g: "＋", t: "Yeni liste…", fn: () => ask("YENİ LİSTE", "", (name) => { FM.remember(JSON.stringify(songs)); FM.createPlaylist(name, JSON.stringify(songs)); toast("≡ " + name + " oluşturuldu"); renderLib(); }) },
      ].concat(ls.map((p) => ({ g: "≡", t: p.name, sub: p.count + " şarkı", fn: () => {
        FM.remember(JSON.stringify(songs));
        const n = FM.addToPlaylist(p.id, JSON.stringify(songs));
        toast(n == null ? "listeye eklenemedi" : "≡ " + p.name + " listesine eklendi", n == null);
      } }))),
    });
  }

  // --- küçük pencereler ----------------------------------------------------------------------------

  function ask(title, value, done, opts) {
    const o = opts || {};
    const m = document.createElement("div");
    m.className = "modal";
    m.innerHTML = '<form class="modal-box"><h3>' + esc(title) + '</h3><input type="text" spellcheck="false" autocomplete="off" placeholder="' + esc(o.placeholder || "isim") + '" />' +
      '<div class="row-btns"><button class="btn btn-ghost" type="button" data-x>VAZGEÇ</button><button class="btn btn-solid" type="submit">' + esc(o.ok || "TAMAM") + "</button></div></form>";
    const inp = $("input", m);
    inp.value = value || "";
    m.addEventListener("click", (e) => { if (e.target === m || e.target.closest("[data-x]")) closeModal(m); });
    $("form", m).addEventListener("submit", (e) => {
      e.preventDefault();
      const v = inp.value.trim();
      if (!v) { inp.focus(); return; }
      closeModal(m);
      done(v);
    });
    document.body.appendChild(m);
    setTimeout(() => { inp.focus(); inp.select(); }, 30);
  }

  function confirmDo(text, fn, action = "SİL") {
    const m = document.createElement("div");
    m.className = "modal";
    m.innerHTML = '<div class="modal-box"><h3>EMİN MİSİN?</h3><p class="panel-desc" style="margin:0">' + esc(text) + '</p>' +
      '<div class="row-btns"><button class="btn btn-ghost" type="button" data-x>VAZGEÇ</button><button class="btn btn-danger" type="button" data-ok>' + esc(action) + '</button></div></div>';
    m.addEventListener("click", (e) => {
      if (e.target.closest("[data-ok]")) { closeModal(m); fn(); setTimeout(poll, 120); return; }
      if (e.target === m || e.target.closest("[data-x]")) closeModal(m);
    });
    document.body.appendChild(m);
  }

  // --- spinner (ULL-Bot: ■ Cooking… ░▒▓█▓▒░░ 3s) ----------------------------------------------

  const VERBS = ["Aranıyor", "Kazılıyor", "Plaklar karıştırılıyor", "Frekans ayarlanıyor", "Kasetler sarılıyor", "Dalga boyu ölçülüyor", "Ritim yakalanıyor"];
  const BOUNCE = ["▄", "■", "▀", "■"];
  const PULSE = "░▒▓█▓▒░░░░";
  const spins = new Map();

  function spinner(node, on) {
    const cur = spins.get(node);
    if (!on) {
      if (cur) { clearInterval(cur.t1); clearInterval(cur.t2); spins.delete(node); }
      node.textContent = "";
      return;
    }
    if (cur) return;
    node.innerHTML = '<span class="glyph"></span><span class="verb"></span><span class="bar"></span><span class="secs"></span>';
    const [glyph, verb, bar, secs] = node.children;
    const started = performance.now();
    let frame = 0;
    const nextVerb = () => { verb.textContent = VERBS[(Math.random() * VERBS.length) | 0] + "…"; };
    const tick = () => {
      glyph.textContent = BOUNCE[frame % BOUNCE.length];
      let s = "";
      for (let j = 0; j < 8; j++) s += PULSE[(((j - frame) % PULSE.length) + PULSE.length) % PULSE.length];
      bar.textContent = s;
      secs.textContent = Math.floor((performance.now() - started) / 1000) + "s";
      frame++;
    };
    nextVerb(); tick();
    spins.set(node, { t1: setInterval(tick, 110), t2: setInterval(nextVerb, 1800) });
  }

  // --- HESAP ------------------------------------------------------------------------------------------

  let acct = J(safe(() => FM.account(), "{}"), { loggedIn: false });
  let arev = -1;
  let syncBusy = false;
  // SoundCloud (sadece masaüstünde); renderAccount da kullandığı için burada tanımlı.
  let sc = HAS_SC ? J(safe(() => FM.scAccount(), "{}"), { loggedIn: false }) : { loggedIn: false };
  let screv = -1;
  let scBusy = false;

  let expiredShown = false;
  function renderAccount() {
    if (!expiredShown && acct && acct.expired && !acct.loggedIn) {
      expiredShown = true;
      toast("Oturum sona erdi. Tekrar giriş yap.", true);
    }
    $("#acct-out").hidden = !!acct.loggedIn;
    $("#acct-in").hidden = !acct.loggedIn;
    $("#acct-badge").textContent = acct.loggedIn ? "BAĞLI" : "GİRİŞ YOK";
    $("#sm-acct").textContent = acct.loggedIn ? (acct.name || "bağlı") + (acct.handle ? " · " + acct.handle : "") : "giriş yapılmadı";
    $("#acct-badge").className = "badge" + (acct.loggedIn ? " red" : "");
    $("#me").classList.toggle("is-in", !!acct.loggedIn);
    const ma = $("#me-art");
    const mp = (acct.loggedIn && acct.photo) || "";
    if (ma.dataset.src !== mp) {
      ma.dataset.src = mp;
      ma.innerHTML = mp ? '<img src="' + esc(mp) + '" onerror="this.remove()" alt="">' : "";
    }
    if (HAS_SC && typeof renderSc === "function") renderSc();
    if (!acct.loggedIn) return;
    $("#acct-name").textContent = acct.name || "YouTube hesabı";
    const when = acct.syncedAt ? "son eşitleme " + new Date(acct.syncedAt).toLocaleString("tr-TR", { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" }) : "henüz eşitlenmedi";
    $("#acct-sub").textContent = (acct.handle ? acct.handle + " · " : "") + (S.syncing ? "eşitleniyor " + S.syncing : when);
    const ph = $("#acct-photo");
    const want = acct.photo || "";
    if (ph.dataset.src !== want) {
      ph.dataset.src = want;
      ph.innerHTML = want ? '<img src="' + esc(want) + '" onerror="this.remove()" alt="">' : "";
    }
    $("#acct-sync").disabled = syncBusy;
  }

  function syncAccount() {
    if (syncBusy) return;
    if (!S.online) { toast("internet yok", true); return; }
    syncBusy = true;
    renderAccount();
    spinner($("#acct-spin"), true);
    call("syncAccount").then((d) => {
      toast("↻ " + d.lists + " liste · " + d.songs + " şarkı eşitlendi");
      libMode = "lists";
      if (tab === "lib") renderLib();
    }).catch((e) => toast("eşitlenemedi: " + e.message, true)).finally(() => {
      syncBusy = false;
      spinner($("#acct-spin"), false);
      acct = J(FM.account(), acct);
      renderAccount();
    });
  }

  /**
   * Masaüstü: giriş sayfası varsayılan tarayıcıda açılır, uygulama oturum açılmasını
   * bekler. Beklerken düğmeye tekrar basmak girişi iptal eder.
   */
  function desktopLogin(btn, name, onDone) {
    if (btn.dataset.busy) { FM.loginCancel(); return; }
    btn.dataset.busy = "1";
    const label = btn.textContent;
    btn.textContent = "TARAYICIDA GİRİŞ BEKLENİYOR… (İPTAL)";
    toast("tarayıcında " + name + " hesabına giriş yap");
    call(name === "SoundCloud" ? "scLogin" : "login").then((d) => {
      if (!d.ok) toast("giriş tamamlanmadı");
      onDone(d.ok);
    }).catch((e) => toast("giriş: " + e.message, true)).finally(() => {
      delete btn.dataset.busy;
      btn.textContent = label;
    });
  }

  /** Telefon girişi: hesap birkaç saniye içinde gelirse arayüzü tazele. */
  function watchLogin(service, refresh) {
    let n = 0;
    const tick = () => {
      if (++n > 40) return;
      try {
        const st = J(service === "soundcloud" ? FM.scAccount() : FM.account(), {});
        if (st && st.loggedIn) {
          refresh();
          toast(service === "soundcloud" ? "◉ SoundCloud bağlandı" : "◉ YouTube bağlandı");
          if (service === "soundcloud" && typeof scSync === "function") scSync();
          return;
        }
      } catch (e) { /* hesap henüz hazır değil */ }
      setTimeout(tick, 1500);
    };
    setTimeout(tick, 1500);
  }

  $("#acct-login").addEventListener("click", () => {
    if (!S.online) { toast("internet yok", true); return; }
    if (DESKTOP) {
      if (settingsOpen && setPage !== "acct") openSub("acct");
      desktopLogin($("#acct-login"), "YouTube", () => { acct = J(FM.account(), acct); renderAccount(); });
      return;
    }
    // Telefon: giriş sayfası uygulamanın içinde açılır, bitince hesap kendiliğinden gelir.
    try {
      FM.mLogin("youtube");
      toast("giriş penceresi açıldı");
      watchLogin("youtube", () => { acct = J(FM.account(), acct); renderAccount(); });
    } catch (e) {
      toast("giriş açılamadı: " + e.message, true);
    }
  });
  $("#acct-logout").addEventListener("click", () => confirmDo("YouTube hesabından çıkılsın mı? Eşitlenmiş listeler ve indirilenler " + DEV + "da kalır.", () => {
    FM.logout();
    acct = J(FM.account(), { loggedIn: false });
    renderAccount();
    toast("çıkış yapıldı");
  }));
  $("#acct-sync").addEventListener("click", syncAccount);

  // --- SOUNDCLOUD (masaüstü) ---------------------------------------------------------------------

  function renderSc() {
    if (!HAS_SC) return;
    $("#sc-out").hidden = !!sc.loggedIn;
    $("#sc-in").hidden = !sc.loggedIn;
    $("#sc-badge").textContent = sc.loggedIn ? "BAĞLI" : "GİRİŞ YOK";
    $("#sc-badge").className = "badge" + (sc.loggedIn ? " red" : "");
    const parts = [];
    if (acct.loggedIn) parts.push("YT: " + (acct.name || "bağlı"));
    if (sc.loggedIn) parts.push("SC: " + (sc.name || "bağlı"));
    $("#sm-acct").textContent = parts.length ? parts.join(" · ") : "YouTube Music, SoundCloud";
    if (!sc.loggedIn) return;
    $("#sc-name").textContent = sc.name || "SoundCloud hesabı";
    const when = sc.syncedAt ? "son eşitleme " + new Date(sc.syncedAt).toLocaleString("tr-TR", { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" }) : "henüz eşitlenmedi";
    $("#sc-sub").textContent = (sc.handle ? sc.handle + " · " : "") + (S.scSyncing ? "eşitleniyor " + S.scSyncing : when);
    const ph = $("#sc-photo");
    const want = sc.photo || "";
    if (ph.dataset.src !== want) {
      ph.dataset.src = want;
      ph.innerHTML = want ? '<img src="' + esc(want) + '" onerror="this.remove()" alt="">' : "";
    }
    $("#sc-sync").disabled = scBusy;
  }

  function scSync() {
    if (scBusy) return;
    if (!S.online) { toast("internet yok", true); return; }
    scBusy = true;
    renderSc();
    spinner($("#sc-spin"), true);
    call("scSync").then((d) => {
      toast("↻ SoundCloud: " + d.lists + " liste · " + d.songs + " şarkı");
      libMode = "lists";
      if (tab === "lib") renderLib();
    }).catch((e) => toast("eşitlenemedi: " + e.message, true)).finally(() => {
      scBusy = false;
      spinner($("#sc-spin"), false);
      sc = J(FM.scAccount(), sc);
      renderSc();
    });
  }

  if (HAS_SC) {
    $("#sc-login").addEventListener("click", () => {
      if (!S.online) { toast("internet yok", true); return; }
      const done = (ok) => {
        sc = J(FM.scAccount(), sc);
        renderSc();
        if (ok) { toast("◉ SoundCloud bağlandı — kitaplık eşitleniyor"); scSync(); }
      };
      if (DESKTOP) { desktopLogin($("#sc-login"), "SoundCloud", done); return; }
      // Android: SoundCloud'un giriş sayfası uygulama içinde açılır.
      try {
        FM.mLogin("soundcloud");
        toast("giriş penceresi açıldı");
        watchLogin("soundcloud", () => { sc = J(FM.scAccount(), sc); renderSc(); });
      } catch (e) {
        toast("giriş: " + e.message, true);
      }
    });
    $("#sc-sync").addEventListener("click", scSync);
    $("#sc-logout").addEventListener("click", () => confirmDo("SoundCloud hesabından çıkılsın mı? Eşitlenmiş listeler ve indirilenler bilgisayarda kalır.", () => {
      FM.scLogout();
      sc = J(FM.scAccount(), { loggedIn: false });
      renderSc();
      toast("çıkış yapıldı");
    }));
  }
  // Profil: YouTube Music ve (masaüstünde) SoundCloud hesapları birlikte.
  $("#me").addEventListener("click", () => {
    const items = acct.loggedIn ? [
      { g: "▶", t: "YouTube Music · " + (acct.name || acct.handle || "hesap"), fn: () => { openSettings(); openSub("acct"); } },
      { g: "↻", t: "YouTube kitaplığını eşitle", fn: syncAccount },
      { g: "⏻", t: "YouTube'dan çıkış yap", danger: true, fn: () => $("#acct-logout").click() },
    ] : [{ g: "◉", t: "YouTube ile giriş yap", fn: () => $("#acct-login").click() }];
    if (HAS_SC) {
      if (sc.loggedIn) items.push(
        { g: "☁", t: "SoundCloud · " + (sc.name || sc.handle || "hesap"), fn: () => { openSettings(); openSub("acct"); } },
        { g: "↻", t: "SoundCloud kitaplığını eşitle", fn: scSync },
        { g: "⏻", t: "SoundCloud'dan çıkış yap", danger: true, fn: () => $("#sc-logout").click() },
      );
      else items.push({ g: "☁", t: "SoundCloud ile giriş yap", fn: () => $("#sc-login").click() });
    }
    items.push({ g: "⌂", t: "Ana sayfayı yenile", fn: () => refreshHome() }, { g: "⚙", t: "Ayarlar", fn: openSettings });
    menu({
      title: acct.loggedIn ? acct.name || "YouTube hesabı" : sc.loggedIn ? sc.name || "SoundCloud hesabı" : "Giriş yapılmadı",
      sub: [acct.loggedIn && (acct.handle || "YouTube Music"), HAS_SC && sc.loggedIn && (sc.handle || "SoundCloud")].filter(Boolean).join(" · "),
      song: acct.photo || sc.photo ? { thumb: acct.photo || sc.photo } : null, remote: true,
      items,
    });
  });

  // --- AYAR ------------------------------------------------------------------------------------------

  if (DESKTOP) {
    $('#set-menu [data-open="acct"]').insertAdjacentHTML("afterend",
      '<button type="button" data-open="privacy"><span class="g">◇</span><span class="t"><b>Gizlilik</b><small>Discord paylaşımı ve otomatik giriş</small></span><i>›</i></button>');
    $("#acct-panel").insertAdjacentHTML("beforebegin", `<div class="panel sp" data-sp="privacy" hidden>
      <div class="panel-head"><h2>GİZLİLİK</h2></div>
      <div class="opt col">
        <div class="n">Discord profilinde dinleme etkinliğini paylaş</div>
        <div class="d">Genel durum yalnızca “Müzik dinliyor” bilgisini paylaşır. Ayrıntılı paylaşımda parça, sanatçı, kapak, süre ve dinleme bağlantısı da Discord’a gönderilir.</div>
        <div class="seg" data-pref="discordSharing"><button type="button" data-v="off">Kapalı</button><button type="button" data-v="general">Genel durum</button><button type="button" data-v="details">Ayrıntılı</button></div>
      </div>
      <div class="opt col">
        <div class="n">Tarayıcıdan YouTube Music hesabını algıla</div>
        ${prefs.customData ? '<div class="d">Özel veri klasöründe otomatik algılama kapalıdır. Hesap bölümünden giriş yapabilirsin.</div>' :
          `<div class="d">İzin verirsen sonraki açılışlarda kayıtlı oturum çalışmadığında FluxMusic, Firefox ve benzeri tarayıcıların profillerindeki veya kendi giriş penceresindeki YouTube oturum çerezlerini okur. Bulduğu hesabı Google ile doğrulayıp otomatik giriş yapar ve oturumu kaydeder. İzni kaldırmak kayıtlı oturumu kapatmaz.</div>
          <div class="seg" data-pref="browserAutoLogin"><button type="button" data-v="false">İzin verme</button><button type="button" data-v="true">İzin ver</button></div>`}
      </div>
    </div>`);
  }

  if (DESKTOP && window.FM_WINDOWS) {
    $('[data-sp="play"] .panel-head').insertAdjacentHTML("afterend", `
      <div class="opt col">
        <div class="n">Pencereyi kapatınca</div>
        <div class="d">Arka planda çalışırken müzik devam eder. Uygulamayı kapatmak için sistem tepsisindeki Flux Music simgesine sağ tıklayıp “Tamamen çık”ı seç.</div>
        <div class="seg" data-pref="closeToTray" role="group" aria-label="Pencereyi kapatınca">
          <button type="button" data-v="false">Uygulamadan çık</button>
          <button type="button" data-v="true">Arka planda çalış</button>
        </div>
      </div>`);
  }

  function renderPrefs() {
    if (!DESKTOP) $("#opt-crossfade").hidden = true;
    if (!DESKTOP) $('[data-pref="videoQuality"]').closest(".opt").hidden = prefs.playMusicVideos !== "true";
    document.documentElement.dataset.theme = prefs.theme || "midnight";
    document.documentElement.dataset.style = prefs.style || "glass";
    $$("[data-pref]").forEach((seg) => {
      const v = prefs[seg.dataset.pref];
      $$("button", seg).forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.v === v)));
    });
    $$("[data-pref-switch]").forEach((sw) => sw.setAttribute("aria-checked", String(prefs[sw.dataset.prefSwitch] === "true")));
  }
  $$("[data-pref]").forEach((seg) => seg.addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (!b) return;
    prefs[seg.dataset.pref] = b.dataset.v;
    if (seg.dataset.pref !== "closeToTray" && !seg.closest('[data-sp="privacy"]')) savePlayerPref(seg.dataset.pref, b.dataset.v);
    if (seg.dataset.pref === "playerAccent") savePlayerPref("playerAccent", b.dataset.v);
    else FM.setPref(seg.dataset.pref, b.dataset.v);
    if (seg.dataset.pref === "normalize" || seg.dataset.pref === "crossfadeSecs") {
      try { FM.applyAudioPrefs(); } catch (e) { /* yok */ }
    }
    renderPrefs();
    if (seg.dataset.pref === "playerAccent") applyPlayerAccent(S.cur);
    if (seg.dataset.pref === "videoQuality") applyVideoQuality(b.dataset.v);
  }));
  // Video kalitesi: seg ve mini secici ayni yolu kullanir.
  function applyVideoQuality(v) {
    prefs.videoQuality = v;
    const vq0 = $("#pb-vq");
    if (vq0 && vq0.value !== v) vq0.value = v;
    const vq1 = $("#np-vq");
    if (vq1 && vq1.value !== v) vq1.value = v;
    if (S.cur && S.cur.wide) {
      try { FM.replayCurrent(Math.round(estimatedPos(performance.now()))); } catch (e) { /* yok */ }
      setTimeout(() => poll(), 200);
    }
  }
  // Video alaninin ustundeki oynat/duraklat dugmesi (mini cubukla ayni istenir).
  const npVplay = $("#np-vplay");
  if (npVplay) npVplay.addEventListener("click", () => { FM.toggle(); setTimeout(poll, 100); });
  // Video alanindaki kalite secici: mini cubuktakiyle ayni degeri paylasir.
  const npVq = $("#np-vq");
  if (npVq) {
    npVq.value = prefs.videoQuality || "720";
    npVq.addEventListener("change", () => {
      const v = npVq.value;
      try { FM.setPref("videoQuality", v); } catch (e) { /* yok */ }
      applyVideoQuality(v);
      toast("Video kalitesi: " + (v === "best" ? "En iyi" : v + "p"));
    });
  }
  const pbVq = $("#pb-vq");
  if (pbVq) {
    pbVq.value = prefs.videoQuality || "720";
    pbVq.addEventListener("change", () => {
      const v = pbVq.value;
      try { FM.setPref("videoQuality", v); } catch (e) { /* yok */ }
      applyVideoQuality(v);
      toast("Video kalitesi: " + (v === "best" ? "En iyi" : v + "p"));
    });
  }
  if (!DESKTOP) {
    const quality = $('[data-pref="videoQuality"]').closest(".opt");
    const option = document.createElement("div");
    option.className = "opt mobile-video-option";
    option.innerHTML = '<div class="txt"><div class="n" id="video-setting-title">Videolu şarkıları video ile oynat</div>' +
      '<div class="d" id="video-setting-desc">Kapalıyken yalnızca kapak görseli gösterilir ve veri tasarrufu sağlanır.</div></div>' +
      '<button class="switch" type="button" role="switch" data-pref-switch="playMusicVideos" aria-labelledby="video-setting-title" aria-describedby="video-setting-desc"></button>';
    quality.before(option);
  }
  $$("[data-pref-switch]").forEach((sw) => sw.addEventListener("click", () => {
    const k = sw.dataset.prefSwitch;
    prefs[k] = prefs[k] === "true" ? "false" : "true";
    FM.setPref(k, prefs[k]);
    if (k === "gapless") { try { FM.applyAudioPrefs(); } catch (e) { /* yok */ } }
    renderPrefs();
    if (k === "radio") { qs.rev = -1; if (prefs.radio === "true") FM.refreshSuggestions(); if (DESKTOP) poll(); else qsTick(); }
    if (k === "lyricsEnabled") {
      if (prefs.lyricsEnabled !== "true") { ++lyricsRequest; lyricsData = null; lyricsSongId = null; showLyricsMessage("Sözler kapalı"); }
      else if (S.cur) fetchLyrics(S.cur, true);
    }
  }));

  function lyricProviderPrefs() {
    const stored = J(prefs.lyricsProviders || "[]", []);
    const map = new Map((Array.isArray(stored) ? stored : []).map((x) => [x.id, x]));
    return LYRIC_PROVIDERS.map((x) => Object.assign({}, x, { enabled: map.has(x.id) ? map.get(x.id).enabled !== false : !x.optIn }))
      .sort((a, b) => {
        const aa = Array.isArray(stored) ? stored.findIndex((x) => x.id === a.id) : -1;
        const bb = Array.isArray(stored) ? stored.findIndex((x) => x.id === b.id) : -1;
        return (aa < 0 ? 99 : aa) - (bb < 0 ? 99 : bb);
      });
  }
  function saveLyricProviderPrefs(items) {
    const value = JSON.stringify(items.map((x) => ({ id: x.id, enabled: !!x.enabled })));
    prefs.lyricsProviders = value;
    FM.setPref("lyricsProviders", value);
    if (S.cur && !songSource(S.cur.id) && prefs.lyricsEnabled !== "false") fetchLyrics(S.cur, true);
    renderLyricProviders();
  }
  function renderLyricProviders() {
    const host = $("#lyr-provider-list");
    if (!host) return;
    const items = lyricProviderPrefs();
    host.innerHTML = items.map((p, i) => '<div class="lyr-provider"><span class="lyr-order">' + (i + 1) + '</span><span class="lyr-name"><a href="' + esc(p.site) + '" target="_blank" rel="noreferrer">' + esc(p.name) + '</a></span>' +
      '<button class="lyr-move" type="button" data-lyr-move="up" data-id="' + p.id + '" aria-label="Yukarı taşı" ' + (i === 0 ? "disabled" : "") + '>↑</button>' +
      '<button class="lyr-move" type="button" data-lyr-move="down" data-id="' + p.id + '" aria-label="Aşağı taşı" ' + (i === items.length - 1 ? "disabled" : "") + '>↓</button>' +
      '<button class="switch" type="button" role="switch" data-lyr-toggle="' + p.id + '" aria-checked="' + String(p.enabled) + '"></button></div>').join("");
  }
  $("#lyr-provider-list").addEventListener("click", (e) => {
    const toggle = e.target.closest("[data-lyr-toggle]");
    const move = e.target.closest("[data-lyr-move]");
    const items = lyricProviderPrefs();
    if (toggle) {
      const item = items.find((x) => x.id === toggle.dataset.lyrToggle);
      if (item) item.enabled = !item.enabled;
      saveLyricProviderPrefs(items);
    } else if (move) {
      const i = items.findIndex((x) => x.id === move.dataset.id);
      const to = i + (move.dataset.lyrMove === "up" ? -1 : 1);
      if (i >= 0 && to >= 0 && to < items.length) { [items[i], items[to]] = [items[to], items[i]]; saveLyricProviderPrefs(items); }
    }
  });

  function renderStats() {
    const st = J(FM.stats(), {});
    $("#st-bytes").textContent = bytes(st.bytes || 0) + " · " + (st.downloaded || 0) + " şarkı";
    $("#sm-dl").textContent = (st.downloaded || 0) + " şarkı indirili · " + bytes(st.bytes || 0);
    $("#st-local").textContent = (st.local || 0) + " şarkı";
  }

  const DL_STATE = { wait: "bekliyor", run: "", done: "✓ indi", error: "hata" };
  function renderDownloads() {
    const d = J(FM.downloads(), []);
    const active = d.filter((x) => x.state === "wait" || x.state === "run").length;
    $("#dl-count").textContent = active ? active + " aktif" : String(d.length);
    $("#dl-list").innerHTML = d.length ? d.slice(0, 60).map((x) =>
      '<div class="dl-row ' + x.state + '"><span class="nm">' + esc(x.title) + "</span>" +
      (x.state === "run" ? '<span class="pb"><i style="width:' + Math.round(x.progress * 100) + '%"></i></span><span class="st">%' + Math.round(x.progress * 100) + "</span>" :
        '<span class="st">' + (x.state === "error" ? esc(x.error || "hata") : DL_STATE[x.state]) + "</span>") +
      "</div>").join("") : '<p class="muted mono" style="font-size:.78rem;margin:.2rem 0 0">indirme yok</p>';
  }
  $("#dl-clear").addEventListener("click", () => { FM.dlClear(); renderDownloads(); });
  $("#dl-cancel").addEventListener("click", () => { FM.dlCancel(); renderDownloads(); toast("indirmeler durduruldu"); });

  $("#scan").addEventListener("click", () => {
    const b = $("#scan");
    if (b.disabled) return;
    const html = b.innerHTML;
    b.disabled = true;
    b.textContent = "TARANIYOR…";
    call("scanLocal").then((d) => {
      toast("◆ " + d.count + " yerel şarkı bulundu");
      renderStats();
    }).catch((e) => toast(e.message, true)).finally(() => {
      b.disabled = false;
      b.innerHTML = html;
    });
  });

  // Masaüstü: klasörler (sistemin kendi klasör seçme penceresi açılır).
  function renderDirs() {
    if (!DESKTOP) return;
    const d = J(safe(() => FM.dirs(), "{}"), {});
    $("#dl-dir").textContent = d.dl || "—";
    $("#local-dir").textContent = d.local || "—";
  }
  function pickDir(btn, what, done) {
    if (btn.disabled) return;
    btn.disabled = true;
    call(what).then((d) => { if (d.path) done(d); }).catch((e) => toast(e.message, true))
      .finally(() => { btn.disabled = false; renderDirs(); renderStats(); });
  }
  if (DESKTOP) {
    $("#dl-dir-pick").addEventListener("click", () => pickDir($("#dl-dir-pick"), "pickDlDir", () => toast("↓ yeni indirmeler bu klasöre")));
    $("#local-pick").addEventListener("click", () => {
      if (settingsOpen && setPage !== "local") openSub("local");
      else if (!settingsOpen) { openSettings(); openSub("local"); }
      pickDir($("#local-pick"), "pickLocalDir", (d) => toast("◆ " + d.count + " yerel şarkı bulundu"));
    });
  }

  // Güncelleme paneli her yoklamada yeniden yazılıyordu (innerHTML); aynı veri
  // gelince hiç dokunma. Kaydırma sırasında kare düşmesinin bir kaynağı buydu.
  let updSig = "";
  function renderUpdate() {
    const u = S.update;
    if (!u) return;
    const sig = [u.phase, u.current, u.latest, u.progress, u.error, u.canInstall, u.notes].join("|");
    if (sig === updSig) return;
    updSig = sig;
    const btn = $("#upd-install");
    const cur = "kurulu: <b>v" + esc(u.current) + "</b>";
    btn.hidden = !(u.phase === "available" || (u.phase === "error" && u.latest));
    btn.textContent = "İNDİR VE KUR " + (u.latest || "");
    $("#upd-bar").hidden = !(u.phase === "downloading" || u.phase === "installing");
    $("#upd-fill").style.width = Math.round((u.progress || 0) * 100) + "%";
    $("#upd-badge").hidden = u.phase !== "available";
    $("#sm-upd").innerHTML = "kurulu v" + esc(u.current) + (u.phase === "available" ? ' · yeni: <b class="red">' + esc(u.latest) + "</b>" : "");
    $("#upd-check").disabled = u.phase === "checking" || u.phase === "downloading";
    const notes = $("#upd-notes");
    notes.hidden = !(u.phase === "available" && u.notes);
    notes.textContent = u.notes || "";
    $("#upd-info").innerHTML = {
      idle: cur,
      checking: cur + " · kontrol ediliyor…",
      latest: cur + " · <b>güncel</b>" + (u.latest ? " (son: " + esc(u.latest) + ")" : ""),
      available: cur + " · yeni sürüm <b class=\"red\">" + esc(u.latest) + "</b>",
      downloading: cur + " · indiriliyor %" + Math.round((u.progress || 0) * 100),
      installing: cur + " · kurulum penceresi açılıyor…",
      error: cur + " · <span class=\"red\">" + esc(u.error || "hata") + "</span>",
    }[u.phase] || cur;
    // Sekmede küçük kırmızı nokta: yeni sürüm var.
    const t = $("#gear");
    let dot = t.querySelector(".upd");
    if (u.phase === "available" && !dot) { dot = document.createElement("span"); dot.className = "upd"; t.appendChild(dot); }
    if (u.phase !== "available" && dot) dot.remove();
  }
  // Açılışta: yeni sürüm varsa ekranda sor (şimdi güncelle / sonra). "Sonra" bu açılış için.
  let updAsked = false, updModal = null;
  function updatePrompt() {
    const u = S.update;
    if (!u) return;
    if (updModal && (u.phase === "downloading" || u.phase === "installing")) {
      $(".upd-p", updModal).textContent = u.phase === "installing" ? "kuruluyor…" : "indiriliyor %" + Math.round((u.progress || 0) * 100);
      return;
    }
    if (updModal && u.phase === "error") { $(".upd-p", updModal).textContent = "hata: " + (u.error || "?"); $("[data-ok]", updModal).hidden = false; $("[data-ok]", updModal).textContent = "TEKRAR DENE"; return; }
    if (u.phase === "ready") {
      if (updModal) closeModal(updModal);
      updModal = null;
      toast("güncellendi, yeniden başlatılıyor…");
      if (FM.restartApp) FM.restartApp();
      S.update.phase = "idle";
      return;
    }
    if (updAsked || u.phase !== "available" || (DESKTOP && u.canInstall === false)) return;
    updAsked = true;
    const m = document.createElement("div");
    m.className = "modal";
    m.innerHTML = '<div class="modal-box upd-box"><h3>YENİ SÜRÜM: ' + esc(u.latest) + '</h3>' +
      '<p class="panel-desc" style="margin:0">Kurulu: v' + esc(u.current) + '. Kitaplığın, listelerin ve indirdiklerin yerinde kalır.</p>' +
      (u.notes ? '<pre class="upd-n">' + esc(u.notes.slice(0, 600)) + "</pre>" : "") + '<p class="panel-desc upd-p" style="margin:0"></p>' +
      '<div class="row-btns"><button class="btn btn-ghost" type="button" data-x>SONRA</button><button class="btn btn-solid" type="button" data-ok>ŞİMDİ GÜNCELLE</button></div></div>';
    m.addEventListener("click", (e) => {
      if (e.target.closest("[data-ok]")) {
        FM.installUpdate(); setTimeout(poll, 150);
        $("[data-ok]", m).hidden = true; $("[data-x]", m).textContent = "ARKA PLANDA";
        $(".upd-p", m).textContent = "indiriliyor…";
        updModal = m;
        return;
      }
      if (e.target.closest("[data-x]")) { closeModal(m); updModal = null; }
    });
    document.body.appendChild(m);
  }
  setTimeout(() => { if (S.online !== false && S.update && S.update.phase === "idle") { FM.checkUpdate(); setTimeout(poll, 1500); } }, 2500);

  $("#upd-check").addEventListener("click", () => {
    if (!S.online) { toast("internet yok", true); return; }
    FM.checkUpdate(); setTimeout(poll, 150);
  });
  $("#upd-install").addEventListener("click", () => { FM.installUpdate(); setTimeout(poll, 150); });

  // --- animasyon ayarları ------------------------------------------------------------------------

  function renderAnim() {
    $("#anim-list").innerHTML = ANIMS.map((x) => {
      const c = anim[x.k];
      return '<div class="an-row' + (c.on ? "" : " is-off") + '" data-an="' + x.k + '">' +
        '<div class="head"><div class="n">' + x.n + '</div><span class="val">' + (c.on ? Number(c.speed).toFixed(2).replace(/0$/, "") + "×" : "kapalı") + "</span>" +
        '<button class="switch" type="button" role="switch" aria-checked="' + c.on + '"></button></div>' +
        '<div class="d">' + x.d + " · " + (c.on ? ams(x.k) + " ms" : "anında") + "</div>" +
        '<input type="range" min="0.25" max="3" step="0.25" value="' + c.speed + '" aria-label="hız" />' +
        '<div class="row-btns demo"><button class="btn btn-ghost" type="button" data-demo>DENE ▶</button></div></div>';
    }).join("");
  }
  $("#anim-list").addEventListener("click", (e) => {
    const row = e.target.closest("[data-an]");
    if (!row) return;
    const k = row.dataset.an;
    if (e.target.closest(".switch")) { anim[k].on = !anim[k].on; applyAnim(); renderAnim(); return; }
    if (e.target.closest("[data-demo]")) {
      if (k === "menu") menu({ title: "ÖRNEK MENÜ", sub: "hız: " + anim.menu.speed + "×", items: [{ g: "✓", t: "Tamam", fn: () => {} }] });
      else if (k === "modal") confirmDo("Bu bir örnek pencere.", () => {});
      else if (k === "toast") toast("örnek bildirim");
      else if (k === "over") { showSetMenu(true); setTimeout(() => openSub("anim"), Math.max(80, ams("over"))); }
      else if (k === "tab") { closeSettings(); go(tab === "home" ? "lib" : "home"); }
    }
  });
  $("#anim-list").addEventListener("input", (e) => {
    const row = e.target.closest("[data-an]");
    if (!row || e.target.type !== "range") return;
    anim[row.dataset.an].speed = Number(e.target.value);
    applyAnim();
    const c = anim[row.dataset.an];
    $(".val", row).textContent = c.on ? c.speed.toFixed(2).replace(/0$/, "") + "×" : "kapalı";
    $(".d", row).textContent = ANIMS.find((x) => x.k === row.dataset.an).d + " · " + (c.on ? ams(row.dataset.an) + " ms" : "anında");
  });
  $("#anim-reset").addEventListener("click", () => { anim = animDefaults(); applyAnim(); renderAnim(); toast("animasyonlar varsayılana döndü"); });

  // --- olaylar ---------------------------------------------------------------------------------------

  let lastLog = 0;
  function pollLogs() {
    const lines = J(FM.logs(lastLog), []);
    const term = $("#term");
    if (!lines.length) {
      if (!term.children.length) term.innerHTML = '<div class="empty">olay yok</div>';
      return;
    }
    const empty = $(".empty", term);
    if (empty) empty.remove();
    for (const l of lines) {
      lastLog = l.id;
      const d = new Date(l.t);
      const div = document.createElement("div");
      div.className = "ln";
      div.innerHTML = '<span class="t">' + pad(d.getHours()) + ":" + pad(d.getMinutes()) + ":" + pad(d.getSeconds()) + '</span> <span class="g ' + esc(l.tag) + '">' + esc(l.tag) + "</span> " + esc(l.msg);
      term.prepend(div);
    }
    while (term.children.length > 40) term.lastChild.remove();
  }
  $("#log-clear").addEventListener("click", () => { FM.clearLogs(); $("#term").innerHTML = ""; lastLog = 0; pollLogs(); });

  // --- bağlantı göstergesi ----------------------------------------------------------------------------

  let wasOnline = null;
  function renderConn() {
    const c = $("#conn");
    c.hidden = !!S.online && !S.dlActive;
    c.className = "conn " + (S.online ? "is-ok" : "is-off");
    $("span", c).textContent = S.online ? "↓" + S.dlActive : (S.dlActive ? "↓" + S.dlActive + " · " : "") + "ÇEVRİMDIŞI";
    if (wasOnline !== null && wasOnline !== S.online) {
      toast(S.online ? "internet geldi" : "çevrimdışı — indirilenler çalmaya devam eder");
      renderQueue();
      if (tab === "lib") renderLib();
      renderSearchState();
      if (S.online) loadHome(false);
      if (tab === "home") renderHome();
    }
    wasOnline = S.online;
  }

  // --- öneriler ----------------------------------------------------------------------------------

  /** Birkaç tohum şarkının "benzer şarkılar"ını karıştırıp birleştir; zaten olanları çıkar. */
  /** Aynı şarkının farklı yüklemeleri için anahtar: ad + ilk sanatçı (parantezler, "official video" vb. hariç). */
  function songKey(s) {
    const n = (x) => norm(x).replace(/\(.*?\)|\[.*?\]/g, " ")
      .replace(/\b(official|video|audio|lyrics?|music|hd|4k|klip|sozleri)\b/g, " ")
      .replace(/[^\p{L}\p{N}]+/gu, " ").trim();
    return n(s.title) + "|" + n(String(s.artist || "").split(/,| & | ve | feat| ft\./i)[0]);
  }
  function suggest(seeds, exclude, max, avoid) {
    const ids = seeds.filter((s) => s && String(s.id || "").startsWith("yt:")).slice(0, 3);
    if (!ids.length) return Promise.resolve([]);
    return Promise.all(ids.map((s) => call("similar", s.id.slice(3)).then((d) => d.songs || []).catch(() => [])))
      .then((lists) => {
        const out = [], seen = new Set(exclude);
        const keys = new Set((avoid || []).map(songKey));
        for (let i = 0; out.length < max && lists.some((l) => i < l.length); i++) {
          for (const l of lists) {
            const x = l[i];
            if (!x || seen.has(x.id)) continue;
            const k = songKey(x);
            if (keys.has(k)) continue;
            seen.add(x.id); keys.add(k);
            out.push(Object.assign({ kind: "song" }, x));
          }
        }
        return out.slice(0, max);
      });
  }

  // Sıranın altında: çalma servisinin öneri listesi (sıraya girenler de buradan).
  // Kendiliğinden yenilenmez: sadece yeni şarkı başlatınca ya da ↻ ile.
  let qs = { items: [], rev: -1 };
  function qsTick(data) {
    const on = prefs.radio === "true";
    $("#qs-panel").hidden = !on;
    if (!on || S.srev === qs.rev) return;
    qs.rev = S.srev;
    qs.items = DESKTOP ? data.suggestions : J(FM.suggestions(), []);
    const c = DESKTOP ? data.suggestChips : J(FM.suggestChips ? FM.suggestChips() : "{}", {});
    qs.chips = c.chips || [];
    qs.sel = c.sel == null ? -1 : c.sel;
    renderQs();
  }
  function renderQsChips() {
    const el = $("#qs-chips");
    if (!qs.chips || !qs.chips.length) { el.innerHTML = ""; return; }
    // YouTube'un ilk düğmesi genelde "Hepsi"; seçili değilse o basılı görünsün.
    el.innerHTML = qs.chips.map((c, i) =>
      '<button type="button" data-chip-i="' + i + '" aria-pressed="' + (qs.sel === i || (qs.sel < 0 && i === 0 && c.sel)) + '">' + esc(c.title) + "</button>").join("");
  }
  $("#qs-chips").addEventListener("click", (e) => {
    const b = e.target.closest("[data-chip-i]");
    if (!b) return;
    if (!S.online) { toast("internet yok", true); return; }
    const i = Number(b.dataset.chipI);
    const sel = qs.sel === i || (i === 0 && qs.chips[0] && qs.chips[0].sel && qs.sel < 0) ? -1 : i;
    qs.sel = sel;
    qs.items = [];
    renderQs();
    spinner($("#qs-spin"), true);
    setTimeout(() => spinner($("#qs-spin"), false), 2500);
    FM.setSuggestChip(sel);
  });

  function renderQs() {
    renderQsChips();
    const have = new Set(queue.map((q) => q.id));
    qs.items = qs.items.filter((x) => recommendable(x) && !have.has(x.id));
    $("#qs-list").innerHTML = qs.items.length ? qs.items.map((s, k) => songRow(s, k, { remote: !s.dl })).join("")
      : '<div class="empty-box">' + (S.online ? "öneri yok" : "internet yok") + "</div>";
    if (sideView === "related") syncSideRelated();
  }
  bindSongList($("#qs-list"), () => qs.items, () => ({
    kind: "qsugg",
    onAdd: (it) => {
      enqueue([it], "end");
      qs.items = qs.items.filter((x) => x.id !== it.id);
      renderQs();
    },
  }));
  $("#qs-refresh").addEventListener("click", () => {
    if (!S.online) { toast("internet yok", true); return; }
    qs.items = [];
    renderQs();
    spinner($("#qs-spin"), true);
    setTimeout(() => spinner($("#qs-spin"), false), 2500);
    FM.refreshSuggestions();
  });

  // --- Windows medya denetimleri -----------------------------------------------------------------------
  // Ses mpv'de çalıyor, pencerede değil; bu yüzden klavyedeki medya tuşları ve Windows'un medya
  // göstergesi uygulamayı görmüyordu. Pencerede duyulmayan bir ses döndürülür ki tarayıcı çekirdeği
  // sisteme bir medya oturumu açsın; başlık, kapak ve tuşlar Media Session ile çekirdeğe bağlanır.
  // (Linux'ta bunu pencere başlatıcı MPRIS ile yapıyor.) Pencere window.FM_MEDIA'yı kendisi koyar.
  const media = { audio: null, id: null };

  function silentWav(secs) {
    const rate = 8000, n = rate * secs, b = new Uint8Array(44 + n), v = new DataView(b.buffer);
    const str = (o, t) => { for (let i = 0; i < t.length; i++) b[o + i] = t.charCodeAt(i); };
    str(0, "RIFF"); v.setUint32(4, 36 + n, true); str(8, "WAVEfmt ");
    v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, 1, true);
    v.setUint32(24, rate, true); v.setUint32(28, rate, true); v.setUint16(32, 1, true); v.setUint16(34, 8, true);
    str(36, "data"); v.setUint32(40, n, true);
    b.fill(128, 44);
    return URL.createObjectURL(new Blob([b], { type: "audio/wav" }));
  }

  function mediaTick(state = S) {
    const ms = navigator.mediaSession;
    if (!ms || !window.MediaMetadata) return;
    if (!media.audio) {
      media.audio = new Audio(silentWav(30));
      media.audio.loop = true;
      // Hidden windows stop polling. Refresh only the system media session on a
      // key press, leaving the UI snapshot untouched until visibilitychange.
      const on = (name, fn) => {
        try {
          ms.setActionHandler(name, details => {
            fn(details);
            if (DESKTOP && document.hidden) refreshDesktop(true);
          });
        } catch (e) { /* unsupported action */ }
      };
      on("play", () => FM.play());
      on("pause", () => FM.pause());
      on("stop", () => FM.pause());
      on("nexttrack", () => FM.next());
      on("previoustrack", () => FM.prev());
      if (DESKTOP) {
        on("seekbackward", d => FM.seek(Math.max(0, S.pos - (d.seekOffset || 10) * 1000)));
        on("seekforward", d => { if (S.dur) FM.seek(Math.min(S.dur, S.pos + (d.seekOffset || 10) * 1000)); });
      }
      on("seekto", (d) => { if (d && d.seekTime != null) FM.seek(Math.round(d.seekTime * 1000)); });
    }
    const a = media.audio, cur = state.cur;
    const playing = !!cur && !!(state.playing || (state.want && state.state !== 4));
    if (!cur) {
      if (media.id !== null) { media.id = null; ms.metadata = null; }
    } else if (cur.id !== media.id) {
      media.id = cur.id;
      ms.metadata = new MediaMetadata({
        title: cur.title || "", artist: cur.artist || "",
        artwork: [{ src: new URL(ART + encodeURIComponent(cur.id), location.href).href, sizes: "512x512", type: "image/jpeg" }],
      });
    }
    if (playing && a.paused) a.play().catch(() => {});
    if (!playing && !a.paused) a.pause();
    ms.playbackState = !cur ? "none" : playing ? "playing" : "paused";
    const dur = (state.dur || 0) / 1000;
    if (cur && dur > 0 && ms.setPositionState) {
      try { ms.setPositionState({ duration: dur, position: Math.min(Math.max(0, (state.pos || 0) / 1000), dur), playbackRate: DESKTOP ? pbRate : 1 }); } catch (e) { /* geçersiz konum */ }
    }
  }

  // --- döngü ------------------------------------------------------------------------------------------

  let ticks = 0;
  let ytReady = false;
  let pollSig = "";
  let posAnchor = 0, posAnchorAt = 0, pbRafId = 0, pbTimer = 0;
  let pbRate = 1;
  const PB_MAX = 100000;
  let anchorValid = false, anchorTrack = "", anchorDur = 0;

  function stopPbRaf() {
    clearTimeout(pbTimer); pbTimer = 0;
    if (pbRafId) { cancelAnimationFrame(pbRafId); pbRafId = 0; }
  }

  function estimatedPos(now) {
    if (!anchorValid) return Math.max(0, S.pos || 0);
    if (!S.playing) return posAnchor;
    const dur = S.dur || 0;
    const est = posAnchor + (now - posAnchorAt) * pbRate;
    return Math.max(0, dur > 0 ? Math.min(dur, est) : est);
  }

  // Backend konumu tahminle uzlaştırılır: küçük fark yumuşakça kapatılır,
  // büyük fark (seek, parça/süre değişimi, duraklatma) anında oturtulur.
  function syncPosAnchor(pos, hard) {
    pos = Math.max(0, pos || 0);
    const now = performance.now();
    const tid = S.cur ? S.cur.id : "";
    const dur = S.dur || 0;
    if (hard || !anchorValid || tid !== anchorTrack || Math.abs(dur - anchorDur) > 1000 || !S.playing) {
      posAnchor = pos;
    } else {
      const est = estimatedPos(now);
      const err = pos - est;
      // Geriye sıçrama yalnızca gerçek bir seek/kopma varsa olur; backend konumu
      // 250 ms'lik yoklamada biraz geride kalabilir, bu ilerlemeyi geri sarmasın.
      if (err > 300 || err < -1500) posAnchor = pos;
      else posAnchor = est + err * 0.35;
    }
    posAnchorAt = now;
    anchorTrack = tid;
    anchorDur = dur;
    anchorValid = true;
  }

  // Çubuk, süre metni ve ilerleme göstergeleri tek tahmini konumdan yazılır.
  function paintProgress(est) {
    const dur = S.dur || 0;
    if (floatingPlayer?.open) $("#float-progress").style.transform = "scaleX(" + (dur > 0 ? Math.min(1, Math.max(0, est / dur)) : 0) + ")";
    if (!(dur > 0)) return;
    const frac = Math.min(1, Math.max(0, est / dur));
    const pct = (frac * 100).toFixed(3) + "%";
    const m = $("#mini");
    if (m?.dataset.playerSize === "large") m.style.setProperty("--player-progress", pct);
    const mp = $("#mini-prog");
    if (mp && (!wide() || MODE === "sc")) mp.style.width = pct;
    if (!pbSeekDrag) {
      const pb = $("#pb-seek");
      if (pb) {
        const v = Math.round(frac * PB_MAX);
        if (Number(pb.value) !== v) pb.value = v;
        pb.style.setProperty("--p", pct);
      }
    }
    const sec = Math.floor(est / 1000);
    const txt = fmt(sec) + " / " + fmt(dur / 1000);
    const pt = $("#pb-time");
    if (pt && pt.textContent !== txt) pt.textContent = txt;
    renderLyricsPlayback(est);
    if (playerOpen && !seeking) {
      const sk = $("#np-seek");
      if (sk) {
        const v = Math.round(frac * 1000);
        if (Number(sk.value) !== v) sk.value = v;
        sk.style.setProperty("--p", pct);
      }
      const npos = $("#np-pos");
      const nt = fmt(est / 1000);
      if (npos && npos.textContent !== nt) npos.textContent = nt;
    }
  }

  // Tek ilerleme dongusu: cubuk, sure ve soz vurgusu ayni tahmini konumdan yazilir.
  function stepPbRaf() {
    pbRafId = 0;
    if (!DESKTOP || !S.playing || document.hidden || pbSeekDrag || !(S.dur > 0) || (!playerOpen && $("#mini").hidden)) return;
    paintProgress(estimatedPos(performance.now()));
    startPbRaf();
  }

  function startPbRaf() {
    if (!DESKTOP || pbRafId || pbTimer || !S.playing || document.hidden || pbSeekDrag || !(S.dur > 0)) return;
    // A 200 Hz monitor does not need 200 style invalidations per second.
    const lyrics = playerOpen && (sideView === "lyrics" || lyricTab === "lyrics");
    pbTimer = setTimeout(() => {
      pbTimer = 0;
      pbRafId = requestAnimationFrame(stepPbRaf);
    }, lyrics ? 30 : 80);
  }

  /** Yalnız ilerleme değişti: çubuğu ve süreleri yaz, sayfayı yeniden çizme. */
  let lastMobileTick = -Infinity;
  function mobileTime(el, value) {
    if (el.textContent === value) return;
    if (el.firstChild && el.firstChild.nodeType === 3) el.firstChild.data = value;
    else el.textContent = value;
  }
  function tickProgress() {
    if (!DESKTOP) {
      const now = performance.now();
      if (document.hidden || (!playerOpen && $("#mini").hidden) || now - lastMobileTick < 250) return;
      lastMobileTick = now;
    }
    const dur = S.dur || 0, pos = S.pos || 0;
    const movedWhilePaused = DESKTOP && !S.playing && posAnchor !== pos;
    syncPosAnchor(pos);
    if (movedWhilePaused && !pbSeekDrag) paintProgress(pos);
    const pct = dur > 0 ? Math.min(100, Math.max(0, (pos / dur) * 100)).toFixed(2) : "0";
    const m = $("#mini");
    if (!m.hidden) {
      if (!DESKTOP) {
        $("#mini-prog").style.width = pct + "%";
      }
    }
    if (DESKTOP && !pbSeekDrag) {
      if (S.playing && dur > 0 && (playerOpen || !m.hidden)) startPbRaf();
      else stopPbRaf();
    }
    if (!playerOpen) return;
    if (!DESKTOP && !seeking) {
      const v = dur > 0 ? Math.min(1000, Math.max(0, Math.round((pos / dur) * 1000))) : 0;
      const sk = $("#np-seek");
      if (Number(sk.value) !== v) {
        sk.value = v;
        sk.style.setProperty("--p", v / 10 + "%");
      }
      mobileTime($("#np-pos"), fmt(pos / 1000));
    }
    if (S.cur && S.cur.sc && typeof scTick === "function" && (DESKTOP || scActive())) scTick();
    if (!DESKTOP) renderLyricsPlayback();
  }

  let pendingRead = null;
  async function refreshDesktop(mediaOnly = false) {
    pendingRead?.abort();
    const request = new AbortController();
    pendingRead = request;
    const { signal } = request;
    try {
      const s = await window.FMRead("state", signal);
      if (signal.aborted || document.hidden !== mediaOnly) return;
      if (typeof s.playing !== "boolean" ||
          ![s.lrev, s.qrev, s.arev, s.screv].every(Number.isFinite)) return;
      if (mediaOnly) return mediaTick(s);

      // Apply revisions only after every required read succeeds. A failed
      // batch leaves the previous snapshot intact for the next poll.
      const names = [];
      if (s.lrev !== lrev) names.push("library", "playlists");
      if (s.lrev !== lrev || s.qrev !== qrev) names.push("queue");
      if (s.arev !== arev) names.push("account");
      if (s.screv !== screv) names.push("scAccount");
      if (prefs.radio === "true" && s.srev !== qs.rev) names.push("suggestions", "suggestChips");
      const data = {};
      await Promise.all(names.map(async name => {
        data[name] = await window.FMRead(name, signal);
      }));
      if (signal.aborted || document.hidden) return;
      if (data.playlists) {
        desktopLists = data.playlists.filter(p => p.src !== "yt:LM");
        renderSideLists();
      }
      applySnapshot(s, data);
    } catch (e) {
      if (!signal.aborted && !e.bağlantıyok) showErr(e.message);
      request.abort();
    } finally {
      if (pendingRead === request) {
        pendingRead = null;
        if (!mediaOnly) schedulePoll();
      }
    }
  }

  function poll() {
    if (document.hidden) return;
    if (DESKTOP) {
      clearTimeout(pollTimer);
      return refreshDesktop();
    }
    const s = J(FM.state(), null);
    if (s) applySnapshot(s);
  }

  function applySnapshot(s, data) {
    if (!DESKTOP && S.cur?.id !== s.cur?.id) {
      for (const id of [S.cur?.id, s.cur?.id]) {
        if (!id) continue;
        const key = CSS.escape(String(id));
        $$('[data-sid="' + key + '"], .scs-tr[data-id="' + key + '"]').forEach(el =>
          el.classList.toggle("is-cur", id === s.cur?.id));
      }
    }
    if (DESKTOP && s.streamError && (s.streamError !== S.streamError || s.cur?.id !== S.cur?.id)) {
      toast(s.streamError, true);
    }
    S = s;
    if (DESKTOP) {
      const { codec, bps, hz } = s.audio || {};
      const details = [
        codec?.toUpperCase(), bps && Math.round(bps / 1000) + " kb/sn",
        hz && (hz / 1000).toLocaleString("tr-TR") + " kHz",
      ].filter(Boolean).join(" · ");
      const label = $("#audio-details");
      if (label.textContent !== details) {
        label.textContent = details;
        label.closest("[data-audio-info]").hidden = !details;
        $("#pb-mute").title = details ? "Ses · " + details : "Ses";
      }
    }
    if (floatingPlayer?.open) renderFloatingPlayer();
    if (!DESKTOP) window.fmPlaybackStatus?.(s);
    checkSleepTimer();
    // Hız ölçümü: dokunulan şarkı ilk kez çalmaya başladığında gecikmeyi logla.
    if (tapAt && s.cur && s.cur.id === tapId && s.playing && !lastPlaying) {
      console.info("[FLUX] ilk ses " + Math.round(performance.now() - tapAt) + " ms");
      tapAt = 0;
    }
    lastPlaying = !!s.playing;
    if (window.FM_MEDIA) mediaTick();
    // Şarkı, durum ve revizyonlar aynıysa yalnız ilerlemeyi güncelle: her 500 ms'de
    // tüm arayüzü yeniden çizmek kaydırmayı ağırlaştırıyordu.
    const sig = [
      s.cur ? s.cur.id + (s.cur.liked ? "1" : "0") : "", s.playing, s.want, s.state,
      s.count, s.index, s.online, s.dlActive, s.repeat, s.shuffled, s.dur, s.volume,
      s.qrev, s.lrev, s.arev, s.screv, s.drev, s.ytReady,
    ].join("|");
    const viewSig = !DESKTOP ? sig + "|" + !!s.cur?.wide + "|" + s.cur?.artist : sig;
    const onlyPos = viewSig === pollSig && !data?.suggestions;
    pollSig = viewSig;
    if (onlyPos) {
      tickProgress();
      if (settingsOpen && ticks % 4 === 0) pollLogs();
      if (ticks % 40 === 0) loadHome(false);
      ticks++;
      return;
    }
    const libChanged = s.lrev !== lrev;
    if (libChanged) {
      lrev = s.lrev;
      lib = DESKTOP ? data.library : initialLibrary?.rev === s.lrev ? initialLibrary.songs : J(FM.library(), []);
    }
    if (s.qrev !== qrev || libChanged) {
      qrev = s.qrev;
      const nextQueue = DESKTOP ? data.queue : initialQueue?.rev === s.qrev && initialQueue.libRev === s.lrev
        ? initialQueue.items : J(FM.queue(), []);
      const unchanged = !libChanged && nextQueue.length === queue.length &&
        (!DESKTOP || ($("#queue").childElementCount > 0 && nextQueue.every((x, i) =>
          x.local === queue[i].local && x.sc === queue[i].sc && x.wide === queue[i].wide))) &&
        nextQueue.every((x, i) => x.id === queue[i].id && x.auto === queue[i].auto &&
          x.dl === queue[i].dl && x.title === queue[i].title && x.artist === queue[i].artist &&
          x.dur === queue[i].dur && x.thumb === queue[i].thumb && x.av === queue[i].av);
      queue = nextQueue;
      if (unchanged) markQueue(); else renderQueue();
      if (prefs.radio === "true" && qs.items.length) renderQs();
    } else {
      markQueue();
    }
    if (s.arev !== arev) {
      if (DESKTOP && arev >= 0) {
        hints?.hide();
        $("#s-q").value = "";
        $("#explore").replaceChildren();
        resetDeskSearch();
      }
      const was = acct.loggedIn;
      arev = s.arev;
      acct = DESKTOP ? data.account : J(FM.account(), acct);
      if (DESKTOP) {
        if (collections.size) closeMenu();
        collections.clear();
        renderSideLists();
        if (acct.loggedIn) loadCollection("likes");
        refreshHearts();
        if (sh?.shelves) syncSubscription(sh);
      }
      renderAccount();
      if (tab === "lib") renderLib();
      if (!was && acct.loggedIn) {
        // Açılışta çerezden geri yüklenen oturumda (auto) tüm kitaplığı yeniden
        // eşitlemeyi atla; yalnızca gerçek girişte ya da ilk eşitlemede eşitle.
        if (!acct.auto || !acct.syncedAt) { toast("◉ giriş yapıldı — kitaplık eşitleniyor"); syncAccount(); }
        loadHome(true);
      }
    } else if (settingsOpen && acct.loggedIn) {
      renderAccount();
    }
    const ytNow = !!s.ytReady;
    if (ytNow !== ytReady) {
      ytReady = ytNow;
      // Oturum hazır olur olmaz ana sayfayı bir kez ZORLA tazele (girişli/girişsiz).
      // Aksi halde açılışta kalıcı önbellekteki eski ana sayfa takılı kalıyordu.
      if (ytNow) loadHome(true);
    }
    if (HAS_SC && s.screv !== screv) {
      screv = s.screv;
      sc = DESKTOP ? data.scAccount : J(FM.scAccount(), sc);
      renderSc();
      if (tab === "lib") renderLib();
    } else if (HAS_SC && settingsOpen && sc.loggedIn) {
      renderSc();
    }
    renderConn();
    renderNow();
    renderMini();
    if (!DESKTOP && playerOpen) window.dispatchEvent(new Event("fm-player-state"));
    syncPosAnchor(S.pos || 0);
    if (DESKTOP) paintProgress(estimatedPos(performance.now()));
    if (DESKTOP && S.playing && S.dur > 0 && !pbSeekDrag) startPbRaf(); else stopPbRaf();
    // SoundCloud tam ekran çaların dalgası/süreleri: önceden mobilde scTick hiç
    // çağrılmıyordu (yalnız masaüstü renderBar çağırıyordu), çubuk donuyordu.
    if (playerOpen && S.cur && S.cur.sc && typeof scTick === "function") scTick();
    renderUpdate();
    updatePrompt();
    if (libChanged) {
      if (tab === "home") renderHome();
      if (tab === "lib") renderLib();
      if (sh) reloadSheet();
      if (tab === "search" && sResults.length) renderSearch();
      if (settingsOpen) renderStats();
    }
    if (settingsOpen) {
      if (s.drev !== drev || s.dlActive) { drev = s.drev; renderDownloads(); }
      if (ticks % 4 === 0) pollLogs();
    }
    if (ticks % 20 === 0) loadHome(false);
    qsTick(data);
    ticks++;
  }

  // === MASAÜSTÜ ==========================================================================================
  // Mod anahtarı (YT Music / SoundCloud), üst çubuk, sol menü, kart okları, akış, alt çalar çubuğu ve
  // SoundCloud: parça sayfası, kitaplık, profil, akış. Telefonda da (SC destekleyen köprüyle) çalışır.

  const fmtK = (n) => {
    n = Number(n) || 0;
    if (n >= 1e6) return (n / 1e6).toFixed(n >= 1e7 ? 0 : 1).replace(".", ",") + " Mn";
    if (n >= 1e4) return Math.round(n / 1e3) + " B";
    if (n >= 1e3) return (n / 1e3).toFixed(1).replace(".", ",") + " B";
    return String(n);
  };
  function ago(iso) {
    const t = Date.parse(iso || "");
    if (!t) return "";
    const d = (Date.now() - t) / 1000;
    if (d < 3600) return Math.max(1, Math.round(d / 60)) + " dk önce";
    if (d < 86400) return Math.round(d / 3600) + " saat önce";
    if (d < 86400 * 30) return Math.round(d / 86400) + " gün önce";
    if (d < 86400 * 365) return Math.round(d / (86400 * 30)) + " ay önce";
    return Math.round(d / (86400 * 365)) + " yıl önce";
  }

  // Kaynak başına sayfa durumu: aynı kaynağa dönünce kaydırma konumu ve sekme korunur.
  const modeState = { yt: null, sc: null };
  function setMode(m) {
    if (!HAS_SC || m === MODE) return;
    const pg = $(".view.is-active .page");
    modeState[MODE] = { tab, scroll: pg ? pg.scrollTop : 0 };
    MODE = m;
    document.documentElement.dataset.mode = m;
    FM.setPref("mode", m);
    layoutChrome();
    prefs.mode = m;
    renderModeUi();
    closePlayer(true); closeSettings(); closeSheetAll();
    if (m === "yt" && tab === "feed") go("home");
    // Aramayı yeni moda göre tekrarla.
    if (DESKTOP) { hints.hide(); resetDeskSearch(); }
    else { sResults = []; sAll = null; sLastQ = ""; renderSearch(); }
    if (tab === "search" && $("#s-q").value.trim()) doSearch();
    loadHome(false);
    if (tab === "home") renderHome();
    if (tab === "lib") renderLib();
    const st = modeState[m];
    if (st) {
      if (st.tab && st.tab !== tab) go(st.tab);
      if (st.scroll) {
        const p2 = $(".view.is-active .page");
        if (p2) p2.scrollTop = st.scroll;
      }
    }
    if (navigator.vibrate) navigator.vibrate(8);
    toast(m === "sc" ? "SoundCloud" : "YouTube Music");
  }

  function renderModeUi() {
    if (!HAS_SC) return;
    $$("#modesw [data-mode]").forEach((b) => b.setAttribute("aria-selected", String(b.dataset.mode === MODE)));
    const sc_ = MODE === "sc";
    $("#s-q").placeholder = sc_ ? "SoundCloud'da ara" : DESKTOP ? "Müzik ara (Ctrl+K)" : "Şarkı, albüm, sanatçı veya podcast arayın";
    const lbl = sc_ ? { all: "HEPSİ", songs: "PARÇALAR", artists: "KİŞİLER", albums: "ALBÜMLER", playlists: "LİSTELER" }
      : { all: "TÜMÜ", songs: "ŞARKILAR", videos: "VİDEOLAR", albums: "ALBÜMLER", artists: "SANATÇILAR", playlists: "LİSTELER" };
    $$("#s-filter button").forEach((b) => { if (lbl[b.dataset.f]) b.textContent = lbl[b.dataset.f]; });
    $$("#s-filter button").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.f === sFilter)));
    // SoundCloud'da "HEPSİ" (telefonda da) varsayılan; YouTube'da telefonda "TÜMÜ" yok.
    if (sc_ && (sFilter === "videos" || (!DESKTOP && sFilter === "songs" && !sLastQ))) $('#s-filter [data-f="all"]').click();
    else if (!sc_ && !DESKTOP && sFilter === "all") $('#s-filter [data-f="songs"]').click();
    renderSideLists();
  }

  /** Liste kaynağı etiketi: YT / SC (kendi listelerinde yok). */
  function srcTag(p) {
    return p.sc ? '<span class="side-tag sc">SC</span>' : p.yt ? '<span class="side-tag yt">YT</span>' : "";
  }
  /** Listeleri önce YouTube (ve kendi listelerin), sonra SoundCloud olarak iki gruba ayırır. */
  function splitLists(pls) {
    return [pls.filter((p) => !p.sc), pls.filter((p) => p.sc)];
  }

  /** Sol menüdeki listeler: tam ad + sağda kaynak etiketi; YT grubu, çizgi, SC grubu. */
  function renderSideLists() {
    if (!DESKTOP) return;
    const el = $("#side-lists");
    const cur = sh && sh.kind === "pl" ? sh.id : null;
    const subOf = (p) => {
      if (p.yt && p.id === "LM") return "Otomatik oynatma listesi";
      if (p.id === "liked" || p.name === "Beğenilen müzikler") return "Otomatik oynatma listesi";
      return p.count ? p.count + " parça" : "Oynatma listesi";
    };
    const row = (p) => '<button type="button" class="side-pl' + (p.id === cur ? " is-on" : "") + '" data-pl="' + esc(p.id) + '" title="' +
      esc(p.name) + " · " + subOf(p) + '" aria-label="' + esc(p.name) + '">' + ico("playlist") + '<span class="nm">' + esc(p.name) + '</span><span class="sub">' + esc(subOf(p)) + "</span></button>";
    const [yt, scl] = splitLists(desktopLists);
    const likes = acct.loggedIn ? '<button type="button" class="side-pl" data-account-likes><span>♥</span><span class="nm">Beğenilen müzikler</span><span class="sub">YouTube Music</span></button>' : "";
    el.innerHTML = likes + yt.map(row).join("") + (yt.length && scl.length ? '<div class="side-sep"></div>' : "") + scl.map(row).join("") ||
      '<p class="muted mono side-empty">henüz liste yok</p>';
  }

  // --- masaüstü SoundCloud kitaplığı (soundcloud.com/you/library gibi) ---

  let scLib = null, scLibAt = 0, scLibTab = "overview", scLibItems = [], scLibBusy = false;
  const SCLIB_TABS = { recent: "Son çalınanlar", likes: "Beğeniler", playlists: "Listeler", albums: "Albümler", following: "Takip edilenler", history: "Geçmiş" };

  /** Kare / yuvarlak kart: parça, liste ya da kişi. */
  function scTile(it, q, likeMark) {
    const user = it.kind === "artist";
    const sub = user ? '<span class="scl-fol">♟ ' + fmtK(it.subs) + " takipçi</span>" : esc(it.kind === "song" ? it.user || it.artist || "" : it.artist || "");
    const cur = it.kind === "song" && S.cur && S.cur.id === it.id ? " is-cur" : "";
    return '<div class="scl-card' + (user ? " is-user" : "") + cur + '" data-q="' + q + '"' + (it.kind === "song" ? ' data-id="' + esc(it.id) + '"' : "") + ">" +
      '<div class="art' + (user ? " round" : "") + '">' + (it.thumb ? '<img loading="lazy" src="' + esc(it.thumb) + '" onerror="this.remove()" alt="">' : "") +
      (it.kind !== "artist" ? '<span class="scl-play">▶</span>' : "") + "</div>" +
      '<div class="nm">' + (likeMark && it.kind === "song" ? '<span class="scl-heart">♥</span>' : "") + esc(it.title) + "</div>" +
      '<div class="ar">' + sub + "</div></div>";
  }

  function renderScLib() {
    $$("#sclib-tabs button").forEach((b) => b.setAttribute("aria-selected", String(b.dataset.t === scLibTab)));
    const body = $("#sclib-body");
    if (!sc.loggedIn) {
      body.innerHTML = '<div class="sclib-login"><p>Beğendiğin parçalar, listelerin ve takip ettiklerin burada görünsün.</p>' +
        '<button class="btn btn-solid" type="button" id="sclib-login">SoundCloud\'a giriş yap</button></div>';
      $("#sclib-login").addEventListener("click", () => { openSettings(); openSub("acct"); });
      return;
    }
    if (!scLib || Date.now() - scLibAt > 120000) loadScLib();
    if (!scLib) { if (!body.firstChild) body.innerHTML = '<div class="empty-box">yükleniyor…</div>'; return; }
    scLibItems = [];
    const put = (it) => scLibItems.push(it) - 1;
    const grid = (arr, like, n) => '<div class="scl-grid">' + (n ? arr.slice(0, n) : arr).map((it) => scTile(it, put(it), like)).join("") + "</div>";
    const sec = (key, arr, like, n) => !arr.length ? "" :
      '<section class="scl-sec"><div class="scl-head"><h3>' + SCLIB_TABS[key] + "</h3>" +
      (key !== "recent" && arr.length > n ? '<button type="button" class="scl-all" data-t="' + key + '">Hepsini gör</button>' : "") + "</div>" + grid(arr, like, n) + "</section>";
    let html = "";
    const d = scLib;
    if (scLibTab === "overview") {
      html = sec("recent", d.recent, false, 6) + sec("likes", d.likes, true, 12) + sec("playlists", d.playlists, false, 6) +
        sec("albums", d.albums, false, 6) + sec("following", d.following, false, 6);
      if (!html) html = '<div class="empty-box">kitaplığın boş</div>';
    } else if (scLibTab === "history") {
      html = d.history.length ? '<div class="scl-hist">' + d.history.map((it) => scCard(it, put(it)).replace('data-k="', 'data-q="')).join("") + "</div>"
        : '<div class="empty-box">geçmiş boş</div>';
    } else {
      const arr = d[scLibTab] || [];
      html = arr.length ? '<div class="scl-head"><h3>' + SCLIB_TABS[scLibTab] + '</h3><span class="muted mono">' + arr.length + "</span></div>" + grid(arr, scLibTab === "likes")
        : '<div class="empty-box">burada bir şey yok</div>';
    }
    body.innerHTML = html;
    loadWaves(body);
  }

  function loadScLib() {
    if (scLibBusy || !S.online) return;
    scLibBusy = true;
    call("scLibrary").then((d) => {
      scLib = d; scLibAt = Date.now();
    }).catch((e) => {
      if (!scLib) $("#sclib-body").innerHTML = '<div class="empty-box">yüklenemedi: ' + esc(e.message) + "</div>";
    }).finally(() => {
      scLibBusy = false;
      if (scLib && tab === "lib" && MODE === "sc") renderScLib();
    });
  }

  if (HAS_SC) {
    const toTab = (t) => { scLibTab = t; renderScLib(); $('[data-view="lib"] .page').scrollTo({ top: 0 }); };
    $("#sclib-tabs").addEventListener("click", (e) => {
      const b = e.target.closest("[data-t]");
      if (b) toTab(b.dataset.t);
    });
    $("#sclib-body").addEventListener("click", (e) => {
      const b = e.target.closest(".scl-all");
      if (!b) return;
      e.stopPropagation();
      toTab(b.dataset.t);
    }, true);
    bindSongList($("#sclib-body"), () => scLibItems, () => ({ kind: "sclib" }), ".scl-card, .scs-tr", "q");
  }

  // --- masaüstü arama sayfaları ---

  /** YT: üstte büyük sonuç kartı + şarkıları, altında diğer sonuçlar. SC: kişi kartı + dalga formlu parça kartları. */
  function renderSearchDesk(el) {
    const byId = new Map(lib.map((x) => [x.id, x]));
    const withLib = (r) => { const k = byId.get(r.id); return k ? Object.assign({}, r, { dl: k.dl, liked: k.liked }) : r; };
    const total = MODE === "sc" && sAll ? sAll.total : 0;
    $("#s-sec").innerHTML = sLastQ ? "<b>&gt;</b> “" + esc(sLastQ) + "” · " + (total ? fmtK(total) + " sonuç" : sResults.length + " sonuç") : "";

    if (DESKTOP && MODE === "yt" && sAll?.correction && sAll.correction !== sLastQ) {
      const corrected = sAll.correction;
      const button = document.createElement("button");
      button.className = "btn btn-ghost";
      button.textContent = "Bunu mu demek istediniz? " + corrected;
      button.onclick = () => submitQuery(corrected);
      $("#s-sec").append(button);
    }
    if (!sResults.length) { el.innerHTML = sLastQ ? '<div class="empty-box">sonuç yok</div>' : ""; return; }
    let html = "";
    if (MODE === "sc") {
      html = sResults.map((r, k) => {
        if (r.kind === "artist") {
          return '<div class="scs-user" data-k="' + k + '"><div class="art round">' + (r.thumb ? '<img loading="lazy" src="' + esc(r.thumb) + '" onerror="this.remove()" alt="">' : "") + "</div>" +
            '<div class="t"><div class="nm">' + esc(r.title) + (r.verified ? ' <span class="vf">✓</span>' : "") + "</div>" +
            '<div class="ar mono">♟ ' + fmtK(r.subs) + " takipçi" + (r.tracks ? " · " + fmtK(r.tracks) + " parça" : "") + (r.city ? " · " + esc(r.city) : "") + "</div></div>" +
            '<span class="btn">PROFİL →</span></div>';
        }
        if (r.kind === "list") {
          return '<div class="row pl-row scs-list" data-k="' + k + '">' + artHtml(r, true) +
            '<div class="t"><div class="nm">' + esc(r.title) + '</div><div class="ar">' + (r.album ? "albüm · " : "liste · ") + esc(r.artist || "") +
            (r.count > 0 ? " · " + r.count + " parça" : "") + (r.likes ? " · ♥ " + fmtK(r.likes) : "") + "</div></div>" +
            '<span class="more">→</span></div>';
        }
        return scCard(withLib(r), k);
      }).join("");
      el.innerHTML = '<div class="scs">' + html + "</div>";
      loadWaves(el);
      return;
    }
    // YouTube Music
    const top = sAll && sAll.top;
    let k0 = 0;
    if (top) {
      const round = top.kind === "artist";
      const songs = top.songs || [];
      html += '<div class="yts-top"><div class="yts-card" data-top="1">' +
        '<div class="art' + (round ? " round" : "") + '">' + (top.thumb ? '<img src="' + esc(top.thumb) + '" onerror="this.remove()" alt="">' : "") + "</div>" +
        '<div class="t"><div class="nm">' + heartPrefix(top.song) + esc(top.title) + '</div><div class="ar">' + esc(top.sub || "") + "</div>" +
        '<div class="yts-btns">' + (top.shuffle ? '<button class="btn btn-solid" type="button" data-topact="shuffle">⤮ KARIŞTIR</button>' : "") +
        (top.radio ? '<button class="btn" type="button" data-topact="radio">◉ MIX</button>' : "") +
        (top.kind === "song" ? '<button class="btn btn-solid" type="button" data-topact="play">▶ ÇAL</button>' : "") + "</div></div></div>" +
        (songs.length ? '<div class="yts-songs">' + songs.map((x, i) => songRow(withLib(x), 1 + i, { remote: true, sub: x.sub })).join("") + "</div>" : "") +
        "</div>";
      k0 = 1 + songs.length;
    }
    const rest = sResults.slice(k0);
    if (rest.length) {
      html += '<h3 class="yts-h">' + (top ? "Diğer sonuçlar" : "Sonuçlar") + "</h3>" + rest.map((r, i) => {
        const k = k0 + i;
        if (r.kind === "song" || !r.kind) return songRow(withLib(r), k, { remote: true, sub: r.sub });
        return '<div class="row pl-row' + (r.kind === "artist" ? " is-artist" : "") + '" data-k="' + k + '">' + artHtml(r, true) +
          '<div class="t"><div class="nm">' + esc(r.title) + '</div><div class="ar">' + esc(r.sub || r.artist || "") + "</div></div>" +
          '<span class="more">→</span></div>';
      }).join("");
    }
    el.innerHTML = html;
  }

  /** SoundCloud parça kartı (arama sonuçları): kapak, ▶, ad, dalga formu, sayılar. */
  function scCard(r, k) {
    const cur = S.cur && S.cur.id === r.id;
    return '<div class="scs-tr' + (cur ? " is-cur" : "") + '" data-k="' + k + '" data-id="' + esc(r.id) + '">' + artHtml(r, true) +
      '<div class="scs-body"><div class="scs-top">' +
      '<button class="scs-play" type="button" data-act="play" aria-label="çal">' + ico(cur && S.playing ? "pause" : "play") + "</button>" +
      '<div class="scs-who"><div class="ar">' + esc(r.user || r.artist || "") + '</div><div class="nm">' + esc(r.title) + "</div></div>" +
      '<div class="scs-when mono">' + esc(ago(r.created)) + (r.genre ? '<span class="scs-genre">#' + esc(r.genre) + "</span>" : "") + "</div></div>" +
      '<div class="scs-wave"><canvas data-wave="' + esc(r.waveform || "") + '"></canvas>' +
      '<span class="scs-dur mono">' + fmt(r.dur) + "</span></div>" +
      '<div class="scs-acts mono"><span class="scs-pill">♥ ' + fmtK(r.likes) + '</span><span class="scs-pill">⟲ ' + fmtK(r.reposts) + "</span>" +
      '<button class="add scs-pill" type="button" data-act="add" aria-label="sıraya ekle">＋</button>' +
      '<button class="more scs-pill" type="button" data-act="more" aria-label="menü">⋯</button>' +
      '<span class="scs-stat">▶ ' + fmtK(r.plays) + " · ✉ " + fmtK(r.comments) + "</span></div></div></div>";
  }

  const waveCache = new Map();
  const waveJobs = new Map();
  let waveActive = 0;
  function pumpWaves() {
    for (const [url, job] of waveJobs) {
      if (waveActive >= 4) return;
      if (job.running) continue;
      if (![...job.targets.keys()].some(cv => cv.isConnected)) { waveJobs.delete(url); continue; }
      job.running = true;
      waveActive++;
      call("scWave", url).then(bars => {
        if (waveCache.size >= 160) waveCache.delete(waveCache.keys().next().value);
        waveCache.set(url, bars);
        for (const [cv, frac] of job.targets) if (cv.isConnected) drawMini(cv, bars, frac());
      }).catch(() => {}).finally(() => {
        waveActive--;
        waveJobs.delete(url);
        pumpWaves();
      });
    }
  }
  function drawMini(cv, bars, frac) {
    const w = cv.clientWidth, h = cv.clientHeight;
    if (!w || !h) return;
    const dpr = window.devicePixelRatio || 1;
    cv.width = Math.round(w * dpr); cv.height = Math.round(h * dpr);
    const g = cv.getContext("2d");
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    const cs = getComputedStyle(document.documentElement);
    const played = cs.getPropertyValue("--red").trim() || "#f33";
    const rest = cs.getPropertyValue("--text-3").trim() || "#888";
    const n = Math.max(40, Math.floor(w / 3));
    const base = h * 0.7;
    for (let i = 0; i < n; i++) {
      const v = bars && bars.length ? Math.max(0.05, bars[Math.floor((i / n) * bars.length)]) : 0.08;
      const x = i * (w / n);
      g.fillStyle = i / n < frac ? played : rest;
      g.fillRect(x, base - v * base, 2, v * base);
      g.globalAlpha = 0.3;
      g.fillRect(x, base + 1, 2, v * (h - base - 1));
      g.globalAlpha = 1;
    }
  }
  /** Görünen kartların dalga formlarını çek (önbellekli) ve çiz. */
  function loadWaves(root) {
    $$("canvas[data-wave]", root).forEach((cv) => {
      const url = cv.dataset.wave;
      const card = cv.closest("[data-id]");
      const frac = () => (card && S.cur && S.cur.id === card.dataset.id && S.dur ? S.pos / S.dur : 0);
      if (!url) { drawMini(cv, null, frac()); return; }
      if (waveCache.has(url)) { drawMini(cv, waveCache.get(url), frac()); return; }
      drawMini(cv, null, 0);
      if (DESKTOP) {
        if (!waveJobs.has(url)) waveJobs.set(url, { targets: new Map() });
        waveJobs.get(url).targets.set(cv, frac);
        pumpWaves();
        return;
      }
      call("scWave", url).then((w) => { waveCache.set(url, w); if (cv.isConnected) drawMini(cv, w, frac()); }).catch(() => {});
    });
  }
  /** Çalan parçanın kartını güncel tut (konum + ▶/❚❚). */
  function tickSearchCards() {
    if (!HAS_SC || MODE !== "sc") return;
    $$(".view.is-active .scs-tr, #sheet:not([hidden]) .scs-tr").forEach((c) => {
      const lc = c.classList.contains("scp");
      const cur = lc ? !!(S.cur && (c._tracks || []).some((x) => x.id === S.cur.id)) : S.cur && S.cur.id === c.dataset.id;
      if (lc) $$(".scp-tr", c).forEach((r) => r.classList.toggle("is-cur", !!(S.cur && (c._tracks[r.dataset.i] || {}).id === S.cur.id)));
      c.classList.toggle("is-cur", !!cur);
      const b = $(".scs-play", c);
      if (b) setIco(b, cur && S.playing ? "pause" : "play");
      if (cur || c._wasCur) {
        const cv = $("canvas", c);
        if (cv) drawMini(cv, waveCache.get(cv.dataset.wave), cur && S.dur ? S.pos / S.dur : 0);
      }
      c._wasCur = !!cur;
    });
  }

  // YT üst sonuç kartı: karta dokun → aç; KARIŞTIR / MIX → çal.
  $("#s-list").addEventListener("click", (e) => {
    const card = e.target.closest(".yts-card");
    if (!card || !sAll || !sAll.top) return;
    e.stopPropagation();
    const top = sAll.top;
    const act = e.target.closest("[data-topact]")?.dataset.topact;
    if (act === "shuffle" || act === "radio") {
      const pl = act === "shuffle" ? top.shuffle : top.radio;
      toast(act === "shuffle" ? "⤮ karıştırılıyor…" : "◉ mix hazırlanıyor…");
      call("openYt", pl).then((d) => { if (d.songs && d.songs.length) enqueue(d.songs, act === "shuffle" ? "shuffle" : "replace"); else toast("boş", true); })
        .catch((er) => toast("açılamadı: " + er.message, true));
      return;
    }
    if (top.kind === "artist") openArtist(top.id, top.title, top.thumb);
    else if (top.kind === "list") openYtList(top.list, top.title, top.thumb);
    else if (top.kind === "song" && top.song) enqueue([top.song], "now");
  }, true);

  // --- masaüstü YT sanatçı sayfası: geniş kapak, en çok dinlenenler tablosu, raflar ---
  function paintSubscription(page) {
    if (page !== sh) return;
    const button = $("#sheet-hero [data-hero=subscription]");
    if (!button) return;
    const status = acct.loggedIn && page.subscription?.revision === arev ? page.subscription : null;
    const count = status?.subs || page.subs;
    const pending = page.subRequest != null;
    const label = pending ? "Kontrol ediliyor…" : !acct.loggedIn ? "Abone ol" :
      !status ? "Aboneliği kontrol et" : status.subscribed ? "Abone olundu" : "Abone ol";
    button.disabled = pending;
    button.classList.toggle("is-subscribed", !!status?.subscribed);
    button.textContent = label + (count && !pending ? " " + count : "");
    button.title = !acct.loggedIn ? "YouTube Music hesabına giriş yap" :
      status?.subscribed ? "Abonelikten çık" : label;
    button.setAttribute("aria-label", button.title);
  }

  async function syncSubscription(page, desired) {
    if (!DESKTOP || !page?.shelves || page.sca || page !== sh) return;
    const revision = arev;
    if (!acct.loggedIn) {
      page.subscription = page.subRequest = null;
      paintSubscription(page);
      return;
    }
    if (page.subRequest?.revision === revision) return;
    const writing = typeof desired === "boolean";
    const args = [page.artistId, revision];
    if (writing) {
      if (page.subscription?.revision !== revision) return;
      args.push(page.subscription.channel, desired);
    }
    const request = page.subRequest = { revision };
    paintSubscription(page);
    try {
      const state = await call("ytSubscription", ...args);
      if (page.subRequest !== request || revision !== arev || !acct.loggedIn) return;
      if (state?.revision !== revision || typeof state.subscribed !== "boolean" || !state.channel ||
          (writing && (state.channel !== args[2] || state.subscribed !== desired))) {
        throw new Error("Abonelik doğrulanamadı.");
      }
      if (writing || (page.subscription && page.subscription.subscribed !== state.subscribed)) refreshCollection("artists");
      page.subscription = state;
      page.subs = state.subs || page.subs;
      if (writing && page === sh) toast(desired ? "Abone olundu" : "Abonelikten çıkıldı");
    } catch (error) {
      if (page.subRequest !== request || revision !== arev) return;
      page.subscription = null;
      if (page === sh && (writing || desired === null)) toast(error.message, true);
    } finally {
      if (page.subRequest === request) {
        page.subRequest = null;
        paintSubscription(page);
      }
    }
  }

  function toggleSubscription(page) {
    if (!page || page.subRequest) return;
    if (!acct.loggedIn) { openSettings(); openSub("acct"); return; }
    if (!S.online) { toast("İnternet bağlantısı yok", true); return; }
    const state = page.subscription;
    if (!state || state.revision !== arev) return syncSubscription(page, null);
    if (!state.subscribed) return syncSubscription(page, true);
    confirmDo(page.name + " aboneliğinden YouTube Music hesabında çıkılsın mı?", () => {
      if (page === sh && page.subscription?.revision === state.revision &&
          page.subscription.channel === state.channel && page.subscription.subscribed) {
        syncSubscription(page, false);
      }
    }, "Abonelikten çık");
  }

  if (DESKTOP) window.addEventListener("focus", () => {
    if (!document.hidden && S.online && sh?.shelves) syncSubscription(sh);
  });

  function renderArtistDesk() {
    const hero = $("#sheet-hero");
    const songs = sh.songs || [];
    const img = sh.banner || sh.thumb;
    const likes = collection("likes");
    const likedButton = acct.loggedIn ? '<button type="button" data-hero="artist-likes"' +
      (likes.busy ? " disabled" : "") + '>♥ ' + (likes.error ? "Beğenileri tekrar yükle" :
        likes.busy ? "Beğeniler yükleniyor…" : "Beğendiğim parçalar · " + accountSongs(sh.artistId, songs).length) + '</button>' : "";
    hero.className = "sheet-hero art-hero";
    hero.innerHTML = '<div class="art-info"><h1>' + esc(sh.name || "") + "</h1>" +
      (sh.monthly ? '<div class="art-sub">' + esc(sh.monthly) + "</div>" : "") +
      '<div class="art-btns">' + (sh.shuffle || songs.length ? '<button type="button" data-hero="shuffle">' + ico("shuffle") + 'Karıştır</button>' : "") +
      (sh.radio ? '<button type="button" data-hero="radio">' + ico("mix") + 'Mix</button>' : "") +
      '<button type="button" class="art-subs" data-hero="subscription" aria-live="polite"></button>' + likedButton +
      (songs.length ? '<button class="art-menu" type="button" data-hero="artist-menu" aria-label="Şarkı seçenekleri">' + ico("more") + '</button>' : "") + "</div></div>";
    paintSubscription(sh);
    if (img) {
      const photo = new Image();
      const fallback = sh.thumb;
      photo.className = "art-bg";
      photo.alt = "";
      photo.onerror = () => {
        if (fallback && img !== fallback && photo.getAttribute("src") !== fallback) photo.src = fallback;
        else photo.remove();
      };
      photo.src = img;
      hero.prepend(photo);
    }
    $("#sheet-sec").innerHTML = "";
    $("#sheet-bar").hidden = true;
    const el = $("#sheet-list");
    let html = "";
    if (songs.length) {
      html += '<section class="art-sec"><div class="art-h"><h2>' + esc(sh.songsTitle || "En çok dinlenen şarkılar") + "</h2>" +
        "</div>" +
        '<div class="art-table">' + songs.map((x, k) =>
          '<div class="row art-tr" data-k="' + k + '">' + artHtml(x, !x.dl) +
          '<div class="nm">' + (likedNow(x) ? "♥ " : "") + esc(x.title) + '</div><div class="c mono">' + esc(x.artist || "") + '</div><div class="c mono">' + esc(x.views || "") +
          '</div><div class="c mono">' + esc(x.album || "") + "</div>" +
          '<button class="add" type="button" data-act="add" aria-label="sıraya ekle">＋</button>' +
          '<button class="more" type="button" data-act="more" aria-label="menü">⋯</button></div>').join("") + "</div>" +
        (sh.allId ? '<button class="hs-more" type="button" data-hero-all="1">Tümünü göster</button>' : "") + "</section>";
    }
    let k = songs.length;
    (sh.shelves || []).forEach((sec) => {
      const cells = sec.items.map((it) => {
        const kk = k++;
        if (it.kind === "artist" && hiddenArtists.has(artistKey(it.title))) return "";
        return '<button type="button" class="card' + (it.kind !== "song" ? " is-list" : "") + (it.kind === "artist" ? " is-artist" : "") +
          '" data-k="' + kk + '">' + itemArt(it) + '<div class="nm">' + heartPrefix(it) + esc(it.title) + '</div><div class="ar">' + esc(it.sub || it.artist || "") + "</div></button>";
      }).join("");
      if (!cells) return;
      html += '<section class="hs art-shelf"><div class="hs-head"><div class="tt"><h2>' + esc(sec.title) + "</h2></div>" +
        '<div class="hs-nav"><button type="button" class="hs-more">Diğer</button><button type="button" class="hs-arrow hs-prev" aria-label="Önceki" data-dir="-1">‹</button>' +
        '<button type="button" class="hs-arrow" aria-label="Sonraki" data-dir="1">›</button></div></div>' +
        '<div class="hscroll hs-cards' + (sec.wide ? " is-wide" : "") + '">' + cells + "</div></section>";
    });
    el.innerHTML = html || '<div class="empty-box">şarkı bulunamadı</div>';
  }

  // --- SoundCloud albüm / liste kartı (profildeki gibi: dalga formu + numaralı parçalar) ---

  const listCards = new Map();
  function scListCard(r, k) {
    return '<div class="scs-tr scp" data-k="' + k + '" data-lid="' + esc(r.url || r.list) + '">' + artHtml(r, true) +
      '<div class="scs-body"><div class="scs-top">' +
      '<button class="scs-play" type="button" data-scp="play" aria-label="çal">' + ico("play") + "</button>" +
      '<div class="scs-who"><div class="ar">' + esc(r.artist || "") + '</div><div class="nm">' + esc(r.title) +
      ' <span class="scp-kind">' + (r.album ? "Albüm" : "Liste") + '<i class="scp-year"></i></span></div></div>' +
      '<div class="scs-when mono scp-when"></div></div>' +
      '<div class="scs-wave"><canvas></canvas><span class="scs-dur mono"></span></div>' +
      '<div class="scp-list"><div class="muted mono scp-wait">parçalar yükleniyor…</div></div>' +
      '<div class="scs-acts mono"><span class="scs-pill">♥ ' + fmtK(r.likes) + '</span><span class="scs-pill scp-rep">⟲ –</span>' +
      '<button class="scs-pill" type="button" data-scp="add" aria-label="hepsini sıraya ekle">＋</button>' +
      '<span class="scs-stat">' + (r.count ? r.count + " parça" : "") + "</span></div></div></div>";
  }
  function fillListCard(card, d) {
    const tr = d.tracks || [];
    card._tracks = tr;
    $(".scp-year", card).textContent = d.year ? " · " + d.year : "";
    $(".scp-when", card).innerHTML = esc(ago(d.created)) + (d.genre ? '<span class="scs-genre">#' + esc(d.genre) + "</span>" : "");
    $(".scp-rep", card).textContent = "⟲ " + fmtK(d.reposts);
    const first = tr[0];
    const cv = $(".scs-wave canvas", card);
    if (first) { card.dataset.id = first.id; cv.dataset.wave = first.waveform || ""; $(".scs-dur", card).textContent = fmt(first.dur); }
    const open = card.classList.contains("is-open");
    const cur = S.cur && S.cur.id;
    $(".scp-list", card).innerHTML = tr.length ? '<div class="scp-rows">' + tr.map((x, i) =>
      '<div class="scp-tr' + (x.id === cur ? " is-cur" : "") + '" data-scp="track" data-i="' + i + '"><div class="art">' +
      (x.thumb ? '<img loading="lazy" src="' + esc(x.thumb) + '" onerror="this.remove()" alt="">' : "") + "</div>" +
      '<span class="scp-n mono">' + (i + 1) + ' ·</span><span class="scp-t">' + esc(x.title) + "</span>" +
      '<span class="scp-pl mono">▶ ' + fmtK(x.plays) + "</span></div>").join("") + "</div>" +
      (tr.length > 5 ? '<button type="button" class="scp-more" data-scp="toggle">' + (open ? "Daha az göster" : tr.length + " parçayı gör") + "</button>" : "")
      : '<div class="muted mono scp-wait">parça yok</div>';
    loadWaves(card);
  }
  /** Görünen liste kartlarının parçalarını getir (önbellekli). */
  function loadListCards(root) {
    $$(".scp", root).forEach((card) => {
      const id = card.dataset.lid;
      if (listCards.has(id)) { fillListCard(card, listCards.get(id)); return; }
      call("scListCard", id).then((d) => {
        listCards.set(id, d);
        $$('.scp[data-lid="' + CSS.escape(id) + '"]').forEach((c) => fillListCard(c, d));
      }).catch(() => { const w = $(".scp-wait", card); if (w) w.textContent = "parçalar alınamadı"; });
    });
  }
  if (HAS_SC) {
    // Kart içi: ▶ hepsini çal, parçaya dokun → listeyi oradan çal, ＋ sıraya, aç/kapa.
    document.addEventListener("click", (e) => {
      const b = e.target.closest("[data-scp]");
      if (!b) return;
      const card = b.closest(".scp");
      if (!card) return;
      e.stopPropagation();
      const tr = card._tracks || [];
      const act = b.dataset.scp;
      if (act === "toggle") { card.classList.toggle("is-open"); b.textContent = card.classList.contains("is-open") ? "Daha az göster" : tr.length + " parçayı gör"; return; }
      if (!tr.length) { toast("parçalar yükleniyor…"); return; }
      if (act === "play") { if (card.classList.contains("is-cur")) { FM.toggle(); setTimeout(poll, 100); } else enqueue(tr, "replace", 0); }
      else if (act === "add") enqueue(tr, "end");
      else if (act === "track") enqueue(tr, "replace", Number(b.dataset.i));
    }, true);
  }

  // --- masaüstü SoundCloud sanatçı sayfası (soundcloud.com/<kişi> gibi) ---

  const SCA_TABS = [["all", "Hepsi"], ["popular", "Popüler parçalar"], ["recent", "Parçalar"], ["albums", "Albümler"], ["playlists", "Listeler"], ["reposts", "Repostlar"]];

  function renderScArtistDesk() {
    const a = sh.sca;
    const hero = $("#sheet-hero");
    hero.className = "sheet-hero sca-hero" + (a.banner ? " has-banner" : "");
    hero.innerHTML = '<div class="sca-bg"' + (a.banner ? ' style="background-image:url(&quot;' + esc(a.banner) + '&quot;)"' : "") + "></div>" +
      '<div class="sca-who"><div class="art round sca-av">' + (a.avatar ? '<img src="' + esc(a.avatar) + '" onerror="this.remove()" alt="">' : "") + "</div>" +
      '<div class="sca-names"><h1><span>' + esc(a.name) + "</span>" + (a.verified ? '<i class="sca-vf" title="doğrulanmış">✓</i>' : "") + "</h1>" +
      (a.full && a.full !== a.name ? '<div class="sca-sub">' + esc(a.full) + "</div>" : "") +
      (a.city ? '<div class="sca-sub">' + esc(a.city) + "</div>" : "") +
      (a.pro ? '<div class="sca-pro mono">ARTIST PRO</div>' : "") + "</div></div>";
    $("#sheet-sec").innerHTML = "";
    $("#sheet-bar").hidden = true;

    const items = [];
    const put = (it) => items.push(it) - 1;
    const cards = (arr, n) => (n ? arr.slice(0, n) : arr).map((it) => (it.kind === "song" ? scCard(it, put(it)) : scListCard(it, put(it)))).join("");
    const grid = (arr, n) => '<div class="scl-grid">' + (n ? arr.slice(0, n) : arr).map((it) => scTile(it, put(it)).replace('data-q="', 'data-k="')).join("") + "</div>";
    const head = (t, key, more) => '<div class="sca-h"><h2>' + t + "</h2>" + (more ? '<button type="button" class="sca-more" data-sca-tab="' + key + '">Hepsini gör</button>' : "") + "</div>";
    const t = sh.scaTab || "all";
    let main = "";
    if (t === "all") {
      if (a.recent.length) main += head("Son paylaşılanlar", "recent", a.recent.length > 3) + cards(a.recent, 3);
      if (a.popular.length) main += head("Popüler parçalar", "popular", a.popular.length > 3) + cards(a.popular, 3);
      if (a.albums.length) main += head("Albümler", "albums", a.albums.length > 2) + cards(a.albums, 2);
      if (a.playlists.length) main += head("Listeler", "playlists", a.playlists.length > 2) + cards(a.playlists, 2);
      if (a.reposts.length) main += head("Repostlar", "reposts", a.reposts.length > 3) + cards(a.reposts, 3);
    } else if (a[t].length) main = cards(a[t]);
    if (!main) main = '<div class="empty-box">burada bir şey yok</div>';
    if (t !== "all" && a.next && a.next[t]) main += '<div class="sca-loading mono muted">' + (sh.scaBusy ? "yükleniyor…" : "↓ kaydırdıkça devamı gelir") + "</div>";

    // Sağ sütun: sayılar, benzer sanatçılar (üçer üçer, YENİLE ile sıradakiler), takipçiler.
    const rel = (a.related || []).filter(u => !hiddenArtists.has(artistKey(u.title)));
    const off = rel.length ? (sh.scaRel || 0) % rel.length : 0;
    const relShown = rel.slice(off, off + 3).concat(off + 3 > rel.length ? rel.slice(0, Math.max(0, Math.min(3, rel.length) - (rel.length - off))) : []);
    const side = '<aside class="sca-side">' +
      '<div class="sca-stats"><div><span>Takipçi</span><b>' + fmtK(a.followers) + '</b></div><div><span>Takip</span><b>' + fmtK(a.followings) +
      '</b></div><div><span>Parça</span><b>' + fmtK(a.tracks) + "</b></div></div>" +
      (a.desc ? '<p class="sca-desc">' + esc(a.desc) + "</p>" : "") +
      (relShown.length ? '<div class="sca-sh mono"><span>♟ BENZER SANATÇILAR</span>' +
        (rel.length > 3 ? '<button type="button" class="sca-refresh" data-sca="refresh">↻ Yenile</button>' : "") + "</div>" +
        relShown.map((u) => {
          const k = put(u);
          const on = (sh.scaFollow || {})[u.artist];
          return '<div class="sca-rel" data-k="' + k + '"><div class="art round">' + (u.thumb ? '<img loading="lazy" src="' + esc(u.thumb) + '" onerror="this.remove()" alt="">' : "") + "</div>" +
            '<div class="t"><div class="nm">' + esc(u.title) + (u.verified ? ' <i class="sca-vf">✓</i>' : "") + "</div>" +
            '<div class="ar mono">♟ ' + fmtK(u.subs) + " · ♫ " + fmtK(u.tracks) + "</div></div>" +
            '<button type="button" class="sca-fbtn' + (on ? " is-on" : "") + '" data-sca="follow" data-id="' + esc(u.artist) + '">' + (on ? "Takiptesin" : "Takip et") + "</button></div>";
        }).join("") : "") +
      (a.fans.length ? '<div class="sca-sh mono"><span>♟ ' + fmtK(a.followers) + " TAKİPÇİ</span></div>" +
        '<div class="sca-fans">' + a.fans.map((u) => '<div class="art round" data-k="' + put(u) + '" title="' + esc(u.title) + '">' +
          (u.thumb ? '<img loading="lazy" src="' + esc(u.thumb) + '" onerror="this.remove()" alt="">' : "") + "</div>").join("") + "</div>" : "") +
      "</aside>";

    const me = a.following;
    const bar = '<div class="sca-bar"><nav class="sca-tabs">' + SCA_TABS.map(([k, n]) => '<button type="button" data-sca-tab="' + k + '"' + (k === t ? ' aria-selected="true"' : "") + ">" + n + "</button>").join("") + "</nav>" +
      '<div class="sca-acts"><button type="button" class="btn" data-sca="station">◉ İstasyon</button>' +
      '<button type="button" class="btn' + (me ? "" : " btn-solid") + '" data-sca="follow" data-id="' + esc(a.id) + '">' + (me ? "♟ Takiptesin" : "♟ Takip et") + "</button>" +
      '<button type="button" class="btn" data-sca="share">⤴ Paylaş</button></div></div>';

    sh.lists = items;
    $("#sheet-list").innerHTML = bar + '<div class="sca-grid"><div class="sca-main">' + main + "</div>" + side + "</div>";
    loadWaves($("#sheet-list"));
    loadListCards($("#sheet-list"));
  }

  /** Sanatçı sayfası: sekmenin sonuna yaklaşınca sonraki sayfayı getir. */
  function scaMore() {
    if (!sh || !sh.sca || sh.scaBusy) return;
    const a = sh.sca, t = sh.scaTab;
    const url = t !== "all" && a.next && a.next[t];
    if (!url) return;
    const cur = sh;
    cur.scaBusy = true;
    call("scMore", url).then((d) => {
      const seen = new Set(a[t].map((x) => x.id || x.url));
      a[t] = a[t].concat((d.items || []).filter((x) => !seen.has(x.id || x.url)));
      a.next[t] = d.next || null;
    }).catch((e) => { a.next[t] = null; toast("devamı alınamadı: " + e.message, true); })
      .finally(() => { cur.scaBusy = false; if (sh === cur && cur.scaTab === t) { renderSheet(); setTimeout(scaCheck, 50); } });
  }
  function scaCheck() {
    const b = $("#sheet-body");
    if (sh && sh.sca && b.scrollTop + b.clientHeight > b.scrollHeight - 900) scaMore();
  }

  if (HAS_SC) {
    $("#sheet-body").addEventListener("scroll", scaCheck, { passive: true });
    // Sekmeler, takip, paylaş, istasyon: satır tıklamasından önce yakala.
    $("#sheet-list").addEventListener("click", (e) => {
      if (!sh || !sh.sca) return;
      const tb = e.target.closest("[data-sca-tab]");
      const b = e.target.closest("[data-sca]");
      if (!tb && !b) return;
      e.stopPropagation();
      if (tb) { sh.scaTab = tb.dataset.scaTab; renderSheet(); $("#sheet-body").scrollTo({ top: 0 }); setTimeout(scaCheck, 50); return; }
      const a = sh.sca;
      const act = b.dataset.sca;
      if (act === "refresh") { sh.scaRel = (sh.scaRel || 0) + 3; renderSheet(); }
      else if (act === "share") {
        (navigator.clipboard && a.url ? navigator.clipboard.writeText(a.url) : Promise.reject(new Error("bağlantı yok")))
          .then(() => toast("⤴ bağlantı kopyalandı")).catch((er) => toast("kopyalanamadı: " + er.message, true));
      } else if (act === "station") {
        const pool = [].concat(a.popular, a.recent).filter((x, i, arr) => x.kind === "song" && arr.findIndex((y) => y.id === x.id) === i);
        if (pool.length) { enqueue(pool, "shuffle"); toast("◉ " + a.name + " istasyonu"); } else toast("parça yok", true);
      } else if (act === "follow") {
        const id = b.dataset.id;
        const self = id === a.id;
        const now = self ? !!a.following : !!(sh.scaFollow || {})[id];
        const cur = sh;
        call("scFollow", id, String(!now)).then(() => {
          if (self) a.following = !now; else (cur.scaFollow = cur.scaFollow || {})[id] = !now;
          toast(!now ? "♟ takip edildi" : "takip bırakıldı");
          if (sh === cur) renderSheet();
        }).catch((er) => toast("olmadı: " + er.message, true));
      }
    }, true);
  }

  /** Akış (SoundCloud): takip ettiklerinin paylaşımları. */
  let feedItems = [];
  let feedAt = 0;
  function renderFeed(force) {
    if (!HAS_SC) return;
    const el = $("#feed");
    if (!sc.loggedIn) {
      el.innerHTML = '<div class="panel"><div class="panel-head"><h2>AKIŞ</h2></div><p class="mono muted">Akış için SoundCloud hesabınla giriş yap.</p>' +
        '<button class="btn btn-solid" type="button" id="feed-login">GİRİŞ YAP</button></div>';
      $("#feed-login").addEventListener("click", () => { openSettings(); openSub("acct"); });
      return;
    }
    const draw = () => {
      el.innerHTML = feedItems.length ? feedItems.map((x, k) =>
        '<div class="feed-it">' +
        '<div class="feed-by"><b>' + esc(x.by || x.artist) + "</b> " + (x.repost ? "repostladı" : "parça paylaştı") + "</div>" +
        scCard(x, k) + "</div>").join("")
        : '<div class="empty-box">akış boş</div>';
      loadWaves(el);
    };
    if (!force && feedItems.length && Date.now() - feedAt < 5 * 60e3) { draw(); return; }
    spinner($("#feed-spin"), true);
    call("scFeed").then((d) => { feedItems = d || []; feedAt = Date.now(); draw(); })
      .catch((e) => { el.innerHTML = '<div class="empty-box">akış alınamadı: ' + esc(e.message) + "</div>"; })
      .finally(() => spinner($("#feed-spin"), false));
  }

  // --- alt çalar çubuğu ---
  let volDrag = false, pbSeekDrag = false;
  function renderBar(c, playing) {
    setIco($("#pb-play-ico") || $("#pb-play"), playing ? "pause" : "play");
    $("#pb-time").textContent = fmt((S.pos || 0) / 1000) + " / " + fmt((S.dur || 0) / 1000);
    if (!pbSeekDrag) {
      $("#pb-seek").value = S.dur ? Math.round((S.pos / S.dur) * PB_MAX) : 0;
      $("#pb-seek").style.setProperty("--p", ($("#pb-seek").value / PB_MAX * 100) + "%");
    }
    const liked = likedNow(c);
    $("#pb-like").setAttribute("aria-pressed", String(liked));
    setIco($("#pb-like"), liked ? "heartOn" : "heart");
    setIco($("#np-fav"), liked ? "heartOn" : "heart");
    $("#np-fav").classList.toggle("is-on", liked);
    $("#pb-like").classList.toggle("is-on", liked);
    $("#pb-rep").setAttribute("aria-pressed", String(!!S.repeat));
    setIco($("#pb-rep"), S.repeat === 1 ? "repeat1" : "repeat");
    if (!volDrag && typeof S.volume === "number") {
      $("#pb-vol").value = S.volume;
      $("#pb-vol").style.setProperty("--p", ((S.volume / 130) * 100).toFixed(1) + "%");
      setIco($("#pb-mute"), S.volume === 0 ? "mute" : "vol");
    }
    if (playerOpen && MODE === "sc") scTick();
    tickSearchCards();
  }

  /** Çalan şarkının gerçek beğeni durumu: kitaplık + SoundCloud yanıtı. */
  function likedNow(c) {
    if (!c) return false;
    if (DESKTOP && acct.loggedIn && c.id?.startsWith("yt:")) return collection("likes").ids.has(c.id);
    if (c.sc && scPage.data && scPage.data.id === c.id) return !!scPage.data.liked;
    const known = lib.find((x) => x.id === c.id);
    return !!(known ? known.liked : c.liked);
  }

  function toggleLike(c) {
    if (!c) return;
    if (DESKTOP && acct.loggedIn && c.id?.startsWith("yt:")) return rateAccountSong(c);
    if (c.sc && sc.loggedIn) {
      const want = !likedNow(c);
      call("scLike", c.id, want).then(() => {
        if (scPage.data && scPage.data.id === c.id) { scPage.data.liked = want; scPage.data.likes += want ? 1 : -1; renderScPage(); }
        const k = lib.find((x) => x.id === c.id);
        if (k) k.liked = want; else if (want) lib.unshift(Object.assign({}, c, { liked: true }));
        if (S.cur && S.cur.id === c.id) S.cur.liked = want;
        renderNow();
        if (playerOpen) renderMini();
        toast(want ? "♥ SoundCloud'da beğenildi" : "beğeni kaldırıldı");
      }).catch((e) => toast(e.message, true));
      return;
    }
    // Beğeni kitaplıktaki kayda yazılır; akıştan gelen şarkı önce kaydedilmeli,
    // yoksa çekirdek beğeniyi sessizce atıyordu.
    const want = !likedNow(c);
    const song = Object.assign({}, c, { liked: want });
    mobLikeOv.set(c.id, want);
    FM.remember(JSON.stringify([song]));
    FM.like(c.id, want);
    // İyimser güncelleme: kalp ağ beklemeden dolsun/boşalsın.
    const known = lib.find((x) => x.id === c.id);
    if (known) known.liked = want; else lib.unshift(song);
    if (S.cur && S.cur.id === c.id) S.cur.liked = want;
    renderNow();
    if (playerOpen) renderMini();
    toast(want ? "♥ Beğenilenler'e eklendi" : "beğeni kaldırıldı");
    setTimeout(poll, 120);
  }

  // --- SoundCloud parça sayfası ---
  const scPage = { id: null, data: null, wave: null, comments: [], busy: false };
  function scActive() { return HAS_SC && playerView === "page" && S.cur && S.cur.sc; }

  function loadScPage(id) {
    if (scPage.id === id) return;
    scPage.id = id; scPage.data = null; scPage.wave = null; scPage.comments = [];
    renderScPage();
    spinner($("#sc-cspin"), true);
    call("scTrack", id).then((d) => {
      if (scPage.id !== id) return;
      scPage.data = d; renderScPage();
      if (d.waveform) call("scWave", d.waveform).then((w) => { if (scPage.id === id) { scPage.wave = w; drawWave(); } }).catch(() => {});
      return call("scComments", id).then((c) => { if (scPage.id === id) { scPage.comments = c || []; renderComments(); } });
    }).catch((e) => {
      if (scPage.id === id) toast("parça bilgisi alınamadı: " + e.message, true);
    }).finally(() => { if (scPage.id === id) spinner($("#sc-cspin"), false); });
  }

  function renderScPage() {
    const on = scActive();
    $("#player").classList.toggle("is-sc", !!on);
    ["#sc-hero", "#sc-comments", "#sc-side"].forEach((q) => { $(q).hidden = !on; });
    if (!on) return;
    const c = S.cur, d = scPage.data;
    $("#sc-title").textContent = (d && d.title) || c.title;
    $("#sc-artist").textContent = (d && d.user.name) || c.artist || "—";
    $("#sc-tsub").textContent = d ? [d.genre && "#" + d.genre, ago(d.created)].filter(Boolean).map((x) => " · " + x).join("") : "";
    const art = (d && d.thumb) || c.thumb || "";
    const a = $("#sc-art");
    if (a.dataset.src !== art) { a.dataset.src = art; a.innerHTML = !DESKTOP && art
      ? '<img loading="lazy" decoding="async" data-cover="' + esc(art) + '" alt="" onerror="window.__fmImgErr(this)">'
      : art ? '<img src="' + esc(art) + '" alt="" onerror="this.remove()">' : ""; }
    $("#sc-likes").textContent = d ? fmtK(d.likes) : "—";
    $("#sc-like").classList.toggle("is-on", !!(d && d.liked));
    $("#sc-like").firstChild.textContent = d && d.liked ? "♥ " : "♡ ";
    const me = $("#sc-me");
    const mp = (d && d.me && d.me.photo) || sc.photo || "";
    if (me.dataset.src !== mp) { me.dataset.src = mp; me.innerHTML = mp ? '<img src="' + esc(mp) + '" alt="">' : ""; }
    $("#sc-cform").hidden = !(d && d.loggedIn && d.commentable);
    if (d) {
      $("#sc-uname").textContent = d.user.name;
      $("#sc-usub").textContent = fmtK(d.user.followers) + " takipçi · " + fmtK(d.user.tracks) + " parça" + (d.user.city ? " · " + d.user.city : "");
      const av = $("#sc-uav");
      if (av.dataset.src !== d.user.avatar) { av.dataset.src = d.user.avatar; av.innerHTML = d.user.avatar ? '<img src="' + esc(d.user.avatar) + '" alt="">' : ""; }
      $("#sc-plays").textContent = fmtK(d.plays);
      $("#sc-likes2").textContent = fmtK(d.likes);
      $("#sc-reposts").textContent = fmtK(d.reposts);
      $("#sc-desc").hidden = !d.desc;
      $("#sc-desc").textContent = d.desc || "";
    }
    renderComments();
    drawWave();
    scTick();
  }

  function renderComments() {
    const list = scPage.comments || [];
    const d = scPage.data;
    $("#sc-ccount").textContent = (d ? fmtK(Math.max(d.comments, list.length)) : list.length) + " YORUM";
    const comments = $("#sc-clist");
    if (DESKTOP && comments._source === list && comments._count === list.length && comments._duration === (d?.dur || S.dur)) return;
    if (DESKTOP) {
      comments._source = list;
      comments._count = list.length;
      comments._duration = d?.dur || S.dur;
    }
    comments.innerHTML = list.length ? list.map((c, i) =>
      '<div class="sc-c"><span class="art sc-cav">' + (c.avatar ? '<img loading="lazy" src="' + esc(c.avatar) + '" alt="">' : "") + "</span>" +
      '<div class="sc-cbody"><div class="sc-cmeta"><b>' + esc(c.user) + "</b>" +
      (c.at >= 0 ? ' · <button type="button" class="sc-at mono" data-at="' + c.at + '">' + fmt(c.at / 1000) + "</button>" : "") +
      ' · <span class="muted">' + esc(ago(c.created)) + "</span></div>" +
      '<div class="sc-ctext">' + esc(c.body) + "</div></div></div>").join("")
      : '<p class="muted mono" style="font-size:.8rem">henüz yorum yok</p>';
    // Dalga formunun altındaki yorum avatarları (zamanına göre).
    const dur = (d && d.dur) || S.dur || 1;
    const marks = list.filter((c) => c.at >= 0).slice(0, 120);
    $("#sc-cmarks").innerHTML = marks.map((c) =>
      '<span class="sc-cm" style="left:' + Math.min(99.5, (c.at / dur) * 100).toFixed(2) + '%" data-at="' + c.at + '" title="' + esc(c.user + ": " + c.body) + '">' +
      (c.avatar ? '<img loading="lazy" src="' + esc(c.avatar) + '" alt="">' : "") + "</span>").join("");
  }

  function drawWave() {
    const cv = $("#sc-canvas");
    if (!cv || $("#sc-hero").hidden) return;
    if (!DESKTOP && window.fmDrawWave) {
      window.fmDrawWave(cv, scPage.wave);
      updateWaveProgress();
      return;
    }
    const w = cv.clientWidth, h = cv.clientHeight;
    if (!w || !h) return;
    const dpr = window.devicePixelRatio || 1;
    if (cv.width !== Math.round(w * dpr) || cv.height !== Math.round(h * dpr)) { cv.width = Math.round(w * dpr); cv.height = Math.round(h * dpr); }
    const g = cv.getContext("2d");
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, w, h);
    const bars = scPage.wave || [];
    const n = bars.length || 120;
    const bw = w / n;
    const effDur = S.dur || (scPage.data && scPage.data.dur) || (S.cur && S.cur.dur ? S.cur.dur * 1000 : 0);
    const frac = effDur ? Math.min(1, (S.pos || 0) / effDur) : 0;
    const base = h * 0.68;
    const cs = getComputedStyle(document.documentElement);
    const played = cs.getPropertyValue("--wave-played").trim() || cs.getPropertyValue("--text").trim() || "#fff";
    const rest = cs.getPropertyValue("--wave-rest").trim() || cs.getPropertyValue("--text-3").trim() || "#888";
    for (let i = 0; i < n; i++) {
      const v = bars.length ? Math.max(0.04, bars[i]) : 0.06;
      const x = i * bw;
      g.fillStyle = i / n < frac ? played : rest;
      const up = v * base;
      g.fillRect(x, base - up, Math.max(1, bw - 1), up);
      g.globalAlpha = 0.35;
      g.fillRect(x, base + 1, Math.max(1, bw - 1), v * (h - base - 1));
      g.globalAlpha = 1;
    }
  }

  function updateWaveProgress() {
    const duration = S.dur || scPage.data?.dur || (S.cur?.dur || 0) * 1000;
    const clip = $("#sc-wave-fill");
    if (clip) clip.style.width = (duration ? Math.min(100, 100 * (S.pos || 0) / duration) : 0) + "%";
  }
  let bubbleAt = -1;
  function scTick() {
    if (!scActive()) { if (playerOpen && (DESKTOP || $("#player").classList.contains("is-sc"))) renderScPage(); return; }
    if (S.cur.id !== scPage.id) { loadScPage(S.cur.id); return; }
    if (document.hidden || !playerOpen) return;
    mobileTime($("#sc-pos"), fmt((S.pos || 0) / 1000));
    const duration = fmt((S.dur || (scPage.data && scPage.data.dur) || 0) / 1000);
    mobileTime($("#sc-dur"), duration);
    const icon = S.want && S.state !== 4 ? "pause" : "play";
    if (!DESKTOP || scTick.icon !== icon) { setIco($("#sc-play"), icon); scTick.icon = icon; }
    const inp = $("#sc-cin");
    if (document.activeElement !== inp) {
      const hint = fmt((S.pos || 0) / 1000) + "'da yorum yap";
      if (inp.placeholder !== hint) inp.placeholder = hint;
    }
    if (!DESKTOP) updateWaveProgress(); else drawWave();
    // Çalan saniyeye denk gelen yorum: dalganın üstünde kısa bir balon.
    const pos = S.pos || 0;
    const hit = (scPage.comments || []).find((c) => c.at >= 0 && c.at <= pos && pos - c.at < 2500);
    const bub = $("#sc-bubble");
    if (hit && hit.at !== bubbleAt) {
      bubbleAt = hit.at;
      bub.innerHTML = "<b>" + esc(hit.user) + "</b> " + esc(hit.body);
      bub.style.left = Math.min(80, (hit.at / (S.dur || (scPage.data && scPage.data.dur) || 1)) * 100) + "%";
      bub.hidden = false;
      clearTimeout(scTick.t);
      scTick.t = setTimeout(() => { bub.hidden = true; }, 3500);
    }
  }

  // Mod anahtarı (YouTube Music / SoundCloud)
  if (HAS_SC) $("#modesw").addEventListener("click", (e) => { const b = e.target.closest("[data-mode]"); if (b) setMode(b.dataset.mode); });
  else { $("#modesw").hidden = true; $("#opt-start").hidden = true; }
  if (!DESKTOP) renderModeUi();

  if (DESKTOP) {
    setupDesktopNav();
    bindContext($("#s-list"), "[data-top]", row => {
      const top = sAll?.top;
      if (top?.song) openSongMenu(top.song, { kind: "search" });
      else if (top) menu({ title: top.title, items: [{ g: "→", t: "Aç", fn: () => row.click() }] });
    });
    bindContext(document, "[data-account-likes]", row => menu({
      title: "Beğenilen müzikler", items: [{ g: "→", t: "Aç", fn: () => row.click() }]
    }));
    bindContext(document, "[data-pl]", row => openListMenu(row.dataset.pl));
    bindContext($("#queue"), ".row[data-i]", row => {
      const k = Number(row.dataset.i);
      if (queue[k]) openSongMenu(queue[k], { kind: "queue", k, rev: qrev });
    });
    bindContext($("#queue-sugg"), "[data-qk]", row => openSongMenu(qSuggEl._items[row.dataset.qk], { kind: "qsugg" }));
    bindContext($("#qs-list-side"), "[data-k]", row => openSongMenu(qs.items[row.dataset.k], { kind: "qsugg" }));
    bindContext(document, "#sheet-hero, #sheet-title, #sheet-more", () => $("#sheet-more").click());
    bindContext(document, "#mini, #np, #player-more", () => {
      if (S.cur) openSongMenu(S.cur, { kind: "now" });
    });
    window.addEventListener("resize", () => { if ($(".scrim.at-pointer")) closeMenu(); });
    // Arama kutusu üst çubukta (geniş ekranda ortada).
    $(".topbar").insertBefore($("#s-form"), $("#gear"));
    $("#s-q").setAttribute("aria-label", "Müzik ara");
    $("#s-q").setAttribute("aria-keyshortcuts", "Control+k");
    setupQuickSearch();
    hints = setupHints();
    $("#s-filter").insertAdjacentHTML("beforebegin", '<section id="explore" hidden></section>');
    $("#s-q").title = "Ara (Ctrl+K) · Hızlı arama (Ctrl+P)";
    $("#s-q").addEventListener("focus", () => { if (tab !== "search" && $("#s-q").value.trim()) go("search"); });
    // Üst çubuktan arama yapınca açık sayfayı kapatıp sonuçları göster.
    $("#s-form").addEventListener("submit", () => { closePlayer(true); closeSettings(); closeSheetAll(); if (tab !== "search") go("search"); });
    // Geri / ileri
    $("#nav-back").addEventListener("click", () => {
      if ($$(".scrim").length) { closeMenu(); return; }
      if (playerOpen) { closePlayer(); return; }
      if (settingsOpen) { $("#settings-close").click(); return; }
      if (!$("#sheet").hidden) { closeSheet(); renderSideLists(); return; }
      if (tab !== "home") go("home");
    });
    $("#nav-fwd").addEventListener("click", () => { if (fwdStack.length) { openSheet(fwdStack.pop(), true); renderSideLists(); } });
    // Fare geri/ileri tuşları
    // (Linux penceresi bu tuşları sayfaya iletmiyor; orada pencere window.fmNav'ı çağırıyor.)
    window.fmNav = (dir) => $(dir < 0 ? "#nav-back" : "#nav-fwd").click();
    window.addEventListener("mouseup", (e) => {
      if (e.button !== 3 && e.button !== 4) return;
      e.preventDefault();
      window.fmNav(e.button === 3 ? -1 : 1);
    });
    // Sol menü
    $("#side-new").addEventListener("click", () => ask("YENİ LİSTE", "", (name) => { FM.createPlaylist(name, "[]"); toast("≡ oluşturuldu: " + name); poll(); }));
    $("#side-lists").addEventListener("click", (e) => {
      if (e.target.closest("[data-account-likes]")) {
        closePlayer(true); closeSettings(); closeSheetAll();
        $("#lib-q").value = "";
        libMode = "liked"; go("lib"); return;
      }
      const b = e.target.closest("[data-pl]");
      if (!b) return;
      closePlayer(true); closeSettings();
      openPlaylist(b.dataset.pl);
      renderSideLists();
    });
    // Ana sayfa: ‹ › kaydır; "Diğer" rafın gerçek listesini yeni sayfada açar
    // (music.youtube.com home'daki "Tümünü gör" gibi; masaüstü YT home'da is-all
    // yerine gerçek liste sayfası). Liste kimliği olmayan raf eski davranışı korur.
    document.addEventListener("click", (e) => {
      const ar = e.target.closest(".hs-arrow");
      const mo = e.target.closest(".hs-more");
      if (!ar && !mo) return;
      const sec = e.target.closest(".hs");
      if (!sec) return; // Artist "show all" belongs to the sheet handler.
      const hs = $(".hscroll", sec);
      if (!hs) return;
      e.stopPropagation();
      if (mo) {
        const all = hs && hs.dataset.all;
        if (DESKTOP && MODE === "yt" && all) { openYtList(all, sec.querySelector("h2")?.textContent || "Liste", "", hs.dataset.allp || "", hs.dataset.alllists || ""); return; }
        sec.classList.toggle("is-all"); mo.textContent = sec.classList.contains("is-all") ? "Daralt" : "Diğer"; return;
      }
      hs.scrollBy({ left: Number(ar.dataset.dir) * hs.clientWidth * 0.9, behavior: "smooth" });
    }, true);
    // Alt çalar çubuğu
    $("#pb-prev").addEventListener("click", () => { FM.prev(); setTimeout(poll, 100); });
    $("#pb-play").addEventListener("click", () => { FM.toggle(); setTimeout(poll, 100); });
    $("#pb-next").addEventListener("click", () => { FM.next(); setTimeout(poll, 100); });
    $("#pb-rep").addEventListener("click", () => { FM.repeat(); setTimeout(poll, 100); });
    $("#pb-shuf").addEventListener("click", toggleShuffle);
    $("#pb-open").addEventListener("click", () => { if (playerOpen) closePlayer(); else openPlayer(); });
    $("#pb-size").addEventListener("click", () => {
      const current = PLAYER_SIZES.indexOf(prefs.playerSize || "compact");
      prefs.playerSize = PLAYER_SIZES[(current + 1) % PLAYER_SIZES.length];
      savePlayerPref("playerSize", prefs.playerSize);
      renderMini();
      layoutChrome();
      toast("Oynatıcı: " + ({ large: "büyük", compact: "kompakt", thin: "ince" }[prefs.playerSize]));
    });
    $("#pb-like").addEventListener("click", () => toggleLike(S.cur));
    $("#pb-more").addEventListener("click", () => { if (S.cur) openSongMenu(S.cur, { kind: "now" }); });
    const seekBar = $("#pb-seek");
      const jumpBy = (delta) => {
        if (!(S.dur > 0)) return;
        const target = Math.max(0, Math.min(S.dur, estimatedPos(performance.now()) + delta));
        FM.seek(target);
        syncPosAnchor(target, true);
        paintProgress(target);
        setTimeout(poll, 100);
      };
      $("#pb-back10").addEventListener("click", () => jumpBy(-10000));
      $("#pb-forward10").addEventListener("click", () => jumpBy(10000));
      const rates = [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2];
      let playbackRate = Number(localStorage.getItem("fm.playbackRate") || 1);
      if (!rates.includes(playbackRate)) playbackRate = 1;
      const applyRate = (rate) => {
        playbackRate = rate;
        const estNow = estimatedPos(performance.now());
        pbRate = rate;
        syncPosAnchor(estNow, true);
        localStorage.setItem("fm.playbackRate", String(rate));
        const sp = $("#pb-speed");
        sp.textContent = rate + "×";
        sp.classList.toggle("is-on", rate !== 1);
        $("#pb-speed-reset").hidden = rate === 1;
        FM.setSpeed(rate);
      };
      applyRate(playbackRate);
      $("#pb-speed").addEventListener("click", (e) => {
        const idx = rates.indexOf(playbackRate);
        const next = e.shiftKey ? 1 : rates[(idx + 1) % rates.length];
        applyRate(next);
      });
      $("#pb-speed-reset").addEventListener("click", () => applyRate(1));
    const seekBubble = $("#pb-bubble");
    // Keep the preview outside clipped player containers. Only change/click seeks.
    document.body.append(seekBubble);
    const hidePreview = () => { seekBubble.hidden = true; };
    function preview(rect, fraction) {
      if (!(S.dur > 0) || !rect.width) return hidePreview();
      const x = rect.left + fraction * rect.width;
      seekBubble.textContent = fmt(fraction * S.dur / 1000);
      seekBubble.style.left = Math.max(44, Math.min(innerWidth - 44, x)) + "px";
      seekBubble.style.top = Math.max(2, rect.top - 28) + "px";
      seekBubble.hidden = false;
    }
    for (const bar of [seekBar, $("#np-seek"), $("#sc-canvas")]) {
      bar.addEventListener("pointermove", e => {
        if (e.pointerType === "touch" || (bar === seekBar && pbSeekDrag)) return;
        const rect = bar.getBoundingClientRect();
        preview(rect, seekFraction(e.clientX, rect));
      });
      bar.addEventListener("pointerleave", hidePreview);
      bar.addEventListener("pointercancel", hidePreview);
    }
    window.addEventListener("blur", hidePreview);
    window.addEventListener("resize", hidePreview);
    document.addEventListener("keydown", hidePreview, true);
    seekBar.addEventListener("focus", () => preview(seekBar.getBoundingClientRect(), seekBar.value / PB_MAX));
    seekBar.addEventListener("blur", () => { pbSeekDrag = false; seekBubble.hidden = true; });
    seekBar.addEventListener("pointercancel", () => { pbSeekDrag = false; seekBubble.hidden = true; });
    seekBar.addEventListener("input", () => {
      pbSeekDrag = true;
      stopPbRaf();
      seekBar.style.setProperty("--p", (seekBar.value / PB_MAX * 100) + "%");
      $("#pb-time").textContent = fmt((seekBar.value / PB_MAX) * (S.dur || 0) / 1000) + " / " + fmt((S.dur || 0) / 1000);
      preview(seekBar.getBoundingClientRect(), seekBar.value / PB_MAX);
    });
    seekBar.addEventListener("change", () => {
      const targetPos = S.dur > 0 ? Math.round((seekBar.value / PB_MAX) * S.dur) : 0;
      if (S.dur > 0) FM.seek(targetPos);
      syncPosAnchor(targetPos, true);
      pbSeekDrag = false;
      paintProgress(targetPos);
      if (S.playing && S.dur > 0) startPbRaf();
      setTimeout(() => { if (document.activeElement !== seekBar) seekBubble.hidden = true; }, 140);
      setTimeout(poll, 100);
    });
    const vol = $("#pb-vol");
    let volT = 0, volEndT = 0;
    const syncVolUi = (v) => {
      vol.style.setProperty("--p", ((v / 130) * 100).toFixed(1) + "%");
      setIco($("#pb-mute"), v === 0 ? "mute" : "vol");
    };
    vol.addEventListener("input", () => {
      volDrag = true;
      const v = Number(vol.value);
      syncVolUi(v);
      clearTimeout(volT);
      volT = setTimeout(() => { FM.setVolume(v); }, 45);
      clearTimeout(volEndT);
      volEndT = setTimeout(() => { volDrag = false; }, 350);
    });
    vol.addEventListener("change", () => {
      clearTimeout(volT);
      clearTimeout(volEndT);
      const v = Number(vol.value);
      FM.setVolume(v);
      syncVolUi(v);
      setTimeout(() => { volDrag = false; }, 120);
    });
    let lastVol = 100;
    $("#pb-mute").addEventListener("click", () => {
      const v = Number(vol.value);
      const next = v > 0 ? (lastVol = v, 0) : (lastVol || 100);
      vol.value = next;
      syncVolUi(next);
      FM.setVolume(next);
      setTimeout(poll, 100);
    });
    let resizeT = 0;
    window.addEventListener("resize", () => { clearTimeout(resizeT); resizeT = setTimeout(syncMiniOverflow, 150); });
    // Uygulama gibi dursun, web sayfası izi kalmasın: tarayıcının sağ tık menüsü, resim/bağlantı
    // sürükleme ve tarayıcı kısayolları (yenile, yazdır, kaydet, kaynak, geliştirici araçları,
    // yakınlaştırma) kapalı. Yazı alanlarında kes/kopyala/yapıştır kısayolları çalışmaya devam eder.
    document.addEventListener("contextmenu", (e) => e.preventDefault());
    document.addEventListener("dragstart", (e) => { if (!e.target.closest || !e.target.closest("[draggable=true]")) e.preventDefault(); });
    document.addEventListener("keydown", (e) => {
      const k = (e.key || "").toLowerCase();
      const ctl = e.ctrlKey || e.metaKey;
      if (k === "f5" || k === "f12" || k === "f3" || k === "f7" || (e.altKey && (k === "arrowleft" || k === "arrowright" || k === "home"))
        || (ctl && ["r", "p", "s", "u", "o", "n", "t", "g", "h", "j", "d", "+", "=", "-", "0", "f"].includes(k))
        || (ctl && e.shiftKey && ["i", "j", "c", "r", "delete"].includes(k))) {
        e.preventDefault();
        if (e.altKey && k === "arrowleft") window.fmNav && window.fmNav(-1);
        if (e.altKey && k === "arrowright") window.fmNav && window.fmNav(1);
      }
    }, true);
    window.addEventListener("wheel", (e) => { if (e.ctrlKey) e.preventDefault(); }, { passive: false });
    // Klavye: boşluk çal/duraklat, ←/→ 5 sn (yazı alanında değilken)
    document.addEventListener("keydown", (e) => {
      if (e.defaultPrevented || e.isComposing) return;
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        $("#s-q").focus();
        $("#s-q").select();
        return;
      }
      if (e.key === "Escape" && !e.target.closest("input, textarea")) { window.onBack(); return; }
      if (e.target.closest("input, textarea, select, [contenteditable=true], [role=slider]") || e.ctrlKey || e.metaKey || e.altKey) return;
      if (e.code === "Space" && (e.repeat || e.target.closest("button, a, [role=button]"))) return;
      if (e.code === "Space") { e.preventDefault(); FM.toggle(); setTimeout(poll, 100); }
      else if (e.code === "ArrowRight" && S.dur) { const t = Math.min(S.dur, estimatedPos(performance.now()) + 5000); FM.seek(t); syncPosAnchor(t, true); paintProgress(t); }
      else if (e.code === "ArrowLeft" && S.dur) { const t = Math.max(0, estimatedPos(performance.now()) - 5000); FM.seek(t); syncPosAnchor(t, true); paintProgress(t); }
    });


    renderModeUi();
  }
  // SoundCloud: akış ve parça sayfası (masaüstü ve telefon).
  if (HAS_SC) {
    // Akış
    $("#feed-refresh").addEventListener("click", () => renderFeed(true));
    $("#feed").addEventListener("click", (e) => {
      const card = e.target.closest(".scs-tr");
      if (!card) return;
      const x = feedItems[Number(card.dataset.k)];
      if (!x) return;
      const act = e.target.closest("[data-act]")?.dataset.act;
      if (act === "add") { enqueue([x], "end"); return; }
      if (act === "more") { openSongMenu(x, { kind: "search" }); return; }
      if (S.cur && S.cur.id === x.id) FM.toggle(); else enqueue([x], "now");
      setTimeout(() => { poll(); renderFeed(); }, 150);
    });
    // SoundCloud parça sayfası
    $("#sc-play").addEventListener("click", () => { FM.toggle(); setTimeout(poll, 100); });
    $("#sc-like").addEventListener("click", () => {
      if (!sc.loggedIn) { toast("beğenmek için SoundCloud'a giriş yap"); return; }
      toggleLike(S.cur);
    });
    $("#sc-artist").addEventListener("click", () => {
      const d = scPage.data;
      if (!d || !d.user.id) return;
      closePlayer(true);
      openArtist("sc:" + d.user.id, d.user.name, d.user.avatar);
    });
    $("#sc-copy").addEventListener("click", () => {
      const u = scPage.data && scPage.data.url;
      if (!u) return;
      (navigator.clipboard ? navigator.clipboard.writeText(u) : Promise.reject(new Error("pano yok")))
        .then(() => toast("⧉ bağlantı kopyalandı")).catch(() => toast(u));
    });
    $("#sc-add").addEventListener("click", () => { if (S.cur) openSongMenu(S.cur, { kind: "now" }); });
    $("#sc-more").addEventListener("click", () => { if (S.cur) openSongMenu(S.cur, { kind: "now" }); });
    const seekWave = (e) => {
      const r = $("#sc-canvas").getBoundingClientRect();
      const f = seekFraction(e.clientX, r);
      if (S.dur) { FM.seek(Math.round(f * S.dur)); setTimeout(poll, 100); }
    };
    $("#sc-canvas").addEventListener("click", seekWave);
    $("#sc-cmarks").addEventListener("click", (e) => { const m = e.target.closest("[data-at]"); if (m) { FM.seek(Number(m.dataset.at)); setTimeout(poll, 100); } });
    $("#sc-clist").addEventListener("click", (e) => { const m = e.target.closest("[data-at]"); if (m) { FM.seek(Number(m.dataset.at)); setTimeout(poll, 100); } });
    $("#sc-cform").addEventListener("submit", (e) => {
      e.preventDefault();
      const inp = $("#sc-cin");
      const text = inp.value.trim();
      if (!text || !S.cur) return;
      const at = S.pos || 0;
      inp.disabled = true;
      call("scComment", S.cur.id, text, at).then(() => {
        scPage.comments.unshift({ id: 0, body: text, at, created: new Date().toISOString(), user: sc.name || "sen", avatar: sc.photo || "" });
        if (scPage.data) scPage.data.comments++;
        renderComments();
        inp.value = "";
        toast("✓ yorum gönderildi");
      }).catch((err) => toast("yorum gönderilemedi: " + err.message, true)).finally(() => { inp.disabled = false; });
    });
    window.addEventListener("resize", () => { if (playerOpen) drawWave(); });
  }

  renderPrefs();
  renderAccount();
  let pollTimer = 0;
  function schedulePoll() {
    clearTimeout(pollTimer);
    // mpv/Rust sesi sürdürür; görünür arayüz yokken köprü yoklaması gerekmez.
    // Pencere görünür olunca visibilitychange hemen poll() çağırır.
    if (document.hidden) return;
    const delay = S.playing ? 250 : 2000;
    pollTimer = setTimeout(() => {
      // Sunucu uykuda/kapalıysa kırmızı şerit çıkarma; sonraki turda sessizce dene.
      try { poll(); } catch (e) { if (!e.bağlantıyok) showErr(e.message); }
      if (!DESKTOP) schedulePoll();
    }, delay);
  }
  document.addEventListener("visibilitychange", () => {
    pendingRead?.abort();
    $("#mini").dataset.pageHidden = String(document.hidden);
    if (document.hidden) { clearTimeout(pollTimer); stopPbRaf(); return; }
    clearTimeout(pollTimer);
    try { poll(); } catch (e) { if (!e.bağlantıyok) showErr(e.message); }
    if (!DESKTOP) schedulePoll();
  });
  if (!DESKTOP) {
    requestAnimationFrame(() => requestAnimationFrame(() => idleTask(async () => {
      const mode = MODE;
      const readHome = async m => {
        const raw = store.get(m === "sc" ? "fm.home.sc" : "fm.home");
        if (!raw || homes[m]) return;
        const cached = await mobileJSON(raw).catch(() => null);
        if (!homes[m]) homes[m] = cached;
      };
      try {
        await readHome(mode);
        const first = J(FM.state(), null);
        if (first && lrev < 0) {
          const songs = await mobileJSON(FM.library());
          if (lrev < 0) initialLibrary = {rev: first.lrev, songs};
          await new Promise(idleTask);
          const items = await mobileJSON(FM.queue());
          if (qrev < 0) initialQueue = {rev: first.qrev, libRev: first.lrev, items};
        }
      } catch (_) { /* poll retries through the normal bridge */ }
      try { poll(); } catch (err) { showErr(err.message); }
      initialQueue = initialLibrary = null;
      schedulePoll();
      idleTask(() => readHome(mode === "yt" ? "sc" : "yt"));
    })));
  } else {
    poll();
    renderHome();
  }
  try { if (FM.boot) FM.boot("ready"); } catch (e) { /* yok */ }

  // --- tarayıcıda geliştirme için sahte köprü ----------------------------------------------------------


  // --- pano baglantisi (kullanici etkilesimiyle) ---
  const URL_RE = /https?:\/\/[^\s]+/i;
  const YT_RE = /^(https?:\/\/)?([\w-]+\.)?(youtube\.com|youtu\.be|music\.youtube\.com)\//i;
  function isYtUrl(u) { return YT_RE.test(u); }
  function isScUrl(u) { return /(^|\.)soundcloud\.com\//i.test(u); }
  function offerLink(url) {
    menu({
      title: "BAGLANTI BULUNDU",
      sub: url.length > 60 ? url.slice(0, 60) + "..." : url,
      items: [
        { g: "\u25b6", t: "Simdi cal", fn: () => playUrl(url) },
        { g: "\u21b3", t: "Siradakine ekle", fn: () => playUrl(url, "next") },
        { g: "\uff0b", t: "Siranin sonuna ekle", fn: () => playUrl(url, "end") },
      ],
    });
  }
  function playUrl(url, mode) {
    mode = mode || "now";
    if (!S.online) { toast("internet yok", true); return; }
    if (isScUrl(url)) {
      call("scResolve", url).then((d) => {
        if (d && d.songs && d.songs.length) { enqueue(d.songs, mode === "now" ? "now" : mode); return; }
        if (d && d.id) { enqueue([d], mode === "now" ? "now" : mode); return; }
        toast("parca bulunamadi", true);
      }).catch((e) => toast("baglanti acilamadi: " + e.message, true));
      return;
    }
    if (isYtUrl(url)) {
      const listMatch = /[?&]list=[\w-]+/.test(url);
      if (!listMatch && /(?:v=|youtu\.be\/|watch\?|shorts\/)/.test(url)) {
        call("importLink", url).then((d) => {
          const songs = (d && d.songs) || [];
          if (songs.length) enqueue(songs, mode === "now" ? "now" : mode);
          else toast("sarki bulunamadi", true);
        }).catch((e) => toast("baglanti acilamadi: " + e.message, true));
      } else {
        importLink(url);
      }
      return;
    }
    toast("desteklenmeyen baglanti: YouTube ya da SoundCloud baglantisi yapistir", true);
  }
  const clipBtn = $("#clip-btn");
  if (clipBtn) {
    clipBtn.addEventListener("click", async () => {
      let text = "";
      try {
        text = await navigator.clipboard.readText();
      } catch (e) {
        toast("pano okunamadi: tarayici izni gerekli", true);
        return;
      }
      text = (text || "").trim();
      if (!text) { toast("pano bos", true); return; }
      const m = text.match(URL_RE);
      const url = m ? m[0] : text;
      if (!isYtUrl(url) && !isScUrl(url)) {
        toast("gecerli bir YouTube/SoundCloud baglantisi degil", true);
        return;
      }
      offerLink(url);
    });
  }
  document.addEventListener("paste", (e) => {
    const t = e.clipboardData ? e.clipboardData.getData("text") : "";
    const m = (t || "").trim().match(URL_RE);
    if (!m) return;
    const url = m[0];
    if (!isYtUrl(url) && !isScUrl(url)) return;
    e.preventDefault();
    offerLink(url);
  });

  function fmtDur(sec) {
    sec = Math.max(0, Math.round(sec || 0));
    if (sec < 60) return sec + " sn";
    if (sec < 3600) return Math.floor(sec / 60) + " dk";
    if (sec < 86400) return (sec / 3600).toFixed(1).replace(".", ",") + " sa";
    return (sec / 86400).toFixed(1).replace(".", ",") + " gun";
  }
  function calendarBounds(now) {
    const y = now.getFullYear(), m = now.getMonth(), d = now.getDate();
    const midnight = offset => new Date(y, m, d + offset).getTime();
    return [...Array.from({ length: 8 }, (_, i) => midnight(i - 6)),
      +new Date(y, m, 1), +new Date(y, 0, 1), midnight(-((now.getDay() + 6) % 7))];
  }
  let listenPeriod = "all", statsRequest = 0;
  function renderListenStats() {
    const request = ++statsRequest;
    const host = $("#listen-stats");
    const hist = $("#play-history");
    if (!host) return;
    const dayNames = ["Paz", "Pzt", "Sal", "Çar", "Per", "Cum", "Cmt"];
    const songRow = (sg, i, meta) => {
      const rank = i === 0 ? "is-1" : i === 1 ? "is-2" : i === 2 ? "is-3" : "";
      const sub = [esc(sg.artist || ""), sg.plays ? sg.plays + " kez" : "", fmtDur(sg.secs)].filter(Boolean).join(" · ");
      return '<div class="row ls-song" data-lstats-song="' + esc(sg.id) + '" role="button" tabindex="0">' +
        '<span class="num ls-rank ' + rank + '">' + pad(i + 1) + '</span>' +
        artHtml(sg, true) +
        '<div class="t"><div class="nm">' + esc(sg.title || sg.id) + '</div><div class="ar">' + sub + '</div></div>' +
        '<span class="ls-badge">' + fmtDur(sg.secs) + '</span></div>';
    };
    const renderHist = (recs) => {
      if (!hist) return;
      if (!recs || !recs.length) {
        hist.innerHTML = '<div class="empty-box">henüz çalınan şarkı yok</div>';
        return;
      }
      hist.innerHTML = recs.map((r) => {
        const when = new Date(r.at);
        const diff = Date.now() - r.at;
        const mins = Math.floor(diff / 60000);
        const whenTxt = diff < 60000 ? "az önce"
          : mins < 60 ? mins + " dk önce"
          : when.toLocaleDateString("tr-TR", { day: "numeric", month: "short" }) + " " + when.toLocaleTimeString("tr-TR", { hour: "2-digit", minute: "2-digit" });
        const sub = [esc(r.artist || ""), r.album ? esc(r.album) : "", whenTxt, fmtDur(r.secs)].filter(Boolean).join(" · ");
        return '<div class="row ls-song" data-hist-id="' + esc(r.id) + '" role="button" tabindex="0">' +
          artHtml(r, true) +
          '<div class="t"><div class="nm">' + esc(r.title || r.id) + '</div><div class="ar">' + sub + '</div></div>' +
          '<button class="rm ls-play" type="button" data-hist-play aria-label="tekrar çal">▶</button></div>';
      }).join("");
      const play = (rec) => { if (rec) enqueue([{ id: rec.id, title: rec.title, artist: rec.artist, album: rec.album, dur: 0, thumb: rec.thumb || "" }], "now"); };
      hist.querySelectorAll("[data-hist-play]").forEach((b) => b.addEventListener("click", (e) => {
        e.stopPropagation();
        const id = b.closest("[data-hist-id]").dataset.histId;
        play(recs.find((x) => x.id === id));
      }));
      hist.querySelectorAll("[data-hist-id]").forEach((el) => {
        el.addEventListener("click", () => play(recs.find((x) => x.id === el.dataset.histId)));
        el.addEventListener("keydown", (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); play(recs.find((x) => x.id === el.dataset.histId)); } });
      });
    };
    call("listenStats", JSON.stringify(calendarBounds(new Date())), listenPeriod).then((st) => {
      if (request !== statsRequest) return;
      if (!st || !st.count) {
        const sm = $("#sm-stats");
        if (sm) sm.textContent = "Henüz dinleme kaydı yok";
        host.innerHTML = '<div class="ls-empty"><div class="ls-empty-ico">♪</div><p>Henüz dinleme kaydı yok.<br><span>Bir şarkı çalınca burada görünecek.</span></p></div>';
        renderHist([]);
        return;
      }
      const sm = $("#sm-stats");
      if (sm) sm.textContent = "bugün " + fmtDur(st.todaySecs) + " / bu hafta " + fmtDur(st.weekSecs);
      const maxDay = Math.max(1, ...st.days);
      const dayBars = st.days.map((dsec, i) => {
        const d = new Date(st.dayStarts[i]);
        const isToday = i === st.days.length - 1;
        const h = Math.round(6 + 44 * (dsec / maxDay));
        const title = d.toLocaleDateString("tr-TR", { day: "numeric", month: "long", weekday: "long" }) + " · " + fmtDur(dsec);
        return '<div class="ls-day' + (isToday ? " is-today" : "") + '" title="' + esc(title) + '"><i style="height:' + h + 'px"></i><span>' + dayNames[d.getDay()] + "</span></div>";
      }).join("");
      const topSongs = (st.topSongs || []).slice(0, 5);
      const maxSong = Math.max(1, ...topSongs.map((x) => x.secs || 0));
      const topArtists = (st.topArtists || []).slice(0, 5);
      const maxArtist = Math.max(1, ...topArtists.map((a) => a.secs || 0));
      const songsHtml = topSongs.map((sg, i) => {
        const pct = Math.round(100 * (sg.secs || 0) / maxSong);
        return songRow(sg, i) + '<div class="ls-bar"><i style="width:' + pct + '%"></i></div>';
      }).join("");
      const artistsHtml = topArtists.map((a, i) => {
        const pct = Math.round(100 * (a.secs || 0) / maxArtist);
        return '<div class="opt ls-artist"><div class="txt"><div class="n">' + esc(a.artist) + '</div></div>' +
          '<span class="ls-bar ls-bar-inline"><i style="width:' + pct + '%"></i></span>' +
          '<span class="badge">' + fmtDur(a.secs) + "</span></div>";
      }).join("");
      host.innerHTML =
        '<div class="ls-grid" role="group" aria-label="Dinleme dönemi">' +
        [["day", "Bugün", st.todaySecs], ["week", "Bu hafta", st.weekSecs],
         ["month", "Bu ay", st.monthSecs], ["year", "Bu yıl", st.yearSecs], ["all", "Toplam", st.totalSecs]]
          .map(([key, label, secs]) => '<button type="button" class="ls-cell' + (key === listenPeriod ? " is-accent" : "") +
            '" data-period="' + key + '" aria-pressed="' + (key === listenPeriod) + '"><b>' + fmtDur(secs) + '</b><span>' + label + '</span></button>').join("") +
        '</div><div class="ls-days-wrap"><span class="ls-sub">Son 7 gün</span><div class="ls-days">' + dayBars + "</div></div>" +
        (st.periodCount === 0 ? '<p class="muted">Bu dönemde dinleme kaydı yok.</p>' : "") +
        (songsHtml ? '<div class="panel-head ls-head"><h2>EN ÇOK DİNLENENLER</h2></div><div class="list ls-list">' + songsHtml + "</div>" : "") +
        (artistsHtml ? '<div class="panel-head ls-head"><h2>EN ÇOK DİNLENEN SANATÇILAR</h2></div>' + artistsHtml : "");
      host.querySelectorAll("[data-period]").forEach(button => {
        button.onclick = () => {
          listenPeriod = button.dataset.period;
          renderListenStats();
        };
      });
      host.querySelectorAll("[data-lstats-song]").forEach((el) => {
        const go = () => {
          const song = (st.topSongs || []).find((x) => x.id === el.dataset.lstatsSong);
          if (song) enqueue([{ id: song.id, title: song.title, artist: song.artist, album: song.album, dur: 0, thumb: song.thumb || "" }], "now");
        };
        el.addEventListener("click", go);
        el.addEventListener("keydown", (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); go(); } });
      });
    }).catch(() => {
      if (request !== statsRequest) return;
      host.innerHTML = '<p class="muted mono" style="font-size:.78rem">istatistik okunamadı</p>';
    });
    if (hist) {
      call("playHistory").then(renderHist).catch(() => { hist.innerHTML = '<div class="empty-box">geçmiş okunamadı</div>'; });
    }
  }
  const histClear = $("#hist-clear");
  if (histClear) histClear.addEventListener("click", () => {
    call("clearHistory").then(() => { mobHist = null; renderListenStats(); toast("geçmiş temizlendi"); })
      .catch((e) => toast("temizlenemedi: " + e.message, true));
  });

  function mockBridge() {
    const songs = [];
    const titles = [
      ["Gesi Bağları", "Barış Manço"], ["Arkadaşım Eşek", "Barış Manço"], ["Kara Sevda", "Cem Karaca"],
      ["Islak Islak", "Cem Karaca"], ["Sarı Laleler", "Erkin Koray"], ["Cemalim", "Erkin Koray"],
      ["Gönül Sabreyle", "Selda Bağcan"], ["Yaz Gülü", "Kâzım Koyuncu"], ["Hadi Bakalım", "Sezen Aksu"],
      ["Rüzgar", "Mor ve Ötesi"], ["Bir Derdim Var", "mor ve ötesi"], ["Unuttun mu Beni", "Duman"],
    ];
    titles.forEach(([t, a], i) => songs.push({ id: "yt:mock" + i, title: t, artist: a, dur: 180 + i * 13, thumb: "", dl: i % 3 !== 2, local: false, liked: i === 1, addedAt: Date.now() - i * 1e6 }));
    const q = songs.slice(0, 7).map((s) => s.id);
    const st = { index: 2, pos: 61000, playing: true, repeat: 0 };
    let qr = 1, lr = 1;
    const lists = [{ id: "p1", name: "yol şarkıları", songs: ["yt:mock0", "yt:mock3", "yt:mock5"] }];
    const find = (id) => songs.find((s) => s.id === id);
    setInterval(() => { if (st.playing) st.pos += 500; }, 500);
    return {
      version: () => "0.1.dev",
      state: () => JSON.stringify({
        ready: true, playing: st.playing, want: st.playing, state: 3, index: st.index, count: q.length,
        pos: st.pos, dur: (find(q[st.index]) || {}).dur * 1000 || 0, repeat: st.repeat, cur: find(q[st.index]) || null,
        qrev: qr, lrev: lr, drev: 1, dlActive: 1, online: true,
        update: { phase: "latest", current: "0.1.dev", latest: "v0.1.dev", notes: "", progress: 0, error: null },
      }),
      queue: () => JSON.stringify(q.map(find)),
      play: () => { st.playing = true; }, pause: () => { st.playing = false; }, toggle: () => { st.playing = !st.playing; },
      next: () => { st.index = Math.min(q.length - 1, st.index + 1); st.pos = 0; },
      prev: () => { st.index = Math.max(0, st.index - 1); st.pos = 0; },
      seek: (ms) => { st.pos = ms; }, jump: (i) => { st.index = i; st.pos = 0; },
      repeat: () => { st.repeat = { 0: 2, 2: 1, 1: 0 }[st.repeat]; },
      enqueue: (json, mode, start) => {
        const a = JSON.parse(json).map((s) => s.id);
        if (mode === "end") q.push(...a);
        else if (mode === "replace" || mode === "shuffle") { q.length = 0; q.push(...a); st.index = start || 0; }
        else q.splice(st.index + 1, 0, ...a);
        qr++; return a.length;
      },
      move: (f, t) => { q.splice(t, 0, q.splice(f, 1)[0]); qr++; },
      remove: (i) => { q.splice(i, 1); qr++; }, clearUpcoming: () => { q.length = st.index + 1; qr++; }, clearQueue: () => { q.length = 0; qr++; },
      shuffleUpcoming: () => { qr++; }, saveQueue: () => "p2",
      library: () => JSON.stringify(songs), remember: () => 1, like: () => { lr++; }, deleteDownload: () => {}, forget: () => {},
      stats: () => JSON.stringify({ songs: songs.length, downloaded: 8, local: 0, bytes: 52e6 }),
      playlists: () => JSON.stringify(lists.map((p) => ({ id: p.id, name: p.name, count: p.songs.length, dl: 2, cover: p.songs[0], yt: p.id === "p1", ids: p.songs, coverV: "0-0", custom: false, src: null }))),
      playlist: (id) => { const p = lists.find((x) => x.id === id); return p ? JSON.stringify({ id: p.id, name: p.name, songs: p.songs.map(find) }) : "null"; },
      createPlaylist: () => "p3", addToPlaylist: () => 1, plRemove: () => {}, plMove: () => {}, plRename: () => {}, plDelete: () => {},
      download: () => 1,
      downloads: () => JSON.stringify([{ id: "yt:mock2", title: "Kara Sevda", state: "run", progress: 0.42, error: null }, { id: "yt:mock5", title: "Cemalim", state: "done", progress: 1, error: null }]),
      dlCancel: () => {}, dlClear: () => {},
      search: (req, q, f) => setTimeout(() => window.FMcb(req, JSON.stringify({ ok: true, data: f === "artists"
        ? [{ kind: "artist", artist: "UC1", title: "TV Girl", subs: 1240000, thumb: "" }]
        : songs.slice(3, 9).map((s) => Object.assign({ kind: "song" }, s)) })), 600),
      importLink: (req) => setTimeout(() => window.FMcb(req, JSON.stringify({ ok: true, data: { name: "örnek liste", songs: songs.slice(0, 5) } })), 600),
      openList: (req) => setTimeout(() => window.FMcb(req, JSON.stringify({ ok: true, data: { name: "albüm", songs: songs.slice(2, 8) } })), 600),
      scanLocal: (req) => setTimeout(() => window.FMcb(req, JSON.stringify({ ok: true, data: { count: 0 } })), 300),
      prefs: () => JSON.stringify({ quality: "high", autoDl: "wifi", tap: "now", skipOffline: "true", dlWifiOnly: "false" }),
      lyrics: (req, id, title, artist) => setTimeout(() => window.FMcb(req, JSON.stringify({ ok: true, data: {
        provider: "mock", providerName: "Örnek sözler", synced: true,
        lines: [{ start: 0, end: 5000, text: title + " · " + artist }, { start: 5000, end: 10000, text: "Senkron sözler burada görünür." }],
      } })), 250),
      home: (req) => setTimeout(() => window.FMcb(req, JSON.stringify({ ok: true, data: [
        { title: "Hızlı seçim", strap: "", rows: false, items: songs.slice(0, 9).map((x) => Object.assign({ kind: "song" }, x)) },
        { title: "Unutulan favoriler", strap: "", rows: false, items: songs.slice(3, 9).map((x) => Object.assign({ kind: "song" }, x)) },
        { title: "Karışıklar", strap: "senin için", rows: false, items: [{ kind: "list", list: "RDTMAK", title: "Mix 1", artist: "Barış Manço, Cem Karaca", thumb: "" }] },
      ] })), 500),
      openYt: (req) => setTimeout(() => window.FMcb(req, JSON.stringify({ ok: true, data: { name: "Mix 1", songs: songs.slice(1, 6) } })), 500),
      jsError: () => {},
      suggestions: () => JSON.stringify(songs.slice(8, 12).map((x) => Object.assign({ kind: "song" }, x))),
      refreshSuggestions: () => {},
      suggestChips: () => JSON.stringify({ chips: [{ title: "Hepsi", sel: true }, { title: "Tanıdık" }, { title: "Keşfet" }, { title: "Sakin" }, { title: "Türkçe" }], sel: -1 }),
      setSuggestChip: () => {},
      similar: (req) => setTimeout(() => window.FMcb(req, JSON.stringify({ ok: true, data: { name: "mix", songs: songs.slice(8, 12) } })), 300),
      boot: () => {}, touch: () => {}, pickCover: () => {}, removeCover: () => {},
      artist: (req) => setTimeout(() => window.FMcb(req, JSON.stringify({ ok: true, data: { name: "TV Girl", thumb: "", all: "OLAK1", songs: songs.slice(0, 5), lists: [{ kind: "list", list: "OLAK2", title: "French Exit", artist: "Albüm · 2014", thumb: "" }] } })), 400),
      account: () => JSON.stringify({ loggedIn: true, name: "Flux", handle: "@fluxthedew", photo: "", syncedAt: Date.now() - 36e5 }),
      login: () => {}, logout: () => {},
      syncAccount: (req) => setTimeout(() => window.FMcb(req, JSON.stringify({ ok: true, data: { lists: 4, songs: 212 } })), 1500),
      syncList: (req) => setTimeout(() => window.FMcb(req, JSON.stringify({ ok: true, data: { songs: 40 } })), 600),
      setPref: () => {}, setAb: () => {}, applyAudioPrefs: () => {}, checkUpdate: () => {}, installUpdate: () => {}, restartApp: () => {},
      scResolve: (req) => setTimeout(() => window.FMcb(req, JSON.stringify({ ok: true, data: songs[0] })), 200),
      listenStats: (req) => setTimeout(() => window.FMcb(req, JSON.stringify({ ok: true, data: { totalSecs: 7200, todaySecs: 1800, weekSecs: 5400, days: [600, 900, 300, 1200, 800, 1500, 1100], dayStarts: Array.from({length:7},(_,i)=>Date.now()-(6-i)*864e5), topSongs: songs.slice(0,3).map((x,i)=>({id:x.id,title:x.title,artist:x.artist,album:"",secs:900-i*100,plays:12-i})), topArtists: [{artist:"Baris Manco",secs:2400}], count: 42 } })), 150),
      playHistory: (req) => setTimeout(() => window.FMcb(req, JSON.stringify({ ok: true, data: songs.slice(0,4).map((x,i)=>({id:x.id,title:x.title,artist:x.artist,album:"",at:Date.now()-(i+1)*36e5,secs:180})) })), 150),
      clearHistory: (req) => setTimeout(() => window.FMcb(req, JSON.stringify({ ok: true, data: { ok: true } })), 100),
      logs: () => "[]", clearLogs: () => {},
    };
  }
})();
