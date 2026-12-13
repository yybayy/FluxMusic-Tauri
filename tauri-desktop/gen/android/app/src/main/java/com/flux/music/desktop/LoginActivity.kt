package com.flux.music.desktop

import android.app.Activity
import android.app.AlertDialog
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.WebChromeClient
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.view.WindowManager
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import android.widget.Toast
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import org.json.JSONObject

/**
 * Telefonda hesap girişi: giriş sayfası uygulamanın içinde, ayrı bir Activity'de
 * açılır (Tauri Android'de tek pencere vardır; ikinci pencere açılmaz).
 *
 * Google, WebView imzasını ("; wv", "Version/x.x") gördüğünde girişi
 * engelleyebilir. Bu yüzden User-Agent Chrome mobil kimliğine yaklaştırılır.
 * Giriş bitince çerezler CookieManager'dan okunur, `login` olayı ile Rust'a
 * yollanır ve pencere kapanır. Hiçbir hata uygulamayı kapatmaz.
 */
class LoginActivity : Activity() {
    companion object {
        const val EXTRA_SERVICE = "service"
        // Chrome mobil UA: "; wv" ve "Version/x.x" yok.
        private const val UA =
            "Mozilla/5.0 (Linux; Android 14; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) " +
                "Chrome/126.0.0.0 Mobile Safari/537.36"
        // SoundCloud mobil webde "uygulamada devam et" duvarı gösteriyor; masaüstü
        // UA'da "Sign in" bağlantısı var, sayfa bitince kendiliğinden tıklanır.
        private const val UA_SC =
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) " +
                "Chrome/126.0.0.0 Safari/537.36"
    }

    private val handler = Handler(Looper.getMainLooper())
    private var web: WebView? = null
    private var service = "youtube"
    private var finished = false
    private var sentCookie = false

    private val ytUrl =
        "https://accounts.google.com/ServiceLogin?ltmpl=music&service=youtube&passive=true" +
            "&continue=https%3A%2F%2Fwww.youtube.com%2Fsignin%3Faction_handle_signin%3Dtrue" +
            "%26next%3Dhttps%253A%252F%252Fmusic.youtube.com%252F"
    private val scUrl = "https://soundcloud.com/signin"

    private fun dp(v: Int): Int =
        TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v.toFloat(), resources.displayMetrics).toInt()

    private fun toast(msg: String) {
        runCatching { Toast.makeText(this, msg, Toast.LENGTH_LONG).show() }
    }

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        service = intent.getStringExtra(EXTRA_SERVICE) ?: "youtube"

        // Tam ekran ve çentik: başlık çubuğu durum çubuğunun altında kalmaz.
        WindowCompat.setDecorFitsSystemWindows(window, false)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            window.attributes = window.attributes.apply {
                layoutInDisplayCutoutMode =
                    WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
            }
        }
        WindowCompat.getInsetsController(window, window.decorView).apply {
            systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            hide(WindowInsetsCompat.Type.systemBars())
        }

        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.parseColor("#0d0b12"))
        }

        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(16), dp(12), dp(8), dp(12))
            setBackgroundColor(Color.parseColor("#17131f"))
        }
        val title = TextView(this).apply {
            text = if (service == "soundcloud") "SoundCloud girişi" else "YouTube girişi"
            setTextColor(Color.WHITE)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
        val paste = TextView(this).apply {
            text = "Çerez yapıştır"
            setTextColor(Color.parseColor("#c9b8e8"))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            setPadding(dp(10), dp(8), dp(10), dp(8))
            setOnClickListener { askCookie() }
        }
        val close = TextView(this).apply {
            text = "Kapat"
            setTextColor(Color.parseColor("#c9b8e8"))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
            setPadding(dp(10), dp(8), dp(12), dp(8))
            setOnClickListener { finish() }
        }
        bar.addView(title)
        bar.addView(paste)
        bar.addView(close)

        // Kullanıcıya tek seferlik olduğunu söyle.
        val info = TextView(this).apply {
            text = "Giriş bir kez yapılır. Oturum bu cihazda saklanır; sonraki açılışlarda tekrar şifre ve doğrulama istemez."
            setTextColor(Color.parseColor("#a89bc0"))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            setPadding(dp(16), dp(8), dp(16), dp(8))
        }

        val progress = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
            isIndeterminate = true
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(2))
        }

        val view = WebView(this)
        web = view
        view.setBackgroundColor(Color.parseColor("#0d0b12"))
        // Otomatik doldurma: telefonun şifre yöneticisi (Google) e-posta ve
        // şifreyi önersin; yazmak yerine tek dokunuşla giriş yapılır.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            view.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_YES
        }
        view.layoutParams = LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            0,
            1f
        )
        view.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            databaseEnabled = true
            userAgentString = if (service == "soundcloud") UA_SC else UA
            mediaPlaybackRequiresUserGesture = false
            cacheMode = WebSettings.LOAD_DEFAULT
            setSupportMultipleWindows(false)
            javaScriptCanOpenWindowsAutomatically = true
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                safeBrowsingEnabled = false
            }
        }
        CookieManager.getInstance().apply {
            setAcceptCookie(true)
            setAcceptThirdPartyCookies(view, true)
        }

        view.webChromeClient = WebChromeClient()
        view.webViewClient = object : WebViewClient() {
            override fun onPageFinished(w: WebView, url: String?) {
                super.onPageFinished(w, url)
                progress.visibility = View.GONE
                checkCookies()
                // SoundCloud ana sayfaya düşerse gerçek "Sign in" bağlantısını aç
                // (yalnızca /signin adresine giden bir bağlantı; başka tıklama yok).
                if (service == "soundcloud") {
                    w.evaluateJavascript(
                        "(function(){var a=document.querySelector('a[href*=\"/signin\"]');" +
                            "if(a){var r=a.getBoundingClientRect();if(r.width>0){a.click();return 'ok';}}return 'yok';})()",
                        null
                    )
                }
            }
        }

        root.addView(bar)
        root.addView(info)
        root.addView(progress)
        root.addView(view)
        // Güvenli alan: çentik, durum çubuğu ve klavye kadar boşluk.
        ViewCompat.setOnApplyWindowInsetsListener(root) { v, insets ->
            val bars = insets.getInsets(
                WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
            )
            val ime = insets.getInsets(WindowInsetsCompat.Type.ime()).bottom
            v.setPadding(bars.left, bars.top, bars.right, maxOf(bars.bottom, ime))
            insets
        }
        setContentView(root)
        view.loadUrl(if (service == "soundcloud") scUrl else ytUrl)
        handler.postDelayed(poll, 1500)
    }

    /** Google girişi engellerse kullanıcı çerezi elle yapıştırabilir. */
    private fun askCookie() {
        val input = EditText(this).apply {
            hint = if (service == "soundcloud") "oauth_token=... (çerez metni)" else "SID=...; SAPISID=... (çerez metni)"
            setTextColor(Color.WHITE)
            setHintTextColor(Color.GRAY)
            setPadding(dp(12), dp(12), dp(12), dp(12))
        }
        AlertDialog.Builder(this)
            .setTitle("Çerez yapıştır")
            .setMessage(
                "Tarayıcıda siteye giriş yap, geliştirici araçlarından çerezleri kopyala ve buraya yapıştır."
            )
            .setView(input)
            .setPositiveButton("Tamam") { _, _ ->
                val text = input.text?.toString()?.trim().orEmpty()
                if (text.isNotBlank()) send(text)
            }
            .setNegativeButton("Vazgeç", null)
            .show()
    }

    private val poll = object : Runnable {
        override fun run() {
            if (finished) return
            checkCookies()
            handler.postDelayed(this, 1500)
        }
    }

    private fun cookieOf(url: String): String =
        runCatching { CookieManager.getInstance().getCookie(url) }.getOrNull() ?: ""

    /**
     * Çerezleri tekilleştirir: aynı ad birden çok alan adında varsa ilk değer kalır.
     * accounts.google.com çerezleri YouTube oturumu için karışıklık yaratıyordu.
     */
    private fun mergeCookies(urls: List<String>): String {
        val seen = LinkedHashMap<String, String>()
        for (u in urls) {
            for (part in cookieOf(u).split(";")) {
                val p = part.trim()
                if (p.isEmpty()) continue
                val name = p.substringBefore("=").trim()
                if (name.isEmpty() || seen.containsKey(name)) continue
                seen[name] = p
            }
        }
        return seen.values.joinToString("; ")
    }

    private fun checkCookies() {
        if (finished) return
        val combined = if (service == "soundcloud") {
            mergeCookies(listOf("https://soundcloud.com"))
        } else {
            // Yalnızca YouTube alan adları; oturum çerezleri burada oluşur.
            mergeCookies(
                listOf(
                    "https://music.youtube.com",
                    "https://www.youtube.com"
                )
            )
        }
        if (combined.isBlank()) return
        if (service == "soundcloud") {
            // Çıkış yapmış sayfada da oauth_token çerezi olabiliyor; gerçekten
            // giriş yapıldı mı diye SoundCloud API'sine sor.
            val token = combined.split(";").map { it.trim() }
                .firstOrNull { it.startsWith("oauth_token=") }
                ?.substringAfter("oauth_token=")?.trim().orEmpty()
            if (token.isEmpty()) return
            verifySc(token, combined)
            return
        }
        val ok = combined.contains("SAPISID") && combined.contains("SID")
        if (!ok) return
        send(combined)
    }

    private var verifying = false

    /** OAuth token ile /me çağrısı: 200 dönerse oturum gerçekten açık. */
    private fun verifySc(token: String, cookie: String) {
        if (verifying) return
        verifying = true
        Thread {
            var ok = false
            try {
                val req = okhttp3.Request.Builder()
                    .url("https://api-v2.soundcloud.com/me")
                    .header("Authorization", "OAuth $token")
                    .header("User-Agent", UA_SC)
                    .header("Accept", "application/json")
                    .build()
                okhttp3.OkHttpClient.Builder()
                    .connectTimeout(15, java.util.concurrent.TimeUnit.SECONDS)
                    .readTimeout(15, java.util.concurrent.TimeUnit.SECONDS)
                    .build()
                    .newCall(req).execute().use { r ->
                        ok = r.code == 200 && (r.body?.string() ?: "").contains("permalink")
                    }
            } catch (e: Throwable) {
                android.util.Log.w("FluxSc", "FLUX SC doğrulama: " + e.message)
            }
            verifying = false
            if (ok) runOnUiThread { send(cookie) }
        }.start()
    }

    private fun send(cookie: String) {
        if (sentCookie) return
        sentCookie = true
        finished = true
        handler.removeCallbacks(poll)
        // Çerezleri kalıcı yaz (uygulama kapanıp açılınca oturum korunur).
        runCatching {
            CookieManager.getInstance().flush()
        }
        val json = JSONObject()
            .put("event", "login")
            .put("service", service)
            .put("cookie", cookie)
            .toString()
        runCatching { PlayerBridge.send(json) }
            .onFailure { toast("Giriş bilgisi iletilemedi") }
        toast("Giriş alındı, hesap kontrol ediliyor…")
        setResult(RESULT_OK)
        finish()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) {
            WindowCompat.getInsetsController(window, window.decorView)
                .hide(WindowInsetsCompat.Type.systemBars())
        }
    }

    override fun onDestroy() {
        finished = true
        handler.removeCallbacksAndMessages(null)
        web?.let {
            it.stopLoading()
            it.destroy()
        }
        web = null
        super.onDestroy()
    }
}
