#!/bin/sh
# Installs the signed HAP on this device (the device is the host: hdc over the
# loopback debug port) and starts it.
set -eu
cd "$(dirname "$0")/../.."
HDC=${HDC:-/storage/Users/currentUser/.harmonybrew/bin/hdc}
BUNDLE=com.office.apex
ABILITY=EntryAbility
HAP=${HAP:-packaging/ohos/hap/entry/build/default/outputs/default/entry-default-signed.hap}
export OHOS_HDC_SERVER_PORT=${OHOS_HDC_SERVER_PORT:-18710}

PORT=${PORT:-$(/bin/param get persist.hdc.port 2>/dev/null || true)}
PORT=${PORT:-45661}
"$HDC" tconn 127.0.0.1:"$PORT" -remove >/dev/null 2>&1 || true
"$HDC" tconn 127.0.0.1:"$PORT" >/dev/null
"$HDC" list targets

"$HDC" shell aa force-stop "$BUNDLE" >/dev/null 2>&1 || true
"$HDC" install -r "$HAP"
"$HDC" shell aa start -a "$ABILITY" -b "$BUNDLE"
echo "started; logs: $0 --logs"
if [ "${1:-}" = "--logs" ]; then
    exec "$HDC" hilog | grep -i -E 'apex-ohos|apexdesk|ApexDesk'
fi
