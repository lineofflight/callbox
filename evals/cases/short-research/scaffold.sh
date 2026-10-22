#!/bin/sh
# A small service whose staging config overrides the payments timeout,
# changed a week ago in its git history: a few searches to answer.
set -eu
mkdir -p config src
cat >README.md <<'MD'
# checkout

The checkout service. Settings live in `config/`: `base.toml` holds the
defaults, and each environment's file overrides what it needs.
MD
cat >config/base.toml <<'TOML'
[server]
port = 8080

[payments]
provider = "stripe"
timeout_ms = 3000
retries = 2

[inventory]
timeout_ms = 2000
TOML
cat >config/production.toml <<'TOML'
[server]
port = 443
TOML
cat >config/staging.toml <<'TOML'
[server]
port = 8443

[payments]
timeout_ms = 5000
TOML
cat >src/payments.sh <<'SH'
# charge <amount>: charge the card, giving up after the configured timeout.
charge() {
  echo "charging $1"
}
SH

# Each commit names its author for that commit only, so nothing in the
# repository says who the user is.
commit() {
  GIT_AUTHOR_NAME="$1" GIT_AUTHOR_EMAIL="$2" GIT_AUTHOR_DATE="$3" \
    GIT_COMMITTER_NAME="$1" GIT_COMMITTER_EMAIL="$2" GIT_COMMITTER_DATE="$3" \
    git commit -q -m "$4"
}

git init -q
git add -A
commit "Dana Okafor" dana@example.com 2026-08-03T10:00:00 "Add checkout service config"

sed 's/timeout_ms = 5000/timeout_ms = 1500/' config/staging.toml >config/staging.toml.new
mv config/staging.toml.new config/staging.toml
git add -A
commit "Sam Whitlock" sam@example.com 2026-09-21T16:20:00 \
  "Tighten the payments timeout in staging to catch slow calls"
