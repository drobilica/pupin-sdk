#!/usr/bin/env bash
set -euo pipefail
umask 022

sdk=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
ui=$(realpath -- "${1:-$sdk/../pupinUI}")
output=$(realpath -m -- "${2:-$sdk/dist}")
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT

timeout 60 git -C "$sdk" archive --prefix=pupin-sdk/ HEAD | tar -x -C "$work"
ui_commit=$(< "$work/pupin-sdk/packaging/pupinui-revision")
timeout 60 git -C "$ui" archive --prefix=pupinUI/ "$ui_commit" | tar -x -C "$work"
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$work/pupin-sdk/Cargo.toml" | head -1)
mkdir "$work/.cargo"
(
    cd "$work"
    cargo vendor --locked --versioned-dirs --manifest-path pupin-sdk/Cargo.toml \
        --sync pupinUI/Cargo.toml vendor > .cargo/config.toml
)
for component in pupin-sdk pupinUI; do
    (cd "$work/$component" && cargo metadata --offline --locked --format-version 1 >/dev/null)
done
cat > "$work/README.txt" <<'TXT'
Pupin Desktop source

The SDK and pupinUI trees include their original licenses and Cargo lockfiles.
The native desktop builds use the vendored Rust dependencies and rustc/Cargo.

    cd pupin-sdk
    cargo build --offline --locked --release -p megalink-viewer -p megalink -p megalink-sim
    cd ../pupinUI
    cargo build --offline --locked --release --no-default-features --bin pupinui

Package assembly is in pupin-sdk/packaging/build-deb.sh.
TXT
mkdir -p "$output"
archive=$output/pupin-desktop_${version}-${PUPIN_DESKTOP_REV:-1}_source.tar.xz
tar -C "$work" -I "xz -T2 -3" -cf "$archive" .cargo README.txt pupin-sdk pupinUI vendor
printf '%s\n' "$archive"
