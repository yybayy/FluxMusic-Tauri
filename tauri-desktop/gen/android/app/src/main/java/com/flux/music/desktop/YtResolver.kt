package com.flux.music.desktop

import okhttp3.OkHttpClient
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONArray
import org.json.JSONObject
import org.schabi.newpipe.extractor.NewPipe
import org.schabi.newpipe.extractor.downloader.Downloader
import org.schabi.newpipe.extractor.downloader.Request
import org.schabi.newpipe.extractor.downloader.Response
import org.schabi.newpipe.extractor.search.SearchInfo
import org.schabi.newpipe.extractor.stream.StreamInfo
import org.schabi.newpipe.extractor.stream.StreamInfoItem
import java.util.concurrent.TimeUnit

/**
 * YouTube çözümleme (Android): yt-dlp Android'de çalışmadığı için NewPipeExtractor
 * kullanılır. Yalnızca doğrudan ses akışı adresi ve arama sonuçları alınır.
 */
object YtResolver {
    @Volatile
    private var ready = false

    private fun init() {
        if (ready) return
        synchronized(this) {
            if (ready) return
            NewPipe.init(NpDownloader())
            ready = true
        }
    }

    fun audioUrl(url: String): String? {
        init()
        val info = StreamInfo.getInfo(url)
        val streams = info.audioStreams
        val best = streams
            .filter { it.isUrl && it.content.isNotEmpty() }
            .maxByOrNull { it.averageBitrate }
        return best?.content
    }

    fun searchJson(query: String): String {
        init()
        val service = NewPipe.getService(0)
        val qh = service.searchQHFactory.fromQuery(query, emptyList(), "")
        val info = SearchInfo.getInfo(service, qh)
        val arr = JSONArray()
        var count = 0
        for (item in info.relatedItems) {
            if (item !is StreamInfoItem) continue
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

    override fun execute(request: Request): Response {
        val body = request.dataToSend()?.toRequestBody(null)
        val rb = okhttp3.Request.Builder()
            .url(request.url())
            .method(request.httpMethod(), body)
        for ((k, values) in request.headers()) {
            for (v in values) rb.addHeader(k, v)
        }
        client.newCall(rb.build()).execute().use { r ->
            return Response(
                r.code,
                r.message,
                r.headers.toMultimap(),
                r.body?.string() ?: "",
                r.request.url.toString()
            )
        }
    }
}
