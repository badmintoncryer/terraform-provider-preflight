#!/usr/bin/env bash
# action.yml の中身。リリースから実行ファイルを取り、注釈を出す形で動かす。
set -euo pipefail

case "$RUNNER_OS-$RUNNER_ARCH" in
  Linux-X64) target=x86_64-unknown-linux-musl ;;
  Linux-ARM64) target=aarch64-unknown-linux-musl ;;
  macOS-ARM64) target=aarch64-apple-darwin ;;
  macOS-X64) target=x86_64-apple-darwin ;;
  Windows-X64) target=x86_64-pc-windows-msvc ;;
  *) echo "::error::tfplan-preflight has no binary for $RUNNER_OS $RUNNER_ARCH"; exit 2 ;;
esac

version="${IN_VERSION#v}"
# uses: ...@v1.2.3 と書かれていれば、その版を使う
if [ -z "$version" ] && [[ "$ACTION_REF" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]; then version="${ACTION_REF#v}"; fi

dir="$(mktemp -d "$RUNNER_TEMP/tfplan-preflight.XXXXXX")"
file="tfplan-preflight-$target.tar.gz"
if [ -n "${TFPLAN_PREFLIGHT_DIST:-}" ]; then
  # リリース前の確かめ用：手元で作ったものを使う
  cp "$TFPLAN_PREFLIGHT_DIST/$file" "$TFPLAN_PREFLIGHT_DIST/SHA256SUMS" "$dir"
else
  gh release download ${version:+"v$version"} --repo "$ACTION_REPO" --dir "$dir" --pattern "$file" --pattern SHA256SUMS
fi
(
  cd "$dir"
  grep " $file\$" SHA256SUMS > sum
  if command -v sha256sum > /dev/null; then sha256sum -c sum; else shasum -a 256 -c sum; fi
  tar -xzf "$file"
)

args=(--format github -C "$IN_DIR")
[ -n "$IN_PLAN" ] && args+=(--plan "$IN_PLAN")
[ -n "$IN_EXCLUDE" ] && args+=(--exclude "$IN_EXCLUDE")
[ "$IN_ENFORCE" = false ] && args+=(--warn)
read -ra plan_args <<< "$IN_PLAN_ARGS"
"$dir/tfplan-preflight" "${args[@]}" -- ${plan_args[@]+"${plan_args[@]}"}
