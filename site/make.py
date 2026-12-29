#!/usr/bin/env python3
"""Writes the pages of the site into site/public/, in Turkish at / and in English at /en/.

DOWNSPOUT_RELEASES, the address of the releases, puts a link to them in the place of the line that says they are to come.
"""

import os
from pathlib import Path

FOLDER = Path(__file__).resolve().parent / "public"

TEXTS = {
    "tr": {
        "base": "", "other": '<a href="en/" hreflang="en" lang="en">English</a>',
        "title": "Downspout: Ücretsiz indirme yöneticisi",
        "head": "Dosyalar daha hızlı insin, yarım kalmasın",
        "lead": "Downspout dosyayı aynı anda birkaç bağlantıyla indirir ve kaldığı yerden devam eder. macOS, Windows ve Linux için ücretsizdir.",
        "soon": "İlk sürüm hazırlanıyor. İndirme bağlantıları burada olacak.",
        "load": "Downspout'u indir",
        "shot": "Downspout penceresi: indirme listesi, seçili indirmenin parçaları ve hızı",
        "speed": "Ne kadar hızlı?",
        "speed_text": "Ubuntu'nun sunucusundan 4 GB'lık bir dosya, veri merkezi hattında. Tek bağlantı ve otomatik ayardaki Downspout, üçer ölçümün ortancası:",
        "rows": [("Tek bağlantı", 93, "93 MB/s"), ("Downspout", 505, "505 MB/s")],
        "speed_note": "Kazanç, sunucu her bağlantıyı sınırladığında büyüktür. Hızlı bir sunucudaki küçük dosyada kazanç olmaz ve hiçbir program hattınızı hızlandıramaz.",
        "points": [
            ("Tarayıcının indirmeleri burada", "Eklentiyle Chrome, Edge, Brave, Vivaldi ve Firefox indirmeleri Downspout'a gelir. Chromium tabanlı tarayıcılarda indirilenler sayfası da Downspout'u açar."),
            ("Sayfadaki videolar ve dosyalar", "Eklenti sayfada ne varsa listeler. Videoyu istediğiniz kalitede ya da yalnızca sesini indirirsiniz. Kurmanız gereken başka bir şey yok."),
            ("Diskteki yeri baştan ayrılır", "Sığmayan dosya daha başlamadan söylenir, uzun indirme sonunda dolu bir diskle karşılaşmaz."),
            ("Kaldığı yerden devam", "Bağlantı kopsa ya da bilgisayar kapansa da inen kısım durur. Sunucudaki dosya değiştiyse baştan başlar."),
            ("Gece indir, bitince kapat", "İndirmenin başlayacağı saati siz seçersiniz. Hepsi bitince Downspout bilgisayarı uyutabilir ya da kapatabilir."),
            ("Yapay zeka da kullanabilir", "Komut satırından da çalışır ve JSON yanıt verir. Asistanınız ya da betiğiniz ekran olmadan indirir, bekler, duraklatır."),
            ("Hesap ve izleme yok", "Yalnızca indirdiğiniz sunucularla ve YouTube programları için GitHub ile konuşur. Oturum çerezleri bellekte kalır, dosyaya yazılmaz."),
        ],
    },
    "en": {
        "base": "../", "other": '<a href="../" hreflang="tr" lang="tr">Türkçe</a>',
        "title": "Downspout: Free download manager",
        "head": "Faster downloads that never have to start over",
        "lead": "Downspout loads a file over several connections at once and goes on where it stopped. Free for macOS, Windows and Linux.",
        "soon": "The first version is on its way. The downloads will be here.",
        "load": "Download Downspout",
        "shot": "The window of Downspout: a list of downloads, and the parts and the speed of the selected one",
        "speed": "How fast is it?",
        "speed_text": "A file of 4 GB from Ubuntu's server on a data centre line. One connection and Downspout with its automatic setting, the middle one of three runs each:",
        "rows": [("1 connection", 93, "93 MB/s"), ("Downspout", 505, "505 MB/s")],
        "speed_note": "The gain is large when a server limits each connection. A small file from a fast server gains nothing, and no program can make your line faster.",
        "points": [
            ("Your browser's downloads, here", "With the extension, downloads of Chrome, Edge, Brave, Vivaldi and Firefox go to Downspout. In Chromium browsers the downloads page opens it too."),
            ("Videos and files of a page", "The extension lists what is on a page. You load a video in the quality you want, or only its sound. There is nothing else to install."),
            ("Its place on the disk comes first", "A file that does not fit is refused before it begins, so a long download never meets a full disk at its end."),
            ("Goes on where it stopped", "What is loaded stays when the line breaks or the computer turns off. If the file on the server changed, it starts again."),
            ("Download at night, then shut down", "You choose the time a download begins. When everything is finished, Downspout can put the computer to sleep or shut it down."),
            ("Your AI assistant can use it", "It works from the command line and answers in JSON. An assistant or a script can download, wait and pause without a screen."),
            ("No account, no tracking", "It only talks to the servers you download from, and to GitHub for the programs that YouTube needs. Session cookies stay in memory and are never written down."),
        ],
    },
}

STYLE = """
@font-face{font-family:Outfit;src:url(%(base)soutfit-latin-wght-normal.woff2) format("woff2");font-weight:100 900;font-display:swap}
*{box-sizing:border-box;margin:0}
body{background:#121212;color:#f2f2f2;font:17px/1.6 Outfit,system-ui,sans-serif;-webkit-font-smoothing:antialiased}
main,header{max-width:1120px;margin:auto;padding:0 24px}
header{display:flex;align-items:center;gap:12px;height:72px;font-weight:500}
header img{width:28px;height:28px}
header a{margin-left:auto}
a{color:#8ab8f5;text-underline-offset:4px}
h1{font-size:clamp(2.2rem,6vw,4rem);line-height:1.08;font-weight:500;letter-spacing:-.02em;max-width:16ch;margin:64px 0 24px;text-wrap:balance}
h2{font-size:1.7rem;font-weight:500;margin:88px 0 12px}
h3{font-size:1.1rem;font-weight:500;margin-bottom:6px}
p{max-width:62ch;color:#a8a8a8}
.lead{font-size:1.2rem;color:#d6d6d6}
.soon{margin:24px 0 48px;padding-left:14px;border-left:2px solid #8ab8f5}
.shot{display:block;width:100%%;height:auto;border:1px solid #2a2a2a}
dl{margin:24px 0}
dl div{display:grid;grid-template-columns:120px 1fr 96px;gap:16px;align-items:center;padding:6px 0}
dd{margin:0}
.bar{height:14px;background:#242424}
.bar i{display:block;height:100%%;background:#8ab8f5}
.number{text-align:right;font-variant-numeric:tabular-nums}
.points{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%%,420px),1fr));border-top:1px solid #2a2a2a;margin:88px 0}
.points section{padding:28px 32px 28px 0;border-bottom:1px solid #2a2a2a}
@media(max-width:560px){dl div{grid-template-columns:1fr auto;gap:4px 16px}dl .bar{grid-row:2;grid-column:1/-1}}
"""

releases = os.environ.get("DOWNSPOUT_RELEASES")

for language, text in TEXTS.items():
    soon = f'<a href="{releases}">{text["load"]}</a>' if releases else text["soon"]
    most = max(value for _, value, _ in text["rows"])
    rows = "".join(
        f'<div><dt>{name}</dt><dd class="bar"><i style="width:{value / most:.1%}"></i></dd><dd class="number">{label}</dd></div>'
        for name, value, label in text["rows"]
    )
    points = "".join(f"<section><h3>{title}</h3><p>{body}</p></section>" for title, body in text["points"])
    base = text["base"]
    page = f"""<!doctype html>
<html lang="{language}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{text["title"]}</title>
<meta name="description" content="{text["lead"]}">
<link rel="icon" href="{base}icon.svg">
<style>{STYLE % {"base": base}}</style>
</head>
<body>
<header><img src="{base}icon.svg" alt="">Downspout{text["other"]}</header>
<main>
<h1>{text["head"]}</h1>
<p class="lead">{text["lead"]}</p>
<p class="soon">{soon}</p>
<img class="shot" src="{base}downspout.png" width="2240" height="1440" alt="{text["shot"]}">
<h2>{text["speed"]}</h2>
<p>{text["speed_text"]}</p>
<dl>{rows}</dl>
<p>{text["speed_note"]}</p>
<div class="points">{points}</div>
</main>
</body>
</html>
"""
    (FOLDER / ("" if language == "tr" else language) / "index.html").write_text(page)
