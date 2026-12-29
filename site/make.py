#!/usr/bin/env python3
"""Writes the pages of the site, in Turkish at / and in English at /en/.

make.py            writes into site/public/, to look at the pages
make.py <address>  writes a copy into site/out/ that also tells search engines where it is, to put online

The files and the version come from the newest release on GitHub. Pictures lie in site/public/, two for each language.
"""

import json
import shutil
import sys
import urllib.request
from html import escape
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPOSITORY = "https://github.com/0furkancolak/downspout"
KINDS = [
    ("Mac", "universal-apple-darwin.dmg", "dmg"),
    ("Windows", "-setup.exe", "exe"),
    ("Linux", ".deb", "deb"),
    ("Windows", "msvc.zip", "zip"),
    ("Linux", "linux-gnu.tar.gz", "tar.gz"),
]
LOGO = (HERE.parent / "brand/logo/lockup.svg").read_text().replace('role="img" aria-label="Downspout"', 'aria-hidden="true"')

# Seconds for a file of 4.08 GB, and the table of the README beside Internet Download Manager.
RACE = [("Downspout", 7.42), ("Internet Download Manager", 33.4), ("hf_transfer", 52.9), ("aria2", 103.7)]
TIMES = [
    ("pythonhosted.org", "16 MB", "0.23", "0.51", "0.58"),
    ("dl.google.com", "78 MB", "0.40", "0.85", "2.06"),
    ("cloud-images.ubuntu.com", "608 MB", "3.00", "7.89", "13.3"),
    ("github.com", "1.07 GB", "1.74", "4.29", "30.9"),
    ("releases.ubuntu.com", "4.08 GB", "7.42", "33.4", "103.7"),
]

TEXTS = {
    "tr": {
        "other": ("en/", "en", "English"),
        "title": "Downspout: Ücretsiz indirme yöneticisi",
        "head": "Dosyalar daha hızlı insin, yarım kalmasın",
        "lead": "Downspout bir dosyayı aynı anda birkaç bağlantıyla indirir, bağlantı kopsa da kaldığı yerden devam eder. Tarayıcınızın indirmelerini ve sayfalardaki videoları da üstlenir. macOS, Windows ve Linux için ücretsizdir.",
        "skip": "İçeriğe geç",
        "menu": ["İndirme", "Hız", "Özellikler"],
        "load": "{} için indir",
        "version": "Sürüm",
        "versions": "bütün sürümler",
        "enlarge": "büyütülebilir",
        "note": "Mac paketi Apple Silicon ve Intel içindir. İlk açılışta sistem onay isteyebilir.",
        "note_link": "Sistem ve kurulum",
        "hero": "Downspout penceresi: indirme listesi, seçili indirmenin parçaları, hızı ve bağlantıları",
        "speed": "Internet Download Manager'dan 4,5 kata kadar hızlı",
        "speed_text": "Ubuntu'nun 4,08 GB'lık dosyası, programın başlamasından dosyanın hazır olmasına kadar geçen süre. Her program kendi varsayılan ayarlarıyla, aynı Windows Server 2022 makinesinde sırayla çalıştı.",
        "second": "sn",
        "caption": "Beş dosyada süreler. İlk iki dosyada beş, ötekilerde üç ölçümün ortancası.",
        "file": "Dosya",
        "speed_note": "Kazanç, sunucu her bağlantıyı sınırladığında büyür. Küçük dosyada tek bağlantı da yeterince hızlıdır, ev hattında sınırı hattın kendisi belirler.",
        "speed_link": "Bütün ölçümler",
        "features": [
            ("Tarayıcının indirmeleri kendiliğinden gelir", "Eklenti Chrome, Edge, Brave, Vivaldi, Chromium ve Firefox indirmelerini Downspout'a aktarır, giriş isteyen siteler de çalışır. Bağlama düğmesi tarayıcıyı hazırlar, eklenti yerine oturunca pencere bunu söyler.", "browsers", "Ayarların tarayıcılar sayfası: bağlama düğmesi ve adımlar", ""),
            ("Sayfadaki videolar ve dosyalar tek listede", "Eklentinin düğmesi sayfadaki video, müzik, belge ve arşivleri gösterir. Videoyu istediğiniz kalitede ya da yalnızca sesini alabilirsiniz. Parça parça oynatılan videolar (HLS, DASH) yeniden kodlanmadan tek MP4 olur.", "popup", "Eklentinin penceresi: sayfadaki videonun kaliteleri ve bulunan dosyalar", " small"),
            ("Ekleme penceresi yalnızca gerekeni sorar", "Adres, klasör, başlama saati. Birden çok adres birlikte eklenebilir, part[01-12].rar on iki dosya sayılır. SHA-256 verildiğinde yalnızca doğru dosya adını alır.", "add", "Yeni indirme penceresi: adres, klasör ve başlama saati", " middle"),
        ],
        "more": "Diğer özellikler",
        "details": [
            ("Kaldığı yerden devam", "Duraklatma, kopan bağlantı ya da yeniden başlatma indirileni silmez. Sunucudaki dosya değiştiyse baştan başlar, ikisi karışmaz."),
            ("Diskte yeri baştan ayrılır", "Sığmayacak dosya daha başlamadan söylenir. Uzun bir indirmenin sonunda dolu diskle karşılaşılmaz."),
            ("Sıra, hız sınırı, saatler", "Bütün indirmelere tek hız sınırı konabilir, indirmeler yalnızca belirli saatlerde çalışabilir."),
            ("Bitince uyku ya da kapanma", "Hepsi bitince Downspout bilgisayarı uyutabilir ya da kapatabilir. Vazgeçmek için bir dakika kalır."),
            ("Türüne göre klasör", "Video, müzik, belge, program ve arşivler istenirse ayrı klasörlere gider."),
            ("Bütün ayrıntılar", "Sunucu, yanıt süresi, ortalama ve en yüksek hız, bağlantıların her biri ayrı ayrı görülebilir."),
            ("Komut satırı ve yapay zeka", "Aynı program komutla da çalışır ve JSON yanıt verir. Betikler ve yapay zeka asistanları ekran olmadan indirebilir."),
            ("Hesap ve izleme yok", "Yalnızca indirdiğiniz sunucularla ve YouTube programları için GitHub ile konuşur. Çerezler bellekte kalır, listeye yazılmaz."),
        ],
        "system": "Sistem ve kurulum",
        "rows": [
            ("Mac", "Apple Silicon ve Intel. İlk açılışta onay gerekirse Sistem Ayarları, Gizlilik ve Güvenlik sayfasında Yine de Aç düğmesi çıkar."),
            ("Windows", "64 bit. Kurulum dosyası ya da kurulum istemeyen zip. SmartScreen uyarısında Ek bilgi, ardından Yine de çalıştır seçilebilir."),
            ("Linux", "64 bit. Debian ve Ubuntu için deb, öteki dağıtımlar için tar.gz."),
            ("Tarayıcılar", "Chrome, Edge, Brave, Vivaldi, Chromium ve Firefox."),
            ("Diller", "Türkçe, İngilizce, Almanca ve İspanyolca."),
            ("Fiyat ve lisans", "Ücretsiz ve açık kaynak, Apache-2.0 lisansıyla."),
        ],
        "tagline": "Mac, Windows ve Linux için indirme yöneticisi. Ücretsiz ve açık kaynak.",
        "foot": [("Bu sayfa", ["İndirme", "Hız", "Özellikler", "Sistem ve kurulum"]), ("Açık kaynak", ["Kaynak kodu", "Sürümler", "Hata bildirimi", "Lisans"]), ("Belgeler", ["Kullanım", "Komut satırı", "Güvenlik", "Değişiklikler"])],
        "readme": ("README.tr.md", "#komut-satırı"),
    },
    "en": {
        "other": ("../", "tr", "Türkçe"),
        "title": "Downspout: Free download manager",
        "head": "Faster downloads that never have to start over",
        "lead": "Downspout loads a file over several connections at once, and goes on where it stopped when the line breaks. It also takes over the downloads of your browser and the videos on a page. Free for macOS, Windows and Linux.",
        "skip": "Skip to the content",
        "menu": ["Download", "Speed", "Features"],
        "load": "Download for {}",
        "version": "Version",
        "versions": "all versions",
        "enlarge": "can be enlarged",
        "note": "The Mac package is for Apple silicon and Intel. The system may ask once before it opens.",
        "note_link": "System and installation",
        "hero": "The window of Downspout: the list of downloads, and the parts, speed and connections of the selected one",
        "speed": "Up to 4.5 times as fast as Internet Download Manager",
        "speed_text": "A file of 4.08 GB from Ubuntu, timed from the start of the program until the file is there. Every program ran with its own default settings on the same Windows Server 2022 machine, taking turns.",
        "second": "s",
        "caption": "Times for five files. The middle one of five runs for the first two, and of three for the others.",
        "file": "File",
        "speed_note": "The gain grows when a server limits each connection. For a small file one connection is fast enough, and at home the line itself sets the limit.",
        "speed_link": "All measurements",
        "features": [
            ("The browser's downloads come by themselves", "The extension hands over the downloads of Chrome, Edge, Brave, Vivaldi, Chromium and Firefox, also from sites with a login. One button prepares the browser, and the window says when the extension is in place.", "browsers", "The page for browsers in the settings: the button that connects them, and the steps", ""),
            ("Videos and files of a page in one list", "The button of the extension shows the videos, music, documents and archives of a page. Take a video in the quality you want, or only its sound. Videos that play in pieces (HLS, DASH) become one MP4 without encoding anything anew.", "popup", "The window of the extension: the qualities of the video on the page, and the files that were found", " small"),
            ("The form asks only for what it needs", "An address, a folder, a time to begin. Several addresses go in together, and part[01-12].rar stands for twelve files. With a SHA-256 only the right file gets its name.", "add", "The form for a new download: address, folder and time to begin", " middle"),
        ],
        "more": "More features",
        "details": [
            ("Goes on where it stopped", "A pause, a broken line or a restart loses nothing. If the file on the server changed, it starts again and never mixes the two."),
            ("Its place on the disk comes first", "A file that does not fit is refused before it begins, so a long download never meets a full disk at its end."),
            ("Queue, speed limit, hours", "One speed limit for all downloads together, and hours in which they may run."),
            ("Sleep or shut down at the end", "When everything is finished, Downspout can put the computer to sleep or shut it down, with a minute to stop it."),
            ("Folders by kind", "Videos, music, documents, programs and archives can go into folders of their own."),
            ("Every detail", "The server, its answer time, the average and the highest speed, and every connection by itself."),
            ("Command line and AI", "The same program takes commands and answers in JSON. Scripts and AI assistants can download without a screen."),
            ("No account, no tracking", "It only talks to the servers you download from, and to GitHub for the programs that YouTube needs. Cookies stay in memory and are never written down."),
        ],
        "system": "System and installation",
        "rows": [
            ("Mac", "Apple silicon and Intel. If the system asks the first time, System Settings, Privacy & Security has the button Open Anyway."),
            ("Windows", "64 bit. A setup program, or a zip that needs none. If SmartScreen warns, choose More info, then Run anyway."),
            ("Linux", "64 bit. A deb for Debian and Ubuntu, a tar.gz for other distributions."),
            ("Browsers", "Chrome, Edge, Brave, Vivaldi, Chromium and Firefox."),
            ("Languages", "English, Turkish, German and Spanish."),
            ("Price and licence", "Free and open source, under the Apache-2.0 licence."),
        ],
        "tagline": "A download manager for Mac, Windows and Linux. Free and open source.",
        "foot": [("This page", ["Download", "Speed", "Features", "System and installation"]), ("Open source", ["Source code", "Releases", "Report a problem", "Licence"]), ("Documents", ["Guide", "Command line", "Safety", "Changes"])],
        "readme": ("README.md", "#command-line"),
    },
}


def newest_release():
    with urllib.request.urlopen("https://api.github.com/repos/0furkancolak/downspout/releases/latest") as answer:
        release = json.load(answer)
    files = []
    for system, ending, label in KINDS:
        file = next(file for file in release["assets"] if file["name"].endswith(ending))
        files.append((system, label, file["browser_download_url"], round(file["size"] / 1e6)))
    return release["tag_name"], files


def size_of(picture):
    """Width and height from the head of a PNG or a lossy WebP."""
    head = picture.read_bytes()[:30]
    if head[:4] == b"\x89PNG":
        return int.from_bytes(head[16:20], "big"), int.from_bytes(head[20:24], "big")
    return int.from_bytes(head[26:28], "little") & 0x3FFF, int.from_bytes(head[28:30], "little") & 0x3FFF


def show(language, number):
    return str(number).replace(".", ",") if language == "tr" else str(number)


def shot(language, text, base, name, alt, more="", is_first=False):
    file = f"{name}-{language}.webp"
    width, height = size_of(HERE / "public" / file)
    loading = 'fetchpriority="high"' if is_first else 'loading="lazy"'
    return (
        f'<a class="shot{more}" href="{base}{file}"><img src="{base}{file}" width="{width}" height="{height}" '
        f'alt="{escape(alt)} ({text["enlarge"]})" {loading}></a>'
    )


def page(language, text, tag, files, address):
    base = "" if language == "tr" else "../"
    path, other_language, other_name = text["other"]
    other = f'<a href="{path}" hreflang="{other_language}" lang="{other_language}">{other_name}</a>'
    home = "./"
    buttons = "".join(
        f'<a class="button" data-system="{system}" href="{url}"{"" if system == "Mac" else " hidden"}>'
        f'{text["load"].format(system)} <small>{label}, {size} MB</small></a>'
        for system, label, url, size in files[:3]
    )
    listed = "".join(f'<li>{system}: <a href="{url}">{label}</a> ({size} MB)</li>' for system, label, url, size in files)
    most = max(seconds for _, seconds in RACE)
    bars = "".join(
        f'<div><dt>{name}</dt><dd>{show(language, seconds)} {text["second"]}</dd>'
        f'<svg class="bar" viewBox="0 0 100 4" preserveAspectRatio="none" aria-hidden="true"><rect width="100" height="4"/>'
        f'<rect class="full" width="{seconds / most * 100:.1f}" height="4"/></svg></div>'
        for name, seconds in RACE
    )
    rows = "".join(
        f"<tr><th scope=row>{server}, {show(language, size)}</th>"
        + "".join(f"<td>{show(language, one)} {text['second']}</td>" for one in times)
        + "</tr>"
        for server, size, *times in TIMES
    )
    pairs = lambda items: "".join(f"<div><dt>{escape(name)}</dt><dd>{escape(body)}</dd></div>" for name, body in items)
    features = "\n".join(
        f'<section class="two"><h2>{escape(title)}</h2><p>{escape(body)}</p>{shot(language, text, base, name, alt, more)}</section>'
        for title, body, name, alt, more in text["features"]
    )
    readme, commands = text["readme"]
    blob = f"{REPOSITORY}/blob/main/"
    links = [
        ["#get", "#speed", "#features", "#system"],
        [REPOSITORY, f"{REPOSITORY}/releases", f"{REPOSITORY}/issues", f"{blob}LICENSE"],
        [blob + readme, blob + readme + commands, f"{blob}docs/SAFETY.md", f"{blob}CHANGELOG.md"],
    ]
    foot = "".join(
        f"<div><h2>{title}</h2><ul>" + "".join(f'<li><a href="{link}">{name}</a></li>' for name, link in zip(names, places)) + "</ul></div>"
        for (title, names), places in zip(text["foot"], links)
    )
    known = ""
    if address:
        here = f"{address}/" if language == "tr" else f"{address}/en/"
        about = {
            "@context": "https://schema.org", "@type": "SoftwareApplication", "name": "Downspout",
            "description": text["lead"], "url": here, "inLanguage": language, "applicationCategory": "UtilitiesApplication",
            "operatingSystem": "macOS, Windows, Linux", "softwareVersion": tag[1:], "downloadUrl": f"{REPOSITORY}/releases/latest",
            "license": "https://www.apache.org/licenses/LICENSE-2.0", "sameAs": REPOSITORY,
            "offers": {"@type": "Offer", "price": 0, "priceCurrency": "USD"},
        }
        about = json.dumps(about, ensure_ascii=False).replace("<", "\\u003c")
        known = f"""
<link rel="canonical" href="{here}">
<link rel="alternate" hreflang="tr" href="{address}/"><link rel="alternate" hreflang="en" href="{address}/en/"><link rel="alternate" hreflang="x-default" href="{address}/en/">
<meta property="og:type" content="website"><meta property="og:url" content="{here}"><meta property="og:title" content="{text["title"]}"><meta property="og:description" content="{escape(text["lead"])}">
<meta property="og:image" content="{address}/social.png"><meta name="twitter:card" content="summary_large_image">
<script type="application/ld+json">{about}</script>"""
    first, second, third = text["menu"]
    return f"""<!doctype html>
<html lang="{language}">
<head>
<meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>{text["title"]}</title>
<meta name="description" content="{escape(text["lead"])}">
<meta name="theme-color" content="#ffffff" media="(prefers-color-scheme:light)"><meta name="theme-color" content="#121212" media="(prefers-color-scheme:dark)">
<link rel="icon" href="{base}icon.svg">{known}
<link rel="preload" href="{base}outfit-latin-wght-normal.woff2" as="font" type="font/woff2" crossorigin>
<link rel="stylesheet" href="{base}style.css"><script src="{base}page.js" defer></script>
</head>
<body>
<a class="skip" href="#content">{text["skip"]}</a>
<header><a class="brand" href="{home}" aria-label="Downspout">{LOGO}</a><nav><a href="#get">{first}</a><a href="#speed">{second}</a><a href="#features">{third}</a><a href="{REPOSITORY}">GitHub</a>{other}</nav></header>
<main id="content">
<section class="hero wide"><div><h1>{text["head"]}</h1><p class="lead">{escape(text["lead"])}</p>
<div class="get" id="get">{buttons}
<ul class="files">{listed}<li>{text["version"]} {tag[1:]}: <a href="{REPOSITORY}/releases">{text["versions"]}</a>, <a href="{REPOSITORY}/releases/download/{tag}/SHA256SUMS">SHA256SUMS</a></li></ul>
<p>{text["note"]} <a href="#system">{text["note_link"]}</a></p></div></div>
{shot(language, text, base, "window", text["hero"], is_first=True)}</section>
<section class="two" id="speed"><h2>{text["speed"]}</h2><div><p class="note">{text["speed_text"]}</p><dl class="bars">{bars}</dl>
<div class="scroll"><table class="speed"><caption>{text["caption"]}</caption><thead><tr><th scope=col>{text["file"]}</th><th scope=col>Downspout</th><th scope=col>IDM</th><th scope=col>aria2</th></tr></thead><tbody>{rows}</tbody></table></div>
<p class="note">{text["speed_note"]} <a href="{blob}{readme}">{text["speed_link"]}</a></p></div></section>
{features}
<section class="two" id="features"><h2>{text["more"]}</h2><dl class="grid">{pairs(text["details"])}</dl></section>
<section class="two" id="system"><h2>{text["system"]}</h2><dl class="rows">{pairs(text["rows"])}</dl></section>
</main>
<footer><div class="about"><a class="brand" href="{home}" aria-label="Downspout">{LOGO}</a><p>{text["tagline"]}</p>{other}</div>{foot}</footer>
</body>
</html>
"""


def main():
    address = sys.argv[1].rstrip("/") if len(sys.argv) > 1 else None
    folder = HERE / "public"
    if address:
        folder = HERE / "out"
        shutil.rmtree(folder, ignore_errors=True)
        shutil.copytree(HERE / "public", folder)
        (folder / "robots.txt").write_text(f"User-agent: *\nAllow: /\nSitemap: {address}/sitemap.xml\n")
        places = "".join(f"<url><loc>{address}{path}</loc></url>" for path in ("/", "/en/"))
        (folder / "sitemap.xml").write_text(
            f'<?xml version="1.0" encoding="UTF-8"?><urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">{places}</urlset>'
        )
    tag, files = newest_release()
    for language, text in TEXTS.items():
        (folder / ("" if language == "tr" else language) / "index.html").write_text(page(language, text, tag, files, address))


main()
