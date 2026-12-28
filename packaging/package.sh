#!/usr/bin/env bash
# Builds the release and packs it with its licences into dist/.
# On macOS, SIGN_IDENTITY holds the name of a "Developer ID Application" certificate. Without it
# the app gets an ad-hoc signature, and macOS warns when somebody opens a downloaded copy.
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
target=$(rustc -vV | sed -n 's/^host: //p')
# One Mac package runs on Apple silicon and Intel.
mac_targets=(aarch64-apple-darwin x86_64-apple-darwin)
exe=""
case "$target" in
    *-apple-darwin) target=universal-apple-darwin ;;
    *-windows-*) exe=.exe ;;
esac
folder="dist/downspout-$version-$target"

sign() {
    # Without this right the app may not ask the Mac to shut down.
    local rights=packaging/entitlements.plist
    if [ -n "${SIGN_IDENTITY:-}" ]; then
        codesign --force --options runtime --entitlements "$rights" --timestamp --sign "$SIGN_IDENTITY" "$1"
    else
        codesign --force --options runtime --entitlements "$rights" --sign - "$1"
    fi
    codesign --verify --strict --verbose=2 "$1"
}

make_app() {
    local app="$folder/Downspout.app"
    local contents="$app/Contents"
    mkdir -p "$contents/MacOS" "$contents/Resources"
    cp "$binary" "$contents/MacOS/downspout"
    cp brand/logo/Downspout.icns LICENSE THIRD_PARTY_LICENSES.txt "$contents/Resources/"
    cp packaging/Info.plist "$contents/Info.plist"
    plutil -insert CFBundleShortVersionString -string "$version" "$contents/Info.plist"
    plutil -insert CFBundleVersion -string "$version" "$contents/Info.plist"
    plutil -insert LSMinimumSystemVersion -string "$MACOSX_DEPLOYMENT_TARGET" "$contents/Info.plist"
    sign "$app"
}

# Without this the program would carry the folder names of whoever builds it.
source_folder=$PWD
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
home_folder=$HOME
if [ -n "$exe" ]; then
    # The compiler and the program write paths with "\", the shell with "/".
    source_folder=$(cygpath -w "$source_folder")
    cargo_home=$(cygpath -w "$cargo_home")
    home_folder=$(cygpath -w "$home_folder")
fi
target_folder="${CARGO_TARGET_DIR:-$source_folder/target}"
rust_flags=()
for map in "$target_folder=/target" "$source_folder=/source" "$cargo_home=/cargo"; do
    rust_flags+=("--remap-path-prefix=$map")
    # The C compiler of Windows does not know this option.
    if [ -z "$exe" ]; then
        export CFLAGS="${CFLAGS:-} -ffile-prefix-map=$map"
        export CXXFLAGS="${CXXFLAGS:-} -ffile-prefix-map=$map"
    fi
done
if [ -n "$exe" ]; then
    # Otherwise it starts only where the Visual C++ runtime is installed.
    rust_flags+=("-Ctarget-feature=+crt-static")
fi
# Cargo splits this variable at the unit separator, so folder names may contain spaces.
CARGO_ENCODED_RUSTFLAGS=$(IFS=$'\x1f'; echo "${rust_flags[*]}")
export CARGO_ENCODED_RUSTFLAGS

if [ "$target" = universal-apple-darwin ]; then
    export MACOSX_DEPLOYMENT_TARGET=11.0
    programs=()
    for mac_target in "${mac_targets[@]}"; do
        cargo build --release --locked --bin downspout --target "$mac_target"
        programs+=("$target_folder/$mac_target/release/downspout")
    done
    mkdir -p "$target_folder/universal"
    binary="$target_folder/universal/downspout"
    lipo -create "${programs[@]}" -output "$binary"
else
    bins=(--bin downspout)
    # Beside the window, Windows needs a program of its own for the terminal.
    [ -z "$exe" ] || bins+=(--bin downspout-console)
    cargo build --release --locked "${bins[@]}"
    binary="$target_folder/release/downspout$exe"
fi
binaries=("$binary")
[ -z "$exe" ] || binaries+=("$target_folder/release/downspout-console.exe")
for binary in "${binaries[@]}"; do
    for private_path in "$cargo_home" "$source_folder" "$target_folder" "$home_folder"; do
        if grep -aqF -e "$private_path/" -e "$private_path\\" "$binary"; then
            # The C code of some crates keeps its folder there. At GitHub that names nobody.
            if [ -n "$exe" ] && [ "${GITHUB_ACTIONS:-}" = true ]; then
                echo "$binary contains the path $private_path"
                continue
            fi
            echo "error: $binary contains the path $private_path" >&2
            exit 1
        fi
    done
    if [ -n "$exe" ] && grep -aqi "vcruntime140" "$binary"; then
        echo "error: $binary needs the Visual C++ runtime" >&2
        exit 1
    fi
done
binary=${binaries[0]}

rm -rf "$folder" "$folder".*
mkdir -p "$folder/docs" "$folder/brand/logo"
cp "$binary" LICENSE THIRD_PARTY_LICENSES.txt README*.md CHANGELOG.md "$folder/"
# The pictures of the README.
cp docs/downspout.png "$folder/docs/"
cp brand/logo/app-icon.svg "$folder/brand/logo/"

if [ "$(uname)" = Darwin ]; then
    sign "$folder/downspout"
    make_app
elif [ -n "$exe" ]; then
    # Somebody who types "downspout" gets the .com before the .exe.
    cp "${binaries[1]}" "$folder/downspout.com"
    "$folder/downspout.com" --version
    # For whoever wants no setup program.
    (cd dist && 7z a -bso0 "$(basename "$folder").zip" "$(basename "$folder")")
else
    cp packaging/linux/downspout.desktop "$folder/"
    tar -C dist --owner=0 --group=0 --numeric-owner -czf "$folder.tar.gz" "$(basename "$folder")"
fi
"$folder/downspout$exe" --version
ls -l dist
