#!/bin/sh
# Builds the release executable for this Linux machine and packs it into
# dist/playterm-<version>-linux-<arch>.tar.gz (arch: x64 or arm64, the machine's own; no cross
# build). The archive holds one folder, playterm-<version>-linux-<arch>/, with the executable,
# a desktop entry, the icon, the READMEs (Korean and English) and the license.
#
#   scripts/package-linux.sh                  # build and package
#   scripts/package-linux.sh --skip-build     # package what an earlier build made (no cargo)
#
# At run time the executable needs the usual desktop libraries (X11 or Wayland, OpenGL), ALSA,
# libudev, OpenSSL 3 and libxkbcommon-x11 with libxcb-xkb (loaded with dlopen, so ldd does not
# list them); the release workflow builds it on Ubuntu 22.04 (glibc 2.35).
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

[ "$(uname -s)" = Linux ] || { echo "package-linux.sh runs on Linux only" >&2; exit 1; }

version=$(sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -n 1)
[ -n "$version" ] || { echo "no version in Cargo.toml" >&2; exit 1; }

case "$(uname -m)" in
    x86_64) arch=x64 ;;
    aarch64 | arm64) arch=arm64 ;;
    *) echo "unsupported architecture: $(uname -m)" >&2; exit 1 ;;
esac

if [ "${1:-}" != --skip-build ]; then
    cargo build --release --locked -p playterm
fi

exe=target/release/playterm
[ -x "$exe" ] || { echo "$exe is missing: build first" >&2; exit 1; }

name="playterm-$version-linux-$arch"
stage="target/package-linux/$name"
rm -rf "target/package-linux"
mkdir -p "$stage" dist
cp "$exe" "$stage/playterm"
cp assets/playterm.png "$stage/playterm.png"
cp LICENSE "$stage/LICENSE"
cp README.md "$stage/README.md"
cp README.en.md "$stage/README.en.md"
cat > "$stage/playterm.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=playterm
Comment=SSH/Telnet/Serial/RDP terminal
Exec=playterm
Icon=playterm
Terminal=false
Categories=System;TerminalEmulator;Network;
EOF

tar -C target/package-linux -czf "dist/$name.tar.gz" "$name"
(cd dist && sha256sum "$name.tar.gz") > "dist/SHA256SUMS-linux-$arch.txt"
echo "== dist/$name.tar.gz"
cat "dist/SHA256SUMS-linux-$arch.txt"
