#!/bin/sh
# Builds the HAP: stages the native module and the ArkTS packages the HAP links
# against, then runs hvigor's assembleHap.
#
# Signing: hvigor signs with the signingConfigs in packaging/ohos/hap/build-profile.json5
# (DevEco's automatic signing writes them). Without any, the HAP comes out
# unsigned and packaging/ohos/sign.sh signs it from packaging/ohos/hap/signing/.
set -eu
cd "$(dirname "$0")/../.."
ROOT=$(pwd)
TOOLS=/storage/Users/currentUser/workspace/command-line-tools
export PATH=$TOOLS/node/bin:$TOOLS/ohpm/bin:$TOOLS/hvigor/bin:$PATH
export DEVECO_SDK_HOME=$TOOLS/sdk

MODE=debug
for arg in "$@"; do
    case $arg in
        --release) MODE=release ;;
        --debug) MODE=debug ;;
    esac
done

# 1. the native module, into the HAP's libs
SO="$ROOT/target/aarch64-unknown-linux-ohos/$MODE/libapexdesk.so"
[ -f "$SO" ] || { echo "missing $SO: run packaging/ohos/build.sh first" >&2; exit 1; }
mkdir -p packaging/ohos/hap/entry/libs/arm64-v8a
# Stripped: the debug build's symbols would make a 300+ MB library.
"$TOOLS/sdk/default/openharmony/native/llvm/bin/llvm-strip" --strip-unneeded -o packaging/ohos/hap/entry/libs/arm64-v8a/libapexdesk.so "$SO"

# 2. the ArkTS packages (the ability layer and the plugins this HAP uses)
SRC=/storage/Users/currentUser/workspace/openharmony-ability-hicodeer
DST="$ROOT/target/ohos-arkts/openharmony-ability"
rm -rf "$DST"
mkdir -p "$DST/plugins"
cp -r "$SRC/native_ability" "$DST/"
# Every plugin module the HAP's build-profile lists (the ArkTS side of the
# ability layer ships them as separate modules).
cp -r "$SRC/plugins/." "$DST/plugins/"
rm -rf "$DST/native_ability/build" "$DST/native_ability/oh_modules" "$DST/native_ability/.hvigor"
find "$DST/plugins" -maxdepth 2 \( -name build -o -name oh_modules -o -name .hvigor \) -exec rm -rf {} +

# 3. build
cd packaging/ohos/hap
# Every dependency is a local file: path, so resolving them needs no network;
# the staging above drops the module links, so this always runs.
ohpm install --all
hvigorw assembleHap --mode module -p product=default -p buildMode=$MODE --no-daemon