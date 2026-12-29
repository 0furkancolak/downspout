#!/usr/bin/env bash
# Installs what installers.sh made, opens the window from where it lands, takes a picture of the
# screen for dist/, and removes it again.
# Only for a throwaway machine such as the one in CI: it changes the installed programs.
set -Eeuo pipefail
trap 'echo "error: line $LINENO: $BASH_COMMAND" >&2' ERR
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
seconds_open=15

# try_window <picture> <command...>: the window has to stay open. `take_picture` differs for each system.
try_window() {
    local picture=$1 window log
    shift
    DOWNSPOUT_DATA_DIR=$(mktemp -d)
    export DOWNSPOUT_DATA_DIR
    log=$(mktemp)
    "$@" > "$log" 2>&1 &
    window=$!
    sleep "$seconds_open"
    cat "$log"
    if ! kill -0 "$window"; then
        echo "error: the program ended by itself" >&2
        exit 1
    fi
    take_picture "$picture"
    kill "$window"
    wait "$window" || true
}

# try_command <command...>: a file has to arrive, loaded by the program in the background.
try_command() {
    local folder file
    DOWNSPOUT_DATA_DIR=$(mktemp -d)
    export DOWNSPOUT_DATA_DIR
    folder=$(mktemp -d)
    file=$("$@" get "https://nodejs.org/dist/v24.0.0/SHASUMS256.txt" --folder "$folder" | tr -d '\r')
    grep -q "node-v24.0.0.tar.gz" "$file"
}

case "$(uname)" in
    Darwin)
        take_picture() { screencapture -x "$1"; }
        volume=$(mktemp -d)
        hdiutil attach -quiet -nobrowse -readonly -mountpoint "$volume" "dist/downspout-$version-universal-apple-darwin.dmg"
        test "$(readlink "$volume/Applications")" = /Applications
        program="$volume/Downspout.app/Contents/MacOS/downspout"
        codesign --verify --strict "$volume/Downspout.app"
        # The runner is an Apple silicon Mac, and Rosetta runs the half for Intel there.
        for processor in arm64 x86_64; do
            arch "-$processor" "$program" --version | grep -F "$version"
            try_command arch "-$processor" "$program"
            try_window "dist/window-macos-$processor.png" arch "-$processor" "$program"
        done
        hdiutil detach -quiet "$volume"
        ;;
    Linux)
        sudo apt-get update -qq
        sudo apt-get install -y -qq xvfb imagemagick xdotool sway grim "./dist/downspout_${version}_amd64.deb" > /dev/null
        /usr/bin/downspout --version | grep -F "$version"
        # Without a screen, as a script or an assistant calls it.
        try_command /usr/bin/downspout
        # An empty window has one colour.
        check_picture() {
            local colours
            colours=$(identify -format %k "$1")
            echo "$1 has $colours colours"
            test "$colours" -gt 100
        }

        # Not of the whole screen: X11 leaves out windows with another colour depth, which this one has.
        take_picture() {
            import -window "$(xdotool search --onlyvisible --class downspout | head -1)" "$1"
        }
        Xvfb :99 -screen 0 1280x800x24 &
        screen=$!
        sleep 2
        # OpenGL, because the Vulkan of Mesa 23.2 draws nothing in Xvfb, not even its own vkcube.
        DISPLAY=:99 VK_ICD_FILENAMES=/nowhere try_window dist/window-linux-x11.png /usr/bin/downspout
        kill "$screen"
        check_picture dist/window-linux-x11.png

        XDG_RUNTIME_DIR=$(mktemp -d)
        export XDG_RUNTIME_DIR
        printf 'xwayland disable\noutput HEADLESS-1 resolution 1280x800\n' > "$XDG_RUNTIME_DIR/sway.conf"
        WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=1 WLR_RENDERER=pixman \
            sway -c "$XDG_RUNTIME_DIR/sway.conf" 2> /dev/null &
        screen=$!
        sleep 4
        export WAYLAND_DISPLAY=wayland-1
        take_picture() { grim "$1"; }
        try_window dist/window-linux-wayland.png /usr/bin/downspout
        kill "$screen"
        check_picture dist/window-linux-wayland.png
        sudo apt-get remove -y -qq downspout > /dev/null
        test ! -e /usr/bin/downspout
        ;;
    *)
        take_picture() { powershell -NoProfile -File packaging/windows/take-picture.ps1 "$1"; }
        installed="$(cygpath "$LOCALAPPDATA")/Programs/Downspout"
        # Twice, because the second time is an update.
        for _ in 1 2; do
            MSYS2_ARG_CONV_EXCL='*' "dist/downspout-$version-x86_64-pc-windows-msvc-setup.exe" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART
        done
        "$installed/downspout.com" --version | grep -F "$version"
        try_command "$installed/downspout.com"
        path_of_user() { powershell -NoProfile -Command "[Environment]::GetEnvironmentVariable('Path', 'User')"; }
        # Once, although it was installed twice.
        test "$(path_of_user | tr ';' '\n' | grep -ic 'Programs.Downspout')" = 1
        test -e "$(cygpath "$APPDATA")/Microsoft/Windows/Start Menu/Programs/Downspout.lnk"
        try_window dist/window-windows.png "$installed/downspout.exe"
        MSYS2_ARG_CONV_EXCL='*' "$installed/unins000.exe" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART
        # The uninstaller goes on in a copy of itself after it returns.
        # It takes the folder out of PATH last.
        is_removed() { [ ! -e "$installed/downspout.exe" ] && ! path_of_user | grep -iq 'Programs.Downspout'; }
        for _ in $(seq 30); do
            if is_removed; then break; fi
            sleep 1
        done
        test ! -e "$installed/downspout.exe"
        is_removed
        ;;
esac
echo "installed, opened and removed Downspout $version"
