#!/bin/sh
# A pre-deploy check that fails on a misspelt key in its config.
set -eu
cat >deploy.conf <<'EOF'
name=ferry
region=eu-west-2
prot=8080
EOF
cat >check.sh <<'EOF'
#!/bin/sh
# Checks deploy.conf has every key a deploy needs.
for key in name region port; do
  if ! grep -q "^$key=" deploy.conf; then
    echo "check: deploy.conf is missing '$key'" >&2
    exit 1
  fi
done
echo "check: ok"
EOF
