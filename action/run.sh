#!/usr/bin/env bash
# What action.yml runs: gets the binary from the release and runs it so that it writes annotations.
set -euo pipefail

case "$RUNNER_OS-$RUNNER_ARCH" in
  Linux-X64) target=x86_64-unknown-linux-musl ;;
  Linux-ARM64) target=aarch64-unknown-linux-musl ;;
  macOS-ARM64) target=aarch64-apple-darwin ;;
  macOS-X64) target=x86_64-apple-darwin ;;
  Windows-X64) target=x86_64-pc-windows-msvc ;;
  *) echo "::error::tf-preflight has no binary for $RUNNER_OS $RUNNER_ARCH"; exit 2 ;;
esac

version="${IN_VERSION#v}"
# With uses: ...@v1.2.3, use that version
if [ -z "$version" ] && [[ "$ACTION_REF" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]; then version="${ACTION_REF#v}"; fi

dir="$(mktemp -d "$RUNNER_TEMP/tf-preflight.XXXXXX")"
file="tf-preflight-$target.tar.gz"
if [ -n "${TF_PREFLIGHT_DIST:-}" ]; then
  # For testing before a release: use a binary that was built locally
  cp "$TF_PREFLIGHT_DIST/$file" "$dir"
else
  gh release download ${version:+"v$version"} --repo "$ACTION_REPO" --dir "$dir" --pattern "$file"
  # Only runs what the release workflow of this repository built. Releases before 0.1.2 have no attestation
  gh attestation verify "$dir/$file" --repo "$ACTION_REPO" --signer-workflow "$ACTION_REPO/.github/workflows/release.yml"
fi
(cd "$dir" && tar -xzf "$file")

args=(--format github -C "$IN_DIR")
[ -n "$IN_PLAN" ] && args+=(--plan "$IN_PLAN")
[ -n "$IN_EXCLUDE" ] && args+=(--exclude "$IN_EXCLUDE")
[ "$IN_ENFORCE" = false ] && args+=(--warn)
read -ra plan_args <<< "$IN_PLAN_ARGS"
"$dir/tfpf" "${args[@]}" -- ${plan_args[@]+"${plan_args[@]}"}
