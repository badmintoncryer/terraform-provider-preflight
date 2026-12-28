#!/usr/bin/env bash
# Loads the binary into a real terraform as a provider and checks that it stops the run. Never connects to AWS.
#   tests/provider.sh target/release/tfpf
set -euo pipefail
bin="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
tf="${TF_BIN:-terraform}"
case "$(uname -s)" in Linux) os=linux ;; Darwin) os=darwin ;; *) os=windows ;; esac
case "$(uname -m)" in x86_64) arch=amd64 ;; *) arch=arm64 ;; esac
exe=""; if [ "$os" = windows ]; then exe=.exe; fi
fixtures="$(cd "$(dirname "$0")/fixtures" && pwd)"
work="$(mktemp -d)"
cp "$(dirname "$0")/fixtures/provider/main.tf" "$work"
# Use the local copy, whether it is asked for from registry.terraform.io or registry.opentofu.org
for host in registry.terraform.io registry.opentofu.org; do
<<<<<<< HEAD
  dir="$work/mirror/$host/badmintoncryer/preflight/0.1.3/${os}_$arch"
  mkdir -p "$dir"
  cp "$bin" "$dir/terraform-provider-preflight_v0.1.3$exe"
=======
  dir="$work/mirror/$host/badmintoncryer/preflight/0.1.4/${os}_$arch"
  mkdir -p "$dir"
  cp "$bin" "$dir/terraform-provider-preflight_v0.1.4$exe"
>>>>>>> origin/names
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
# Use RC when it is set (for a machine that cannot reach the registry and has its own mirror)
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
say "a variable typed in at the prompt stops the run, because nothing was checked"
if echo 20 | "$tf" plan -no-color > out.txt 2>&1; then cat out.txt; exit 1; fi
must "Not checked: "
say "a comment skips the rule"
sed -i.bak 's/^\( *\)timeout  = /\1# tfpf:ignore pf-elbv2-hc-timeout-interval\n&/' main.tf
"$tf" plan -no-color -var timeout=20 > out.txt 2>&1 || { cat out.txt; exit 1; }
must "data.preflight_check.this: Read complete"

say "a replacement that would fail after the old one is gone (the state is read, in a workspace)"
mkdir "$work/replace" && cd "$work/replace"
cp "$fixtures/replace/main.tf" .
cat > check.tf <<EOF
terraform {
  required_providers {
    preflight = { source = "badmintoncryer/preflight" }
  }
}
data "preflight_check" "this" {}
EOF
"$tf" init -input=false > /dev/null
"$tf" workspace new other > /dev/null
mkdir -p terraform.tfstate.d/other
cp "$fixtures/replace/state.json" terraform.tfstate.d/other/terraform.tfstate
if "$tf" plan -no-color -refresh=false > out.txt 2>&1; then cat out.txt; exit 1; fi
must "aws_lb_target_group.gone would be destroyed first"
if grep -q "aws_lb_target_group.kept would be destroyed" out.txt; then cat out.txt; exit 1; fi
tail -40 out.txt

say "a saved plan is applied, and then there are no changes"
mkdir "$work/saved" && cd "$work/saved"
cp ../replace/check.tf .
echo 'resource "terraform_data" "made" {}' > main.tf
"$tf" init -input=false > /dev/null
"$tf" plan -no-color -input=false -refresh -out=saved.tfplan > out.txt 2>&1 || { cat out.txt; exit 1; }
"$tf" apply -no-color -input=false saved.tfplan > out.txt 2>&1 || { cat out.txt; exit 1; }
"$tf" plan -no-color > out.txt 2>&1 || { cat out.txt; exit 1; }
must "No changes"
echo ok
