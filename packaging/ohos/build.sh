#!/bin/sh
# Cross-builds the HAP's native module (libapexdesk.so) for HarmonyOS.
#
# The device is the host: Rust's aarch64-unknown-linux-ohos toolchain plus the
# OHOS SDK's linker wrapper, whose signing hook is what lets cargo run the build
# scripts it compiles for the host (the system refuses to exec unsigned ones).
set -eu
cd "$(dirname "$0")/../.."
SDK=/storage/Users/currentUser/workspace/command-line-tools/sdk/default/openharmony/native
export RUSTUP_TOOLCHAIN=1.99.1-aarch64-unknown-linux-ohos
export PATH=$SDK/llvm/bin:$PATH
export OHOS_NDK_HOME=$SDK
export TMPDIR=/storage/Users/currentUser/tmp

EXTRA=
for arg in "$@"; do
    case $arg in
        --release) EXTRA=--release ;;
        --debug) EXTRA= ;;
        *) echo "unknown option: $arg" >&2; exit 2 ;;
    esac
done

# Keep the checkout path out of the binary's panic locations and debug info.
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$PWD=/src"
if [ "$EXTRA" = "--release" ]; then
    # hicodeer does the same: codegen-units=1 is what the profile asks for, but
    # this machine runs out of memory on it, and 16 makes the binary larger.
    export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=2
fi

# shellcheck disable=SC2086
cargo build --offline -p apex-ohos --target aarch64-unknown-linux-ohos $EXTRA
