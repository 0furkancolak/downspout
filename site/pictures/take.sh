#!/usr/bin/env bash
# take.sh <language> <folder>: see .github/workflows/pictures.yml. Only for a throwaway machine.
set -Eeuo pipefail
trap 'echo "error: line $LINENO: $BASH_COMMAND" >&2' ERR
language=$1
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$2"
pictures=$(cd "$2" && pwd)
npm_folder=$(dirname "$pictures")
export PLAYWRIGHT_BROWSERS_PATH="$HOME/.cache/ms-playwright"
HOME=/home/you
sudo install -d -o "$USER" "$HOME"
export HOME DISPLAY=:97 DOWNSPOUT_DATA_DIR="$HOME/data" LANGUAGE="$language"
# OpenGL, as in packaging/try-installers.sh.
export VK_ICD_FILENAMES=/nowhere GPUI_X11_SCALE_FACTOR=2
mkdir -p "$HOME/Downloads" "$HOME/.config/chromium" "$DOWNSPOUT_DATA_DIR" "$HOME/page" "$HOME/.config/fontconfig"
cat > "$HOME/.config/fontconfig/fonts.conf" <<'XML'
<?xml version="1.0"?><!DOCTYPE fontconfig SYSTEM "fonts.dtd"><fontconfig>
<alias binding="strong"><family>system-ui</family><prefer><family>Noto Sans</family></prefer></alias></fontconfig>
XML
echo "{\"language\":\"$language\",\"folder\":\"$HOME/Downloads\",\"tenths_of_megabyte\":250,\"shows_more\":true}" > "$DOWNSPOUT_DATA_DIR/settings.json"

Xvfb "$DISPLAY" -screen 0 2560x1700x24 > /dev/null 2>&1 &
sleep 2
openbox > /dev/null 2>&1 &
downspout > "$pictures/downspout.log" 2>&1 &
for _ in $(seq 30); do
    if window=$(xdotool search --onlyvisible --class downspout); then break; fi
    sleep 1
done
if [ -z "$window" ]; then
    jobs
    xdotool search --name "" getwindowname %@
    import -window root "$pictures/screen.png"
    exit 1
fi
window=${window%%$'\n'*}
xdotool getwindowgeometry "$window"

# take <name> [<part>]
take() { import -window "$window" ${2:+-crop "$2" +repage} "$pictures/$1.png"; }
# Places are those of a window of 1120 to 720.
click() { xdotool mousemove --window "$window" $(($1 * 2)) $(($2 * 2)) sleep 0.3 click 1; sleep 2; }
keys() { xdotool windowfocus --sync "$window" key "$1"; sleep 2; }

# A page with a film in three qualities and some files.
curl -sSfL https://download.blender.org/durian/trailer/sintel_trailer-1080p.mp4 -o "$HOME/film.mp4"
ffmpeg -loglevel error -i "$HOME/film.mp4" -filter_complex "[0:v]split=3[a][b][c];[b]scale=-2:720[b1];[c]scale=-2:480[c1]" \
    -map "[a]" -map 0:a -map "[b1]" -map 0:a -map "[c1]" -map 0:a -c:v libx264 -preset ultrafast -b:v:0 5M -b:v:1 2.5M -b:v:2 1M \
    -c:a aac -f hls -hls_playlist_type vod -master_pl_name master.m3u8 -var_stream_map "v:0,a:0 v:1,a:1 v:2,a:2" "$HOME/page/%v.m3u8"
head -c 3000000 /dev/urandom > "$HOME/page/sintel-subtitles.zip"
cp "$here/page.html" "$HOME/page/index.html"
python3 -m http.server 8000 --bind 127.0.0.1 --directory "$HOME/page" > /dev/null 2>&1 &

click 721 420
take connect-before
click 464 130
take connect-waiting
ls -R "$HOME/.config/chromium" || true
# The browser that has the extension takes the click on a link, and the window has to notice both.
(cd "$npm_folder" && cp "$here/browser.mjs" . && node browser.mjs "$language" "$DOWNSPOUT_DATA_DIR/extension" "$pictures/popup-$language.png")
take "browsers-$language" 1400x610+420+144
keys Escape
sleep 3
take list-after-browser
downspout list | tee "$pictures/list.txt"
grep -q sintel-subtitles.zip "$pictures/list.txt"
cmp "$HOME/page/sintel-subtitles.zip" "$HOME/Downloads/sintel-subtitles.zip"

# Only what can be downloaded goes from the clipboard to the form.
copy() { printf %s "$1" | xclip -selection clipboard; }
copy "Milk, bread, https://example.com/article"
keys ctrl+n
take form-after-words
keys Escape
copy "https://download.blender.org/release/Blender4.5/blender-4.5.0-macos-arm64.dmg"
keys ctrl+n
take "add-$language" 1120x940+560+143
keys Escape

ids=$(downspout list --json | python3 -c 'import json, sys; items = json.load(sys.stdin); print(*[item["id"] for item in (items["downloads"] if "downloads" in items else items)])')
# shellcheck disable=SC2086
downspout remove $ids > /dev/null
for file in https://upload.wikimedia.org/wikipedia/commons/c/c8/Example.ogg https://www.rfc-editor.org/rfc/rfc9110.pdf \
    https://www.gutenberg.org/ebooks/1342.epub3.images https://download.blender.org/durian/trailer/sintel_trailer-1080p.mp4; do
    downspout get "$file" --seconds 20 > /dev/null || true
done
# The speed limit keeps these on their way for the picture.
downspout get --background https://download.blender.org/release/Blender4.5/blender-4.5.0-macos-arm64.dmg \
    https://download.blender.org/release/Blender4.5/blender-4.5.0-linux-x64.tar.xz \
    https://download.blender.org/demo/movies/BBB/bbb_sunflower_1080p_30fps_normal.mp4.zip > /dev/null
sleep 3
click 400 140
take try-slow-click
xdotool mousemove --window "$window" 800 272 mousedown 1 sleep 0.1 mouseup 1
sleep 1
take try-held
keys Down
take try-key
click 400 180
take try-after-key
take "window-$language"

# A row takes a click, in a new window and after a form was open.
export DOWNSPOUT_DATA_DIR="$HOME/data-2"
mkdir "$DOWNSPOUT_DATA_DIR"
echo "{\"folder\":\"$HOME/Downloads\"}" > "$DOWNSPOUT_DATA_DIR/settings.json"
downspout > "$pictures/downspout-2.log" 2>&1 &
sleep 8
downspout get --background http://127.0.0.1:8000/index.html http://127.0.0.1:8000/0.m3u8 http://127.0.0.1:8000/sintel-subtitles.zip > /dev/null
sleep 2
window=$(xdotool search --onlyvisible --class downspout | sort -n | tail -1)
xdotool search --onlyvisible --class downspout
xdotool windowraise "$window" windowfocus "$window"
take row-0
click 400 140
take row-1
click 60 104
take row-2
click 60 56
keys ctrl+n
keys Escape
click 400 180
take row-3
click 195 701
take row-4
keys Escape
click 400 140
take row-5
click 60 56
downspout remove $(downspout list | awk '{print $1}') > /dev/null
downspout get --background http://127.0.0.1:8000/index.html http://127.0.0.1:8000/sintel-subtitles.zip > /dev/null
sleep 2
click 400 140
take row-6
