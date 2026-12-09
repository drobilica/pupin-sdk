#!/usr/bin/env bash
set -euo pipefail
umask 022

sdk=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
ui=$(realpath -- "${1:-$sdk/../pupinUI}")
output=$(realpath -m -- "${2:-$sdk/dist}")
ui_commit=34e25d16fb5bd800ba0219bcf1bd6bc16872d0b4
target=x86_64-unknown-linux-gnu
[[ $(dpkg --print-architecture) == amd64 ]] || { echo 'Build the desktop package on amd64 Linux.' >&2; exit 1; }
timeout 30 git -C "$ui" cat-file -e "$ui_commit^{commit}" || { echo "The pupinUI checkout needs commit $ui_commit." >&2; exit 1; }

work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
root=$work/root
ui_source=$work/pupinUI
doc=$root/usr/share/doc/pupin-desktop
mkdir -p "$ui_source" "$root/DEBIAN" "$root/usr/bin" "$root/usr/lib/pupin-desktop" "$doc"
timeout 60 git -C "$ui" archive "$ui_commit" | tar -x -C "$ui_source"
sdk_target_dir=${CARGO_TARGET_DIR:-$sdk/target}
sdk_target_dir=$(realpath -m -- "$sdk_target_dir")
ui_target_dir=$sdk_target_dir/desktop-ui

(cd "$sdk" && cargo build --locked --release --target "$target" --target-dir "$sdk_target_dir" -p megalink-viewer -p megalink-sim -p megalink)
(cd "$ui_source" && cargo build --locked --release --target "$target" --target-dir "$ui_target_dir" --no-default-features --bin pupinui)
for binary in megalink-viewer megalink-sim megalink; do
    install -m 755 "$sdk_target_dir/$target/release/$binary" "$root/usr/bin/"
done
install -m 755 "$ui_target_dir/$target/release/pupinui" "$root/usr/lib/pupin-desktop/"
desktop-file-validate "$sdk/packaging/pupin-desktop.desktop"
install -Dm644 "$sdk/packaging/pupin-desktop.desktop" "$root/usr/share/applications/pupin-desktop.desktop"
install -Dm644 "$ui_source/crates/pupinui/assets/boot-logo.png" "$root/usr/share/pixmaps/pupin-desktop.png"
{
    printf 'Pupin SDK (MIT)\n\n'
    cat "$sdk/LICENSE"
    printf '\nBundled pupinUI (GPL-3.0-or-later)\nSource: https://github.com/drobilica/pupinUI/tree/%s\n\n' "$ui_commit"
    cat "$ui_source/LICENSE"
    printf '\nSpleen fonts (BSD-2-Clause)\n\n'
    cat "$sdk/crates/pupin-gfx/assets/fonts/LICENSE.spleen"
} > "$doc/copyright"

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$sdk/Cargo.toml" | head -1)
size=$(du -sk --exclude=DEBIAN "$root" | cut -f1)
mkdir "$work/debian"
cat > "$work/debian/control" <<'CTL'
Source: pupin-desktop
Section: utils
Priority: optional
Maintainer: drobilica <drobilica@users.noreply.github.com>

Package: pupin-desktop
Architecture: amd64
Description: Pupin Desktop
CTL
dependencies=$(cd "$work" && dpkg-shlibdeps -O "$root"/usr/bin/* "$root/usr/lib/pupin-desktop/pupinui")
dependencies=${dependencies#shlibs:Depends=}
cat > "$root/DEBIAN/control" <<CTL
Package: pupin-desktop
Version: $version-${PUPIN_DESKTOP_REV:-4}
Architecture: amd64
Maintainer: drobilica <drobilica@users.noreply.github.com>
Installed-Size: $size
Depends: $dependencies, libx11-6, libxcursor1
Recommends: adb, bluez, iproute2
Section: utils
Priority: optional
Description: Pupin Desktop for CardputerZero
 Runs the native simulator and connects to a physical CardputerZero.
CTL
mkdir -p "$output"
package=$output/pupin-desktop_${version}-${PUPIN_DESKTOP_REV:-4}_amd64.deb
dpkg-deb --root-owner-group -b "$root" "$package" >/dev/null
printf '%s\n' "$package"
