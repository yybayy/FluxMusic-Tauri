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
    private var activityRef: java.lang.ref.WeakReference<android.app.Activity>? = null

    /** PO basımı için etkinlik bağlamı (WebView pencereye eklenmeli). */
    private fun poCtx(): Context? = activityRef?.get() ?: appContext

    private var watching = false

    @JvmStatic
    fun warmRestored(id: String): String {
        val ctx = poCtx() ?: return ""
        val cm = ctx.getSystemService(android.net.ConnectivityManager::class.java)
        if (cm.activeNetwork != null) YtResolver.warmRestored(id, ctx)
        return ""
    }

    @JvmStatic
    fun warmVisible(ids: String): String {
        YtResolver.warmVisible(ids, poCtx())
        return ""
    }

    fun init(context: Context) {
        appContext = context.applicationContext
        if (context is android.app.Activity) {
            activityRef = java.lang.ref.WeakReference(context)
        }
        if (android.os.Build.VERSION.SDK_INT >= 24 && !watching) {
            val cm = context.getSystemService(android.net.ConnectivityManager::class.java)
            runCatching {
                cm.registerDefaultNetworkCallback(object : android.net.ConnectivityManager.NetworkCallback() {
                    private var last: android.net.Network? = null
                    override fun onLost(network: android.net.Network) { if (last == network) last = null }
                    override fun onCapabilitiesChanged(network: android.net.Network, caps: android.net.NetworkCapabilities) {
                        if (!caps.hasCapability(android.net.NetworkCapabilities.NET_CAPABILITY_VALIDATED)) {
                            last = null
                        } else if (network != last) {
                            last = network
                            send(JSONObject().put("event", "network-ready").toString())
                        }
                    }
                })
                watching = true
            }
        }
        // JNI sınıf önbelleği: Java ana iş parçacığında sınıfı Rust'a tanıt.
        runCatching { nativeInit() }
        // PO-token basımı: açılışta başlat (seed video; hedef videoda tazelenir).
        poCtx()?.let { PoMinter.ensure(it) }
        Thread {
            while (true) {
                Thread.sleep(20 * 60 * 1000L)
                poCtx()?.let { PoMinter.ensure(it) }
            }
        }.apply { isDaemon = true }.start()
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
                    o.optLong("durMs", 0),
                    o.optString("audio", ""),
                    o.optBoolean("video", false),
                    o.optString("id", ""),
                    o.optLong("load"),
                    o.optLong("startMs")
                )
            }
            "preload" -> {
                PlaybackService.preload(
                    o.optString("url"),
                    o.optString("title"),
                    o.optString("artist"),
                    o.optString("art"),
                    o.optLong("durMs", 0),
                    o.optString("audio", ""),
                    o.optBoolean("video", false),
                    o.optString("id", ""),
                    o.optLong("load")
                )
            }
            "clearnext" -> PlaybackService.clearNext()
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

    /** YouTube parçasını çözer: PO-token'lı Innertube, tokensız, sonra NewPipe. */
    @JvmStatic
    fun resolveYt(videoId: String): String? {
        return try {
            // Token videoId'ye de bağlı: hedef video için taze token basılması gerekir.
            val u = YtResolver.audioUrlByVideoId(videoId, poCtx())
            u
        } catch (_: YtResolver.LoginRequired) {
            "LOGIN_REQUIRED"
        } catch (e: Throwable) {
            null
        }
    }

    /** YouTube araması: [{"id","title","artist","dur","thumb"}] JSON'u. */
    @JvmStatic
    fun searchYt(query: String): String =
        runCatching { YtResolver.searchJson(query) }.getOrElse { "[]" }

    /**
     * YouTube medya çözümleme: istek JSON'u {"id","video","height"} →
     * {"url","audio"?,"video"} JSON'u (video istenmezse ses adresi).
     */
    @JvmStatic
    fun resolveYtMedia(reqJson: String): String? {
        return try {
            val o = JSONObject(reqJson)
            YtResolver.resolveMedia(
                o.optString("id"),
                o.optBoolean("video", false),
                o.optInt("height", 720),
                poCtx()
            )
        } catch (_: YtResolver.LoginRequired) {
            "LOGIN_REQUIRED"
        } catch (e: Throwable) {
            null
        }
    }

    /** Video yüzeyi dikdörtgeni (WebView CSS pikseli + dpr). */
    @JvmStatic
    fun setVideoRect(json: String) {
        runCatching {
            val o = JSONObject(json)
            val a = activityRef?.get() as? MainActivity ?: return
            a.setVideoRect(
                o.optBoolean("visible", false),
                o.optInt("x", 0), o.optInt("y", 0),
                o.optInt("w", 0), o.optInt("h", 0),
                o.optDouble("dpr", 1.0)
            )
        }
    }

    /** Oynatıcı video en-boy oranını bildirdi. */
    @JvmStatic
    fun setVideoAspect(w: Int, h: Int) {
        runCatching {
            val a = activityRef?.get() as? MainActivity ?: return
            a.setVideoAspect(w, h)
        }
    }
}
