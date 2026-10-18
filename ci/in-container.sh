#!/usr/bin/env bash
# Runs a command inside a pinned toolchain image over the checkout. llama's shell runner has no
# language toolchains on the host by design, so every Linux CI job comes through here.
#
# usage: ci/in-container.sh IMAGE WORKDIR COMMAND...    (WORKDIR is relative to the repo root)
#
# Caches are named podman volumes, so pipelines start warm without GitLab's cache upload:
# cargo's registry and git checkouts, the cargo target dir (/target), npm's cache, and for a
# Rust image its rustup folder, named per image tag so a new image starts from its own
# toolchain (an empty named volume is filled from the image on first use). The checkout is a
# bind mount with SELinux labelling disabled, as llama's runner page prescribes for mounts the
# next job reuses; relabelling with :Z would give each job a private label.
set -euo pipefail

if [ "$#" -lt 3 ]; then
  echo "usage: $0 IMAGE WORKDIR COMMAND..." >&2
  exit 2
fi
image="$1"
workdir="$2"
shift 2

rust_mounts=()
case "$image" in
  */rust:*) rust_mounts=(-v "hive-rustup-${image##*:}:/usr/local/rustup") ;;
esac

exec podman run --rm \
  --security-opt label=disable \
  -v "${CI_PROJECT_DIR:-$PWD}:/w" -w "/w/$workdir" \
  -v hive-cargo-registry:/usr/local/cargo/registry \
  -v hive-cargo-git:/usr/local/cargo/git \
  -v hive-target:/target -e CARGO_TARGET_DIR=/target \
  -v hive-npm:/root/.npm \
  "${rust_mounts[@]}" \
  -e CI=true \
  "$image" "$@"
