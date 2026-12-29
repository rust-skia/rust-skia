# Platforms that produce QA artifacts, as "workflow:artifact" pairs.
qa_platforms := "linux-qa.yaml:skia-org-images-x86_64-unknown-linux-gnu macos-qa.yaml:skia-org-images-aarch64-apple-darwin windows-qa.yaml:skia-org-images-x86_64-pc-windows-msvc windows-arm-qa.yaml:skia-org-images-aarch64-pc-windows-msvc"

# Features of the documentation built on macOS.
doc_features_mac := "gl,vulkan,metal,textlayout,svg,skottie,ureq,webp"

# Features of the local build test.
local_build_features := "gl,vulkan,webp,textlayout"

# A shell command that prints the path of the most recently generated `bindings.rs`.
bindings_latest := 'find target -name "bindings.rs" -exec ls -t {} + | head -n 1'

# List the recipes.
default:
    @just --list --unsorted

code-macos:
    code .vscode/rust-skia-macos.code-workspace

code-graphite:
    code .vscode/rust-skia-graphite.code-workspace

code-macos-gl:
    code .vscode/rust-skia-macos-gl.code-workspace

code-windows:
    code .vscode/rust-skia-windows.code-workspace

check-skia-submodule-tag:
    #!/usr/bin/env bash
    set -euo pipefail

    expected_tag="$(sed -nE 's/^skia = "([^"]+)"/\1/p' skia-bindings/Cargo.toml | head -n1)"
    if [[ -z "$expected_tag" ]]; then
        echo "Could not find [package.metadata].skia in skia-bindings/Cargo.toml" >&2
        exit 1
    fi

    # The recorded tag must be among the tags at the submodule HEAD. Both the current
    # and the previous tag scheme are accepted, so older commits still pass.
    if ! git -C skia-bindings/skia tag --points-at HEAD | grep -Fqx "$expected_tag"; then
        echo "Mismatch: skia-bindings/Cargo.toml expects '$expected_tag' but skia submodule HEAD ($(git -C skia-bindings/skia rev-parse --short HEAD)) is not tagged with it" >&2
        exit 1
    fi

    echo "OK: skia submodule tag matches metadata tag ($expected_tag)"

# Fail when the Android NDK of the Linux CI image differs from the NDK that Skia's CI pins. The
# image builds the prebuilt Android binaries, and users need its NDK or a newer one to link them.
# The image sets `ANDROID_NDK_VERSION`, so the check runs inside it, as a step of the `qa` workflow.
check-android-ndk:
    #!/usr/bin/env bash
    set -euo pipefail

    pin_file=skia-bindings/skia/infra/bots/assets/android_ndk_linux/create.py
    skia_ndk="$(sed -nE 's/^NDK_VER = "android-ndk-([^"]+)"/\1/p' "$pin_file")"
    if [[ -z "$skia_ndk" ]]; then
        echo "Could not find NDK_VER in $pin_file" >&2
        exit 1
    fi
    if [[ -z "${ANDROID_NDK_VERSION:-}" ]]; then
        echo "ANDROID_NDK_VERSION is not set. Run this check in the Linux CI image." >&2
        exit 1
    fi
    if [[ "$ANDROID_NDK_VERSION" != "$skia_ndk" ]]; then
        echo "Mismatch: the Linux CI image has Android NDK $ANDROID_NDK_VERSION, but Skia's CI pins $skia_ndk in $pin_file" >&2
        exit 1
    fi

    echo "OK: the Linux CI image has Android NDK $ANDROID_NDK_VERSION, the version Skia's CI pins"

# Check the third-party commits pinned in Skia's DEPS file against OSV.dev for known vulnerabilities.
audit-skia-deps:
    python3 scripts/audit-skia-deps.py

# Compare the Skia DEPS pins with Chromium's pins for a milestone.
chromium-deps-pins milestone:
    python3 scripts/chromium-deps-pins.py {{ milestone }}

# Generate the Dawn headers of the `wgpu` feature from Skia's upstream DEPS pins for a milestone into skia-bindings/dawn.
dawn-headers milestone:
    python3 scripts/dawn-headers.py {{ milestone }}

# Check that every source path the third-party build files list exists in the pinned checkouts.
check-third-party-sources:
    python3 scripts/check-third-party-sources.py

# Arguments replace the default cargo command, which compiles and links the skia-safe tests.
# Cross-compile for FreeBSD on Linux against a FreeBSD sysroot, as the `freebsd-cross` workflow does.
freebsd-cross *args:
    scripts/freebsd-cross.sh {{ args }}

# Run `freebsd-cross` in the Linux CI image with Docker, on a clone of the working tree.
freebsd-cross-docker *args:
    scripts/freebsd-cross-docker.sh {{ args }}

# Verify the release commit, workflows/assets, binary downloads, and source builds.
release-verify version previous commit remote="upstream":
    bash scripts/release.sh verify "{{ version }}" "{{ previous }}" "{{ commit }}" "{{ remote }}"

# Download matching QA artifacts and compare all generated images across every
# platform that produces QA artifacts. Without `report`, the script writes to a new
# directory under $TMPDIR and prints its path.
release-verify-images previous commit report="" platforms="" runs="":
    bash scripts/compare-images.sh "{{ previous }}" "{{ commit }}" "{{ report }}" "{{ if platforms == "" { qa_platforms } else { platforms } }}" "{{ runs }}"

# Advisory comparison of the SVG and PDF outputs between two commits, across
# every platform that produces QA artifacts. Without `report`, the script writes to
# a new directory under $TMPDIR and prints its path.
release-verify-vector previous commit formats="svg pdf" report="" platforms="" runs="":
    bash scripts/compare-vector.sh "{{ previous }}" "{{ commit }}" "{{ formats }}" "{{ report }}" "{{ if platforms == "" { qa_platforms } else { platforms } }}" "{{ runs }}"

# Publish required crates in dependency order, verify them, and run smoke tests.
release-publish-crates version previous:
    bash scripts/release.sh publish-crates "{{ version }}" "{{ previous }}"

# Create or resume the GitHub release and verify its tag.
release-publish-github version commit notes prerelease="false" remote="upstream":
    bash scripts/release.sh publish-github "{{ version }}" "{{ commit }}" "{{ notes }}" "{{ prerelease }}" "{{ remote }}"

# Mac Catalyst needs `build-std`, see https://github.com/rust-skia/rust-skia/issues/548.
# Build the Mac Catalyst targets with a nightly toolchain.
macos-qa:
    rustup update nightly
    cargo +nightly build -Z build-std --target x86_64-apple-ios-macabi --release
    cargo +nightly build -Z build-std --target aarch64-apple-ios-macabi --release

# Check that skia-bindings packages and builds, from prebuilt binaries and from source.
crate-tests: crate-bindings-binaries crate-bindings-build

# Dry-run the skia-bindings publication with downloaded binaries, with and without GPU features.
crate-bindings-binaries:
    #!/usr/bin/env bash
    set -euxo pipefail
    export FORCE_SKIA_BINARIES_DOWNLOAD=1
    cd skia-bindings
    cargo publish -vv --dry-run --features "ganesh,gl,vulkan,textlayout,binary-cache"
    cargo publish -vv --dry-run

# Packaging skips verification because the source build modifies the extracted Skia tree.
# Build the packaged skia-bindings crate from source, with and without GPU features.
crate-bindings-build:
    #!/usr/bin/env bash
    set -euxo pipefail
    export FORCE_SKIA_BUILD=1
    for features in "ganesh,gl,vulkan,textlayout" ""; do
        rm -rf target/package/skia-bindings-*
        (cd skia-bindings && cargo package -vv --no-verify)
        (cd target/package && tar xzf skia-bindings-*.crate)
        cargo build -vv --manifest-path target/package/skia-bindings-*/Cargo.toml --features "$features"
    done

# The Emscripten build needs `emcc` on the `PATH`. It covers
# https://github.com/rust-skia/rust-skia/issues/1310.
# Install `skia-safe@=<version>` from crates.io, then run it natively and build it for Emscripten.
crate-post-release-test version:
    rm -rf /tmp/skia-test
    cd /tmp && cargo new skia-test
    cd /tmp/skia-test && cargo add "skia-safe@={{ version }}"
    cd /tmp/skia-test && cargo run
    cd /tmp/skia-test && cargo build --target wasm32-unknown-emscripten

# Without `bindings_docs.rs`, `DOCS_RS=1` builds of downstream crates fail when they copy the
# bindings. See https://github.com/rust-skia/rust-skia/issues/720.
# Publish skia-bindings with the documentation bindings in its tarball.
publish-bindings-docs: bindings-docs
    cp /tmp/bindings.rs skia-bindings/bindings_docs.rs
    cd skia-bindings && cargo publish -vv --no-verify --allow-dirty
    rm skia-bindings/bindings_docs.rs

# Publish skia-svg-macros. release.sh runs this only when the crate changed.
publish-svg-macros:
    cd skia-svg-macros && cargo publish -vv

# Publish skia-wgpu. Like skia-safe, it skips verification, which would build skia-bindings.
publish-wgpu:
    cd skia-wgpu && cargo publish -vv --no-verify

# Publish skia-safe.
publish-safe:
    cd skia-safe && cargo publish -vv --no-verify --allow-dirty

# Generate the bindings with the features that docs.rs builds skia-safe with, read from its
# `[package.metadata.docs.rs]`, and copy them to `/tmp/bindings.rs`.
bindings-docs:
    #!/usr/bin/env bash
    set -euo pipefail
    features="$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[] | select(.name == "skia-safe") | .metadata.docs.rs.features | join(",")')"
    cargo build -vv --features "$features"
    cp "$({{ bindings_latest }})" /tmp/bindings.rs

# Build the skia-safe documentation and push it to rust-skia.github.io.
update-doc:
    cargo clean
    rm -rf rust-skia.github.io
    git clone git@github.com:rust-skia/rust-skia.github.io.git
    cd skia-safe && cargo doc --no-deps --lib --features {{ doc_features_mac }}
    cp -r target/doc rust-skia.github.io/
    cd rust-skia.github.io && git add --all
    cd rust-skia.github.io && git commit -m"Auto-Update of /doc" || true
    cd rust-skia.github.io && git push origin master
    rm -rf rust-skia.github.io

# Build the documentation with the macOS features.
doc:
    cargo doc --no-deps --features {{ doc_features_mac }}

# Run all tests that can run on macOS with the full macOS feature set.
test-macos:
    cargo test -p skia-safe --features "all-macos,ureq" --lib
    cargo test -p skia-safe --features "all-macos,ureq" --tests
    cargo build -p skia-safe --features "all-macos,ureq" --examples

# A test for a use after free or an access out of bounds can pass by luck, because the freed or foreign
# memory often still holds plausible values. Valgrind reports the access itself. Reports about
# uninitialized values are off, because Skia's vectorized code reads them on purpose.
# Run the memory safety tests under Valgrind. This needs x86-64 Linux.
test-valgrind:
    CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER="valgrind --error-exitcode=1 --undef-value-errors=no" \
    cargo test --target x86_64-unknown-linux-gnu -p skia-safe --features "ganesh,gl,svg,textlayout" \
        --test memory_safety --test pixel_views

# ThreadSanitizer reports only races between instrumented code, so this builds Skia, the C++ part of
# the bindings, and Rust's standard library from source. The toolchain needs the component `rust-src`.
# Skia's own argument `sanitize` does not fit, because on Linux it selects libc++, and the bindings link
# libstdc++. The largest history makes ThreadSanitizer remember more memory accesses per thread.
# Run the thread safety tests with ThreadSanitizer.
test-tsan toolchain="nightly":
    SKIA_GN_ARGS='extra_cflags_c=["-fsanitize=thread"] extra_cflags_cc=["-fsanitize=thread"]' \
    CXXFLAGS="-fsanitize=thread" \
    RUSTFLAGS="-Zsanitizer=thread" \
    TSAN_OPTIONS="halt_on_error=1 history_size=7" \
    cargo +{{ toolchain }} test -Z build-std --target "$(rustc -vV | sed -n 's/^host: //p')" \
        --target-dir target/tsan -p skia-safe --no-default-features --test thread_safety

# The build finds the WASI SDK at `WASI_SDK_PATH`, or else at `/opt/wasi-sdk`.
# Build `wasm-wgpu-example` with the feature `full`, in release or debug, into its `web/pkg`.
wasm-example profile="release":
    cd wasm-wgpu-example && cargo build {{ if profile == "release" { "--release" } else { "" } }} --target wasm32-unknown-unknown --features full
    wasm-bindgen --target web --out-dir wasm-wgpu-example/web/pkg wasm-wgpu-example/target/wasm32-unknown-unknown/{{profile}}/wasm_wgpu_example.wasm

# Serve the page of `wasm-wgpu-example` at http://127.0.0.1:<port>/.
wasm-example-serve port="8000":
    python3 -m http.server {{port}} --bind 127.0.0.1 --directory wasm-wgpu-example/web

# Check in headless Chrome that `wasm-wgpu-example` draws on each of `backends` without errors.
wasm-example-check +backends="webgpu webgl cpu":
    node scripts/wasm-example-check.mjs {{backends}}

# Regenerate the GitHub workflows from `mk-workflows`.
workflows:
    cargo run -p mk-workflows

# Fail when the committed workflows differ from what `mk-workflows` generates.
check-workflows: workflows
    git status --porcelain -- .github/workflows
    test -z "$(git status --porcelain -- .github/workflows)"

# Run the checks of the `qa` workflow, except cargo-deny, which needs its own tool.
qa: check-skia-submodule-tag check-workflows audit-skia-deps
    cargo fmt -- --check

# The libraries are passed through `SKIA_BUILD_DEFINES` and `SKIA_LIBRARY_SEARCH_PATH`.
# See https://github.com/rust-skia/rust-skia/pull/527.
# Test a build that links locally built Skia libraries.
test-local-build: prepare-local-build build-local-build

# Build the Skia libraries and copy them to `tmp/`.
prepare-local-build:
    cargo clean
    cargo build --release --features {{ local_build_features }}
    rm -rf tmp/
    mkdir -p tmp/
    find target -name "libsk*.a" -type f -exec cp {} tmp/ \;
    find target -name "libicu.a" -type f -exec cp {} tmp/ \;
    find target -name "skia-defines.txt" -type f -exec cp {} tmp/ \;
    # Windows
    find target -name "sk*.lib" -type f -exec cp {} tmp/ \;
    find target -name "icu.lib" -type f -exec cp {} tmp/ \;
    find target -name "icudtl.dat" -type f -exec cp {} tmp/ \;
    # The bindings are expected to be regenerated in a local build.
    rm tmp/*-bindings.*

# Build against the libraries in `tmp/`.
build-local-build:
    cargo clean
    SKIA_SOURCE_DIR="{{ justfile_directory() }}/skia-bindings/skia" SKIA_BUILD_DEFINES="$(cat tmp/skia-defines.txt)" SKIA_LIBRARY_SEARCH_PATH="{{ justfile_directory() }}/tmp" cargo build --release --no-default-features -vv --features {{ local_build_features }}

# A Skia fork patch stack is every commit on top of the upstream chrome/mXX branch named by
# `[package.metadata].skia`, so edited, added, and dropped patches show up regardless of their
# subject. By default it prints one line per patch, marked `=` (unchanged), `!` (edited), `<`
# (dropped), or `>` (added). Run `just diff-skia ""` to see the patch diffs behind the `!` lines.
#
# The recipe fetches `master` from the `upstream` remote first, because a local master branch can
# be behind and would hide the fork patches that master gained since it was last pulled. Pass a
# different ref as `master` when the rust-skia repository has another remote name.
# Diff the Skia fork patch stack of the submodule checkout with the one master records.
diff-skia flags="--no-patch" master="upstream/master":
    #!/usr/bin/env bash
    set -euo pipefail
    milestone() { sed -nE 's/^skia = "m([0-9]+)[.-].*/\1/p'; }
    master="{{ master }}"
    git fetch --quiet "${master%%/*}" "${master#*/}"
    cd skia-bindings/skia
    master_tip="$(git -C ../.. rev-parse {{ master }}:skia-bindings/skia)"
    master_base="$(git merge-base "$master_tip" "upstream/chrome/m$(git -C ../.. show {{ master }}:skia-bindings/Cargo.toml | milestone)")"
    base="$(git merge-base HEAD "upstream/chrome/m$(milestone <../Cargo.toml)")"
    git range-diff {{ flags }} "$master_base..$master_tip" "$base..HEAD"

# The diff also lists what master changed since that release. It needs cargo public-api.
# Diff the public skia-safe API with the latest release on crates.io into `target/skia-safe-api.diff`.
diff-api:
    mkdir -p target
    cargo public-api -p skia-safe -s --features=all-macos diff latest -- >target/skia-safe-api.diff

# Print the path of the most recently generated `bindings.rs`.
locate-bindings:
    @{{ bindings_latest }}

# Open the most recently generated `bindings.rs` in VS Code.
open-bindings:
    code "$({{ bindings_latest }})"

# Print the skia.org pages with fiddles that `skia-org/README.md` lists neither as ported nor as
# skipped, and fail when there are any.
org-unlisted-pages:
    bash scripts/org-unlisted-pages.sh

# Render the skia-org examples with two raster drivers and list the images that differ, see
# `scripts/compare-org.sh`.
compare-org a="cpu" b="wgpu" features="wgpu" fuzz="2%":
    bash scripts/compare-org.sh "{{ a }}" "{{ b }}" "{{ features }}" "{{ fuzz }}"
