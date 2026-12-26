#!/bin/sh
# tests/fixtures/*/plan.json を作り直す（名前を渡すとその 1 つだけ）。AWS には接続しない（偽の認証情報で plan だけを実行する）。
set -eu
cd "$(dirname "$0")/fixtures"
export AWS_EC2_METADATA_DISABLED=true
for d in ${1:-*}; do
  (
    cd "$d"
    terraform init -input=false > /dev/null
    terraform plan -input=false -out=p.tfplan > /dev/null
    terraform show -json p.tfplan > plan.json
    rm p.tfplan
  )
done
