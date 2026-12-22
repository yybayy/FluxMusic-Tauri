package com.flux.music.desktop

import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONArray
import org.json.JSONObject
import org.schabi.newpipe.extractor.NewPipe
import org.schabi.newpipe.extractor.downloader.Downloader
import org.schabi.newpipe.extractor.downloader.Request as NpRequest
import org.schabi.newpipe.extractor.downloader.Response as NpResponse
import org.schabi.newpipe.extractor.search.SearchInfo
import java.util.concurrent.TimeUnit

/**
 * YouTube çözümleme (Android).
 *
 * 0) Innertube "VISIONOS" + visitorData: PC'de yt-dlp'nin kullandığı yol.
 *    Sayfadan (watch?v=…) taze visitorData alınır; VISIONOS botsuz çalışır,
 *    PO-token gerekmez, adresler kota 403 vermez (PC'de doğrulandı, 12.2026).
 * 1) Innertube "ANDROID" + PO-token: 12.2026'da oturumsuz ANDROID adresleri
 *    kota (`rqh=1`) ile ~1 dk sonra 403 veriyor; PO-token kotayı kaldırır.
 *    Token [PoMinter] ile gizli WebView'da basılır, gövdeye ve adrese eklenir.
 * 2) Innertube "ANDROID" (tokensız): token basılamadıysa; bazı videolarda çalışır.
 * 3) NewPipeExtractor v0.27.1 yedeği.
 */
object YtResolver {
    class LoginRequired : Exception()
    private const val ANDROID_KEY = "AIzaSyA8eiZmM1FaDVjRy-df2KTyQ_vz_yYM39w"
    private const val UA =
        "Mozilla/5.0 (Linux; Android 13; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36"
    private const val VISIONOS_UA =
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15"
    private const val IOS_PRODUCER_UA =
        "com.google.ios.youtubeproducer/0.147.945 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)"

    @Volatile
    private var npReady = false

    // Adresleri çözen istemcinin User-Agent'ı. googlevideo bazı akışlarda
    // farklı UA ile 403 verir; oynatıcı bu adresler için aynı UA'yı gönderir.
    private val uaByUrl = java.util.concurrent.ConcurrentHashMap<String, String>()

    @Synchronized private fun tag(u: String, ua: String): String {
        if (uaByUrl.size >= 8) uaByUrl.keys.firstOrNull()?.let { uaByUrl.remove(it) }
        uaByUrl[u] = ua
        return u
    }

    fun uaFor(url: String): String? = uaByUrl[url]

    /**
     * Önce önbellekteki resolver UA'sını döner; yoksa (ör. Rust tarafından çözülen
     * veya süreç yeniden başlamış adreslerde) URL'deki `c=` istemcisinden çıkarır.
     */
    fun uaForSmart(url: String): String? {
        uaByUrl[url]?.let { return it }
        val c = Regex("[?&]c=([^&]+)").find(url)?.groupValues?.get(1)?.uppercase() ?: return null
        return when {
            c.startsWith("VISIONOS") -> VISIONOS_UA
            c.startsWith("IOS_PRODUCER") -> IOS_PRODUCER_UA
            c.startsWith("ANDROID") -> UA
            else -> null
        }
    }

    // Çözülen ses adresleri TTL önbelleği (expire - 10 min) ve eş zamanlı çözüm tekilleştirme.
    private data class CachedUrl(val url: String, val expiresAtMs: Long)
    private val urlCache = java.util.concurrent.ConcurrentHashMap<String, CachedUrl>()
    private val refreshSources = linkedMapOf<String, String>()
    private class Flight(val task: java.util.concurrent.FutureTask<String?>, var users: Int = 0)
    private val inFlight = mutableMapOf<String, Flight>()
    private val workers = java.util.concurrent.Executors.newFixedThreadPool(5)
    private val visible = java.util.concurrent.Executors.newFixedThreadPool(2)
    private var pending = emptyList<java.util.concurrent.Future<*>>()
    private val primed = java.util.concurrent.atomic.AtomicBoolean()
    @Volatile private var newPipeUrls = emptySet<String>()

    @Synchronized fun warmVisible(ids: String, ctx: android.content.Context?) {
        pending.forEach { it.cancel(true) }
        pending = ids.split(',').filter { it.matches(Regex("[A-Za-z0-9_-]{11}")) }.distinct().take(6).map { id ->
            visible.submit {
                android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_BACKGROUND)
                audioUrlByVideoId(id, ctx)
            }
        }
    }

    fun sourceOf(url: String): String? = if (url in newPipeUrls) "NEWPIPE"
        else Regex("[?&]c=([A-Za-z0-9_]+)").find(url)?.groupValues?.get(1)

    @Synchronized private fun remember(id: String, url: String) {
        val expiry = parseExpireMs(url)
        if (expiry <= System.currentTimeMillis()) return
        if (urlCache.size >= 8 && !urlCache.containsKey(id))
            urlCache.minByOrNull { it.value.expiresAtMs }?.let { invalidate(it.key) }
        urlCache[id] = CachedUrl(url, expiry)
    }

    private fun parseExpireMs(url: String): Long {
        val now = System.currentTimeMillis()
        val expSec = Regex("[?&]expire=(\\d+)").find(url)?.groupValues?.get(1)?.toLongOrNull()
        return if (expSec != null) (expSec * 1000L - 600_000L).coerceAtMost(now + 5 * 3600_000L) else 0L
    }

    @Synchronized fun reject(id: String, url: String, audio: String, refresh: Boolean) {
        // SoundCloud may have resolved to a cached YouTube fallback.
        val vid = if (id.startsWith("yt:")) id.removePrefix("yt:")
            else urlCache.entries.firstOrNull { it.value.url == url }?.key ?: return
        val cached = urlCache[vid]
        if (cached != null && cached.url != url && cached.url != audio) return
        invalidate(vid)
        synchronized(inFlight) {
            inFlight.keys.removeAll { it.startsWith("$vid:") }
        }
        if (refresh) {
            refreshSources[vid] = sourceOf(url).orEmpty()
            if (refreshSources.size > 8) refreshSources.remove(refreshSources.keys.first())
        }
    }

    @Synchronized fun invalidate(videoId: String) {
        if (videoId.isBlank()) return
        urlCache.remove(videoId)?.let { uaByUrl.remove(it.url) }
    }

    // visitorData önbelleği: değer ziyaretçiye bağlıdır, videoya değil.
    // Sayfa indirme/ayrıştırma (~300-600 ms) parça başına tekrarlanmaz.
    @Volatile private var vdCached: String? = null
    @Volatile private var vdAt: Long = 0L

    private fun vdCachedValue(): String? {
        val v = vdCached ?: return null
        return if (System.currentTimeMillis() - vdAt < 600_000L) v else null
    }

    private fun vdStore(v: String) { vdCached = v; vdAt = System.currentTimeMillis() }
    private fun vdClear() { vdCached = null }

    private val client = OkHttpClient.Builder()
        .callTimeout(6, TimeUnit.SECONDS)
        .connectTimeout(5, TimeUnit.SECONDS)
        .readTimeout(6, TimeUnit.SECONDS)
        .followRedirects(true)
        .build()

    private fun initNp() {
        if (npReady) return
        synchronized(this) {
            if (npReady) return
            NewPipe.init(NpDownloader())
            npReady = true
        }
    }

    /** videoId'den en yüksek bitrate'li ses adresini alır; TTL önbellekli ve eş zamanlı tekilleştirilmiş. */
    fun warmRestored(vid: String, ctx: android.content.Context) {
        if (primed.compareAndSet(false, true)) workers.execute { runCatching { fetchVisitorData(vid) } }
        bounded(vid, null, ctx, restored = true)
    }

    // Match the player's initial GET. A byte-range probe alone can succeed on a rejected stream.
    private fun rejected(url: String): Boolean {
        val request = Request.Builder().url(url)
            .header("User-Agent", uaForSmart(url) ?: PlaybackService.UA)
            .header("Accept", "*/*").build()
        val call = client.newCall(request)
        call.timeout().timeout(900, TimeUnit.MILLISECONDS)
        return runCatching {
            call.execute().use {
                android.util.Log.d("FluxResolve", "FLUX ön kontrol: kod=" + it.code)
                it.code in setOf(403, 410, 416)
            }
        }.getOrDefault(false)
    }

    fun audioUrlByVideoId(videoId: String, ctxForPo: android.content.Context? = null): String? {
        val vid = videoId.removePrefix("yt:")
        val avoid = synchronized(this) { refreshSources.remove(vid) }
        if (avoid != null) {
            return bounded(vid, avoid, ctxForPo)
                ?: if (avoid.isNotEmpty()) bounded(vid, null, ctxForPo) else null
        }
        val now = System.currentTimeMillis()
        urlCache[vid]?.let { c ->
            if (c.expiresAtMs > now) return c.url
            urlCache.remove(vid, c)
        }
        if (primed.compareAndSet(false, true)) workers.execute { runCatching { fetchVisitorData(vid) } }
        return bounded(vid, null, ctxForPo)
    }

    private fun bounded(vid: String, avoid: String?, ctx: android.content.Context?, restored: Boolean = false): String? {
        val key = vid + ":" + avoid.orEmpty()
        val background = restored || android.os.Process.getThreadPriority(android.os.Process.myTid()) >=
            android.os.Process.THREAD_PRIORITY_BACKGROUND
        val flight = synchronized(inFlight) {
            inFlight.getOrPut(key) {
                val task = java.util.concurrent.FutureTask<String?> {
                    val tid = android.os.Process.myTid()
                    val priority = android.os.Process.getThreadPriority(tid)
                    try {
                        if (background) android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_BACKGROUND)
                        val first = resolveAudioChain(vid, avoid, ctx)
                        if (restored && first != null && rejected(first)) {
                            resolveAudioChain(vid, sourceOf(first) ?: "NEWPIPE", ctx)
                                ?: resolveAudioChain(vid, null, ctx)
                        } else first
                    } finally {
                        if (background) runCatching { android.os.Process.setThreadPriority(priority) }
                    }
                }
                workers.execute(task)
                Flight(task)
            }.also { it.users++ }
        }
        return try {
            val result = flight.task.get(6, TimeUnit.SECONDS)
            synchronized(this) {
                if (synchronized(inFlight) { inFlight[key] === flight }) {
                    result?.also { remember(vid, it) }
                } else null
            }
        } catch (e: java.util.concurrent.ExecutionException) {
            if (e.cause is LoginRequired) throw LoginRequired()
            null
        } catch (_: InterruptedException) {
            Thread.currentThread().interrupt()
            null
        } catch (_: Exception) {
            null
        } finally {
            synchronized(inFlight) {
                flight.users--
                if (flight.users == 0) {
                    if (inFlight[key] === flight) inFlight.remove(key)
                    if (!flight.task.isDone) flight.task.cancel(true)
                }
            }
        }
    }

    private fun resolveAudioChain(videoId: String, avoidClient: String?, ctxForPo: android.content.Context?): String? {
        val t0 = System.currentTimeMillis()
        // 0) Önce NEWPIPE: tüm diğer istemciler şu an rqh=1 döndüğü için
        // gereksiz ~0.6-0.8 sn ön deneme kaybını ortadan kaldırır.
        if (avoidClient == null || !avoidClient.startsWith("NEWPIPE")) {
            try {
                initNp()
                val info = org.schabi.newpipe.extractor.stream.StreamInfo
                    .getInfo("https://www.youtube.com/watch?v=$videoId")
                val npUrl = info.audioStreams
                    .filter { it.isUrl && it.content.isNotEmpty() }
                    .maxByOrNull { it.averageBitrate }?.content
                if (npUrl != null) {
                    android.util.Log.d("FluxResolve", "FLUX çözüldü: client=NEWPIPE ms=${System.currentTimeMillis() - t0}")
                    synchronized(this) { newPipeUrls = (newPipeUrls.toList().takeLast(7) + npUrl).toSet() }
                    return npUrl
                }
            } catch (e: Throwable) {
                android.util.Log.w("FluxResolve", "FLUX NewPipe başarısız, yedek istemcilere geçildi: " + e.javaClass.simpleName)
            }
        }
        if (Thread.interrupted()) return null
        val skipVision = avoidClient != null && avoidClient.startsWith("VISIONOS")
        // 1) Yedek: VISIONOS + visitorData.
        if (!skipVision) {
            visionosAudioUrl(videoId)?.let {
                android.util.Log.d("FluxResolve", "FLUX çözüldü: client=VISIONOS ms=${System.currentTimeMillis() - t0}")
                return it
            }
        }
        // 2) Yedek: IOS_PRODUCER.
        if (avoidClient == null || !avoidClient.startsWith("IOS_PRODUCER")) {
            iosProducerAudioUrl(videoId)?.let {
                android.util.Log.d("FluxResolve", "FLUX çözüldü: client=IOS_PRODUCER ms=${System.currentTimeMillis() - t0}")
                return it
            }
        }
        android.util.Log.w("FluxResolve", "FLUX IOS_PRODUCER başarısız, ANDROID yoluna düşüldü")
        if (Thread.currentThread().isInterrupted) return null
        if (ctxForPo != null) {
            try { PoMinter.ensureFor(ctxForPo, videoId) } catch (e: Throwable) {
            }
        }
        if (avoidClient?.startsWith("ANDROID") != true) PoMinter.currentFor(videoId)?.let { pair ->
            innertubeAudioUrl(videoId, pair.first, pair.second)?.let {
                android.util.Log.d("FluxResolve", "FLUX çözüldü: client=ANDROID ms=${System.currentTimeMillis() - t0}")
                return it
            }
            android.util.Log.w("FluxResolve", "FLUX PO'lu çözüm başarısız, tokensıza düşüldü")
        }
        if (avoidClient == null || !avoidClient.startsWith("ANDROID")) {
            innertubeAudioUrl(videoId, null, null)?.let {
                android.util.Log.d("FluxResolve", "FLUX çözüldü: client=ANDROID ms=${System.currentTimeMillis() - t0}")
                return it
            }
        }
        return null
    }

    /**
     * Medya çözümleme (Android): ses ya da video.
     * video=true ise seçilen kaliteye (maxHeight) uygun görüntü + ses adreslerini JSON döner:
     * {"url": video, "audio"?: ses, "video": true}. Bulunamazsa ses akışına düşer.
     */
    fun resolveMedia(videoId: String, wantVideo: Boolean, height: Int, ctxForPo: android.content.Context? = null): String? {
        if (wantVideo) {
            visionosMedia(videoId, height)?.let { return it.toString() }
            iosProducerMedia(videoId, height)?.let { return it.toString() }
        }
        val a = audioUrlByVideoId(videoId, ctxForPo) ?: return null
        return JSONObject().put("url", a).put("video", false).toString()
    }

    private fun addPot(u0: String, pot: String?): String {
        if (pot == null || pot.isEmpty() || u0.contains("pot=")) return u0
        return u0 + (if (u0.contains("?")) "&" else "?") + "pot=" + java.net.URLEncoder.encode(pot, "UTF-8")
    }

    /** streamingData içinden en iyi ses akışını seç (varsa PO-token ekle). */
    private fun pickAudio(sd: JSONObject, pot: String?, ua: String): YtPick? {
        val arr = JSONArray()
        sd.optJSONArray("adaptiveFormats")?.let { for (i in 0 until it.length()) it.optJSONObject(i)?.let { f -> arr.put(f) } }
        sd.optJSONArray("formats")?.let { for (i in 0 until it.length()) it.optJSONObject(i)?.let { f -> arr.put(f) } }
        var best: YtPick? = null
        for (i in 0 until arr.length()) {
            val f = arr.optJSONObject(i) ?: continue
            val mime = f.optString("mimeType")
            val u0 = f.optString("url")
            if (!mime.startsWith("audio/") || u0.isEmpty()) continue
            val br = f.optInt("bitrate", 0)
            val len = f.optString("contentLength").toLongOrNull() ?: 0L
            if (best == null || br > best.bitrate) best = YtPick(0, br, tag(addPot(u0, pot), ua), len)
        }
        return best
    }

    /**
     * streamingData'dan video + (gerekirse) ses seç. Önce ses+görüntü tek parça
     * (progressive) akış tercih edilir; istenen kalite yalnız adaptive ise ayrı
     * görüntü ve ses adresleri döner. Adresler Range ile yoklanır.
     */
    private fun mediaFromStreamingData(sd: JSONObject, maxHeight: Int, ua: String, pot: String?): JSONObject? {
        val hMax = if (maxHeight <= 0) 720 else maxHeight
        var mux: YtPick? = null
        val formats = sd.optJSONArray("formats")
        if (formats != null) for (i in 0 until formats.length()) {
            val f = formats.optJSONObject(i) ?: continue
            val mime = f.optString("mimeType")
            val u0 = f.optString("url")
            if (u0.isEmpty() || !mime.startsWith("video/")) continue
            val hasAudio = f.optString("audioQuality").isNotEmpty() || f.has("audioBitrate") || mime.contains("mp4a") || mime.contains("opus")
            if (!hasAudio) continue
            val h = f.optInt("height", 0)
            if (h <= 0 || h > hMax) continue
            val br = f.optInt("bitrate", 0)
            if (mux == null || h > mux.height || (h == mux.height && br > mux.bitrate)) {
                mux = YtPick(h, br, addPot(u0, pot), f.optString("contentLength").toLongOrNull() ?: 0L)
            }
        }
        var vid: YtPick? = null
        var vidScore = -1
        var aud: YtPick? = null
        val adaptive = sd.optJSONArray("adaptiveFormats")
        if (adaptive != null) for (i in 0 until adaptive.length()) {
            val f = adaptive.optJSONObject(i) ?: continue
            val mime = f.optString("mimeType")
            val u0 = f.optString("url")
            if (u0.isEmpty()) continue
            val len = f.optString("contentLength").toLongOrNull() ?: 0L
            if (mime.startsWith("audio/")) {
                val br = f.optInt("bitrate", 0)
                if (aud == null || br > aud.bitrate) aud = YtPick(0, br, addPot(u0, pot), len)
            } else if (mime.startsWith("video/")) {
                val h = f.optInt("height", 0)
                if (h <= 0 || h > hMax) continue
                val mp4 = if (mime.contains("mp4")) 1 else 0
                val score = h * 1000 + mp4 * 400 + minOf(f.optInt("bitrate", 0) / 10000, 399)
                if (score > vidScore) {
                    vidScore = score
                    vid = YtPick(h, f.optInt("bitrate", 0), addPot(u0, pot), len)
                }
            }
        }
        // Muxed akış en az adaptive kalite kadar iyiyse tek akış kullan.
        val useMux = mux != null && (vid == null || mux.height >= vid.height)
        if (useMux && probeOk(mux!!.url, ua, mux.len)) {
            return JSONObject().put("url", tag(mux.url, ua)).put("video", true)
        }
        if (vid != null && aud != null && probeOk(vid.url, ua, vid.len) && probeOk(aud.url, ua, aud.len)) {
            return JSONObject().put("url", tag(vid.url, ua))
                .put("audio", tag(aud.url, ua)).put("video", true)
        }
        if (mux != null && !useMux && probeOk(mux.url, ua, mux.len)) {
            return JSONObject().put("url", tag(mux.url, ua)).put("video", true)
        }
        return null
    }

    private fun visionosMedia(videoId: String, maxHeight: Int): JSONObject? {
        visionosData(videoId, false)?.let { sd -> mediaFromStreamingData(sd, maxHeight, VISIONOS_UA, null)?.let { return it } }
        vdClear()
        visionosData(videoId, true)?.let { sd -> mediaFromStreamingData(sd, maxHeight, VISIONOS_UA, null)?.let { return it } }
        return null
    }

    private fun iosProducerMedia(videoId: String, maxHeight: Int): JSONObject? {
        val sd = iosProducerData(videoId) ?: return null
        return mediaFromStreamingData(sd, maxHeight, IOS_PRODUCER_UA, null)
    }

    /** Eski giriş: tam URL'den videoId çıkarır. */
    fun audioUrl(url: String): String? {
        val id = Regex("[?&]v=([^&]+)").find(url)?.groupValues?.get(1) ?: return null
        return audioUrlByVideoId(id)
    }

    /**
     * Watch sayfasını indirip `visitorData` çıkarır; yoksa null.
     * VISIONOS istemcisi visitorData'sız bot duvarına (LOGIN_REQUIRED) takılır;
     * sayfadan taze değerle çalışır (PC'de doğrulandı).
     */
    private fun fetchVisitorData(videoId: String): String? {
        vdCachedValue()?.let { return it }
        return try {
            val rq = Request.Builder()
                .url("https://music.youtube.com/watch?v=$videoId")
                .header("User-Agent", VISIONOS_UA)
                .header("Accept-Language", "en-US,en;q=0.9")
                .build()
            val html = client.newCall(rq).execute().use { it.body?.string() ?: "" }
            Regex("\"visitorData\":\"([^\"]+)\"").find(html)?.groupValues?.get(1)?.also { vdStore(it) }
        } catch (e: Throwable) {
            null
        }
    }

    /** Önbelleği atlayarak sayfadan taze visitorData al (deneme için). */
    private fun fetchVisitorDataFresh(videoId: String): String? {
        vdClear()
        return fetchVisitorData(videoId)
    }

    /**
     * VISIONOS istemcisiyle en yüksek bitrate'li ses adresini alır.
     * PO-token gerekmez (PC yt-dlp yolu); adres Range ile yoklanır, 206 değilse reddedilir.
     */
    private fun visionosAudioUrl(videoId: String): String? {
        var sd = visionosData(videoId, false)
        if (sd == null) {
            // Önbellekteki visitorData bayatlamış olabilir: bir kez taze sayfayla dene.
            vdClear()
            sd = visionosData(videoId, true) ?: return null
        }
        val best = pickAudio(sd, null, VISIONOS_UA) ?: return null
        return if (probeOk(best.url, VISIONOS_UA, best.len)) best.url else null
    }

    private fun visionosAudioUrlOnce(videoId: String, fresh: Boolean): String? {
        val sd = visionosData(videoId, fresh) ?: return null
        val best = pickAudio(sd, null, VISIONOS_UA) ?: return null
        return if (probeOk(best.url, VISIONOS_UA, best.len)) best.url else null
    }

    /** VISIONOS player yanıtından streamingData'yı al (ses ve video ortak yol). */
    private fun visionosData(videoId: String, fresh: Boolean): JSONObject? {
        return try {
            val vd = if (fresh) {
                // Tazeleme: önce önbelleği atla, sayfadan yeniden al.
                fetchVisitorDataFresh(videoId) ?: return null
            } else {
                fetchVisitorData(videoId) ?: return null
            }
            val cli = JSONObject()
            cli.put("clientName", "VISIONOS")
            cli.put("clientVersion", "1.02")
            cli.put("deviceMake", "Apple")
            cli.put("deviceModel", "RealityDevice17,1")
            cli.put("userAgent", VISIONOS_UA)
            cli.put("osName", "visionOS")
            cli.put("osVersion", "26.5.23O471")
            cli.put("hl", "en")
            cli.put("gl", "US")
            cli.put("visitorData", vd)
            val body = JSONObject()
            val ctx = JSONObject()
            ctx.put("client", cli)
            body.put("context", ctx)
            body.put("videoId", videoId)
            val pp = JSONObject()
            val cp = JSONObject()
            cp.put("vis", 0)
            cp.put("splay", false)
            pp.put("contentPlaybackContext", cp)
            body.put("playbackContext", pp)
            body.put("racyCheckOk", true)
            body.put("contentCheckOk", true)
            val rb = Request.Builder()
                .url("https://www.youtube.com/youtubei/v1/player?key=$ANDROID_KEY&prettyPrint=false")
                .post(body.toString().toRequestBody(null))
                .header("Content-Type", "application/json")
                .header("User-Agent", VISIONOS_UA)
                .header("X-YouTube-Client-Name", "101")
                .header("X-YouTube-Client-Version", "1.02")
                .header("X-Goog-Visitor-Id", vd)
                .header("Origin", "https://www.youtube.com")
                .header("Referer", "https://www.youtube.com/")
            val raw = client.newCall(rb.build()).execute().use { it.body?.string() ?: "" }
            val j = JSONObject(raw)
            val ps = j.optJSONObject("playabilityStatus")
            if (ps?.optString("status") == "LOGIN_REQUIRED") throw LoginRequired()
            return j.optJSONObject("streamingData")
        } catch (e: LoginRequired) {
            throw e
        } catch (e: Throwable) {
            null
        }
    }

    /** Adresin başı ve (uzunsa) ~1 MB sonrası iniyor mu? Kota 403'ünü oynatıcıya gitmeden yakalar. */
    private fun probeOk(url: String, ua: String, contentLength: Long): Boolean {
        // rqh=1: bu adres kotaya takılmış; yoklama 206 dönse bile oynatıcıda 403 verir
        // (PO-token yoksa). Başka istemci yolunu denemek için reddet.
        if (url.contains("rqh=1") && !url.contains("pot=")) {
            android.util.Log.d("FluxResolve", "FLUX adres rqh=1 (kota), reddedildi")
            return false
        }
        fun check(range: String): Int {
            return try {
                val rq = Request.Builder().url(url)
                    .header("Range", range)
                    .header("User-Agent", ua)
                    .build()
                client.newCall(rq).execute().use { it.code }
            } catch (e: Throwable) { -1 }
        }
        val first = check("bytes=0-0")
        android.util.Log.d("FluxResolve", "FLUX adres yoklama: kod=$first")
        if (first != 206 && first != 200) return false
        if (contentLength > 2_000_000L) {
            val mid = check("bytes=1000000-1000063")
            android.util.Log.d("FluxResolve", "FLUX adres yoklama(1MB): kod=$mid")
            if (mid != 206 && mid != 200) return false
        }
        return true
    }

    /**
     * IOS_PRODUCER istemcisiyle en yüksek bitrate'li ses adresini alır.
     * VISIONOS'un "kullanılamıyor" dediği (ör. çocuk) videolarda çalışır;
     * PO-token gerekmez, adresler kota 403 vermeden iner (yt-dlp 2026.12 yolu).
     */
    private fun iosProducerAudioUrl(videoId: String): String? {
        val sd = iosProducerData(videoId) ?: return null
        val best = pickAudio(sd, null, IOS_PRODUCER_UA) ?: return null
        return if (probeOk(best.url, IOS_PRODUCER_UA, best.len)) best.url else null
    }

    private fun iosProducerData(videoId: String): JSONObject? {
        return try {
            val vd = fetchVisitorData(videoId) ?: return null
            val cli = JSONObject()
            cli.put("clientName", "IOS_PRODUCER")
            cli.put("clientVersion", "0.147.945")
            cli.put("deviceMake", "Apple")
            cli.put("deviceModel", "iPhone16,2")
            cli.put("userAgent", IOS_PRODUCER_UA)
            cli.put("osName", "iPhone")
            cli.put("osVersion", "18.3.2.22D82")
            cli.put("hl", "en")
            cli.put("gl", "US")
            cli.put("visitorData", vd)
            val body = JSONObject()
            val ctx = JSONObject()
            ctx.put("client", cli)
            body.put("context", ctx)
            body.put("videoId", videoId)
            val pp = JSONObject()
            val cp = JSONObject()
            cp.put("vis", 0)
            cp.put("splay", false)
            pp.put("contentPlaybackContext", cp)
            body.put("playbackContext", pp)
            body.put("racyCheckOk", true)
            body.put("contentCheckOk", true)
            val rb = Request.Builder()
                .url("https://www.youtube.com/youtubei/v1/player?key=$ANDROID_KEY&prettyPrint=false")
                .post(body.toString().toRequestBody(null))
                .header("Content-Type", "application/json")
                .header("User-Agent", IOS_PRODUCER_UA)
                .header("X-YouTube-Client-Name", "92")
                .header("X-YouTube-Client-Version", "0.147.945")
                .header("X-Goog-Visitor-Id", vd)
                .header("Origin", "https://www.youtube.com")
                .header("Referer", "https://www.youtube.com/")
            val raw = client.newCall(rb.build()).execute().use { it.body?.string() ?: "" }
            val j = JSONObject(raw)
            val ps = j.optJSONObject("playabilityStatus")
            if (ps?.optString("status") == "LOGIN_REQUIRED") throw LoginRequired()
            return j.optJSONObject("streamingData")
        } catch (e: LoginRequired) {
            throw e
        } catch (e: Throwable) {
            null
        }
    }
    private fun innertubeAudioUrl(videoId: String, pot: String?, potVd: String?): String? {
        return try {
            // PC'de doğrulanan ayarlar (20.10.38); yeni sürüm adres vermiyor.
            val ver = "20.10.38"
            val body = JSONObject()
            val cli = JSONObject()
            cli.put("clientName", "ANDROID")
            cli.put("clientVersion", ver)
            cli.put("platform", "MOBILE")
            cli.put("clientFormFactor", "UNKNOWN_FORM_FACTOR")
            cli.put("hl", "en")
            cli.put("gl", "US")
            cli.put("androidSdkVersion", 33)
            cli.put("osName", "Android")
            cli.put("osVersion", "13")
            if (potVd != null) cli.put("visitorData", potVd)
            val ctx = JSONObject()
            ctx.put("client", cli)
            body.put("context", ctx)
            body.put("videoId", videoId)
            val pp = JSONObject()
            val cp = JSONObject()
            cp.put("vis", 0)
            cp.put("splay", false)
            pp.put("contentPlaybackContext", cp)
            body.put("playbackContext", pp)
            body.put("racyCheckOk", true)
            body.put("contentCheckOk", true)
            if (pot != null) {
                val sid = JSONObject()
                sid.put("poToken", pot)
                body.put("serviceIntegrityDimensions", sid)
            }

            val rb = Request.Builder()
                .url("https://www.youtube.com/youtubei/v1/player?key=$ANDROID_KEY&prettyPrint=false")
                .post(body.toString().toRequestBody(null))
                .header("Content-Type", "application/json")
                .header("User-Agent", UA)
                .header("X-YouTube-Client-Name", "3")
                .header("X-YouTube-Client-Version", ver)
                .header("Origin", "https://www.youtube.com")
                .header("Referer", "https://www.youtube.com/")
            if (potVd != null) rb.header("X-Goog-Visitor-Id", potVd)
            val req = rb.build()
            val raw = client.newCall(req).execute().use { it.body?.string() ?: "" }
            val j = JSONObject(raw)
            val ps = j.optJSONObject("playabilityStatus")
            if (ps?.optString("status") == "LOGIN_REQUIRED") throw LoginRequired()
            val sd = j.optJSONObject("streamingData") ?: run {
                android.util.Log.w("FluxResolve", "FLUX Innertube: streamingData yok, anahtarlar=${j.keys().asSequence().toList()}")
                return null
            }
            android.util.Log.d("FluxResolve", "FLUX streamingData anahtarları: ${sd.keys().asSequence().toList()} adaptif=${sd.optJSONArray("adaptiveFormats")?.length() ?: 0} sabr=${sd.has("serverAbrStreamingUrl")}")
            val arr = JSONArray()
            sd.optJSONArray("adaptiveFormats")?.let { for (i in 0 until it.length()) it.optJSONObject(i)?.let { f -> arr.put(f) } }
            sd.optJSONArray("formats")?.let { for (i in 0 until it.length()) it.optJSONObject(i)?.let { f -> arr.put(f) } }
            var best: Triple<Int, String, Long>? = null
            for (i in 0 until arr.length()) {
                val f = arr.optJSONObject(i) ?: continue
                val mime = f.optString("mimeType")
                var u = f.optString("url")
                if (!mime.startsWith("audio") || u.isEmpty()) continue
                val br = f.optInt("bitrate", 0)
                val len = f.optString("contentLength").toLongOrNull() ?: 0L
                if (pot != null && !u.contains("pot=")) {
                    u += (if (u.contains("?")) "&" else "?") + "pot=" + java.net.URLEncoder.encode(pot, "UTF-8")
                }
                if (best == null || br > best!!.first) best = Triple(br, u, len)
            }
            val u = best?.second
            // Adresin gerçekten indirilebildiğini anında yokla (baş + ~1 MB).
            if (u != null && !probeOk(u, UA, best!!.third)) return null
            if (u != null) tag(u, UA)
            u
        } catch (e: LoginRequired) {
            throw e
        } catch (e: Throwable) {
            null
        }
    }

    fun searchJson(query: String): String {
        initNp()
        val service = NewPipe.getService(0)
        val qh = service.searchQHFactory.fromQuery(query, emptyList(), "")
        val info = SearchInfo.getInfo(service, qh)
        val arr = JSONArray()
        var count = 0
        for (item in info.relatedItems) {
            if (item !is org.schabi.newpipe.extractor.stream.StreamInfoItem) continue
            val id = Regex("[?&]v=([^&]+)").find(item.url)?.groupValues?.get(1) ?: continue
            val o = JSONObject()
            o.put("id", id)
            o.put("title", item.name)
            o.put("artist", item.uploaderName)
            o.put("dur", item.duration)
            o.put("thumb", item.thumbnails.firstOrNull()?.url ?: "")
            o.put("url", item.url)
            arr.put(o)
            if (++count >= 30) break
        }
        return arr.toString()
    }
}

private class YtPick(val height: Int, val bitrate: Int, val url: String, val len: Long)

private class NpDownloader : Downloader() {
    private val client = OkHttpClient.Builder()
        .callTimeout(6, TimeUnit.SECONDS)
        .connectTimeout(5, TimeUnit.SECONDS)
        .readTimeout(6, TimeUnit.SECONDS)
        .followRedirects(true)
        .build()

    override fun execute(request: NpRequest): NpResponse {
        val body = request.dataToSend()?.toRequestBody(null)
        val rb = Request.Builder()
            .url(request.url())
            .method(request.httpMethod(), body)
        for ((k, values) in request.headers()) {
            for (v in values) rb.addHeader(k, v)
        }
        client.newCall(rb.build()).execute().use { r ->
            return NpResponse(
                r.code,
                r.message,
                r.headers.toMultimap(),
                r.body?.string() ?: "",
                r.request.url.toString()
            )
        }
    }
}
