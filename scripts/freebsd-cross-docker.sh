#!/usr/bin/env bash
# Runs `freebsd-cross.sh` in the Linux CI image, so a FreeBSD regression that CI reports reproduces
# locally. The container builds a clone of the current commit plus the uncommitted and untracked
# files of the working tree, with the Skia commit that the submodule has checked out. Uncommitted
# edits inside the Skia submodule are not included. The clone lives in a Docker volume, so the
# Linux `gn` and Skia's third-party checkouts that the build downloads stay out of the working
# tree. Run it from the repository root of a main checkout, not from a linked git worktree.
#
# Usage: freebsd-cross-docker.sh [cargo arguments...]
set -euo pipefail

image=ghcr.io/pragmatrix/rust-skia-linux:latest
skia_git=$(git -C skia-bindings/skia rev-parse --absolute-git-dir)

# Both are mounted at their host paths, because the Skia module's git directory names its working
# tree with a relative path.
docker run --rm --platform linux/amd64 \
    -v "$PWD:$PWD:ro" \
    -v "$skia_git:$skia_git:ro" \
    -e REPO="$PWD" -e SKIA_GIT="$skia_git" \
    -e SKIA_COMMIT="$(git -C skia-bindings/skia rev-parse HEAD)" \
    -v rust-skia-freebsd-cross:/work \
    -v rust-skia-freebsd-cross-cargo:/root/.cargo/registry \
    "$image" bash -c '
set -euo pipefail
git config --global --add safe.directory "*"
command -v bsdtar >/dev/null || {
    apt-get update -qq && apt-get install -y -qq libarchive-tools >/dev/null
}
rustup target add x86_64-unknown-freebsd

[ -d /work/rust-skia ] || git clone -q "$REPO" /work/rust-skia
cd /work/rust-skia
git fetch -q "$REPO" HEAD
git checkout -q -f --detach FETCH_HEAD
git clean -q -fd
# The Skia submodule comes from the local checkout instead of GitHub.
git config submodule.skia.url "$SKIA_GIT"
git -c protocol.file.allow=always submodule update -q --init skia-bindings/skia
git -C skia-bindings/skia fetch -q "$SKIA_GIT" "$SKIA_COMMIT"
git -C skia-bindings/skia checkout -q --detach "$SKIA_COMMIT"
# The submodule pointer is left out of the diff, because the checkout above already applied it.
(cd "$REPO" && git diff --binary --ignore-submodules=all HEAD) | git apply --allow-empty
(cd "$REPO" && git ls-files -z --others --exclude-standard | tar --null -T - -cf -) | tar -xf -

scripts/freebsd-cross.sh "$@"
' freebsd-cross-docker "$@"
