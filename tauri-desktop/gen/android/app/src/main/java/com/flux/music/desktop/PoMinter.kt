package com.flux.music.desktop

import android.app.Activity
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.view.ViewGroup

/**
 * PO-token basımı: YouTube'un kendi web oynatıcısı BotGuard ile token üretir.
 *
 * Gizli WebView (pencereye 1x1 eklenir, saydam) izleme sayfasını açar; oynatıcı
 * gerçekten oynatılır. Token yalnızca `videoplayback` (medya) isteklerindeki
 * `pot=` parametresinden kabul edilir; altyazı (timedtext) token'ı GVS'de
 * geçersizdir. Token videoId'ye de bağlıdır; [currentFor] bunu uygular.
 */
object PoMinter {
    private const val UA =
        "Mozilla/5.0 (Linux; Android 14; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) " +
            "Chrome/126.0.0.0 Mobile Safari/537.36"
    private const val SEED_VIDEO = "dQw4w9WgXcQ"
    private const val TTL_MS = 15 * 60 * 1000L
    private const val TIMEOUT_MS = 15_000L
    private const val POLL_MS = 500L

    @Volatile private var token: String? = null
    @Volatile private var visitorData: String? = null
    @Volatile private var tokenVideo: String? = null
    @Volatile private var mintedAt: Long = 0
    @Volatile private var minting = false
    private val lock = Object()

    fun current(): Pair<String, String>? = currentFor(null)

    fun currentFor(videoId: String?): Pair<String, String>? {
        val t = token ?: return null
        val vd = visitorData ?: return null
        if (System.currentTimeMillis() - mintedAt > TTL_MS) return null
        if (videoId != null && tokenVideo != videoId) return null
        return t to vd
    }

    fun ensure(ctx: Context) = ensureFor(ctx, SEED_VIDEO)

    fun ensureFor(ctx: Context, videoId: String) {
        if (currentFor(videoId) != null) return
        synchronized(lock) {
            if (minting) return
            minting = true
        }
        Handler(Looper.getMainLooper()).post {
            runCatching { mint(ctx, videoId) }.onFailure {
                android.util.Log.e("FluxPo", "FLUX PO basım hatası: ${it.message}")
                synchronized(lock) { minting = false }
            }
        }
    }

    /** Belirli video için token'ı senkron bekler (zaman aşımı ile). */
    fun awaitFor(ctx: Context, videoId: String, timeoutMs: Long): Pair<String, String>? {
        ensureFor(ctx, videoId)
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            currentFor(videoId)?.let { return it }
            Thread.sleep(300)
        }
        return currentFor(videoId)
    }

    private val POT_RE = Regex("""[?&]pot=([^&]+)""")

    private fun mint(ctx: Context, seedVideo: String) {
        android.util.Log.d("FluxPo", "FLUX PO basımı başlatılıyor ($seedVideo)")
        val main = Handler(Looper.getMainLooper())
        var web: WebView? = null
        var done = false
        val deadline = System.currentTimeMillis() + TIMEOUT_MS

        fun finish(pot: String?, vd: String?) {
            if (done) return
            done = true
            main.removeCallbacksAndMessages(null)
            if (pot != null && vd != null) {
                synchronized(lock) {
                    token = pot
                    visitorData = vd
                    tokenVideo = seedVideo
                    mintedAt = System.currentTimeMillis()
                }
                android.util.Log.d("FluxPo", "FLUX PO basıldı ($seedVideo, ${pot.length} karakter)")
            } else {
                android.util.Log.w("FluxPo", "FLUX PO basılamadı (zaman aşımı)")
            }
            synchronized(lock) { minting = false }
            runCatching {
                val w = web
                if (w != null) {
                    (w.parent as? ViewGroup)?.removeView(w)
                    w.stopLoading()
                    w.destroy()
                }
            }
            web = null
        }

        var pollOnce: () -> Unit = {}
        val hook = """
            (function(){if(window.__potHook)return;window.__potHook=1;window.__potVp=null;
            function scan(u){try{if(!u)return;var s=(typeof u==='string')?u:((u&&u.url)||'');
            if(s.indexOf('videoplayback')<0)return;
            var m=s.match(/[?&]pot=([^&]+)/);if(m&&m[1])window.__potVp=decodeURIComponent(m[1]);}catch(e){}}
            var of=window.fetch;if(of){window.fetch=function(i){scan(i);return of.apply(this,arguments);};};
            var oo=XMLHttpRequest.prototype.open;XMLHttpRequest.prototype.open=function(m2,u){scan(u);return oo.apply(this,arguments);};
            if(navigator.sendBeacon){var ob=navigator.sendBeacon.bind(navigator);
            navigator.sendBeacon=function(u,d){scan(u);return ob(u,d);};}
            })();
        """.trimIndent()

        val w = WebView(ctx).apply {
            alpha = 0f
            layoutParams = ViewGroup.LayoutParams(1, 1)
            settings.apply {
                javaScriptEnabled = true
                domStorageEnabled = true
                databaseEnabled = true
                userAgentString = UA
                mediaPlaybackRequiresUserGesture = false
                setSupportMultipleWindows(false)
                javaScriptCanOpenWindowsAutomatically = true
                cacheMode = WebSettings.LOAD_DEFAULT
                if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.O) {
                    safeBrowsingEnabled = false
                }
            }
            webChromeClient = android.webkit.WebChromeClient()
            webViewClient = object : WebViewClient() {
                override fun onPageFinished(view: WebView, url: String) {
                    android.util.Log.d("FluxPo", "FLUX sayfa yüklendi: ${url.take(60)}")
                    runCatching { view.evaluateJavascript(hook, null) }
                    main.postDelayed({ pollOnce() }, 300)
                }
                override fun onReceivedError(
                    view: WebView,
                    request: WebResourceRequest,
                    error: android.webkit.WebResourceError
                ) {
                    android.util.Log.w("FluxPo", "FLUX sayfa hatası: ${error.errorCode} ${error.description} ${request.url}")
                }
                override fun shouldInterceptRequest(
                    view: WebView,
                    request: WebResourceRequest
                ): android.webkit.WebResourceResponse? {
                    val url = request.url?.toString() ?: return null
                    val m = POT_RE.find(url) ?: return null
                    val isVp = url.contains("videoplayback")
                    android.util.Log.d("FluxPo", "FLUX pot istek: vp=$isVp ${url.take(90)}")
                    if (!isVp) return null
                    val pot = runCatching { android.net.Uri.decode(m.groupValues[1]) }.getOrNull()
                        ?: return null
                    main.post {
                        if (done) return@post
                        val vdJs = "(function(){try{var d=(window.ytcfg&&window.ytcfg.data_)?window.ytcfg.data_:{};" +
                            "var g=(window.ytcfg&&window.ytcfg.get)?function(k){return window.ytcfg.get(k);}:function(){return null;};" +
                            "return d.VISITOR_DATA||g('VISITOR_DATA')||'';}catch(e){return '';}})();"
                        runCatching {
                            view.evaluateJavascript(vdJs) { r ->
                                val vd = r?.trim('"')?.takeIf { it.isNotEmpty() }
                                if (vd != null) finish(pot, vd)
                            }
                        }
                    }
                    return null
                }
            }
        }
        web = w
        // WebView pencereye bağlı değilse oynatıcı medyayı başlatmayabilir.
        if (ctx is Activity) {
            runCatching {
                (ctx.window.decorView as ViewGroup).addView(
                    w,
                    ViewGroup.LayoutParams(1, 1)
                )
            }
        }
        runCatching { w.addJavascriptInterface(JsBridge { pot, vd -> finish(pot, vd) }, "FluxPoBridge") }
        w.loadUrl("https://m.youtube.com/watch?v=$seedVideo")
        runCatching { w.evaluateJavascript(hook, null) }

        pollOnce = {
            android.util.Log.d("FluxPo", "FLUX yoklama çalıştı")
            if (!done) {
            if (System.currentTimeMillis() > deadline) {
                finish(token?.takeIf { tokenVideo == seedVideo }, visitorData)
            } else {
            val js = """
                (function(){try{
                var v=document.querySelector('video');
                if(v){v.muted=true;v.volume=0;if(v.paused){var p=v.play();if(p&&p.catch)p.catch(function(){});}}
                var b=document.querySelector('.ytp-play-button');
                if(b&&v&&v.paused){b.click();}
                var d=(window.ytcfg&&window.ytcfg.data_)?window.ytcfg.data_:{};
                var get=(window.ytcfg&&window.ytcfg.get)?function(k){return window.ytcfg.get(k);}:function(){return null;};
                var vd=d.VISITOR_DATA||get('VISITOR_DATA')||'';
                var pot=window.__potVp||'';
                if(!pot){try{var es=performance.getEntriesByType('resource')||[];
                for(var i=es.length-1;i>=0;i--){var n=es[i].name||'';
                if(n.indexOf('videoplayback')<0)continue;
                var m=n.match(/[?&]pot=([^&]+)/);if(m&&m[1]){pot=decodeURIComponent(m[1]);break;}}}}catch(e){}}
                if(window.FluxPoBridge&&pot&&vd){window.FluxPoBridge.onMinted(pot,vd);}
                if(window.FluxPoBridge&&window.FluxPoBridge.logState){window.FluxPoBridge.logState('kopru=var video='+(v?('dur='+v.duration+' hazir='+v.readyState+' oynuyor='+!v.paused+' hata='+(v.error?v.error.message:'')):'yok')+' potVar='+(pot?'evet':'yok'));}
                return pot?'var':'yok';
                }catch(e){return 'hata';}})();
            """.trimIndent()
            runCatching { w.evaluateJavascript(js, null) }
            main.postDelayed({ pollOnce() }, POLL_MS)
            }
            }
        }
        main.postDelayed({ pollOnce() }, 800)
    }

    private class JsBridge(private val cb: (String?, String?) -> Unit) {
        @android.webkit.JavascriptInterface
        fun onMinted(pot: String?, vd: String?) {
            cb(pot?.takeIf { it.isNotEmpty() }, vd?.takeIf { it.isNotEmpty() })
        }

        /** Teşhis: oynatıcının <video> durumu (yalnız log). */
        @android.webkit.JavascriptInterface
        fun logState(msg: String?) {
            android.util.Log.d("FluxPo", "FLUX video durumu: $msg")
        }
    }
}
