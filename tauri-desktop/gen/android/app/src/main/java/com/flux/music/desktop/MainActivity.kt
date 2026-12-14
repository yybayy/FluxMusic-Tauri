package com.flux.music.desktop

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.app.ActivityCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat

class MainActivity : TauriActivity() {
  private var webView: WebView? = null
  private val handler = Handler(Looper.getMainLooper())
  // [üst, alt, sol, sağ] — sistem çubukları ve çentik (piksel).
  private val insets = intArrayOf(0, 0, 0, 0)
  // Klavye (IME) yüksekliği; arama kutusu klavyenin altında kalmasın.
  private var imeHeight = 0

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)

    // Tam ekran: durum ve gezinti çubukları gizli. Kenardan kaydırınca
    // geçici görünür, sonra kendiliğinden gizlenir.
    WindowCompat.setDecorFitsSystemWindows(window, false)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
      window.attributes = window.attributes.apply {
        layoutInDisplayCutoutMode =
          WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
      }
    }
    hideSystemBars()

    PlayerBridge.init(this)
    if (Build.VERSION.SDK_INT >= 33 &&
      checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
    ) {
      ActivityCompat.requestPermissions(this, arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1)
    }
    webView = findWebView(window.decorView)
    // Geri tuşu: önce web katmanı açık pencereyi kapatsın. Web katmanı işi
    // yapmadıysa (false) varsayılan davranış sürsün (uygulama kapanır).
    // JS cevabı gelmezse yine de uygulamayı kapatma; pencere kapanması
    // (player/sheet) gerçekleşmişse uygulama açık kalmalı. Bu yüzden
    // yalnızca açıkça "false" cevabı gelirse kapat, zaman aşımında kapatma.
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        // onCreate'teki erken arama WebView'i bulamayabilir; basıldığı anda yeniden ara.
        val w = webView ?: findWebView(window.decorView)
        if (w == null) { finish(); return }
        webView = w
        val answered = java.util.concurrent.atomic.AtomicBoolean(false)
        w.post {
          w.evaluateJavascript("window.onBack && window.onBack() === true") { r ->
            answered.set(true)
            if (r != "true") finish()
          }
        }
        // JS yanıt vermezse (örn. sayfa yükleniyor) uygulamayı zorla kapatma:
        // zaman aşımında hiçbir şey yapma, uygulama açık kalsın.
        handler.postDelayed({
          if (!answered.get()) { /* cevapsız: uygulama açık kalır */ }
        }, 800)
      }
    })
    // Kenardan kenara çizim yüzünden sistem çubuklarının yüksekliği arayüze CSS
    // değişkeni olarak verilir: alt menü ve çalar çubuğu çakışmaz.
    ViewCompat.setOnApplyWindowInsetsListener(window.decorView) { _, insets ->
      val bars = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
      )
      apply(bars.top, bars.bottom, bars.left, bars.right)
      setIme(insets.getInsets(WindowInsetsCompat.Type.ime()).bottom)
      insets
    }
  }

  private fun hideSystemBars() {
    val c = WindowCompat.getInsetsController(window, window.decorView)
    c.systemBarsBehavior =
      WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
    c.hide(WindowInsetsCompat.Type.systemBars())
  }

  // Uygulamaya dönüşte çubuklar yeniden gizlenir.
  override fun onWindowFocusChanged(hasFocus: Boolean) {
    super.onWindowFocusChanged(hasFocus)
    if (hasFocus) hideSystemBars()
  }

  private fun apply(top: Int, bottom: Int, left: Int, right: Int) {
    if (insets[0] == top && insets[1] == bottom && insets[2] == left && insets[3] == right) return
    insets[0] = top
    insets[1] = bottom
    insets[2] = left
    insets[3] = right
    inject()
  }

  private fun setIme(h: Int) {
    if (imeHeight == h) return
    imeHeight = h
    val w = webView ?: return
    val js = "document.documentElement.style.setProperty('--kb','${h}px');"
    w.post { runCatching { w.evaluateJavascript(js, null) } }
  }

  /** Sayfadaki CSS değişkenlerini günceller (--sat/--sab/--sal/--sar/--kb). */
  private fun inject() {
    val w = webView ?: return
    val js = "document.documentElement.style.setProperty('--sat','${insets[0]}px');" +
      "document.documentElement.style.setProperty('--sab','${insets[1]}px');" +
      "document.documentElement.style.setProperty('--sal','${insets[2]}px');" +
      "document.documentElement.style.setProperty('--sar','${insets[3]}px');" +
      "document.documentElement.style.setProperty('--kb','${imeHeight}px');"
    w.post { runCatching { w.evaluateJavascript(js, null) } }
  }

  override fun onResume() {
    super.onResume()
    hideSystemBars()
    webView?.onResume()
    webView?.resumeTimers()
    // Sayfa yeniden yüklenmiş olabilir: değerleri birkaç kez tazele.
    for (delay in longArrayOf(0, 300, 1000, 2500)) {
      handler.postDelayed({ inject() }, delay)
    }
  }

  override fun onPause() {
    super.onPause()
    handler.removeCallbacksAndMessages(null)
    // Ekran kapalı/arka planda WebView'i duraklat: müzik serviste devam eder.
    webView?.onPause()
    webView?.pauseTimers()
  }

  private fun findWebView(v: View): WebView? {
    if (v is WebView) return v
    if (v is ViewGroup) {
      for (i in 0 until v.childCount) {
        val found = findWebView(v.getChildAt(i))
        if (found != null) return found
      }
    }
    return null
  }
}
