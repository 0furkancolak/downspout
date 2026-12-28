<div align="center">

<img src="brand/logo/app-icon.svg" width="112" alt="Downspout logosu">

<h1>Downspout</h1>

macOS, Windows ve Linux için ücretsiz indirme yöneticisi. Dosyayı birden fazla bağlantıyla indirir, kaldığı yerden devam eder.

[English](README.md) | Türkçe

</div>

![Downspout penceresi: indirme listesi, seçili indirmenin parçaları ve hızı](docs/downspout.png)

## Neler yapar

- **Dosyayı parça parça indirir.** Downspout 8 bağlantıyla başlar, indirme hızlandıkça 32'ye kadar bağlantı ekler. İşi biten bağlantı, kalan en uzun parçanın yarısını üstlenir.
- **Duraklatma, kopan bağlantı ve yeniden başlatmadan sonra devam eder.** Sunucudaki dosya bu arada değiştiyse baştan başlar, ikisini asla karıştırmaz.
- **Tarayıcının indirmelerinin yerini alır.** Chrome, Edge, Brave, Vivaldi, Chromium ve Firefox'taki her indirme, giriş isteyen sitelerdekiler de dahil, Downspout'a gelebilir. Chromium tabanlı tarayıcılarda indirilenler sayfası Downspout'u açar.
- **Sayfada ne varsa bulur.** Eklentinin düğmesi sayfadaki videoları, müzikleri, belgeleri ve arşivleri listeler; birini ya da hepsini alırsınız. Her videonun üstünde küçük bir düğme de durur.
- **Videoyu seçtiğiniz kalitede indirir.** En iyisinden 360p'ye kadar ya da yalnızca sesi, parça parça oynatan (HLS, DASH) sayfalardan da. [Bunun için gerekenler](#videolar).
- **Düzeni korur.** Sıra, bütün indirmeler için ortak hız sınırı, indirme saatleri ve türe göre klasörler vardır.
- **Diskteki yerini baştan ayırır.** Sığmayan dosyayı, öbür indirmelerin gerektirdiği yeri de hesaba katarak, başlamadan reddeder. Kaldırdığınız indirmenin yeri geri verilir.
- **Merak edene nasıl yaptığını gösterir.** **Daha fazla ayrıntı** düğmesi sunucuyu, yanıt süresini, ortalama ve en yüksek hızı, her bağlantıyı tek tek gösterir.
- **Dosyayı denetler.** SHA-256 değerini verirseniz yalnızca doğru dosya adını alır.
- **Gece çalışır.** İndirme seçtiğiniz saatte başlar ya da hepsi yalnızca belirli saatlerde iner. Hepsi bitince Downspout kapanabilir, bilgisayarı uyutabilir ya da kapatabilir; iptal etmek için bir dakikanız olur.
- **Dilinizi konuşur.** Türkçe, İngilizce, Almanca ve İspanyolca. Sistemin dilini izler, ayarlardan değiştirilebilir.
- **Toplu ekler.** İçinde adres geçen herhangi bir metni yapıştırın. `part[01-12].rar` on iki dosya demektir.

Hesap, reklam ve izleme yoktur. Downspout yalnızca indirdiğiniz sunucularla konuşur.

## Ne kadar hızlı

Herkese açık sunuculardan dosyalar, veri merkezi hattında, sırayla ikişer ya da üçer ölçüm. Sayılar MB/s cinsinden ortalamadır:

| Dosya | Downspout, otomatik | aria2, 16 bağlantı |
| --- | --- | --- |
| releases.ubuntu.com, 4,08 GB | 530 | 517 |
| repo.anaconda.com, 1,1 GB | 333 | 506 |
| cloud-images.ubuntu.com, 608 MB | 186 | 170 |
| nodejs.org, 32 MB | 76 | 40 |
| dl.google.com, 31 MB | 36 | 37 |

curl tek bağlantıyla ilk dosyada 89 ve 96 MB/s aldı. Yani Downspout tek bağlantıdan çok daha hızlıdır. Çok bağlantı kullanan başka iyi bir programın yanında ise sonuç sunucuya göre değişir.

Internet Download Manager 6.43 ile, onun varsayılan ayarlarıyla, kiralık bir Windows Server 2022 makinesinde, sırayla üçer ölçüm:

| Dosya | Downspout, otomatik | Internet Download Manager |
| --- | --- | --- |
| 4,08 GB | 265, 358 ve 444 MB/s | 82, 76 ve 72 MB/s |
| 608 MB | 203, 188 ve 207 MB/s | 74, 92 ve 90 MB/s |

4,08 GB'lık dosya ortalama 12 saniyede, diğer programda 53 saniyede hazırdı. Sistem bundan sonra belleğindekini diske yazmayı sürdürür. Son bayt diske inene kadar 28'e karşı 61 saniye geçti, yani 2,1 kat hız. Küçük dosyada bu 6'ya karşı 11 saniyedir. Hızı hattın belirlediği yavaş bir ev bağlantısı için pek bir şey söylemez.

Daha küçük dosyalar, `tests/speed.rs` ile, başlangıçtan bitmiş dosyaya kadar:

| Sunucu | 1 bağlantı | 8 bağlantı |
| --- | --- | --- |
| Her bağlantıya 4 MB/s veren test sunucusu | 4,0 MB/s | 31,5 MB/s |
| cloud-images.ubuntu.com, 245 MB | 20,2 MB/s | 64,1 MB/s |
| nodejs.org, 32 MB | 66,9 MB/s | 39,6 MB/s |

Çok bağlantı, sunucu her bağlantıyı sınırladığında ya da uzakta olduğunda işe yarar. Hattınızı olduğundan hızlı yapamaz. Son satır diğer yüzünü gösterir: hızlı bir sunucudaki küçük dosyada kazanç yoktur. Son iki satır birer ölçümdür, hepsi tek makinede yapıldı, sizinki farklı çıkacaktır.

```bash
cargo test --release --test speed -- --nocapture --test-threads=1
```

## Tarayıcıyı bağlama

1. Downspout'ta **Ayarlar, Tarayıcılar** sayfasını açıp **Tarayıcılarımı bağla** düğmesine basın. Eklentinin klasörü açılır, eklentiler sayfasının adresi kopyalanır.
2. Kopyalanan `chrome://extensions` adresini tarayıcıya yapıştırın, geliştirici modunu açın ve klasörü sayfaya sürükleyin. Firefox eklentiyi `about:debugging` sayfasından, kapanana kadar yükler.
3. Her zamanki gibi indirin. Her indirme kendiliğinden Downspout'a gelir. Eklentinin düğmesi bunu açıp kapatır.

Bu yalnızca bir kez gerekir. Tarayıcı bir eklentiyi bu adımlar olmadan yalnızca kendi mağazasından kurar, bu eklenti henüz orada değil.

Tarayıcılar, eklentilerin indirilenler sayfasını değiştirmesine izin vermez. Bu yüzden eklenti sayfanın açıldığını görür, onu kapatır ve Downspout'u öne getirir. Gizli pencerelere dokunmaz.

## Videolar

Videoyu parça parça oynatan sayfalarda indirilecek tek bir dosya yoktur. Downspout bunlar için, YouTube dahil pek çok siteyi tanıyan [yt-dlp](https://github.com/yt-dlp/yt-dlp) ile görüntüyü ve sesi birleştiren [ffmpeg](https://ffmpeg.org) programlarını kullanır. Bunlar başkalarının ücretsiz programlarıdır ve Downspout'la gelmez: **Ayarlar, Videolar** sayfası hangilerinin olduğunu gösterir, eksikleri winget ya da Homebrew ile kurar veya komutunu verir.

Sayfayı açın, eklentinin düğmesine basın, kaliteyi seçin. Adresi Downspout'a yapıştırmak da olur.

Yalnızca hakkınız olanı indirin: kendi videolarınız, serbest olanlar ya da sahibinin ve sitenin izin verdikleri. Örneğin YouTube'un koşulları, kendisinin sunmadığı indirmeleri yasaklar. Kopya korumalı ve giriş isteyen videolar inmez.

Böyle bir site değiştiğinde videolarının yeniden inmesi için yt-dlp'nin güncellenmesi gerekebilir.

## Neler yapmaz

- FTP, BitTorrent ve magnet bağlantıları yoktur.
- Kopya korumalı içerik ve sürmekte olan canlı yayın indirmez.
- Form göndererek (POST) başlayan indirme düz adres olarak yeniden istenir, bazı sunucular bunu reddeder. Böyle bir sitede eklentiyi kapatın.
- Linux'ta bilgisayar indirme sırasında uykuya geçebilir. İndirme sonra devam eder.

## Derleme

`rust-toolchain.toml` içindeki Rust sürümü gerekir, `rustup` onu kendisi kurar. macOS'ta Xcode, Linux'ta `.github/workflows/ci.yml` içindeki paketler de gerekir.

```bash
cargo run --release
```

`packaging/package.sh` ve `packaging/installers.sh`; `.dmg`, Windows kurulum programı, `.deb` ve `.tar.gz` dosyalarını üretir.

Apache-2.0, bkz. [LICENSE](LICENSE). Pencere [GPUI](https://www.gpui.rs) ile yapılmıştır.
