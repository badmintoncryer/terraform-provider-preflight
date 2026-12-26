#!/usr/bin/env bash
# 実行ファイルを provider として本物の terraform に読み込ませ、止まることを確かめる。AWS には接続しない。
#   tests/provider.sh target/release/tfpf
set -euo pipefail
bin="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
tf="${TF_BIN:-terraform}"
case "$(uname -s)" in Linux) os=linux ;; Darwin) os=darwin ;; *) os=windows ;; esac
case "$(uname -m)" in x86_64) arch=amd64 ;; *) arch=arm64 ;; esac
exe=""; if [ "$os" = windows ]; then exe=.exe; fi
work="$(mktemp -d)"
cp "$(dirname "$0")/fixtures/provider/main.tf" "$work"
# registry.terraform.io と registry.opentofu.org のどちらから取る形でも、手元のものを使う
for host in registry.terraform.io registry.opentofu.org; do
  dir="$work/mirror/$host/badmintoncryer/preflight/0.1.0/${os}_$arch"
  mkdir -p "$dir"
  cp "$bin" "$dir/terraform-provider-preflight_v0.1.0$exe"
done
cd "$work"
mirror="$work/mirror"; if [ "$os" = windows ]; then mirror="$(cygpath -m "$mirror")"; fi
ours='"registry.terraform.io/badmintoncryer/preflight", "registry.opentofu.org/badmintoncryer/preflight"'
cat > cli.tfrc <<EOF
provider_installation {
  filesystem_mirror {
    path    = "$mirror"
    include = [$ours]
  }
  direct { exclude = [$ours] }
}
EOF
# RC があれば、それを使う（registry につながらない環境で、手元の置き場を使うため）
export TF_CLI_CONFIG_FILE="${RC:-$PWD/cli.tfrc}"
"$tf" init -input=false > /dev/null
say() { echo "--- $1"; }
must() { if ! grep -q "$1" out.txt; then cat out.txt; echo "missing: $1"; exit 1; fi; }

say "plan stops"
if "$tf" plan -no-color -var timeout=20 > out.txt 2>&1; then cat out.txt; exit 1; fi
must "health_check.timeout 20 is not smaller"
must "^main.tf line [0-9]*:"
say "plan passes, and says that it checked"
"$tf" plan -no-color -var timeout=5 > out.txt 2>&1
must "data.preflight_check.this: Read complete"
if grep -q Warning out.txt; then cat out.txt; exit 1; fi
say "apply stops before anything is created, also when there is a state to lock"
"$tf" apply -no-color -auto-approve -var timeout=20 -target=terraform_data.made > out.txt 2>&1
if "$tf" apply -no-color -auto-approve -var timeout=20 > out.txt 2>&1; then cat out.txt; exit 1; fi
must "health_check.timeout 20 is not smaller"
if grep -q "Creating\.\.\." out.txt; then cat out.txt; exit 1; fi
cat out.txt | tail -12
echo ok
