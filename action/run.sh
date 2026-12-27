#!/usr/bin/env bash
# What action.yml runs: gets the binary from the release and runs it so that it writes annotations.
set -euo pipefail

exe=""
case "$RUNNER_OS-$RUNNER_ARCH" in
  Linux-X64) platform=linux_amd64 ;;
  Linux-ARM64) platform=linux_arm64 ;;
  macOS-ARM64) platform=darwin_arm64 ;;
  macOS-X64) platform=darwin_amd64 ;;
  Windows-X64) platform=windows_amd64; exe=.exe ;;
  *) echo "::error::tf-preflight has no binary for $RUNNER_OS $RUNNER_ARCH"; exit 2 ;;
esac

# The version that this copy of the action belongs to, so a pinned tag and a pinned commit both run what they name
version="${IN_VERSION#v}"
if [ -z "$version" ]; then version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$(dirname "$0")/../Cargo.toml" | head -1)"; fi

dir="$(mktemp -d "$RUNNER_TEMP/tf-preflight.XXXXXX")"
file="terraform-provider-preflight_${version}_$platform.zip"
if [ -n "${TF_PREFLIGHT_DIST:-}" ]; then
  # For testing before a release: use a binary that was built locally
  cp "$TF_PREFLIGHT_DIST/$file" "$dir"
else
  gh release download "v$version" --repo "$ACTION_REPO" --dir "$dir" --pattern "$file"
  # Only runs what the release workflow of this repository built
  gh attestation verify "$dir/$file" --repo "$ACTION_REPO" --signer-workflow "$ACTION_REPO/.github/workflows/release.yml"
fi
# Git Bash on Windows has no unzip, but the tar that comes with Windows reads zip files
if [ "$RUNNER_OS" = Windows ]; then (cd "$dir" && "$SYSTEMROOT/System32/tar.exe" -xf "$file"); else unzip -q "$dir/$file" -d "$dir"; fi

args=(--format github -C "$IN_DIR")
[ -n "$IN_PLAN" ] && args+=(--plan "$IN_PLAN")
[ -n "$IN_EXCLUDE" ] && args+=(--exclude "$IN_EXCLUDE")
[ "$IN_ENFORCE" = false ] && args+=(--warn)
read -ra plan_args <<< "$IN_PLAN_ARGS"
"$dir/terraform-provider-preflight_v$version$exe" "${args[@]}" -- ${plan_args[@]+"${plan_args[@]}"}
