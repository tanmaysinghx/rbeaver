#!/usr/bin/env bash
# Makes the .tar.gz, .deb and .AppImage from a release binary.
# Usage: package.sh <rbeaver binary> <version> <output dir>; rbeaver-cli is taken from the same folder
set -euo pipefail
bin=$(realpath "$1") version=$2
cli=$(dirname "$bin")/rbeaver-cli
mkdir -p "$3"; out=$(realpath "$3")
root=$(cd "$(dirname "$0")/../.." && pwd)
here=$root/packaging/linux
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT

# files under /usr, the same in the .deb and the AppImage
usr=$work/usr
install -Dm755 "$bin" "$usr/bin/rbeaver"
install -Dm755 "$cli" "$usr/bin/rbeaver-cli"
install -Dm644 "$here/dev.artcraft.rbeaver.desktop" -t "$usr/share/applications"
for n in 16 32 48 64 128 256 512; do
  install -Dm644 "$root/assets/icon/png/rbeaver-$n.png" "$usr/share/icons/hicolor/${n}x${n}/apps/rbeaver.png"
done
install -Dm644 "$root"/LICENSE-* "$root/assets/fonts/Noto-LICENSE.txt" -t "$usr/share/doc/rbeaver"

# .tar.gz
tar=$work/rbeaver-$version; mkdir "$tar"
cp "$bin" "$tar/rbeaver"; cp "$cli" "$tar/rbeaver-cli"
cp "$root"/LICENSE-* "$root/README.md" "$root/assets/fonts/Noto-LICENSE.txt" "$tar"
tar -C "$work" --owner=0 --group=0 -czf "$out/RBeaver-linux-x64.tar.gz" "rbeaver-$version"

# .deb: window-system and graphics libraries are loaded at run time, so they are listed by hand
deb=$work/deb; mkdir -p "$deb/DEBIAN"; cp -r "$usr" "$deb/usr"
cat > "$deb/DEBIAN/control" <<EOF
Package: rbeaver
Version: $version
Architecture: amd64
Maintainer: The RBeaver contributors <tanmaysinghx@users.noreply.github.com>
Installed-Size: $(du -sk "$usr" | cut -f1)
Depends: libc6 (>= 2.35), libgcc-s1, libstdc++6 (>= 12), libwayland-client0, libwayland-egl1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0, libegl1
Recommends: mesa-vulkan-drivers, xdg-desktop-portal, gnome-keyring | kwalletmanager
Section: database
Priority: optional
Homepage: https://github.com/tanmaysinghx/rbeaver
Description: Native database client with DBeaver's layout and shortcuts
 RBeaver browses, queries and edits SQLite, PostgreSQL, MySQL, MariaDB,
 Oracle and ClickHouse databases. rbeaver-cli does so from a terminal.
EOF
dpkg-deb --build --root-owner-group "$deb" "$out/RBeaver-linux-x64.deb"

# AppImage: tool and runtime are pinned by version and checksum
fetch() { curl -fsSL --retry 3 -o "$work/$1" "$2"; echo "$3  $work/$1" | sha256sum -c -; }
gh=https://github.com/AppImage
fetch appimagetool "$gh/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage" ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
fetch runtime "$gh/type2-runtime/releases/download/20251108/runtime-x86_64" 2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
chmod +x "$work/appimagetool"
app=$work/AppDir; mkdir "$app"; cp -r "$usr" "$app/usr"
cp "$here/dev.artcraft.rbeaver.desktop" "$app/"
cp "$root/assets/icon/png/rbeaver-256.png" "$app/rbeaver.png"
ln -s usr/bin/rbeaver "$app/AppRun"
ARCH=x86_64 VERSION=$version "$work/appimagetool" --appimage-extract-and-run --no-appstream \
  --runtime-file "$work/runtime" "$app" "$out/RBeaver-linux-x64.AppImage"

# each package must hold a program that starts and reports this version
want="rbeaver $version"
[ "$("$out/RBeaver-linux-x64.AppImage" --appimage-extract-and-run --version)" = "$want" ]
dpkg-deb -x "$out/RBeaver-linux-x64.deb" "$work/check"
[ "$("$work/check/usr/bin/rbeaver" --version)" = "$want" ]
[ "$("$work/check/usr/bin/rbeaver-cli" --version)" = "rbeaver-cli $version" ]
