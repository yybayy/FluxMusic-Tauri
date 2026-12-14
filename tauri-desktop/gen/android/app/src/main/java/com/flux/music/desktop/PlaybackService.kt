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
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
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
        val durMs: Long = 0
    )

    // Şarkı meta verisinden beklenen süre (ms). HLS'te oynatıcı süresi
    // TIME_UNSET dönerse arayüz bu süreyle ilerler.
    @Volatile
    private var expectedDurMs: Long = 0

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
                    .setBufferDurationsMs(5_000, 20_000, 800, 500)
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
                setWakeMode(C.WAKE_MODE_NETWORK) // yalnızca çalarken etkin
                addListener(object : Player.Listener {
                    override fun onIsPlayingChanged(isPlaying: Boolean) {
                        Log.d(TAG, "FLUX durum: playing=$isPlaying")
                        emit("state", isPlaying)
                    }

                    override fun onPositionDiscontinuity(
                        oldPosition: Player.PositionInfo,
                        newPosition: Player.PositionInfo,
                        reason: Int
                    ) {
                        emitPos()
                    }

                    override fun onPlaybackStateChanged(state: Int) {
                        Log.d(TAG, "FLUX player hazırlık durumu: ${stateName(state)}")
                        emitState(state)
                        if (state == Player.STATE_ENDED) emitEnded()
                        if (state == Player.STATE_READY) emitPos()
                    }

                    override fun onPlayerError(error: PlaybackException) {
                        Log.e(TAG, "FLUX hata: ${error.errorCodeName} ${error.message}", error)
                        val o = JSONObject()
                        o.put("event", "player-error")
                        o.put("message", "Ses akışı açılamadı (" + error.errorCodeName + ")")
                        o.put("code", error.errorCodeName)
                        PlayerBridge.send(o.toString())
                    }

                    override fun onEvents(player: Player, events: Player.Events) {
                        if (player.playbackState == Player.STATE_READY) emitPos()
                    }
                })
            }
        player = p
        val openApp = PendingIntent.getActivity(
            this, 0,
            Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        val next = CommandButtonNext()
        val prev = CommandButtonPrev()
        session = MediaSession.Builder(this, p)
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
                        .setCustomLayout(listOf(prev.button, next.button))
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
        // Bildirim: önceki/sonraki düğmeleri + sistemin çalma çubuğu (seek).
        // İlerleme, geçen/toplam süre ve kapak MediaSession üzerinden senkron olur.
        provider = DefaultMediaNotificationProvider(this).apply {
            setSmallIcon(android.R.drawable.ic_media_play)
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
        Log.d(TAG, "FLUX akış adresi alındı: ${url.take(60)}… headers=${if (yt) "youtube" else "soundcloud"} potVar=${url.contains("&pot=")} uzunluk=${url.length}")
        return if (yt) mapOf(
            "User-Agent" to UA,
            "Origin" to "https://www.youtube.com",
            "Referer" to "https://www.youtube.com/",
            "Accept" to "*/*"
        ) else mapOf(
            "User-Agent" to UA_SC,
            "Origin" to "https://soundcloud.com",
            "Referer" to "https://soundcloud.com/",
            "Accept" to "*/*"
        )
    }

    /** Ana iş parçacığında çalışır: MediaItem + başlıklı veri kaynağı hazırla. */
    private fun loadNow(r: Req) {
        val p = player ?: run {
            pending = r
            return
        }
        if (r.url.isBlank()) {
            Log.e(TAG, "FLUX hata: akış adresi boş")
            PlayerBridge.send("{\"event\":\"player-error\",\"message\":\"Akış adresi bulunamadı\"}")
            return
        }
        expectedDurMs = r.durMs
        Log.d(TAG, "FLUX player hazır: ${r.title} — ${r.artist} (beklenen süre ${r.durMs} ms)")
        val headers = headersFor(r.url)
        // OkHttp veri kaynağı: ExoPlayer'ın dahili HttpURLConnection isteği bazı
        // adreslerde 403 veriyordu; OkHttp ile aynı adresler indirilebiliyor.
        val okClient = okhttp3.OkHttpClient.Builder()
            .connectTimeout(20, java.util.concurrent.TimeUnit.SECONDS)
            .readTimeout(30, java.util.concurrent.TimeUnit.SECONDS)
            .followRedirects(true)
            .build()
        val ds = androidx.media3.datasource.okhttp.OkHttpDataSource.Factory(okClient)
            .setUserAgent(headers["User-Agent"] ?: UA)
            .setDefaultRequestProperties(headers)
        val meta = MediaMetadata.Builder()
            .setTitle(r.title)
            .setArtist(r.artist)
            .setMediaType(MediaMetadata.MEDIA_TYPE_MUSIC)
            .setIsBrowsable(false)
            .apply { if (r.art.isNotEmpty()) setArtworkUri(Uri.parse(r.art)) }
            .build()
        val item = MediaItem.Builder().setUri(r.url).setMediaMetadata(meta).build()
        // URL'ye göre doğru kaynağı seç: progressive dosya ya da HLS (.m3u8).
        p.setMediaSource(DefaultMediaSourceFactory(ds).createMediaSource(item))
        p.prepare()
        Log.d(TAG, "FLUX prepare çağrıldı")
        // Kullanıcı çalmak istiyorsa hazırlıktan hemen sonra başlat (Rust "play" yolu
        // hazırlıktan önce gelebildiği için burada da uygulanır).
        if (r.play) p.play()
        Log.d(TAG, "FLUX prepare sonrası playWhenReady=" + p.playWhenReady)
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        val p = player
        if (p == null || !p.isPlaying) stopSelf()
    }

    override fun onDestroy() {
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
        private const val UA =
            "Mozilla/5.0 (Linux; Android 14; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) " +
                "Chrome/126.0.0.0 Mobile Safari/537.36"
        private const val UA_SC =
            "Mozilla/5.0 (Linux; Android 14; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) " +
                "Chrome/126.0.0.0 Mobile Safari/537.36"

        @Volatile
        var instance: PlaybackService? = null

        @Volatile
        private var pending: Req? = null

        fun ensureStarted(ctx: Context) {
            // Uygulama ön plandayken başlatılır; MediaSessionService çalma başlayınca
            // kendisi ön plan bildirimine geçer (startForegroundService 5 sn kuralı yok).
            runCatching {
                ctx.startService(Intent(ctx, PlaybackService::class.java))
            }.onFailure { Log.e(TAG, "FLUX hata: hizmet başlamadı", it) }
        }

        /** Rust'tan gelen yükleme isteği. Ana iş parçacığına postalanır. */
        fun load(ctx: Context, url: String, title: String, artist: String, art: String, play: Boolean = true, durMs: Long = 0) {
            Log.d(TAG, "FLUX yükleme istendi: $title (play=$play)")
            val req = Req(url, title, artist, art, play, durMs)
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
