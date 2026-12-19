<div align="center">

# 📸 SnapBlur

**%100 Saf Rust ile yazılmış, ~567 KB boyutunda, ultra hızlı Windows ekran görüntüsü, çoklu blur/sansür ve çevrimdışı yazı kopyalama (OCR) aracı.**

[![Language: Rust](https://img.shields.io/badge/Language-Rust-orange?style=flat-square&logo=rust)](https://www.rust-lang.org/)
[![Platform: Windows](https://img.shields.io/badge/Platform-Windows%2010%2F11-0078D6?style=flat-square&logo=windows)](https://www.microsoft.com/windows)
[![Binary Size](https://img.shields.io/badge/Portable%20EXE-~567%20KB-10B981?style=flat-square)](https://github.com/yigitforapps-jpg/snapblur/releases)
[![CI](https://github.com/yigitforapps-jpg/snapblur/actions/workflows/ci.yml/badge.svg)](https://github.com/yigitforapps-jpg/snapblur/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue?style=flat-square)](LICENSE)

*Electron yok · WebView yok · .NET / harici runtime yok · Tek taşınabilir `.exe`*

</div>

---

## ✨ Neden SnapBlur?

Windows'un yerleşik Ekran Alıntısı Aracı (Snipping Tool) basit bir sansürleme veya anlık büyüteç/renk seçici için bile ağır kalabiliyor. **SnapBlur**, doğrudan resmi Win32 ve WinRT API'leri üzerinde çalışan saf Rust bir araçtır:

- ⚡ **Anında Tepki:** `Win + Shift + S` kısayolunu düşük seviyeli klavye kancası (`WH_KEYBOARD_LL`) ile yakalar, Windows'un aracını açtırmadan milisaniyeler içinde ekranı dondurur.
- 🪶 **~567 KB Tek Dosya:** Kurulum gerektirmez, sistem tepsisinde (tray) sessizce çalışır ve çok düşük RAM tüketir.
- 🖥️ **Çoklu Monitör & 4K DPI Desteği:** `PerMonitorV2` DPI farkındalığı ile farklı ölçekli tüm ekranları piksel kaybı olmadan tek tuvalde yakalar.

---

## 🚀 Özellikler

### 1. Kısayol Yakalama (Global Hook)
- **`Win + Shift + S`**: Windows Snipping Tool yerine doğrudan **SnapBlur** ekran yakalamayı başlatır (Başlat menüsünün fırlamasını engeller).
- **`Win + Shift + T`**: Doğrudan **Anında Yazı Kopyalama (OCR)** modunu açar.
- **`PrintScreen` (İsteğe bağlı)**: Sistem tepsisi menüsünden tek tıkla açılıp kapatılabilir.
- **Windows ile Başlat**: `HKCU\...\Run` üzerinden tek tıkla açılışta başlatma desteği.

### 2. 5 Farklı Blur / Sansür Motoru
Tüm efektler saf Rust ile CPU üzerinde gerçek zamanlı çalışır; hem **Dikdörtgen Alan** hem **Serbest Fırça (Brush)** aracıyla uygulanabilir:

| Tuş | Mod | Açıklama |
| :---: | :--- | :--- |
| `1` | **Gaussian Blur** | $O(W \times H)$ 3 geçişli ayrılabilir kutu filtresi ile pürüzsüz, yüksek hızlı bulanıklık |
| `2` | **Mozaik (Pixelate)** | Klasik blok ortalamalı sansür |
| `3` | **Buzlu Cam (Frosted Glass)** | Deterministik piksel dağıtma + hafif yumuşatma |
| `4` | **Hareket Bulanıklığı (Motion)** | Yönlü çift geçişli sinematik bulanıklık |
| `5` | **Tam Sansür (Solid Redact)** | Geri döndürülemez, kesin koyu kapatma (`#0F1117`) |

- **Canlı Şiddet / Fırça Boyutu:** Fare tekerleği veya `+` / `-` tuşları ile anlık ayar.
- **Geri / İleri Al:** 20 adımlı `Ctrl + Z` / `Ctrl + Y` geçmişi.

### 3. Anında Çevrimdışı Yazı Kopyalama (OCR)
- İnternet bağlantısı veya harici model indirmesi **gerektirmez** — Windows'un yerleşik `Windows.Media.Ocr` motorunu kullanır.
- Küçük UI yazılarını ve kenara yapışık karakterleri yüksek doğrulukla okumak için otomatik **2× bilinear büyütme** ve **12 px kenar dolgusu** uygular.
- **Hızlı Mod (`Win + Shift + T`):** Yeşil çerçeveyle yazının üstünü sürükleyip bıraktığınız anda metin panoya kopyalanır ve sistem tepsisinde önizleme bildirimi çıkar.
- **Düzenleyici İçinden:** Normal ekran görüntüsü modunda **`Yazı Kopyala`** butonu (`O` veya `T`) ile seçili alandaki yazıyı panoya alabilirsiniz.

### 4. 9× Büyüteç + Renk Seçici (Eyedropper)
- Seçim sırasında veya `Renk` aracında imleç altındaki 15×15 piksel alanı **9× yakınlaştırarak** gösterir.
- Merkez pikselin canlı **`HEX`** ve **`RGB`** değerini ve koordinatını gösterir.
- **`C`** tuşuna basarak (veya `Renk` aracında tıklayarak) pikselin `#RRGGBB` kodunu anında panoya kopyalayın.

### 5. Hızlı Geçmiş (Mini History)
- Son **15 ekran görüntüsünü** bellekte sıkıştırılmış PNG olarak saklar.
- Sistem tepsisi sağ tık menüsünden:
  - Son yakalamayı tek tıkla tekrar panoya kopyalayabilir,
  - Geçmişteki herhangi bir yakalamayı tekrar düzenleyiciye açıp yeniden blurlayabilir veya OCR uygulayabilirsiniz.

### 6. Çizim & Seçim Araçları
- **Ok**, **Dikdörtgen Kutu**, **Serbest Kalem** araçları.
- Seçim sonrası **8 kenar/köşe tutamacı** ile hassas boyutlandırma ve **`Alt + Sürükle`** ile seçili çerçeveyi taşıma.
- Tek tıkla **Panoya Kopyala** (`Enter` / `Ctrl + C`) veya **PNG Kaydet** (`Ctrl + S`).

---

## ⌨️ Klavye Kısayolları

| Kısayol | İşlev |
| :--- | :--- |
| `Win + Shift + S` | Ekran görüntüsü & blur modunu başlat (sistem genelinde) |
| `Win + Shift + T` | **Anında Yazı Kopyala (OCR)** modunu başlat (sistem genelinde) |
| `F` | Tüm ekranı seç |
| `1` – `5` | Blur modları (Gaussian / Mozaik / Buzlu / Hareket / Sansür) |
| `Fare Tekerleği` / `+` / `-` | Blur şiddetini (%10–%100) veya fırça çapını ayarla |
| `O` veya `T` | Seçili alandaki yazıyı panoya kopyala (OCR) |
| `C` | İmleç altındaki pikselin `HEX` renk kodunu kopyala |
| `L` | Büyüteç + Renk Seçiciyi aç/kapat |
| `Alt + Sürükle` | Seçim çerçevesini taşı |
| `Ctrl + Z` / `Ctrl + Y` | Geri Al / İleri Al |
| `Enter` veya `Ctrl + C` | Panoya kopyala ve kapat |
| `Ctrl + S` | PNG olarak kaydet |
| `Sağ Tık` | Seçimi sıfırla / tekrar alan seç |
| `Esc` | İptal et |

---

## 📦 Kurulum ve Kullanım

### Hazır Çalıştırılabilir Dosya (Önerilen)
1. [Releases](https://github.com/yigitforapps-jpg/snapblur/releases) sayfasından `snapblur.exe` dosyasını indirin.
2. Çift tıklayın — uygulama sistem tepsisinde (sağ alt) sessizce çalışmaya başlar.
3. `Win + Shift + S` veya `Win + Shift + T` ile hemen kullanın!

### Kaynak Koddan Derleme

Gereksinimler: **Windows 10/11** ve **Rust** (`rustup` / `cargo`).

```powershell
git clone https://github.com/yigitforapps-jpg/snapblur.git
cd snapblur
cargo test
cargo build --release
```

Üretilen tek taşınabilir dosya:
```text
target\release\snapblur.exe
```

---

## 🏗️ Proje Mimarisi

```mermaid
flowchart LR
    Hook["hook.rs\nWH_KEYBOARD_LL\nWin+Shift+S / T"] -->|PostMessageW| Main["main.rs\nTek Örnek & Mesaj Döngüsü"]
    Tray["tray.rs\nSistem Tepsisi & Startup"] --> Main
    Main --> Capture["capture.rs\nBitBlt + PerMonitorV2"]
    Capture --> Overlay["overlay.rs\nÇift Tamponlu Win32 Arayüz\nBüyüteç & Araç Çubuğu"]
    Overlay --> Blur["blur.rs\n5 Mod Blur & Fırça"]
    Overlay --> Draw["draw.rs\n2D Çizim & GDI Metin"]
    Overlay --> Ocr["ocr.rs\n2× Büyütme + WinRT OCR"]
    Overlay --> Clip["clipboard.rs\nCF_DIB & CF_UNICODETEXT"]
    Overlay --> Hist["history.rs\nSon 15 PNG Geçmişi"]
```

| Modül | Sorumluluk |
| :--- | :--- |
| `src/main.rs` | Per-Monitor V2 DPI kurulumu, tek örnek (mutex) kontrolü, ana Win32 olay döngüsü |
| `src/hook.rs` | `WH_KEYBOARD_LL` ile `Win+Shift+S`, `Win+Shift+T` ve `PrintScreen` yakalama |
| `src/capture.rs` | Çoklu monitör sanal ekranını doğrudan 32-bit BGRA DIB tamponuna yakalama |
| `src/blur.rs` | Gaussian (3 geçişli $O(n)$), Mozaik, Buzlu Cam, Hareket, Tam Sansür + fırça maskeleme |
| `src/ocr.rs` | 2× bilinear büyütme + kenar dolgulu MTA WinRT `Windows.Media.Ocr` sarmalayıcısı |
| `src/overlay.rs` | Çift tamponlu tam ekran düzenleyici, 9× büyüteç, renk seçici, araç çubuğu ve kısayollar |
| `src/draw.rs` | Alfa harmanlama, yuvarlatılmış dikdörtgen, anti-aliased ok/çizgi ve ClearType GDI metin |
| `src/clipboard.rs` | `CF_DIB` görüntü ve `CF_UNICODETEXT` Türkçe metin pano desteği |
| `src/history.rs` | Bellek içi PNG kodlama/çözme ile son 15 yakalama geçmişi ve dosyaya kaydetme |
| `src/tray.rs` | Bellekte üretilen programatik ikon, sağ tık geçmiş menüsü ve Windows başlangıç ayarı |

---

## 🛠️ Kullanılan Bağımlılıklar

Yalnızca **2** doğrudan crate kullanılır:
- [`windows`](https://crates.io/crates/windows) — Resmi Microsoft Win32 & WinRT bağlamaları
- [`png`](https://crates.io/crates/png) — Saf Rust PNG kodlayıcı/çözücü

---

## 📄 Lisans

Bu proje [MIT Lisansı](LICENSE) ile lisanslanmıştır.
