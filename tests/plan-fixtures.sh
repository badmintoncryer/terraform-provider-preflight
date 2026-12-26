#!/bin/sh
# Rebuilds tests/fixtures/*/plan.json (only one of them when given its name). Never connects to AWS: it only runs plan, with fake credentials.
set -eu
cd "$(dirname "$0")/fixtures"
export AWS_EC2_METADATA_DISABLED=true
for d in ${1:-*}; do
  (
    cd "$d"
    terraform init -input=false > /dev/null
    # A fixture that changes something that exists comes with its state
    state=""; if [ -f state.json ]; then state="-refresh=false -state=state.json"; fi
    terraform plan -input=false $state -out=p.tfplan > /dev/null
    terraform show -json p.tfplan > plan.json
    rm p.tfplan
  )
done
