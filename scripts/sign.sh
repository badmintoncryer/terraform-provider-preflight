#!/usr/bin/env bash
# Signs the _SHA256SUMS file of a release with GPG_PRIVATE_KEY and GPG_PASSPHRASE. The Registry takes RSA and DSA keys only.
#   scripts/sign.sh <folder that scripts/registry.sh made>
set -euo pipefail
cd "$1"
if [ -z "${GPG_PRIVATE_KEY:-}" ]; then echo "::error::The Registry takes signed releases only, and GPG_PRIVATE_KEY is not set"; exit 1; fi
sums="$(ls terraform-provider-preflight_*_SHA256SUMS)"
sha256sum -c "$sums"
GNUPGHOME="$(mktemp -d)"
export GNUPGHOME
trap 'gpgconf --kill gpg-agent; rm -rf "$GNUPGHOME"' EXIT
printf '%s\n' "$GPG_PRIVATE_KEY" | gpg --batch --quiet --import
printf '%s' "${GPG_PASSPHRASE:-}" | gpg --batch --yes --pinentry-mode loopback --passphrase-fd 0 --detach-sign "$sums"
gpg --verify "$sums.sig" "$sums"
