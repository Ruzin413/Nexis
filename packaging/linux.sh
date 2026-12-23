#!/bin/bash
# Packs a built Nexis for Linux: target/linux/Nexis-linux-x86_64.tar.gz and .deb
#
#   packaging/linux.sh <program> <list of licences> [number of the build]
#
# Runs on Debian or Ubuntu; needs only dpkg-dev.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
program=$(realpath "$1")
licences=$(realpath "$2")
version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' "$root/Cargo.toml")
[ -n "$version" ] || { echo "no version in Cargo.toml"; exit 1; }
out=$root/target/linux
rm -rf "$out"
mkdir -p "$out"
umask 022

# Names of functions stay, for the reports of crashes.
strip --strip-debug -o "$out/nexis" "$program"

folder=$out/Nexis-linux-x86_64
install -Dm755 "$out/nexis" "$folder/nexis"
install -m644 "$root/packaging/nexis.desktop" "$root/assets/brand/nexis-512.png" "$licences" "$folder/"
mv "$folder/nexis-512.png" "$folder/nexis.png"
tar -C "$out" --owner=0 --group=0 -czf "$out/Nexis-linux-x86_64.tar.gz" Nexis-linux-x86_64

deb=$out/deb
install -Dm755 "$out/nexis" "$deb/usr/bin/nexis"
install -Dm644 "$root/packaging/nexis.desktop" "$deb/usr/share/applications/nexis.desktop"
for size in 192 512; do
  install -Dm644 "$root/assets/brand/nexis-$size.png" "$deb/usr/share/icons/hicolor/${size}x$size/apps/nexis.png"
done
install -Dm644 "$licences" "$deb/usr/share/doc/nexis/$(basename "$licences")"

# The libraries it is linked with, then those it opens by itself.
mkdir -p "$out/debian"
echo "Source: nexis" > "$out/debian/control"
linked=$(cd "$out" && dpkg-shlibdeps -O nexis | sed -n 's/^shlibs:Depends=//p')
[ -n "$linked" ] || { echo "its libraries are not known"; exit 1; }
mkdir -p "$deb/DEBIAN"
cat > "$deb/DEBIAN/control" <<END
Package: nexis
Version: $version+${3:-0}
Architecture: amd64
Maintainer: Nexis <nexis@localhost>
Section: editors
Priority: optional
Installed-Size: $(du -sk "$deb/usr" | cut -f1)
Depends: $linked, libvulkan1, libwayland-client0, libegl1, xdg-utils
Recommends: mesa-vulkan-drivers, libgl1-mesa-dri, xdg-desktop-portal, xdg-desktop-portal-gtk | xdg-desktop-portal-backend, zenity | kdialog, cups-client
Suggests: fonts-liberation, fonts-crosextra-caladea, fonts-noto-core
Description: Documents, workbooks and presentations
 Nexis opens and writes the files of Word, Excel and PowerPoint, and reads
 PDF files.
END
dpkg-deb --root-owner-group --build "$deb" "$out/Nexis-linux-x86_64.deb"
dpkg-deb --info "$out/Nexis-linux-x86_64.deb"
ls -l "$out"/*.gz "$out"/*.deb
