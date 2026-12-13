package com.flux.music.desktop

import android.content.Context
import android.content.Intent
import org.json.JSONObject

/**
 * Rust çekirdeği ↔ Kotlin oynatma köprüsü.
 *
 * Rust, JNI üzerinden [command] çağırır; Kotlin, konum/bitiş olaylarını
 * [nativeEvent] ile Rust'a geri bildirir. Oynatma mantığı (sıra, öneri)
 * Rust'ta kalır; burada yalnızca Media3 ExoPlayer ve MediaSessionService var.
 */
object PlayerBridge {
    private var appContext: Context? = null

    fun init(context: Context) {
        appContext = context.applicationContext
        // Teşhis: uygulama içinden DNS çözümü (sorun ağ mı, ad çözümü mü?).
        Thread {
            for (h in listOf("www.youtube.com", "youtubei.googleapis.com", "soundcloud.com")) {
                try {
                    val a = java.net.InetAddress.getAllByName(h)
                    android.util.Log.d("FluxDns", "FLUX DNS $h -> " + a.joinToString())
                } catch (e: Throwable) {
                    android.util.Log.e("FluxDns", "FLUX DNS $h -> " + e.javaClass.simpleName + ": " + e.message)
                }
            }
        }.start()
        // JNI sınıf önbelleği: Java ana iş parçacığında sınıfı Rust'a tanıt.
        runCatching { nativeInit() }
    }

    private external fun nativeInit()

    /** Android bildirimi (Toast). Rust'tan çağrılır; ana iş parçacığına gider. */
    @JvmStatic
    fun toast(msg: String) {
        val ctx = appContext ?: return
        android.os.Handler(android.os.Looper.getMainLooper()).post {
            runCatching {
                android.widget.Toast.makeText(ctx, msg, android.widget.Toast.LENGTH_LONG).show()
            }
        }
    }

    /** Rust'tan gelen komut (JSON dizesi). */
    @JvmStatic
    fun command(json: String) {
        val ctx = appContext ?: return
        val o = runCatching { JSONObject(json) }.getOrNull() ?: return
        android.util.Log.d("FluxBridge", "FLUX komut: " + o.optString("cmd"))
        when (o.optString("cmd")) {
            "load" -> {
                PlaybackService.load(
                    ctx,
                    o.optString("url"),
                    o.optString("title"),
                    o.optString("artist"),
                    o.optString("art"),
                    o.optBoolean("play", true),
                    o.optLong("durMs", 0)
                )
            }
            "play" -> PlaybackService.play()
            "pause" -> PlaybackService.pause()
            "stop" -> PlaybackService.stopNow()
            "seek" -> PlaybackService.seek(o.optLong("ms", 0))
            "speed" -> PlaybackService.setSpeed(o.optDouble("v", 1.0).toFloat())
            "volume" -> PlaybackService.setVolume(o.optInt("v", 100))
        }
    }

    /** Rust'a olay gönderir (JNI, Rust'ta dışa aktarılmış `nativeEvent`). */
    @JvmStatic
    fun send(json: String) {
        runCatching { nativeEvent(json) }
    }

    private external fun nativeEvent(json: String)

    /** Hesap girişi penceresini açar (youtube | soundcloud). */
    @JvmStatic
    fun openLogin(service: String) {
        val ctx = appContext ?: return
        val i = Intent(ctx, LoginActivity::class.java)
        i.putExtra(LoginActivity.EXTRA_SERVICE, service)
        i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        runCatching { ctx.startActivity(i) }
    }

    /** Çıkış: giriş penceresinin çerezlerini siler (tekrar giriş istenir). */
    @JvmStatic
    fun clearLoginCookies() {
        runCatching {
            val cm = android.webkit.CookieManager.getInstance()
            cm.removeAllCookies(null)
            cm.flush()
        }
    }

    /** YouTube parçasını NewPipeExtractor ile çözer: doğrudan ses akışı adresi. */
    @JvmStatic
    fun resolveYt(videoId: String): String? = try {
        val u = YtResolver.audioUrl("https://www.youtube.com/watch?v=$videoId")
        android.util.Log.d("FluxResolve", "FLUX çözümleme tamam: ${if (u == null) "adres yok" else u.take(60)}")
        u
    } catch (e: Throwable) {
        android.util.Log.e("FluxResolve", "FLUX çözümleme hatası: " + e.javaClass.simpleName + ": " + e.message, e)
        null
    }

    /** YouTube araması: [{"id","title","artist","dur","thumb"}] JSON'u. */
    @JvmStatic
    fun searchYt(query: String): String =
        runCatching { YtResolver.searchJson(query) }.getOrElse { "[]" }
}
