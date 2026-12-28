#!/bin/sh
# Rebuilds tests/fixtures/*/plan.json (only one of them when given its name). Never connects to AWS: it only runs plan, with fake credentials.
set -eu
cd "$(dirname "$0")/fixtures"
export AWS_EC2_METADATA_DISABLED=true
for d in ${1:-*}; do
  (
    cd "$d"
    # The provider asks for its account only here. A stand-in for AWS answers
    if grep -q allowed_account_ids main.tf; then
      python3 ../../corpus/fake-aws.py 4599 > /dev/null 2>&1 & trap "kill $!" EXIT
      export AWS_ENDPOINT_URL=http://127.0.0.1:4599; sleep 1
    fi
    terraform init -input=false > /dev/null
    # A fixture that changes something that exists comes with its state
    state=""; if [ -f state.json ]; then state="-refresh=false -state=state.json"; fi
    terraform plan -input=false $state -out=p.tfplan > /dev/null
    terraform show -json p.tfplan > plan.json
    rm p.tfplan
  )
done
