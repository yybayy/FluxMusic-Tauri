# FluxMusic (Tauri)

[English](README.md) · [Windows ve Android indirmeleri](https://github.com/yybayy/FluxMusic-Tauri/releases/tag/v0.1.2)

FluxMusic, [FluxTheDew/FluxMusic](https://github.com/FluxTheDew/FluxMusic)
projesini temel alan, resmi olmayan bir YouTube Music ve SoundCloud oynatıcısıdır.
Tauri 2 ve Rust ile yeniden yazılan uygulama masaüstünde mpv, Android'de
Media3 (ExoPlayer) kullanır.

## v0.1.2 kurulumu

**Windows x64** için Microsoft Edge WebView2 gerekir.
[Kurulum dosyasını](https://github.com/yybayy/FluxMusic-Tauri/releases/download/v0.1.2/FluxMusic_0.1.2_windows_x64-setup.exe)
çalıştır veya [taşınabilir ZIP paketinin](https://github.com/yybayy/FluxMusic-Tauri/releases/download/v0.1.2/FluxMusic_0.1.2_windows_x64-portable.zip)
**tamamını** bir klasöre çıkarıp `FluxMusic.exe` dosyasını aç.
Paketteki mpv ve yt-dlp dosyalarının konumunu koru. İndirdiğin dosyanın
SHA-256 değerini [checksums.txt](https://github.com/yybayy/FluxMusic-Tauri/releases/download/v0.1.2/checksums.txt) ile karşılaştır.

**Android 7.0 ve üzeri (ARM64)** için [APK dosyasını](https://github.com/yybayy/FluxMusic-Tauri/releases/download/v0.1.2/FluxMusic-android-v0.1.2.apk)
indir ve [SHA-256 değerini](https://github.com/yybayy/FluxMusic-Tauri/releases/download/v0.1.2/FluxMusic-android-v0.1.2.apk.sha256)
kontrol et. APK'yı aç. Android isterse kullandığın tarayıcıya veya dosya
yöneticisine uygulama yükleme izni ver. Kurulumdan sonra izni geri alabilirsin.

APK (1002), v0.1.1 ile aynı hata ayıklama sertifikasıyla imzalandı.
v0.1.0'ın imzası farklı olduğu için üzerine kurulamaz. Kaldırma işlemi uygulama
verilerini siler. Önce yerel verilerini yedekle. v0.1.2 cihazda kurulup denenmedi.

**Güncellemeler elle yapılır.** [GitHub sürümlerinden](https://github.com/yybayy/FluxMusic-Tauri/releases) istediğin paketi
indirip kur. Uygulama içindeki denetim GitHub'a bağlanmadan “güncel” sonucu verir.
Linux desteği deneyseldir. v0.1.2 için Linux paketi yok. Linux CI ortamındaki
ekransız çalıştırma testi başarısız oldu.

## Müzik dinleme

Kaynak değiştirerek şarkı, sanatçı ve albüm arayabilirsin. Listeleri, beğenileri
ve indirmeleri yönetebilir, sırayı düzenleyebilir, sıradakileri karıştırabilir
ve uyku zamanlayıcısını ayarlayabilirsin. Masaüstünde yerel müzik klasörlerini
tarayabilirsin. Android'de mini oynatıcı, tam oynatıcı, açık ve koyu tema bulunur.

Erişim sağlayıcıya, bölgeye ve hesaba göre değişir. Bağlantıların süresi
dolabilir, HTTP 403 hatası veya geçişlerde kısa boşluklar yaşanabilir.
Android v0.1.2'de video oynatma cihazda denenmedi. Önceki bir Android testinde
SoundCloud araması sonuç vermedi. Last.fm dinleme bildirimi desteği yok.

Önceki derlemelerden [masaüstü oynatıcı](docs/screenshots/desktop-player.png)
ve [Android oynatıcı](docs/screenshots/06-oynatici.jpg) görüntüleri.

## Geliştirme dalı

Aşağıdaki değişiklikler `masaustu-iyilestirme` dalında bulunur.
Sürüm numarası aynı görünse bile yayımlanan v0.1.2 paketlerinde yer almaz.

- **Windows** · Tam ekrana veya her zaman üstte kalan mini oynatıcıya geçebilirsin.
  Esc önceki görünüme döndürür. Pencereyi kapatınca uygulama varsayılan olarak
  kapanır. Ayarlar → Çalma bölümünde arka planda çalışmayı açarsan uygulamayı
  sistem tepsisinden “Tamamen çık” ile kapatabilirsin.
- **Masaüstü** · Sol menüyü daraltabilir veya genişliğini değiştirebilirsin.
  Ctrl+K arama alanına gider. Ctrl+P ile şarkı, sanatçı, liste ve komut arayabilirsin.
  Yalnızca komutlar için `>` yaz. İlerleme çubuğunda fareyi gezdirerek süreyi gör.
  Çalma ayarlarında varsa kodek, bit hızı ve örnekleme hızı görünür. Geçiş sesi
  (crossfade) varsayılan olarak kapalıdır. Sonraki parça hazırsa iki parça
  4, 8 veya 12 saniyelik geçişle birlikte çalabilir.
- **Sözler ve geçmiş** · Kelime vurgusu için kaynağın kelime zamanlarını
  sağlaması gerekir. Aksi durumda varsa satır zamanları kullanılır.
  Günlük, haftalık, aylık ve yıllık sıralamalar en fazla 2.000 yerel kayda dayanır.
  Önerilerden şarkı veya sanatçı gizleyip Ayarlar → Çalma bölümünden geri
  alabilirsin. Bu işlem kitaplığı ve sağlayıcı hesabını değiştirmez.

## Gizlilik

**Windows v0.1.2** varsayılan profilde tarayıcı oturumunu otomatik algılayabilir
ve çalışan Discord istemcisiyle parça bilgilerini paylaşabilir. Özel `--data`
klasörü yalnızca otomatik tarayıcı algılamasını devre dışı bırakır.

**Masaüstü geliştirme sürümünde** Ayarlar → Gizlilik altındaki iki seçenek de
varsayılan olarak kapalıdır. İzin verirsen uygulama sonraki açılışlarda tarayıcıdaki
YouTube oturum çerezlerini okuyabilir, Google ile doğrulayabilir ve oturumu
kaydedebilir. İzni geri almak mevcut oturumu kapatmaz. Discord'da genel dinleme
durumunu veya parça, sanatçı, kapak, süre ve bağlantı bilgilerini paylaşabilirsin.

Geçmiş, tercihler ve kayıtlı oturumlar yerel olarak saklanır. Arama ve oynatma
sırasında dış hizmetlere istek gönderilir. Ctrl+P ile iki veya daha fazla karakter
yazdığında sorgun seçili sağlayıcıya gidebilir. Yerel komutlar için `>` kullan.
Hesap verilerini, günlükleri ve kişisel bilgi içeren ekran görüntülerini paylaşma.

## Kaynaktan derleme

Kararlı Rust ve Node.js 20+ kullan. Windows'ta MSVC C++ derleme araçlarını
ve WebView2'yi kur. [Windows yapılandırmasında](tauri-desktop/tauri.windows.conf.json)
belirtilen `mpv/mpv.exe`, `mpv/vulkan-1.dll` ve `yt-dlp.exe` dosyalarını
`tauri-desktop/` altında hazırla. Bu dosyalar Git deposunda bulunmaz.

```sh
cd tauri-desktop
npm ci
npm run dev
# Windows NSIS
npm run build
```

Android için JDK 21, Android SDK 37 ve NDK kur. `ANDROID_HOME` ve `NDK_HOME`
değişkenlerini ayarla. `tauri-desktop/` içinde şu komutları çalıştır.

```sh
rustup target add aarch64-linux-android
npm run tauri -- android build --debug --target aarch64
```

Android yapılandırmasında varsayılan sürüm 0.1.1. Yayımlanan paket için sürüm
ayrı bir yapılandırmayla değiştirildi. Dağıtımdan önce imzalamayı yapılandır.
Yayın anahtar deposu bulunamazsa Gradle hata ayıklama imzasını kullanır.

Linux için [CI bağımlılıklarını ve derleme adımlarını](.github/workflows/build-linux.yml)
incele. mpv ve yt-dlp sistem paketlerini kur.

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
