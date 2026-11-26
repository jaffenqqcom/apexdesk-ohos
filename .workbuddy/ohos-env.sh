#!/bin/sh
# HarmonyOS cross-build environment for ApexDesk (device-side, "the device is the host").
SDK=/storage/Users/currentUser/workspace/command-line-tools/sdk/default/openharmony/native
export RUSTUP_TOOLCHAIN=1.99.1-aarch64-unknown-linux-ohos
export PATH=$SDK/llvm/bin:$PATH
export OHOS_NDK_HOME=$SDK
export TMPDIR=/storage/Users/currentUser/tmp
export CARGO_TARGET_DIR=/storage/Users/currentUser/workspace/apexdesk-ohos/target-ohos
