#!/usr/bin/env bash
# Runs terraform plan on the examples of terraform-aws-modules at fixed commits, and keeps each plan as JSON.
# Talks to a local stand-in for AWS with made-up credentials. Never connects to the real AWS.
#   tests/corpus/plans.sh <output folder>
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$1"; out="$(cd "$1" && pwd)"
work="$(mktemp -d)"
port=4599
while read -r name sha; do
  git init -q "$work/$name"
  git -C "$work/$name" fetch -q --depth=1 "https://github.com/terraform-aws-modules/$name" "$sha"
  git -C "$work/$name" checkout -q FETCH_HEAD
done < "$here/modules.txt"
python3 "$here/prepare.py" "$work"
python3 "$here/fake-aws.py" "$port" &
trap 'kill %1; rm -rf "$work"' EXIT
export AWS_ENDPOINT_URL="http://127.0.0.1:$port" AWS_ACCESS_KEY_ID=x AWS_SECRET_ACCESS_KEY=x AWS_MAX_ATTEMPTS=1 AWS_REGION=eu-west-1
export AWS_EC2_METADATA_DISABLED=true CHECKPOINT_DISABLE=1 TF_INPUT=0 TF_PLUGIN_CACHE_DIR="$work/cache" work out
export TF_PLUGIN_CACHE_MAY_BREAK_DEPENDENCY_LOCK_FILE=1 # there is no lock file, and without this the cache is not used
mkdir "$TF_PLUGIN_CACHE_DIR"
name() { local n="${1#"$work"/terraform-aws-}"; echo "${n//\//_}"; }
plan() {
  cd "$1"
  [ -f ready ] || exit 0
  timeout 180 terraform plan -no-color -lock=false -out=plan > plan.log 2>&1 || echo "plan $(name "$1"): $(grep -m1 Error plan.log)"
  # Terraform also saves what it had when an error stopped it, a call that the stand-in does not know for example. That part is still of use
  if [ -f plan ]; then terraform show -json plan > "$out/$(name "$1").json" || rm "$out/$(name "$1").json"; fi
}
export -f name plan
mapfile -t examples < <(find "$work" -path '*/examples/*' -name '*.tf' -printf '%h\n' | sort -u)
# One at a time, because the plugin cache must not be written by two
for e in "${examples[@]}"; do
  if timeout 180 terraform -chdir="$e" init -no-color -backend=false > "$e/init.log" 2>&1 < /dev/null; then touch "$e/ready"
  else echo "init $(name "$e"): $(grep -m1 Error "$e/init.log")"; fi
done
printf '%s\0' "${examples[@]}" | xargs -0 -P 4 -I{} bash -c 'plan "$1"' _ {}
echo "$(find "$out" -name '*.json' | wc -l) of ${#examples[@]} examples planned"
