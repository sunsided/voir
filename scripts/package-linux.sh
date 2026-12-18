#!/usr/bin/env bash
# Package an auditable release build into dist/:
#   voir-<version>-<target>.tar.gz    binary, SBOM, desktop entry, icon, README, LICENSE
#   voir-<version>-<target>.cdx.json  CycloneDX SBOM extracted from the binary
# and, for glibc targets, a .deb (cargo-deb) and voir-<version>-<arch>.AppImage.
#
# Usage: scripts/package-linux.sh <target-triple> <version>
# Expects target/<target-triple>/release/voir built with `cargo auditable build`.
# AppImage needs APPIMAGETOOL and APPIMAGE_RUNTIME (type2 runtime file); without them it is skipped.
set -euo pipefail

target=${1:?target triple}
version=${2:?version, e.g. v0.1.0}
arch=${target%%-*}
bin="target/$target/release/voir"
stem="voir-$version-$target"

mkdir -p dist
# actions/attest only accepts CycloneDX with a serialNumber, which auditable2cdx omits.
auditable2cdx "$bin" | jq --arg sn "urn:uuid:$(cat /proc/sys/kernel/random/uuid)" \
    '{bomFormat, specVersion, serialNumber: $sn} + .' > "dist/$stem.cdx.json"

staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT
mkdir "$staging/$stem"
cp "$bin" assets/voir.desktop assets/voir.svg README.md LICENSE "$staging/$stem/"
cp "dist/$stem.cdx.json" "$staging/$stem/voir.cdx.json"
tar -czf "dist/$stem.tar.gz" -C "$staging" "$stem"

case "$target" in
  *-linux-gnu) ;;
  *) exit 0 ;;
esac

cargo deb --no-build --no-strip --target "$target" --output dist/

if [ -z "${APPIMAGETOOL:-}" ] || [ -z "${APPIMAGE_RUNTIME:-}" ]; then
  echo "APPIMAGETOOL or APPIMAGE_RUNTIME unset; skipping the AppImage" >&2
  exit 0
fi
appdir="$staging/voir.AppDir"
install -Dm755 "$bin" "$appdir/usr/bin/voir"
install -Dm644 assets/voir.desktop "$appdir/usr/share/applications/voir.desktop"
install -Dm644 assets/voir.svg "$appdir/usr/share/icons/hicolor/scalable/apps/voir.svg"
cp assets/voir.desktop assets/voir.svg "$appdir/"
ln -s voir.svg "$appdir/.DirIcon"
ln -s usr/bin/voir "$appdir/AppRun"
# Extract-and-run: CI runners have no FUSE for the appimagetool AppImage itself.
ARCH=$arch APPIMAGE_EXTRACT_AND_RUN=1 "$APPIMAGETOOL" --runtime-file "$APPIMAGE_RUNTIME" \
  "$appdir" "dist/voir-$version-$arch.AppImage"
