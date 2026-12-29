#!/usr/bin/env bash
# Turns the folder that package.sh left in dist/ into something a person can open and install:
# a disk image for the Mac, a setup program for Windows, a package for Debian and Ubuntu.
# On macOS, SIGN_IDENTITY signs the disk image. The app in it keeps the signature it has.
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
summary=$(sed -n 's/^description = "\(.*\)"/\1/p' Cargo.toml | head -1)

make_disk_image() {
    local folder="dist/downspout-$version-universal-apple-darwin" content
    content=$(mktemp -d)
    ditto "$folder/Downspout.app" "$content/Downspout.app"
    ln -s /Applications "$content/Applications"
    hdiutil create -quiet -ov -volname "Downspout $version" -srcfolder "$content" -fs HFS+ -format UDZO "$folder.dmg"
    rm -r "$content"
    if [ -n "${SIGN_IDENTITY:-}" ]; then
        codesign --force --timestamp --sign "$SIGN_IDENTITY" "$folder.dmg"
    fi
    echo "$folder.dmg"
}

make_setup_program() {
    export APP_VERSION="$version" APP_FOLDER="downspout-$version-x86_64-pc-windows-msvc"
    "/c/Program Files (x86)/Inno Setup 6/ISCC.exe" -Q packaging/windows/setup.iss
    echo "dist/$APP_FOLDER-setup.exe"
}

make_debian_package() {
    local folder="dist/downspout-$version-x86_64-unknown-linux-gnu" root work depends
    local package="dist/downspout_${version}_amd64.deb"
    work=$(mktemp -d)
    root="$work/root"
    install -Dm755 "$folder/downspout" "$root/usr/bin/downspout"
    install -Dm644 LICENSE "$root/usr/share/doc/downspout/copyright"
    install -Dm644 -t "$root/usr/share/doc/downspout" THIRD_PARTY_LICENSES.txt README*.md CHANGELOG.md
    install -Dm644 -t "$root/usr/share/applications" packaging/linux/downspout.desktop
    install -Dm644 brand/logo/app-icon.svg "$root/usr/share/icons/hicolor/scalable/apps/downspout.svg"
    # dpkg-shlibdeps only works beside a debian/control file.
    mkdir "$work/debian"
    touch "$work/debian/control"
    depends=$(cd "$work" && dpkg-shlibdeps -O "root/usr/bin/downspout" | sed 's/^shlibs:Depends=//')
    # The window loads these at run time, so the program file does not name them.
    depends+=", libxkbcommon-x11-0, libvulkan1, mesa-vulkan-drivers"
    # Without one of the fonts that the window knows it does not open.
    depends+=", fonts-dejavu-core | fonts-noto-core | fonts-ubuntu | fonts-cantarell"
    mkdir "$root/DEBIAN"
    cat > "$root/DEBIAN/control" <<CONTROL
Package: downspout
Version: $version
Architecture: amd64
Maintainer: The Downspout contributors <noreply@downspout.invalid>
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: $depends
Section: net
Priority: optional
Description: $summary
CONTROL
    chmod -R u=rwX,go=rX "$root"
    dpkg-deb --root-owner-group --build "$root" "$package" > /dev/null
    rm -r "$work"
    echo "$package"
}

case "$(uname)" in
    Darwin) make_disk_image ;;
    Linux) make_debian_package ;;
    *) make_setup_program ;;
esac
