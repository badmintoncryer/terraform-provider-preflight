#!/usr/bin/env bash
# Repacks the release archives in the form that the Terraform Registry asks for, next to them:
#   terraform-provider-preflight_<version>_<os>_<arch>.zip, _manifest.json, _SHA256SUMS and _SHA256SUMS.sig
#   scripts/registry.sh <folder with the .tar.gz files>
# Signs with GPG_PRIVATE_KEY (and GPG_PASSPHRASE) when it is set. The Registry takes RSA and DSA keys only.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
dist="$(cd "$1" && pwd)"
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -1)"
name="terraform-provider-preflight"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
for pair in x86_64-unknown-linux-musl:linux_amd64 aarch64-unknown-linux-musl:linux_arm64 \
  x86_64-apple-darwin:darwin_amd64 aarch64-apple-darwin:darwin_arm64 x86_64-pc-windows-msvc:windows_amd64; do
  exe=""; case "$pair" in *windows*) exe=.exe ;; esac
  dir="$work/${pair#*:}"
  mkdir "$dir"
  tar -xzf "$dist/tf-preflight-${pair%:*}.tar.gz" -C "$dir"
  mv "$dir/tfpf$exe" "$dir/${name}_v$version$exe"
  chmod +x "$dir/${name}_v$version$exe"
  rm -f "$dist/${name}_${version}_${pair#*:}.zip"
  (cd "$dir" && zip -q "$dist/${name}_${version}_${pair#*:}.zip" ./*)
done
cp "$root/terraform-registry-manifest.json" "$dist/${name}_${version}_manifest.json"
cd "$dist"
sha256sum "${name}_${version}_"*.zip "${name}_${version}_manifest.json" > "${name}_${version}_SHA256SUMS"
cat "${name}_${version}_SHA256SUMS"
if [ -n "${GPG_PRIVATE_KEY:-}" ]; then
  export GNUPGHOME="$work/gnupg"
  mkdir -m 700 "$GNUPGHOME"
  printf '%s\n' "$GPG_PRIVATE_KEY" | gpg --batch --quiet --import
  printf '%s' "${GPG_PASSPHRASE:-}" | gpg --batch --yes --pinentry-mode loopback --passphrase-fd 0 \
    --detach-sign "${name}_${version}_SHA256SUMS"
  gpg --verify "${name}_${version}_SHA256SUMS.sig" "${name}_${version}_SHA256SUMS"
  gpgconf --kill gpg-agent
else
  echo "not signed: GPG_PRIVATE_KEY is not set"
fi
