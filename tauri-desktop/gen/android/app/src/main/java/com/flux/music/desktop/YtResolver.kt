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
    private const val ANDROID_KEY = "AIzaSyA8eiZmM1FaDVjRy-df2KTyQ_vz_yYM39w"
    private const val UA =
        "Mozilla/5.0 (Linux; Android 13; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36"
    private const val VISIONOS_UA =
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15"

    @Volatile
    private var npReady = false

    private val client = OkHttpClient.Builder()
        .connectTimeout(20, TimeUnit.SECONDS)
        .readTimeout(30, TimeUnit.SECONDS)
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

    /** videoId'den en yüksek bitrate'li ses adresini alır; olmazsa null. */
    fun audioUrlByVideoId(videoId: String, ctxForPo: android.content.Context? = null): String? {
        // 0) VISIONOS + taze visitorData (PO-token'sız, kota yok). PC yolu bu.
        visionosAudioUrl(videoId)?.let { return it }
        android.util.Log.w("FluxResolve", "FLUX VISIONOS başarısız, ANDROID yoluna düşüldü")
        // Token videoId'ye de bağlı: önceden basılmış token bu videoya geçersiz.
        // Hedef video için taze token bekle (WebView oynatıcısı basar).
        val pair = when {
            ctxForPo != null -> try {
                PoMinter.awaitFor(ctxForPo, videoId, 25_000)
            } catch (e: Throwable) {
                android.util.Log.e("FluxResolve", "FLUX PO bekleme hatası: ${e.message}")
                null
            }
            else -> PoMinter.currentFor(videoId)
        }
        if (pair != null) {
            innertubeAudioUrl(videoId, pair.first, pair.second)?.let { return it }
            android.util.Log.w("FluxResolve", "FLUX PO'lu çözüm başarısız, tokensıza düşüldü")
        }
        PoMinter.currentFor(videoId)?.let {
            innertubeAudioUrl(videoId, it.first, it.second)?.let { return it }
            android.util.Log.w("FluxResolve", "FLUX PO'lu tekrar başarısız")
        }
        innertubeAudioUrl(videoId, null, null)?.let { return it }
        return try {
            initNp()
            val info = org.schabi.newpipe.extractor.stream.StreamInfo
                .getInfo("https://www.youtube.com/watch?v=$videoId")
            info.audioStreams
                .filter { it.isUrl && it.content.isNotEmpty() }
                .maxByOrNull { it.averageBitrate }?.content
        } catch (e: Throwable) {
            android.util.Log.e("FluxResolve", "FLUX NewPipe yedeği de başarısız: " + e.javaClass.simpleName + ": " + e.message)
            null
        }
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
        return try {
            val rq = Request.Builder()
                .url("https://music.youtube.com/watch?v=$videoId")
                .header("User-Agent", VISIONOS_UA)
                .header("Accept-Language", "en-US,en;q=0.9")
                .build()
            val html = client.newCall(rq).execute().use { it.body?.string() ?: "" }
            Regex("\"visitorData\":\"([^\"]+)\"").find(html)?.groupValues?.get(1)
        } catch (e: Throwable) {
            android.util.Log.w("FluxResolve", "FLUX visitorData alınamadı: ${e.message}")
            null
        }
    }

    /**
     * VISIONOS istemcisiyle en yüksek bitrate'li ses adresini alır.
     * PO-token gerekmez (PC yt-dlp yolu); adres Range ile yoklanır, 206 değilse reddedilir.
     */
    private fun visionosAudioUrl(videoId: String): String? {
        return try {
            val vd = fetchVisitorData(videoId) ?: return null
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
            val status = ps?.optString("status") ?: "?"
            android.util.Log.d("FluxResolve", "FLUX VISIONOS durumu: $status ${ps?.optString("reason") ?: ""}")
            val sd = j.optJSONObject("streamingData") ?: return null
            val arr = JSONArray()
            sd.optJSONArray("adaptiveFormats")?.let { for (i in 0 until it.length()) it.optJSONObject(i)?.let { f -> arr.put(f) } }
            sd.optJSONArray("formats")?.let { for (i in 0 until it.length()) it.optJSONObject(i)?.let { f -> arr.put(f) } }
            var best: Pair<Int, String>? = null
            for (i in 0 until arr.length()) {
                val f = arr.optJSONObject(i) ?: continue
                val mime = f.optString("mimeType")
                val u = f.optString("url")
                if (!mime.startsWith("audio") || u.isEmpty()) continue
                val br = f.optInt("bitrate", 0)
                if (best == null || br > best!!.first) best = br to u
            }
            val u = best?.second ?: return null
            // Kota 403'ü erken yakala: adres gerçekten iniyor mu?
            val code = try {
                val rq = Request.Builder().url(u)
                    .header("Range", "bytes=0-1048575")
                    .header("User-Agent", VISIONOS_UA)
                    .build()
                client.newCall(rq).execute().use { it.code }
            } catch (e: Throwable) { -1 }
            android.util.Log.d("FluxResolve", "FLUX VISIONOS adres yoklama: kod=$code")
            if (code == 206 || code == 200) u else null
        } catch (e: Throwable) {
            android.util.Log.e("FluxResolve", "FLUX VISIONOS hatası: " + e.javaClass.simpleName + ": " + e.message)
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
            android.util.Log.d("FluxResolve", "FLUX Innertube(ilk 600): " + raw.take(600))
            val ps = j.optJSONObject("playabilityStatus")
            val status = ps?.optString("status") ?: "?"
            android.util.Log.d("FluxResolve", "FLUX Innertube durumu: $status ${ps?.optString("reason") ?: ""} streamVar=${j.has("streamingData")} pot=${pot != null}")
            val sd = j.optJSONObject("streamingData") ?: run {
                android.util.Log.w("FluxResolve", "FLUX Innertube: streamingData yok, anahtarlar=${j.keys().asSequence().toList()}")
                return null
            }
            android.util.Log.d("FluxResolve", "FLUX streamingData anahtarları: ${sd.keys().asSequence().toList()} adaptif=${sd.optJSONArray("adaptiveFormats")?.length() ?: 0} sabr=${sd.has("serverAbrStreamingUrl")}")
            val arr = JSONArray()
            sd.optJSONArray("adaptiveFormats")?.let { for (i in 0 until it.length()) it.optJSONObject(i)?.let { f -> arr.put(f) } }
            sd.optJSONArray("formats")?.let { for (i in 0 until it.length()) it.optJSONObject(i)?.let { f -> arr.put(f) } }
            var best: Pair<Int, String>? = null
            for (i in 0 until arr.length()) {
                val f = arr.optJSONObject(i) ?: continue
                val mime = f.optString("mimeType")
                var u = f.optString("url")
                if (!mime.startsWith("audio") || u.isEmpty()) continue
                val br = f.optInt("bitrate", 0)
                if (pot != null && !u.contains("pot=")) {
                    u += (if (u.contains("?")) "&" else "?") + "pot=" + java.net.URLEncoder.encode(pot, "UTF-8")
                }
                if (best == null || br > best!!.first) best = br to u
            }
            val u = best?.second
            android.util.Log.d("FluxResolve", "FLUX Innertube: " + if (u == null) "adres yok" else u.take(60) + " potVar=${u.contains("&pot=")}")
            // Adresin gerçekten indirilebildiğini anında yokla (1 blok).
            if (u != null) {
                val code = try {
                    val rq = Request.Builder().url(u)
                        .header("Range", "bytes=0-1048575")
                        .header("User-Agent", UA)
                        .build()
                    client.newCall(rq).execute().use { it.code }
                } catch (e: Throwable) {
                    -1
                }
                android.util.Log.d("FluxResolve", "FLUX adres yoklama: kod=$code")
            }
            u
        } catch (e: Throwable) {
            android.util.Log.e("FluxResolve", "FLUX Innertube hatası: " + e.javaClass.simpleName + ": " + e.message)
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

private class NpDownloader : Downloader() {
    private val client = OkHttpClient.Builder()
        .connectTimeout(20, TimeUnit.SECONDS)
        .readTimeout(30, TimeUnit.SECONDS)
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
