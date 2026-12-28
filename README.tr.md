<div align="center">

<img src="brand/logo/app-icon.svg" width="112" alt="Downspout logosu">

<h1>Downspout</h1>

macOS, Windows ve Linux için ücretsiz indirme yöneticisi. Dosyayı birden fazla bağlantıyla indirir, kaldığı yerden devam eder.

[English](README.md) | Türkçe

</div>

![Downspout penceresi: indirme listesi, seçili indirmenin parçaları ve hızı](docs/downspout.png)

## Neler yapar

- **Dosyayı parça parça indirir.** Bir dosyayı en çok 16 bağlantı paylaşır. İşi biten bağlantı, kalan en uzun parçanın yarısını üstlenir.
- **Duraklatma, kopan bağlantı ve yeniden başlatmadan sonra devam eder.** Sunucudaki dosya bu arada değiştiyse baştan başlar, ikisini asla karıştırmaz.
- **Tarayıcının indirmelerinin yerini alır.** Chrome, Edge, Brave, Vivaldi, Chromium ve Firefox'taki her indirme, giriş isteyen sitelerdekiler de dahil, Downspout'a gelebilir. Chromium tabanlı tarayıcılarda indirilenler sayfası Downspout'u açar.
- **Düzeni korur.** Sıra, bütün indirmeler için ortak hız sınırı, indirme saatleri ve türe göre klasörler vardır.
- **Dosyayı denetler.** SHA-256 değerini verirseniz yalnızca doğru dosya adını alır.
- **Toplu ekler.** İçinde adres geçen herhangi bir metni yapıştırın. `part[01-12].rar` on iki dosya demektir.

Hesap, reklam ve izleme yoktur. Downspout yalnızca indirdiğiniz sunucularla konuşur.

## Ne kadar hızlı

`tests/speed.rs` ile, başlangıçtan bitmiş dosyaya kadar ölçüldü:

| Sunucu | 1 bağlantı | 8 bağlantı |
| --- | --- | --- |
| Her bağlantıya 4 MB/s veren test sunucusu | 4,0 MB/s | 31,5 MB/s |
| cloud-images.ubuntu.com, 245 MB | 20,2 MB/s | 64,1 MB/s |
| nodejs.org, 32 MB | 66,9 MB/s | 39,6 MB/s |

Çok bağlantı, sunucu her bağlantıyı sınırladığında ya da uzakta olduğunda işe yarar. Hattınızı olduğundan hızlı yapamaz. Son satır diğer yüzünü gösterir: hızlı bir sunucudaki küçük dosyada kazanç yoktur. Gerçek sunucu değerleri tek makinede birer ölçümdür, sizinki farklı çıkacaktır.

```bash
cargo test --release --test speed -- --nocapture --test-threads=1
```

## Tarayıcıyı bağlama

1. Downspout'ta **Settings, Browsers** sayfasını açıp **Connect browsers** düğmesine basın.
2. **Show the extension** düğmesine basın. Tarayıcıda `chrome://extensions` sayfasını açın, geliştirici modunu açın, **Paketlenmemiş öğe yükle** ile o klasörü seçin. Firefox eklentiyi `about:debugging` sayfasından, kapanana kadar yükler.
3. Her zamanki gibi indirin. Eklentinin düğmesi bunu açıp kapatır.

Tarayıcılar, eklentilerin indirilenler sayfasını değiştirmesine izin vermez. Bu yüzden eklenti sayfanın açıldığını görür, onu kapatır ve Downspout'u öne getirir. Gizli pencerelere dokunmaz.

## Neler yapmaz

- FTP, BitTorrent ve magnet bağlantıları yoktur.
- Yayın sitelerinden video (HLS, DASH) ya da kopya korumalı içerik indirmez.
- Form göndererek (POST) başlayan indirme düz adres olarak yeniden istenir, bazı sunucular bunu reddeder. Böyle bir sitede eklentiyi kapatın.
- Linux'ta bilgisayar indirme sırasında uykuya geçebilir. İndirme sonra devam eder.

## Derleme

`rust-toolchain.toml` içindeki Rust sürümü gerekir, `rustup` onu kendisi kurar. macOS'ta Xcode, Linux'ta `.github/workflows/ci.yml` içindeki paketler de gerekir.

```bash
cargo run --release
```

`packaging/package.sh` ve `packaging/installers.sh`; `.dmg`, Windows kurulum programı, `.deb` ve `.tar.gz` dosyalarını üretir.

Apache-2.0, bkz. [LICENSE](LICENSE). Pencere [GPUI](https://www.gpui.rs) ile yapılmıştır.
