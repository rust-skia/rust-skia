#!/bin/sh
# Cross-compiles rust-skia for x86_64-unknown-freebsd on a Linux host against a FreeBSD sysroot, so
# a FreeBSD build regression shows up without a FreeBSD machine. The arguments are a cargo command.
# By default it compiles and links the skia-safe tests, which checks the Skia build, the bindings,
# and the link libraries. The tests do not run. Run it from the repository root.
#
# Needs clang, lld, llvm-ar, ninja, python3, bsdtar, and the Rust target x86_64-unknown-freebsd.
#
# Usage: freebsd-cross.sh [cargo arguments...]
set -eu

# A release that reaches its end of life disappears from download.freebsd.org, so bump it before.
release=14.4
target=x86_64-unknown-freebsd
sysroot="${FREEBSD_SYSROOT:-$PWD/target/freebsd-sysroot-$release}"

if [ ! -d "$sysroot" ]; then
    python3 -I scripts/freebsd-sysroot.py "$sysroot" "$release" fontconfig freetype2
fi

export CC=clang CXX=clang++
# rust-skia passes `SDKROOT` as `--sysroot` to Skia's build and to bindgen.
export SDKROOT="$sysroot"
# No prebuilt Skia binaries exist for FreeBSD, so the download is not tried.
export FORCE_SKIA_BUILD=1
# pkg-config reports the ports libraries of the sysroot, not those of the host.
export PKG_CONFIG_ALLOW_CROSS=1 PKG_CONFIG_SYSROOT_DIR="$sysroot"
export PKG_CONFIG_LIBDIR="$sysroot/usr/local/libdata/pkgconfig"
# C dependencies that the `cc` crate builds, such as zstd-sys, compile against the sysroot too.
export CFLAGS_x86_64_unknown_freebsd="--sysroot=$sysroot"
export CXXFLAGS_x86_64_unknown_freebsd="--sysroot=$sysroot"
# Rust links FreeBSD binaries with clang and lld against the sysroot.
export CARGO_TARGET_X86_64_UNKNOWN_FREEBSD_LINKER=clang
export CARGO_TARGET_X86_64_UNKNOWN_FREEBSD_RUSTFLAGS="-C link-arg=--target=$target \
-C link-arg=--sysroot=$sysroot -C link-arg=-fuse-ld=lld -C link-arg=-L$sysroot/usr/local/lib"

[ $# -gt 0 ] || set -- test -p skia-safe --no-run
# The target follows the subcommand, so arguments after `--` still reach the tool cargo runs.
command=$1
shift
cargo "$command" --target "$target" "$@"
