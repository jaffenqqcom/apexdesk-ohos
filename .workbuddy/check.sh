#!/bin/sh
# Runs cargo for the OHOS target and keeps the full log in .workbuddy/last-check.log
set -u
cd /storage/Users/currentUser/workspace/apexdesk-ohos
. .workbuddy/ohos-env.sh
cargo check --offline -p apex-ohos --target aarch64-unknown-linux-ohos "$@" > .workbuddy/last-check.log 2>&1
code=$?
echo "exit=$code"
grep -c '^error' .workbuddy/last-check.log
