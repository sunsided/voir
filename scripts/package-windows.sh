#!/usr/bin/env bash
# Package an auditable Windows release build into dist/:
#   voir-<version>-<target>.zip       voir.exe, SBOM, README, LICENSE: unzip and run, nothing to install
#   voir-<version>-<target>.cdx.json  CycloneDX SBOM extracted from the executable
#
# Usage: scripts/package-windows.sh <target-triple> <version>
# Expects target/<target-triple>/release/voir.exe built with `cargo auditable build`.
# Runs in Git Bash on the GitHub Windows runners (jq, 7z and pwsh available).
set -euo pipefail

target=${1:?target triple}
version=${2:?version, e.g. v0.1.0}
bin="target/$target/release/voir.exe"
stem="voir-$version-$target"

mkdir -p dist
# actions/attest only accepts CycloneDX with a serialNumber, which auditable2cdx omits.
uuid=$(pwsh -NoProfile -Command '[guid]::NewGuid().ToString()' | tr -d '\r')
auditable2cdx "$bin" | jq --arg sn "urn:uuid:$uuid" \
    '{bomFormat, specVersion, serialNumber: $sn} + .' > "dist/$stem.cdx.json"

staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT
mkdir "$staging/$stem"
cp "$bin" README.md LICENSE "$staging/$stem/"
cp "dist/$stem.cdx.json" "$staging/$stem/voir.cdx.json"
(cd "$staging" && 7z a -tzip -mx=9 -bso0 "$stem.zip" "$stem")
mv "$staging/$stem.zip" dist/
