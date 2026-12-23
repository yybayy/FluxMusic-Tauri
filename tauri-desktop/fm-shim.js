/* Masaüstü köprüsü: Android'deki window.FM ile aynı adlar, çağrılar yerel sunucuya gider.
 * Android'de köprü eşzamanlı (sonucu hemen döner) olduğu için burada da eşzamanlı XHR;
 * uzun işler (arama vb.) arka planda yapılır ve sonuç FMcb(req, …) ile verilir. */
(function () {
  "use strict";
  const ASYNC = new Set(["search", "searchAll", "ytSuggest", "ytExplore", "importLink", "openList", "openYt", "home", "similar", "artist", "ytSubscription", "ytCollection", "ytRate",
    "syncAccount", "syncList", "scanLocal", "login", "scLogin", "scSync", "pickDlDir", "pickLocalDir",
    "scTrack", "scResolve", "listenStats", "playHistory", "clearHistory", "scListCard", "scMore", "scLibrary", "scFollow", "scComments", "scWave", "scLike", "scComment", "scFeed",
    "lyrics"]);

  function post(name, args, async) {
    const x = new XMLHttpRequest();
    x.open("POST", "/fm/" + name, async);
    x.setRequestHeader("X-FM-Token", window.FM_TOKEN);
    x.setRequestHeader("Content-Type", "application/json");
    return { x, send: () => x.send(JSON.stringify(args)) };
  }

  function decode(x) {
    if (x.status === 404) return undefined; // masaüstünde olmayan fonksiyon
    if (x.status !== 200) throw new Error("FM " + x.status + ": " + x.responseText);
    switch (x.getResponseHeader("X-FM-Type")) {
      case "n": return Number(x.responseText);
      case "b": return x.responseText === "true";
      case "v": return undefined;
      default: return x.responseText;
    }
  }

  // Sunucuya ulaşılamazsa ham İngilizce XMLHttpRequest hatası yerine anlaşılır,
  // tek satırlık bir mesaj ver. (Uygulama kapalıyken arayüz açık kalırsa olur.)
  class BağlantıYok extends Error {
    constructor(ad) {
      super("uygulama kapal\u0131 veya ba\u011flant\u0131 koptu (" + ad + ")");
      this.bağlantıyok = true;
    }
  }

  // Only desktop snapshot reads use promises. Keep FM and FMcb compatible with Android.
  if (window.FM_DESKTOP) {
    const arrays = new Set(["library", "queue", "playlists", "suggestions"]);
    const objects = new Set(["state", "account", "scAccount", "suggestChips"]);
    window.FMRead = async (name, signal) => {
      if (!arrays.has(name) && !objects.has(name)) throw new Error("Unknown FM read");
      const controller = new AbortController();
      const abort = () => controller.abort();
      const timer = setTimeout(abort, 5000);
      signal?.addEventListener("abort", abort);
      try {
        if (signal?.aborted) throw new BağlantıYok(name);
        const response = await fetch("/fm/" + name, {
          method: "POST", body: "[]", signal: controller.signal,
          headers: { "X-FM-Token": window.FM_TOKEN, "Content-Type": "application/json" },
        });
        if (!response.ok) throw new BağlantıYok(name);
        const value = await response.json();
        if (!value || typeof value !== "object" || Array.isArray(value) !== arrays.has(name))
          throw new BağlantıYok(name);
        return value;
      } catch (_) {
        throw new BağlantıYok(name);
      } finally {
        clearTimeout(timer);
        signal?.removeEventListener("abort", abort);
      }
    };
  }

  window.FM = new Proxy({}, {
    get(_, name) {
      if (typeof name !== "string") return undefined;
      return (...args) => {
        if (ASYNC.has(name)) {
          const req = args[0];
          const p = post(name, args, true);
          p.x.onload = () => window.FMcb && window.FMcb(req, p.x.status === 200 ? p.x.responseText
            : JSON.stringify({ ok: false, error: "FM " + p.x.status }));
          p.x.onerror = () => window.FMcb && window.FMcb(req, JSON.stringify({ ok: false, error: "bağlantı yok" }));
          p.send();
          return undefined;
        }
        try {
          const p = post(name, args, false);
          p.send();
          return decode(p.x);
        } catch (e) {
          // Sunucu yoksa tarayıcının ürettiği ham mesajı geçirme.
          if (e && /XMLHttpRequest|Failed to load|NetworkError/i.test(e.message || "")) throw new BağlantıYok(name);
          throw e;
        }
      };
    },
  });
})();
