#!/usr/bin/env bash
# Packs the built binaries in the form that the Terraform Registry asks for. These are all the files of a release:
#   terraform-provider-preflight_<version>_<os>_<arch>.zip, _manifest.json and _SHA256SUMS
#   scripts/registry.sh <folder with the .tar.gz files of the build> <new folder for the release>
# scripts/sign.sh adds _SHA256SUMS.sig.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
built="$(cd "$1" && pwd)"
mkdir "$2"
dist="$(cd "$2" && pwd)"
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -1)"
name="terraform-provider-preflight"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
for pair in x86_64-unknown-linux-musl:linux_amd64 aarch64-unknown-linux-musl:linux_arm64 \
  x86_64-apple-darwin:darwin_amd64 aarch64-apple-darwin:darwin_arm64 x86_64-pc-windows-msvc:windows_amd64; do
  exe=""; case "$pair" in *windows*) exe=.exe ;; esac
  dir="$work/${pair#*:}"
  mkdir "$dir"
  tar -xzf "$built/${pair%:*}.tar.gz" -C "$dir"
  mv "$dir/tfpf$exe" "$dir/${name}_v$version$exe"
  chmod +x "$dir/${name}_v$version$exe"
  (cd "$dir" && zip -q "$dist/${name}_${version}_${pair#*:}.zip" ./*)
done
cp "$root/terraform-registry-manifest.json" "$dist/${name}_${version}_manifest.json"
cd "$dist"
sha256sum "${name}_${version}_"*.zip "${name}_${version}_manifest.json" > "${name}_${version}_SHA256SUMS"
cat "${name}_${version}_SHA256SUMS"
