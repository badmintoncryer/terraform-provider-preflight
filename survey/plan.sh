#!/usr/bin/env bash
# terraform plan without network. plan.sh <folder>
here="$(cd "$(dirname "$0")" && pwd)"; cd "$1" || exit 9
if [ "${INSIDE:-}" != 1 ]; then INSIDE=1 exec unshare --user --map-root-user --net --pid --fork --kill-child -- "$here/plan.sh" "$1"; fi
# From here on, only the loopback exists, with the stand-in for AWS on it
export AWS_ENDPOINT_URL=http://127.0.0.1:4599 AWS_ACCESS_KEY_ID=x AWS_SECRET_ACCESS_KEY=x AWS_MAX_ATTEMPTS=1
python3 "$here/loopback.py"
python3 "$here/fake-aws.py" 4599 > /dev/null 2>&1 &
sleep 0.5
timeout 200 terraform plan -no-color -lock=false -parallelism=20 -out=plan > plan.log 2>&1; code=$?
cat plan.log
if [ -f plan ]; then timeout 60 terraform show -json plan > plan.json 2> /dev/null; fi
exit $code
