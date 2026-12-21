# FluxMusic (Tauri)

YouTube Music ve SoundCloud için resmi olmayan masaüstü ve mobil çalar.

**Temel: [FluxTheDew/FluxMusic](https://github.com/FluxTheDew/FluxMusic).**
Bu repo, o projenin Tauri 2 + Rust ile yeniden yazılmış hâlidir.
Orijinal proje Kotlin (Android) ve Java masaüstü uygulaması +
NewPipeExtractor kullanıyordu. Bu sürüm aynı web arayüzü fikrini korur;
masaüstünde Rust çekirdek + mpv, Android'de Media3 (ExoPlayer) kullanır.

![Masaüstü](docs/screenshots/desktop-player.png)
![Mobil](docs/screenshots/mobile-home.png)

## Özellikler

Bu repodaki kodda doğrulananlar:

- Tauri 2 + Rust çekirdek (`tauri-desktop/src/`), web arayüzü `tauri-desktop/web/`
- Windows masaüstü (NSIS kurulum) ve Android (arm64 APK, Media3 oynatma)
- YouTube Music ve SoundCloud tek arayüzde, kaynak anahtarıyla
- Kuyruk: çal, duraklat, sonraki/önceki, sarma, atlama, tekrar
  (kapalı / tek şarkı / tüm sıra), sıradakileri karıştır, kuyruğu temizle,
  açılışta kuyruğu geri yükleme
- Otomatik oynatma / öneriler: otomatik sıradaki şarkılar ve öneri çipleri
- Oynatma hızı (0,5x - 2,0x), ses, uyku zamanlayıcısı
- Kitaplık, beğeniler, indirmeler, çalma listeleri (oluştur, yeniden adlandır, sil, sırala)
- YouTube Music ve SoundCloud hesap girişi (tarayıcı tabanlı giriş akışı,
  çerezler cihazda kalır; Windows'ta korumalı saklama DPAPI kullanır)
- Sözler görünümü, sanatçı sayfaları, filtreli arama, ana sayfa akışı
- Kapak görselinden dinamik vurgu rengi (çalardaki vurgu modu)
- Last.fm dinleme bildirimi (isteğe bağlı, bağlantı kurulmadıkça kapalı)
- Yerel dosya tarama, indirme klasörü seçimi
- Düşük kaynak/pil iyileştirmeleri: gizli/küçültülmüş arayüzde yoklama durur,
  Windows'ta arka planda WebView2 askıya alma + düşük bellek ve süreç güç
  kısıtlaması, paylaşımlı HTTP istemcisi, seyrek ağ yoklaması,
  mobilde ağır bulanıklık olmadan çizim
- Güncelleme denetimi (GitHub Releases dosyalarından elle kurulum)
- Ayarlarda tanı günlüğü

İddia edilmeyenler: reklam engelleme, DRM aşma veya premium özellikler.
Oynatma, herkese açık akışların yt-dlp (masaüstü) / NewPipeExtractor
(Android) ile çözülmesine dayanır.

## Ekran görüntüleri

| Ana sayfa | Oynatıcı |
| --- | --- |
| ![Ana sayfa](docs/screenshots/desktop-home.png) | ![Oynatıcı](docs/screenshots/desktop-player.png) |

| Video oynatıcı | Çalma listesi |
| --- | --- |
| ![Video oynatıcı](docs/screenshots/desktop-video-player.png) | ![Çalma listesi](docs/screenshots/desktop-playlist.png) |

| Şarkı sözleri | Keşfet |
| --- | --- |
| ![Şarkı sözleri](docs/screenshots/desktop-lyrics.png) | ![Keşfet](docs/screenshots/desktop-discover.png) |

## Kurulum

### Windows

[Windows v0.1.2 sürümünden](../../releases/tag/v0.1.2) `FluxMusic_0.1.2_windows_x64-setup.exe`
dosyasını indir ve kurulumu çalıştır. mpv ve yt-dlp birlikte gelir.
WebView2 gerekir (çoğu Windows 10/11 kurulumunda zaten vardır;
kurulum sırasında indirilebilir).

### Android

[Android v0.1.1](../../releases/tag/v0.1.1) sayfasından `FluxMusic-android-v0.1.1.apk` dosyasını indir,
tarayıcı/dosya yöneticisi için "bilinmeyen kaynaklara izin ver"i aç,
sonra APK'yı aç. Uygulama arm64-v8a cihazları hedefler (Android 7+, minSdk 24).

### Linux

Deneyseldir. 2026-12-13 tarihinde CI kontrolleri geçti (derleme,
`cargo test`, xvfb altında çökmeden başlangıç) ama ses oynatma ve
hesap girişi gerçek bir Linux masaüstünde **test edilmedi**. Kendi
riskinizle kullanın.

Yayınlandığında Linux, sistem paketleri `mpv` ve `yt-dlp` gerektirir:

```sh
sudo apt install mpv yt-dlp
```

mpv, Linux paketlerinin içine bilerek gömülmez.

## Kaynaktan derleme

Gerekenler:

- Rust (stable) ve Node.js 20+
- Windows: WebView2 çalışma zamanı
- Android: JDK 17, Android SDK + NDK (`ANDROID_HOME`, `NDK_HOME`)
- Linux (Ubuntu 22.04): `libwebkit2gtk-4.1-dev libgtk-3-dev
  libayatana-appindicator3-dev librsvg2-dev libsoup-3.0-dev libssl-dev
  pkg-config mpv yt-dlp`

```sh
cd tauri-desktop
npm install
npm run tauri dev        # geliştirme
npm run tauri build      # Windows NSIS kurulum paketi
```

Android (imzalı release; anahtar deposu ortam değişkenleriyle, asla commit etme):

```sh
cd tauri-desktop
# FLUX_KEYSTORE, FLUX_KEYSTORE_PASS, FLUX_KEY_PASS, FLUX_KEY_ALIAS ayarlı olmalı
npx tauri android build --apk --target aarch64
```

Linux:

```sh
cd tauri-desktop
npx tauri build --bundles appimage,deb
```

## Yasal uyarı

Bu, resmi olmayan bir istemcidir. YouTube, Google veya SoundCloud ile
bağlantısı yoktur, onlar tarafından desteklenmez. Kişisel kullanım
içindir. İlgili hizmetlerin kullanım şartlarına ve ülkenizin yasalarına
uymak kullanıcının sorumluluğundadır. Ücretli içeriklerin, DRM'in veya
hizmetin zorunlu tuttuğu reklamların aşılması için kullanmayın.

## Lisans ve katkı/atıf

Orijinal proje: [FluxTheDew/FluxMusic](https://github.com/FluxTheDew/FluxMusic)
(yazıldığı sırada orijinal repoda lisans dosyası yoktu; orijinal çalışma
için lisans iddia edilmiyor — kodunu yeniden dağıtmadan önce orijinal
repoyu kontrol edin).

Bu Tauri yeniden yazımı olduğu gibi, kişisel kullanım için sunulur.
Çatallarsanız yukarıdaki atfı koruyun ve gömülü bileşenlerin lisanslarını
kontrol edin (mpv, yt-dlp, `tauri-desktop/web/fonts/` içindeki yazı tipleri,
Media3, NewPipeExtractor).

Katkılar: sorun bildirimleri ve çekme istekleri hoş karşılanır. Gizli
anahtarları, keystore dosyalarını, çerezleri ve oturum verisini commit'lere
koymayın (bkz. `.gitignore`).
