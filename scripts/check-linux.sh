#!/bin/sh
# On a Mac: builds and tests callbox on Linux, in the Lima VM named `callbox`
# (Ubuntu 24.04, arm64). Run it from the repository's root. Creates and
# starts the VM and installs the build tools and Rust, each only the first
# time. dictation's 2 models are the Mac's, from the home Lima mounts, where
# the Mac has them; else they are fetched, once. speech's Pocket bundles and voices,
# the ONNX ones, come from the Mac's cache the same way, where it has them.
# What the VM already has in its cache is left as it is.
#   scripts/check-linux.sh
#
# Runs clippy and the tests, both of dictation's models on the fixtures,
# transcribes a fixture, and drives a run of dictation alone through callbox's
# socket with `--no-keys`: press, release, and the sentence must land in
# the output file. Both hear English, the default, through Unified. CALLBOX_PORT keeps it clear
# of speech's port. Then English's round trip, in release, after `callbox models
# speech --fetch` has checked or fetched English's pack. With no terminal on stdout, callbox logs to files,
# `~/.cache/callbox/logs/callbox.log.*` in the VM, shown when the flow fails;
# `/tmp/listen.log` there catches only a panic.
set -eu
vm=callbox
root=$(pwd)
fixture=crates/listen/tests/fixtures/short.wav
if ! limactl list --quiet 2>/dev/null | grep -qx "$vm"; then
  limactl create --name=$vm --cpus=4 --memory=8 --disk=40 --tty=false template://ubuntu-24.04
fi
limactl list --format '{{.Status}}' "$vm" | grep -qx Running || limactl start "$vm"
sh_vm() { limactl shell "$vm" -- bash -lc "$1"; }
sh_vm 'command -v cargo >/dev/null || {
  sudo apt-get update -qq &&
  sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq build-essential pkg-config \
    libasound2-dev libssl-dev libxkbcommon-dev libxdo-dev libx11-dev libxtst-dev rsync curl git &&
  curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal -c clippy,rustfmt
}'
rsync -a --delete --exclude target/ --exclude dist/ --exclude .worktrees/ --exclude .git/ --exclude .superpowers/ \
  -e "ssh -F $HOME/.lima/$vm/ssh.config" "$root/" "lima-$vm:callbox/"
for models in parakeet-unified-en-0.6b-onnx parakeet-tdt-0.6b-v3-onnx pocket-tts-onnx-lineofflight; do
  if [ -d "$HOME/Library/Caches/callbox/$models" ]; then
    sh_vm "mkdir -p ~/.cache/callbox && { [ -e ~/.cache/callbox/$models ] || ln -sfn '$HOME/Library/Caches/callbox/$models' ~/.cache/callbox/$models; }"
  fi
done
sh_vm ". ~/.cargo/env; cd ~/callbox &&
  sh scripts/fetch-models.sh >/dev/null &&
  cargo clippy --workspace --all-targets -- -D warnings &&
  cargo test --workspace &&
  cargo test --release -p listen --test unified --test onnx -- --ignored &&
  cargo run -q --bin callbox -- transcribe --timings $fixture &&
  rm -f /tmp/out.txt &&
  export CALLBOX_PORT=12255 &&
  { ./target/debug/callbox run dictation --no-keys --input $fixture --output /tmp/out.txt >/tmp/listen.log 2>&1 & } &&
  listen=\$! && sleep 8 &&
  ./target/debug/callbox key press && sleep 6 && ./target/debug/callbox key release && sleep 3 &&
  cat /tmp/out.txt && echo &&
  { grep -qi 'tests again' /tmp/out.txt && echo 'socket flow ok'; } ||
  { echo 'socket flow failed; the last of ~/.cache/callbox/logs/callbox.log.* in the VM:' >&2;
    tail -n 20 ~/.cache/callbox/logs/callbox.log.* >&2; false; }
  r=\$?; [ -z \"\${listen:-}\" ] || kill \$listen
  [ \$r -eq 0 ] && ./target/debug/callbox models speech --fetch >/dev/null &&
  cargo test --release -p say --test english -- --ignored"
