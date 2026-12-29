<div align="center">

<img src="brand/logo/app-icon.svg" width="112" alt="Downspout logosu">

<h1>Downspout</h1>

macOS, Windows ve Linux için ücretsiz indirme yöneticisi. Dosyayı birden fazla bağlantıyla indirir, kaldığı yerden devam eder.

[English](README.md) | Türkçe

</div>

![Downspout penceresi: indirme listesi, seçili indirmenin parçaları ve hızı](docs/downspout.png)

## İndirin

[En yeni sürümü indirin](https://github.com/0furkancolak/downspout/releases/latest): Mac için `.dmg`, Windows için `-setup.exe`, Debian ve Ubuntu için `.deb`, diğer Linux dağıtımları için `.tar.gz`.

Paketler henüz imzalı değil. Mac uygulamayı ilk seferinde durdurur: bir kez açın, sonra **Sistem Ayarları, Gizlilik ve Güvenlik** bölümünde **Yine de Aç** seçeneğini seçin. Windows da sorabilir: **Ek bilgi**, ardından **Yine de çalıştır** deyin.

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

Hesap, reklam ve izleme yoktur. Downspout yalnızca indirdiğiniz sunucularla ve YouTube için gereken iki programı almak üzere GitHub ile konuşur.

## Ne kadar hızlı

### Internet Download Manager ile

Kendi varsayılan ayarlarındaki Internet Download Manager 6.43 ve diğer programlar, GitHub'ın bir Windows Server 2022 makinesinde sırayla çalıştı. Her sayı, programın başlamasından dosyanın hazır olmasına kadar geçen sürenin ortancasıdır: ilk iki dosyada beş, diğerlerinde üç ölçüm.

| Dosya | Downspout | IDM | aria2, 16 bağlantı | hf_transfer | curl, tek bağlantı | IDM'nin kaç katı hızlı |
| --- | --- | --- | --- | --- | --- | --- |
| pythonhosted.org, 16 MB | 0,23 sn | 0,51 sn | 0,58 sn | 0,24 sn | 0,18 sn | 2,2 |
| dl.google.com, 78 MB | 0,40 sn | 0,85 sn | 2,06 sn | 0,78 sn | 0,40 sn | 2,1 |
| cloud-images.ubuntu.com, 608 MB | 3,00 sn | 7,89 sn | 13,3 sn | 6,39 sn | 5,54 sn | 2,6 |
| github.com, 1,07 GB | 1,74 sn | 4,29 sn | 30,9 sn | 8,73 sn | 2,95 sn | 2,5 |
| releases.ubuntu.com, 4,08 GB | 7,42 sn | 33,4 sn | 103,7 sn | 52,9 sn | ölçülmedi | 4,5 |

Küçük dosyalarda tek bağlantı da aynı hızda ya da biraz daha hızlıdır. aria2 Windows'ta Linux'takinden çok daha yavaş çıktı, bu yüzden onu aşağıdaki tabloyla değerlendirin.

Dosya hazır olduğunda sistem, bellekte tuttuğunu hâlâ diske yazar. Bu daha katı ölçüde fark küçülür:

| Son bayt diske yazılana kadar | Downspout | IDM | |
| --- | --- | --- | --- |
| 16 MB | 0,53 sn | 0,86 sn | 1,6 kat |
| 78 MB | 1,22 sn | 1,77 sn | 1,5 kat |
| 608 MB | 7,65 sn | 12,97 sn | 1,7 kat |
| 1,07 GB | 10,0 sn | 12,8 sn | 1,3 kat |
| 4,08 GB | 35,7 sn | 59,1 sn | 1,7 kat |

Bunların hiçbiri yavaş bir ev bağlantısı için pek bir şey söylemez, orada hızı hattın kendisi belirler.

### aria2 ve curl ile

Herkese açık sunuculardan, veri merkezi hattında, programın başlamasından bitişine kadar. Her sayı beş ölçümün, en büyük dosyada üç ölçümün ortancasıdır. Downspout ve aria2 sırayla çalıştı, curl daha önce ayrıca ölçüldü:

| Dosya | Downspout, otomatik | aria2, 16 bağlantı | curl, tek bağlantı | aria2'ye göre kaç kat hızlı |
| --- | --- | --- | --- | --- |
| releases.ubuntu.com, 4,08 GB | 7,9 sn | 8,2 sn | 44,0 sn | 1,0 |
| repo.anaconda.com, 1,1 GB | 1,79 sn | 2,23 sn | 11,9 sn | 1,2 |
| github.com, 1,07 GB | 1,90 sn | 2,50 sn | 11,1 sn | 1,3 |
| cloud-images.ubuntu.com, 608 MB | 2,61 sn | 3,44 sn | 28,0 sn | 1,3 |
| nodejs.org, 32 MB | 0,65 sn | 0,93 sn | 0,57 sn | 1,4 |
| dl.google.com, 31 MB | 0,55 sn | 0,88 sn | 0,50 sn | 1,6 |

En büyük dosya 516 MB/s ile, tek bağlantıda 93 MB/s ile indi. Orada Downspout ile aria2 yaklaşık başa baştır, çünkü hat daha fazlasını vermez. Hızlı bir sunucudaki küçük dosya tek bağlantıyla da aynı çabuklukta iner.

### Bilgisayardan ne kadar kaynak alır

GitHub'daki 1,07 GB'lık dosya, programların bütün süreçleri sayılarak. İşlemci süresi bütün çekirdeklerin toplamıdır, bir ve iki çekirdek küçük bir bilgisayarın yerini tutar:

| | Downspout | aria2, 16 bağlantı |
| --- | --- | --- |
| 4 çekirdek: süre | 2,0 sn | 2,6 sn |
| 4 çekirdek: işlemci süresi | 1,04 sn | 1,07 sn |
| 4 çekirdek: bellek | 18 MB | 16 MB |
| 2 çekirdek: süre | 1,7 sn | 2,8 sn |
| 2 çekirdek: işlemci süresi | 0,93 sn | 1,05 sn |
| 1 çekirdek: süre | 1,8 sn | 2,8 sn |
| 1 çekirdek: işlemci süresi | 0,78 sn | 0,99 sn |

Bunlar komut satırının değerleridir. Pencere Linux'ta toplamda yaklaşık 100 MB bellek kullanır. Bir şey inerken sol alt köşesi Downspout'un işlemciden ve bellekten ne kadar aldığını gösterir, `downspout status` da aynısını söyler.

### Kütüphane olarak

Motor `crates/engine` içinde ayrı bir kütüphanedir. Rust ve Python (`nafru-downspout`) ile Node.js (`@nafru/downspout`) paketleri `bindings/` içindedir. Henüz yayımlanmadılar. Hugging Face'ten 988 MB'lık bir model, beş ölçümün ortancası, Downspout'un komut satırıyla:

| | Süre | İşlemci süresi | Bellek |
| --- | --- | --- | --- |
| Downspout | 1,6 sn | 0,9 sn | 19 MB |
| hf_transfer 0.1.9 | 2,3 sn | 2,1 sn | 1340 MB |
| hf_xet 1.8.2, yüksek başarım | 2,5 sn | 2,2 sn | 780 MB |
| hf_xet 1.8.2 | 3,8 sn | 2,5 sn | 650 MB |

hf_xet sürelerinin yaklaşık 0,35 saniyesi Python'un açılışıdır. hf_xet başka bir dosyayla gelen parçaları yeniden kullanabilir, Downspout bunu yapamaz.

### Parça parça videolar

En iyi kalite, görüntü ve ses tek MP4'te, sırayla üçer ölçüm. Öteki program ffmpeg ile birlikte yt-dlp:

| Video | Downspout | yt-dlp, aynı anda 16 parça | yt-dlp, varsayılan |
| --- | --- | --- | --- |
| HLS, 108 MB | 2,3 sn | 5,3 sn | 28,9 sn |
| Bütün dosyalar halinde DASH, 1,69 GB | 5,6 sn | 18,9 sn | 19,4 sn |

### Çok bağlantı mı, tek mi

`tests/speed.rs` ile, başlangıçtan bitmiş dosyaya kadar:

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

1. Downspout'ta **Ayarlar, Tarayıcılar** sayfasını açıp **Tarayıcılarımı bağla** düğmesine basın. Mac'te tarayıcının eklentiler sayfası kendiliğinden açılır. Windows ve Linux'ta sayfanın adresi (`chrome://extensions`) kopyalanır, tarayıcıya siz yapıştırırsınız.
2. Sayfanın sağ üstünden geliştirici modunu açın, Downspout'un gösterdiği klasörü sayfaya sürükleyin. Eklenti bağlanınca ayarlar bunu söyler. Firefox eklentiyi `about:debugging` sayfasından, kapanana kadar yükler.
3. Her zamanki gibi indirin. Her indirme kendiliğinden Downspout'a gelir. Eklentinin düğmesi bunu açıp kapatır.

Bu yalnızca bir kez gerekir. Tarayıcı bir eklentiyi bu adımlar olmadan yalnızca kendi mağazasından kurar, bu eklenti henüz orada değil.

Tarayıcılar, eklentilerin indirilenler sayfasını değiştirmesine izin vermez. Bu yüzden eklenti sayfanın açıldığını görür, onu kapatır ve Downspout'u öne getirir. Gizli pencerelere dokunmaz.

## Videolar

Pek çok sayfa videoyu yüzlerce küçük parça halinde oynatır, indirilecek tek bir dosya yoktur. Downspout parçaların listesini kendisi okur (HLS ve DASH), parçaları çok sayıda bağlantıyla indirir, görüntüyle sesi yeniden kodlamadan tek bir MP4'te birleştirir. Bunun için başka bir programa ihtiyaç duymaz.

Videoyu oynatın, eklentinin düğmesine basın, kaliteyi ya da yalnızca sesi seçin. Listenin adresini (`.m3u8` ya da `.mpd`) Downspout'a yapıştırmak da olur.

Yalnızca hakkınız olanı indirin: kendi videolarınız, serbest olanlar ya da sahibinin ve sitenin izin verdikleri.

YouTube'da böyle bir liste yoktur, üstelik videolarının bulunma yolunu sürekli değiştirir. Ücretsiz [yt-dlp](https://github.com/yt-dlp/yt-dlp) programı bunu izler, [Deno](https://deno.com) da sayfanın betiğini onun için çalıştırır. Sizin bir şey kurmanız gerekmez: Downspout ilk açılışında ikisini de geliştiricilerinden indirir (yaklaşık 85 MB), doğrular ve günde bir kez yeni sürümlerine bakar. Bu programlar yalnızca dosyaların yerini bulur, indiren ve birleştiren Downspout'tur. YouTube'un koşulları, kendisinin sunmadığı indirmeleri yasaklar.

Kopya korumalı videolar, hâlâ süren yayınlar ve birden çok bölümden oluşan videolar inmez. MP4 parçalarında H.264, H.265, AV1 ve AAC, eski tür parçalarda H.264 ile AAC çalışır. Eski tür parçalardaki diğer biçimler `.ts` dosyası olur.

## Komut satırı

Aynı program komut da alır. Hepsini `downspout --help` gösterir. Komutlar ve çıktıları her dilde İngilizcedir, çünkü onları başka programlar okur.

```bash
downspout look https://example.com/film.m3u8
downspout get https://example.com/film.m3u8 --quality 720 --folder ~/Filmler
downspout get https://example.com/big.iso --background --json
downspout wait 3 --seconds 60 --json
```

- `get` dosya bitene kadar bekler ve dosyanın yerini yazar. `--background` hemen indirmenin numarasını verir; `wait`, `list`, `show`, `pause`, `resume`, `restart` ve `remove` bu numarayla çalışır.
- `downspout status` hızı ve Downspout'un işlemciden ve bellekten ne kadar aldığını gösterir.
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
