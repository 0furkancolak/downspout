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
- **Komut satırından çalışır.** Betikler ve yapay zeka asistanları onunla indirebilir, ekranı olmayan bilgisayarda bile. [Nasıl](#komut-satırı).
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

Pek çok sayfa videoyu yüzlerce küçük parça halinde oynatır, indirilecek tek bir dosya yoktur. Downspout parçaların listesini kendisi okur (HLS ve DASH), parçaları çok sayıda bağlantıyla indirir, görüntüyle sesi yeniden kodlamadan tek bir MP4'te birleştirir. Bunun için başka bir programa ihtiyaç duymaz.

Videoyu oynatın, eklentinin düğmesine basın, kaliteyi ya da yalnızca sesi seçin. Listenin adresini (`.m3u8` ya da `.mpd`) Downspout'a yapıştırmak da olur.

Yalnızca hakkınız olanı indirin: kendi videolarınız, serbest olanlar ya da sahibinin ve sitenin izin verdikleri.

YouTube çalışmaz, çünkü videolarını yalnızca kendi oynatıcısına verir. Kopya korumalı videolar, hâlâ süren yayınlar ve birden çok bölümden oluşan videolar da inmez. MP4 parçalarında H.264, H.265, AV1 ve AAC, eski tür parçalarda H.264 ile AAC çalışır. Eski tür parçalardaki diğer biçimler `.ts` dosyası olur.

## Komut satırı

Aynı program komut da alır. Hepsini `downspout --help` gösterir. Komutlar ve çıktıları her dilde İngilizcedir, çünkü onları başka programlar okur.

```bash
downspout look https://example.com/film.m3u8
downspout get https://example.com/film.m3u8 --quality 720 --folder ~/Filmler
downspout get https://example.com/big.iso --background --json
downspout wait 3 --seconds 60 --json
```

- `get` dosya bitene kadar bekler ve dosyanın yerini yazar. `--background` hemen indirmenin numarasını verir; `wait`, `list`, `show`, `pause`, `resume`, `restart` ve `remove` bu numarayla çalışır.
- `--json` alan adları değişmeyen JSON yazar. Çıkış kodu, her şey yolundaysa 0, bir şey başarısız olduysa ya da duraklatıldıysa 1, komut yanlışsa 2, `--seconds` süresi dolduysa ve indirme sürüyorsa 3 olur.
- Pencere açıksa indirmeler orada görünür. Kapalıysa arka planda, işi bitince kendiliğinden kapanan bir program indirir.

Komut çalıştırabilen bir yapay zeka asistanına şu cümle yeter: "Dosya indirmek için `downspout` kullan, önce `downspout --help` çıktısını oku."

Linux ve Windows'ta `downspout` kurulumla gelir, Windows'ta yeni açılan terminalde çalışır. Mac'te bir kez bağlantı oluşturun:

```bash
sudo mkdir -p /usr/local/bin && sudo ln -s /Applications/Downspout.app/Contents/MacOS/downspout /usr/local/bin/downspout
```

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
