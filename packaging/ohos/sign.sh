#!/bin/sh
# Signs the HAP hvigor left unsigned, with the material in packaging/ohos/hap/signing/:
# apexdesk.p12, apexdesk.cer, apexdesk.p7b (the three files DevEco's automatic
# signing produces for this bundle).
#
# Passwords come from the environment (KEY_PWD / STORE_PWD): DevEco stores them
# encrypted in build-profile.json5, and the plain values belong in the shell
# that runs this, not in a file.
set -eu
cd "$(dirname "$0")/../.."
L=/storage/Users/currentUser/workspace/command-line-tools/sdk/default/openharmony/toolchains/lib
S=packaging/ohos/hap/signing
IN=packaging/ohos/hap/entry/build/default/outputs/default/entry-default-unsigned.hap
OUT=${OUT:-$S/apexdesk-debug.hap}

[ -f "$S/apexdesk.p12" ] || { echo "missing $S/apexdesk.p12" >&2; exit 1; }
[ -f "$S/apexdesk.p7b" ] || { echo "missing $S/apexdesk.p7b" >&2; exit 1; }
: "${KEY_PWD:?set KEY_PWD to the keystore key password}"
: "${STORE_PWD:?set STORE_PWD to the keystore password}"

java -jar "$L/hap-sign-tool.jar" sign-app \
    -mode localSign \
    -keyAlias "${KEY_ALIAS:-apexdesk}" \
    -keyPwd "$KEY_PWD" -keystorePwd "$STORE_PWD" \
    -keystoreFile "$S/apexdesk.p12" \
    -appCertFile "$S/apexdesk.cer" \
    -profileFile "$S/apexdesk.p7b" -profileSigned 1 \
    -signAlg SHA256withECDSA \
    -compatibleVersion 24 \
    -inFile "$IN" -outFile "$OUT"
echo "signed: $OUT"
