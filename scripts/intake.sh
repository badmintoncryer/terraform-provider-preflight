#!/usr/bin/env bash
# Takes in the current shared rules: rebuilds the mapping, the list of usable rules and the embedded data.
# Needs a checkout of aws-preflight-rules with npm ci done (RULES, or next to this repository), and terraform.
#   scripts/intake.sh
set -euo pipefail
cd "$(dirname "$0")/.."
export RULES="${RULES:-$PWD/../aws-preflight-rules}"
version="$(sed -n '/hashicorp\/aws"/,/}/s/.*version *= "\(.*\)"/\1/p' tests/fixtures/accept/.terraform.lock.hcl)"
init=.cache/aws-$version
if [ ! -f "$init/ready" ]; then
  mkdir -p "$init"
  printf 'terraform {\n  required_providers {\n    aws = { source = "hashicorp/aws", version = "%s" }\n  }\n}\n' "$version" > "$init/main.tf"
  "${TF_BIN:-terraform}" -chdir="$init" init -input=false > /dev/null
  "${TF_BIN:-terraform}" -chdir="$init" providers schema -json > .cache/aws-schema.json
  curl -sSfL --retry 5 -o .cache/names_data.hcl "https://raw.githubusercontent.com/hashicorp/terraform-provider-aws/v$version/names/data/names_data.hcl"
  touch "$init/ready"
fi
npm run -s --prefix "$RULES" bundle
node scripts/map.js
node scripts/gate.js
node scripts/provider.js "$init"
node scripts/data.js
