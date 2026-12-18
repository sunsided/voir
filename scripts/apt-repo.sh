#!/usr/bin/env bash
# Build a signed apt repository (suite "stable", component "main") from .deb files.
# Usage: scripts/apt-repo.sh <out-dir> <deb>...
# Signs with the secret key in GNUPGHOME; APT_SIGNING_PASSPHRASE unlocks it, if it has one.
# Also writes the landing page from pages/index.html, with the version and key fingerprint.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
out=$1
shift
rm -rf "$out"
pool=pool/main/v/voir
mkdir -p "$out/$pool"
cp "$@" "$out/$pool/"
cd "$out"

mapfile -t archs < <(for deb in "$pool"/*.deb; do dpkg-deb -f "$deb" Architecture; done | sort -u)
for arch in "${archs[@]}"; do
    dir=dists/stable/main/binary-$arch
    mkdir -p "$dir"
    apt-ftparchive --arch "$arch" packages pool > "$dir/Packages"
    gzip -9kn "$dir/Packages"
done

# Written outside dists/ first, so the Release file does not list itself.
apt-ftparchive \
    -o APT::FTPArchive::Release::Origin=voir \
    -o APT::FTPArchive::Release::Label=voir \
    -o APT::FTPArchive::Release::Suite=stable \
    -o APT::FTPArchive::Release::Codename=stable \
    -o APT::FTPArchive::Release::Components=main \
    -o "APT::FTPArchive::Release::Architectures=${archs[*]}" \
    release dists/stable > Release
mv Release dists/stable/Release

sign() {
    gpg --batch --yes --pinentry-mode loopback --passphrase-fd 0 "$@" <<< "${APT_SIGNING_PASSPHRASE:-}"
}
sign --clearsign --output dists/stable/InRelease dists/stable/Release
sign --armor --detach-sign --output dists/stable/Release.gpg dists/stable/Release

gpg --export > voir-archive-keyring.gpg
gpg --armor --export > voir-archive-keyring.asc

version=$(dpkg-deb -f "$(ls "$pool"/*.deb | head -n 1)" Version)
fingerprint=$(gpg --with-colons --list-keys | awk -F: '/^fpr/ { print $10; exit }' | sed 's/.\{4\}/& /g; s/ $//')
sed -e "s/@VERSION@/${version%-*}/" -e "s/@FINGERPRINT@/$fingerprint/" "$root/pages/index.html" > index.html
cp "$root/assets/voir.svg" voir.svg
