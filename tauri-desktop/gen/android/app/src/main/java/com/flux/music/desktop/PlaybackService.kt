package com.flux.music.desktop

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.util.Log
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.ForwardingPlayer
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.common.VideoSize
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.source.MergingMediaSource
import android.view.TextureView
import androidx.media3.session.MediaSession
import androidx.media3.session.DefaultMediaNotificationProvider
import androidx.media3.session.MediaSessionService
import androidx.media3.session.SessionCommand
import org.json.JSONObject

/**
 * Ön plan MediaSessionService: Media3 ExoPlayer, bildirim/kilit ekranı kontrolleri,
 * ses odağı ve kulaklık çıkınca duraklatma.
 *
 * ÖNEMLİ: ExoPlayer'a yalnızca ana iş parçacığından dokunulabilir. Rust komutları
 * JNI iş parçacığından gelir; bu yüzden her komut [main] işleyicisine postalanır.
 * Hizmet henüz kurulmadıysa istek [pending] içinde bekler ve hizmet açılınca uygulanır.
 */
@androidx.media3.common.util.UnstableApi
class PlaybackService : MediaSessionService() {
    private val main = Handler(Looper.getMainLooper())
    private var player: ExoPlayer? = null
    private var session: MediaSession? = null
    private lateinit var provider: DefaultMediaNotificationProvider

    data class Req(
        val url: String,
        val title: String,
        val artist: String,
        val art: String,
        val play: Boolean = true,
        val durMs: Long = 0,
        val audio: String = "",
        val video: Boolean = false,
        val id: String = ""
    )

    // OkHttp bağlantı havuzu tüm yüklemelerde paylaşılır (şarkı geçişi hızlı olsun).
    private val okClient by lazy {
        okhttp3.OkHttpClient.Builder()
            .connectTimeout(6, java.util.concurrent.TimeUnit.SECONDS)
            .readTimeout(6, java.util.concurrent.TimeUnit.SECONDS)
            .addNetworkInterceptor { chain ->
                chain.proceed(chain.request()).also {
                    Log.d(TAG, "FLUX HTTP host=" + it.request.url.host + " kod=" + it.code)
                }
            }
            .followRedirects(true)
            .build()
    }

    // Şarkı meta verisinden beklenen süre (ms). HLS'te oynatıcı süresi
    // TIME_UNSET dönerse arayüz bu süreyle ilerler.
    @Volatile
    private var expectedDurMs: Long = 0
    @Volatile
    private var nextReq: Req? = null
    @Volatile
    private var currentReq: Req? = null
    @Volatile
    private var lastRetriedKey: String = ""
    @Volatile
    private var loadStartedAtMs: Long = 0L
    private val retryExec = java.util.concurrent.Executors.newSingleThreadExecutor()

    private fun effDur(): Long {
        val d = player?.duration ?: 0L
        return if (d > 0) d else expectedDurMs
    }

    override fun onCreate() {
        super.onCreate()
        instance = this
        val p = ExoPlayer.Builder(this)
            // Hızlı başlangıç: daha küçük tamponla çalmaya geç, arkada doldurmaya devam et.
            .setLoadControl(
                androidx.media3.exoplayer.DefaultLoadControl.Builder()
                    // Sadece ses: başlamak için 800 ms tampon beklemek şarkı
                    // geçişine boşluk ekliyordu. 120 ms yeterli; az gelirse
                    // ExoPlayer yeniden tamponlar (300 ms).
                    .setBufferDurationsMs(5_000, 20_000, 120, 300)
                    .build()
            )
            .build()
            .apply {
                setAudioAttributes(
                    AudioAttributes.Builder()
                        .setUsage(C.USAGE_MEDIA)
                        .setContentType(C.AUDIO_CONTENT_TYPE_MUSIC)
                        .build(),
                    true // ses odağı
                )
                setHandleAudioBecomingNoisy(true) // kulaklık çıkınca duraklat
                // Sıradaki parça listeye ekliyse ilk 5 sn önceden belleğe alınır;
                // parça bitince geçiş ağ beklemeden olur.
                setPreloadConfiguration(ExoPlayer.PreloadConfiguration(5_000_000L))
                setWakeMode(C.WAKE_MODE_NETWORK) // yalnızca çalarken etkin
                addListener(object : Player.Listener {
                    override fun onIsPlayingChanged(isPlaying: Boolean) {
                        Log.d(TAG, "FLUX durum: playing=$isPlaying")
                        emit("state", isPlaying)
                    }

                    override fun onMediaItemTransition(mediaItem: MediaItem?, reason: Int) {
                        if (reason == Player.MEDIA_ITEM_TRANSITION_REASON_AUTO && mediaItem != null) {
                            // Önceden hazırlanan sıradaki parçaya geçildi: eski parçayı
                            // listeden çıkar (geçerli öğe 0'da kalsın).
                            currentReq = nextReq?.takeIf { it.id == mediaItem.mediaId }
                            nextReq = null
                            lastRetriedKey = ""
                            Log.d(TAG, "FLUX otomatik geçiş: ${mediaItem.mediaMetadata.title} (${mediaItem.mediaId})")
                            val ev = JSONObject()
                            ev.put("event", "advanced")
                            ev.put("id", mediaItem.mediaId ?: "")
                            PlayerBridge.send(ev.toString())
                            main.post {
                                runCatching {
                                    val pl = player ?: return@post
                                    val cur = pl.currentMediaItemIndex
                                    if (cur > 0) pl.removeMediaItems(0, cur)
                                }
                            }
                        }
                    }

                    override fun onPositionDiscontinuity(
                        oldPosition: Player.PositionInfo,
                        newPosition: Player.PositionInfo,
                        reason: Int
                    ) {
                        emitPos()
                    }

                    override fun onPlaybackStateChanged(state: Int) {
                        if (state == Player.STATE_READY && loadStartedAtMs > 0L) {
                            Log.d(TAG, "FLUX ilk ses hazır: ms=${System.currentTimeMillis() - loadStartedAtMs}")
                            loadStartedAtMs = 0L
                        }
                        Log.d(TAG, "FLUX player hazırlık durumu: ${stateName(state)}")
                        emitState(state)
                        if (state == Player.STATE_ENDED) emitEnded()
                        if (state == Player.STATE_READY) emitPos()
                    }

                    override fun onPlayerError(error: PlaybackException) {
                        val c = error.cause
                        val httpCode = if (c is androidx.media3.datasource.HttpDataSource.InvalidResponseCodeException) c.responseCode else -1
                        Log.e(TAG, "FLUX http hata: kod=$httpCode")
                        val r = currentReq
                        val cleanVid = r?.id?.removePrefix("yt:") ?: ""
                        val retryKey = if (r != null) r.id.ifBlank { r.url } else ""
                        if ((httpCode in setOf(403, 410, 416) || c is java.io.IOException) && r != null && cleanVid.isNotBlank() && !r.id.startsWith("sc:") && !r.video && !r.url.startsWith("/") && lastRetriedKey != retryKey) {
                            lastRetriedKey = retryKey
                            val badClient = YtResolver.sourceOf(r.url)
                            val position = player?.currentPosition ?: 0L
                            retryExec.execute {
                                val fresh = runCatching {
                                    YtResolver.resolveAudioAlternate(cleanVid, badClient, applicationContext)
                                        ?: if (currentReq === r) YtResolver.audioUrlByVideoId(cleanVid, applicationContext) else null
                                }.getOrNull()
                                main.post {
                                    if (currentReq !== r || player == null) return@post
                                    if (!fresh.isNullOrBlank()) {
                                        loadNow(r.copy(url = fresh, play = player?.playWhenReady == true), isRetry = true)
                                        if (position > 0) player?.seekTo(position)
                                    } else reportFailure()
                                }
                            }
                            return
                        }
                        if (r != null && lastRetriedKey == retryKey) YtResolver.invalidate(cleanVid)
                        reportFailure()
                    }

                    override fun onEvents(player: Player, events: Player.Events) {
                        if (player.playbackState == Player.STATE_READY) emitPos()
                    }

                    override fun onVideoSizeChanged(videoSize: VideoSize) {
                        if (videoSize.width > 0 && videoSize.height > 0) {
                            PlayerBridge.setVideoAspect(videoSize.width, videoSize.height)
                        }
                    }
                })
            }
        player = p
        videoView?.let { runCatching { p.setVideoTextureView(it) } }
        val openApp = PendingIntent.getActivity(
            this, 0,
            Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        val sessionPlayer = object : ForwardingPlayer(p) {
            override fun getAvailableCommands(): Player.Commands =
                super.getAvailableCommands().buildUpon()
                    .add(Player.COMMAND_SEEK_TO_NEXT)
                    .add(Player.COMMAND_SEEK_TO_PREVIOUS)
                    .add(Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM)
                    .add(Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM)
                    .build()

            override fun isCommandAvailable(command: Int): Boolean =
                command == Player.COMMAND_SEEK_TO_NEXT ||
                    command == Player.COMMAND_SEEK_TO_PREVIOUS ||
                    command == Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM ||
                    command == Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM ||
                    super.isCommandAvailable(command)

            override fun hasNextMediaItem(): Boolean = true
            override fun hasPreviousMediaItem(): Boolean = true

            override fun seekToNext() {
                PlayerBridge.send("{\"event\":\"next-request\"}")
            }

            override fun seekToNextMediaItem() {
                PlayerBridge.send("{\"event\":\"next-request\"}")
            }

            override fun seekToPrevious() {
                PlayerBridge.send("{\"event\":\"prev-request\"}")
            }

            override fun seekToPreviousMediaItem() {
                PlayerBridge.send("{\"event\":\"prev-request\"}")
            }
        }
        val next = CommandButtonNext()
        val prev = CommandButtonPrev()
        session = MediaSession.Builder(this, sessionPlayer)
            .setCallback(object : MediaSession.Callback {
                override fun onConnect(
                    session: MediaSession,
                    controller: MediaSession.ControllerInfo
                ): MediaSession.ConnectionResult {
                    val result = super.onConnect(session, controller)
                    return MediaSession.ConnectionResult.AcceptedResultBuilder(session)
                        .setAvailableSessionCommands(
                            result.availableSessionCommands
                                .buildUpon()
                                .add(next.command)
                                .add(prev.command)
                                .build()
                        )
                        .build()
                }

                override fun onCustomCommand(
                    session: MediaSession,
                    controller: MediaSession.ControllerInfo,
                    customCommand: SessionCommand,
                    args: Bundle
                ): com.google.common.util.concurrent.ListenableFuture<androidx.media3.session.SessionResult> {
                    when (customCommand.customAction) {
                        ACTION_NEXT -> PlayerBridge.send("{\"event\":\"next-request\"}")
                        ACTION_PREV -> PlayerBridge.send("{\"event\":\"prev-request\"}")
                    }
                    return com.google.common.util.concurrent.Futures.immediateFuture(
                        androidx.media3.session.SessionResult(androidx.media3.session.SessionResult.RESULT_SUCCESS)
                    )
                }
            })
            .setSessionActivity(openApp)
            .build()
        // Bildirim: standart MediaSession sonraki/önceki + FluxMusic küçük ikonu.
        provider = DefaultMediaNotificationProvider(this).apply {
            setSmallIcon(R.drawable.ic_stat_flux)
        }
        setMediaNotificationProvider(provider)
        // KRİTİK: Oturumu hizmete kaydet. MediaNotificationManager ancak addSession
        // sonrası bildirim denetleyicisini bağlar; kayıt yoksa bildirim hiç oluşmaz
        // (denetleyici listesinde oturum görünür ama bildirim mesajı çıkmaz).
        session?.let { addSession(it) }
        // Hizmet açılmadan gelen yükleme isteği varsa şimdi uygula.
        pending?.let {
            pending = null
            loadNow(it)
        }
        // Konum/süre akışı: Rust ve arayüz ilerlemeyi görsün (500 ms).
        main.postDelayed(ticker, 500)
    }

    private val ticker = object : Runnable {
        override fun run() {
            val p = player
            // Konum akışı: çalarken 500 ms (2/sn). Duraklatılınca gönderme;
            // denetim aralığını uzat (pil). Bildirim ilerlemesi MediaSession'da.
            if (p != null && p.isPlaying) {
                emitPos()
                main.postDelayed(this, 500)
            } else {
                main.postDelayed(this, 2000)
            }
        }
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? = session

    private fun emit(end: String, v: Boolean) {
        PlayerBridge.send("{\"event\":\"$end\",\"data\":$v}")
    }

    private fun emitState(state: Int) {
        val o = JSONObject()
        o.put("event", "player-state")
        o.put("state", stateName(state))
        o.put("dur", effDur())
        o.put("pos", player?.currentPosition ?: 0)
        PlayerBridge.send(o.toString())
    }

    private fun emitEnded() {
        PlayerBridge.send("{\"event\":\"end-file\",\"reason\":\"eof\"}")
    }

    private fun emitPos() {
        val p = player ?: return
        val o = JSONObject()
        o.put("event", "status")
        o.put("pos", p.currentPosition)
        o.put("dur", effDur())
        o.put("playing", p.isPlaying)
        PlayerBridge.send(o.toString())
    }

    /** Akış adresine göre başlıklar: YouTube ve SoundCloud farklı başlık ister. */
    private fun headersFor(url: String): Map<String, String> {
        val yt = url.contains("googlevideo") || url.contains("youtube")
        if (yt) {
            // YtResolver'ın ürettiği adresleri çözen istemcinin UA'sı ile ve
            // yalnızca UA ile iste: yoklama da böyle yapıyor; Origin/Referer
            // eklemek bazı googlevideo akışlarında 403'e yol açıyor.
            // Önce önbellekteki resolver UA'sı, yoksa URL'deki c= parametresinden çıkarım.
            val tagged = YtResolver.uaForSmart(url)
            if (tagged != null) {
                Log.d(TAG, "FLUX başlık: istemci UA eşleşti")
                return mapOf("User-Agent" to tagged)
            }
            Log.d(TAG, "FLUX başlık: varsayılan youtube UA (Origin/Referer yok)")
            return mapOf("User-Agent" to UA, "Accept" to "*/*")
        }
        return mapOf(
            "User-Agent" to UA_SC,
            "Origin" to "https://soundcloud.com",
            "Referer" to "https://soundcloud.com/",
            "Accept" to "*/*"
        )
    }

    /** Ana iş parçacığında çalışır: MediaItem + başlıklı veri kaynağı hazırla. */
    private fun reportFailure() {
        PlayerBridge.send(JSONObject().put("event", "player-error")
            .put("message", "Ses akışı açılamadı").toString())
    }

    private fun loadNow(r: Req, isRetry: Boolean = false) {
        val p = player ?: run {
            pending = r
            return
        }
        if (r.url.isBlank()) {
            Log.e(TAG, "FLUX hata: akış adresi boş")
            PlayerBridge.send("{\"event\":\"player-error\",\"message\":\"Akış adresi bulunamadı\"}")
            return
        }
        if (!isRetry) lastRetriedKey = ""
        nextReq = null
        currentReq = r
        loadStartedAtMs = System.currentTimeMillis()
        expectedDurMs = r.durMs
        Log.d(TAG, "FLUX player hazır: ${r.title} — ${r.artist} (beklenen süre ${r.durMs} ms)")
        // Video yüzeyi: yalnız video akışlarında bağla; ses parçalarında bırak.
        if (r.video) videoView?.let { runCatching { p.setVideoTextureView(it) } }
        else runCatching { p.clearVideoSurface() }
        p.setMediaSource(buildSource(r))
        p.prepare()
        Log.d(TAG, "FLUX prepare çağrıldı")
        // Kullanıcı çalmak istiyorsa hazırlıktan hemen sonra başlat (Rust "play" yolu
        // hazırlıktan önce gelebildiği için burada da uygulanır).
        p.playWhenReady = r.play
        Log.d(TAG, "FLUX prepare sonrası playWhenReady=" + p.playWhenReady)
    }

    /** Akış adresinden Media3 kaynağı üretir (progressive/HLS; video+ses ayrıysa birleşik). */
    private fun buildSource(r: Req): androidx.media3.exoplayer.source.MediaSource {
        val headers = headersFor(r.url)
        val isLocal = r.url.startsWith("/") || r.url.startsWith("file://")
        val mediaUri = if (r.url.startsWith("/")) Uri.fromFile(java.io.File(r.url)) else Uri.parse(r.url)
        val okDs = androidx.media3.datasource.okhttp.OkHttpDataSource.Factory(okClient)
            .setUserAgent(headers["User-Agent"] ?: UA)
            .setDefaultRequestProperties(headers)
        // Yerel indirilen dosyalar için DefaultDataSource (FileDataSource + OkHttp) kullan.
        val ds: androidx.media3.datasource.DataSource.Factory =
            if (isLocal) androidx.media3.datasource.DefaultDataSource.Factory(this, okDs) else okDs
        val meta = MediaMetadata.Builder()
            .setTitle(r.title)
            .setArtist(r.artist)
            .setMediaType(MediaMetadata.MEDIA_TYPE_MUSIC)
            .setIsBrowsable(false)
            .apply {
                if (r.art.isNotEmpty()) {
                    setArtworkUri(if (r.art.startsWith("/")) Uri.fromFile(java.io.File(r.art)) else Uri.parse(r.art))
                }
            }
            .build()
        val item = MediaItem.Builder().setUri(mediaUri).setMediaId(r.id).setMediaMetadata(meta).build()
        // URL'ye göre doğru kaynağı seç: progressive dosya ya da HLS (.m3u8).
        // Video kalitesi ile ses ayrı akışlardaysa Media3 ikisini tek zaman
        // çizelgesinde birleştirir (MergingMediaSource).
        val factory = DefaultMediaSourceFactory(ds)
        if (!isLocal && !r.video && !r.id.startsWith("sc:")) {
            // Retry with a new signed stream instead of backing off on a rejected one.
            factory.setLoadErrorHandlingPolicy(androidx.media3.exoplayer.upstream.DefaultLoadErrorHandlingPolicy(0))
        }
        return if (r.audio.isNotBlank()) {
            val audioItem = MediaItem.Builder().setUri(r.audio).setMediaId(r.id).setMediaMetadata(meta).build()
            MergingMediaSource(factory.createMediaSource(item), factory.createMediaSource(audioItem))
        } else {
            factory.createMediaSource(item)
        }
    }

    /** Sıradaki parçayı oynatıcının listesine ekler (ön yükleme için). */
    private fun setNextNow(r: Req) {
        val p = player ?: return
        if (r.url.isBlank()) return
        val cur = p.currentMediaItemIndex
        // Aynı parça zaten sıradaysa yeniden ekleme (prefetch iki kez çağırabilir).
        if (p.mediaItemCount > cur + 1) {
            val existing = p.getMediaItemAt(cur + 1)
            if (r.id.isNotEmpty() && existing.mediaId == r.id) return
        }
        runCatching {
            if (p.mediaItemCount > cur + 1) {
                p.removeMediaItems(cur + 1, p.mediaItemCount - (cur + 1))
            }
            nextReq = r
            p.addMediaSource(cur + 1, buildSource(r))
            // Oynatıcı zaten hazırsa prepare() yeniden tamponlamaya yol açabilir;
            // yalnızca boştaysa hazırla.
            if (p.playbackState == Player.STATE_IDLE) p.prepare()
        }.onFailure { Log.e(TAG, "FLUX ön yükleme hatası") }
        Log.d(TAG, "FLUX sıradaki ön yüklendi: ${r.title}")
    }

    /** Sıradaki parça listesini temizle (tekrar tek parça / kuyruk sonu). */
    private fun clearNextNow() {
        val p = player ?: return
        runCatching {
            val cur = p.currentMediaItemIndex
            if (p.mediaItemCount > cur + 1) {
                p.removeMediaItems(cur + 1, p.mediaItemCount - (cur + 1))
            }
        }
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        val p = player
        if (p == null || !p.isPlaying) stopSelf()
    }

    override fun onDestroy() {
        currentReq = null
        retryExec.shutdownNow()
        main.removeCallbacksAndMessages(null)
        session?.release()
        session = null
        player?.release()
        player = null
        instance = null
        super.onDestroy()
    }

    companion object {
        private const val TAG = "FluxPlayer"
        internal const val UA =
            "Mozilla/5.0 (Linux; Android 14; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) " +
                "Chrome/126.0.0.0 Mobile Safari/537.36"
        private const val UA_SC =
            "Mozilla/5.0 (Linux; Android 14; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) " +
                "Chrome/126.0.0.0 Mobile Safari/537.36"

        @Volatile
        var instance: PlaybackService? = null

        @Volatile
        private var pending: Req? = null

        // MainActivity'nin ekran üstü video yüzeyi (TextureView).
        @Volatile
        var videoView: TextureView? = null

        fun ensureStarted(ctx: Context) {
            // Uygulama ön plandayken başlatılır; MediaSessionService çalma başlayınca
            // kendisi ön plan bildirimine geçer (startForegroundService 5 sn kuralı yok).
            runCatching {
                ctx.startService(Intent(ctx, PlaybackService::class.java))
            }.onFailure { Log.e(TAG, "FLUX hata: hizmet başlamadı", it) }
        }

        /** Rust'tan gelen yükleme isteği. Ana iş parçacığına postalanır. */
        fun load(ctx: Context, url: String, title: String, artist: String, art: String, play: Boolean = true, durMs: Long = 0, audio: String = "", video: Boolean = false, id: String = "") {
            Log.d(TAG, "FLUX yükleme istendi: $title (play=$play, video=$video, sesAyri=${audio.isNotEmpty()})")
            val req = Req(url, title, artist, art, play, durMs, audio, video, id)
            val svc = instance
            if (svc == null) {
                pending = req
                ensureStarted(ctx)
            } else {
                svc.main.post { svc.loadNow(req) }
            }
        }

        private fun onMain(f: (PlaybackService) -> Unit) {
            val svc = instance ?: return
            svc.main.post { f(svc) }
        }

        /** Rust'tan gelen sıradaki parça: oynatıcı listesine eklenip önceden belleğe alınır. */
        fun preload(
            url: String, title: String, artist: String, art: String,
            durMs: Long = 0, audio: String = "", video: Boolean = false, id: String = ""
        ) {
            val req = Req(url, title, artist, art, true, durMs, audio, video, id)
            onMain { svc -> svc.setNextNow(req) }
        }

        /** Sıradaki parça ön yüklemesini kaldır. */
        fun clearNext() = onMain { svc -> svc.clearNextNow() }

        fun play() = onMain {
            Log.d(TAG, "FLUX play komutu geldi")
            val p = it.player
            if (p == null) {
                Log.e(TAG, "FLUX hata: player yok")
            } else {
                p.play()
                Log.d(TAG, "FLUX playWhenReady=" + p.playWhenReady + " state=" + stateName(p.playbackState))
            }
        }
        fun pause() = onMain { it.player?.pause() }
        fun stopNow() = onMain { it.player?.stop() }
        fun seek(ms: Long) = onMain { it.player?.seekTo(ms) }
        fun setSpeed(v: Float) = onMain { it.player?.setPlaybackSpeed(v.coerceIn(0.5f, 2.0f)) }
        fun setVolume(v: Int) = onMain { it.player?.volume = (v / 100f).coerceIn(0f, 1.3f) }

        /** WebView üstü video yüzeyini bağla. */
        fun attachVideoView(v: TextureView?) {
            videoView = v
            onMain { svc -> runCatching { svc.player?.setVideoTextureView(v) } }
        }
    }
}

private fun stateName(state: Int): String = when (state) {
    Player.STATE_IDLE -> "idle"
    Player.STATE_BUFFERING -> "buffering"
    Player.STATE_READY -> "ready"
    Player.STATE_ENDED -> "ended"
    else -> "?"
}

private const val ACTION_NEXT = "com.flux.music.NEXT"
private const val ACTION_PREV = "com.flux.music.PREV"

private class CommandButtonNext {
    val command = SessionCommand(ACTION_NEXT, Bundle())
    val button = androidx.media3.session.CommandButton.Builder()
        .setDisplayName("Sonraki")
        .setIconResId(android.R.drawable.ic_media_next)
        .setSessionCommand(command)
        .build()
}

private class CommandButtonPrev {
    val command = SessionCommand(ACTION_PREV, Bundle())
    val button = androidx.media3.session.CommandButton.Builder()
        .setDisplayName("Önceki")
        .setIconResId(android.R.drawable.ic_media_previous)
        .setSessionCommand(command)
        .build()
}
