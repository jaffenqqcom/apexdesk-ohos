#!/bin/sh
# Builds the HAP's native module for HarmonyOS.
set -u
cd /storage/Users/currentUser/workspace/apexdesk-ohos
. .workbuddy/ohos-env.sh
exec cargo build --offline -p apex-ohos --target aarch64-unknown-linux-ohos "$@"
