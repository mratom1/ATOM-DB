#!/usr/bin/env bash
set -euo pipefail
# Usage: bash tools/qa/apple_ios_smoke.sh <XCFramework-dir> <result-dir>
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
FRAMEWORK=$(cd "$1" && pwd)
mkdir -p "$2"
RESULT=$(cd "$2" && pwd)
WORK=$(mktemp -d)
BUNDLE=org.atomdb.sdk.smoke
UDID=""
cleanup() {
    if [[ -n "$UDID" ]]; then
        xcrun simctl terminate "$UDID" "$BUNDLE" || true
        xcrun simctl uninstall "$UDID" "$BUNDLE" || true
    fi
    rm -rf "$WORK"
}
trap cleanup EXIT
# Read Apple's actual available simulator list; fail rather than report a silent skip.
xcrun simctl list devices available -j > "$RESULT/simulator-devices.json"
UDID=$(python3 - "$RESULT/simulator-devices.json" <<'PY'
import json,sys
r=json.load(open(sys.argv[1]))['devices']
for runtime in sorted(r,reverse=True):
    if '.iOS-' not in runtime: continue
    for d in r[runtime]:
        if d.get('isAvailable') and d['name'].startswith('iPhone'):
            print(d['udid']); raise SystemExit
raise SystemExit('No available iPhone simulator')
PY
)
ARCH=$(uname -m)
SLICE=$(python3 - "$FRAMEWORK/Info.plist" "$ARCH" <<'PY'
import plistlib,sys
with open(sys.argv[1],'rb') as f: p=plistlib.load(f)
for v in p['AvailableLibraries']:
    if v['SupportedPlatform']=='ios' and v.get('SupportedPlatformVariant')=='simulator' and sys.argv[2] in v['SupportedArchitectures']:
        print(v['LibraryIdentifier']); break
else: raise SystemExit('Host simulator architecture absent in packaged XCFramework')
PY
)
APP="$WORK/AtomDbSmoke.app"
mkdir -p "$APP"
SDK=$(xcrun --sdk iphonesimulator --show-sdk-path)
CC=(xcrun --sdk iphonesimulator clang -target "$ARCH-apple-ios13.0-simulator" -isysroot "$SDK")
"${CC[@]}" -std=c11 -Wall -Wextra -Werror -Dmain=atomdb_sdk_smoke_main -I"$FRAMEWORK/$SLICE/Headers" -c "$ROOT/sdk/c/smoke.c" -o "$WORK/smoke.o"
"${CC[@]}" -std=c11 -Wall -Wextra -Werror -Dmain=atomdb_adaptive_smoke_main -I"$FRAMEWORK/$SLICE/Headers" -c "$ROOT/sdk/c/adaptive-pq-smoke.c" -o "$WORK/adaptive-smoke.o"
"${CC[@]}" -fobjc-arc -I"$FRAMEWORK/$SLICE/Headers" "$ROOT/tools/qa/apple_ios_smoke.m" "$WORK/smoke.o" "$WORK/adaptive-smoke.o" "$FRAMEWORK/$SLICE/libatomdb.a" -framework UIKit -framework Foundation -framework Security -framework CoreFoundation -framework SystemConfiguration -liconv -o "$APP/AtomDbSmoke"
python3 - "$APP/Info.plist" "$BUNDLE" <<'PY'
import plistlib,sys
with open(sys.argv[1],'wb') as f:
    plistlib.dump(dict(CFBundleIdentifier=sys.argv[2], CFBundleExecutable='AtomDbSmoke', CFBundleName='ATOM DB SDK Smoke', CFBundlePackageType='APPL',CFBundleShortVersionString='1.0',CFBundleVersion='1', MinimumOSVersion='13.0', UIDeviceFamily=[1], CFBundleSupportedPlatforms=['iPhoneSimulator'], UILaunchScreen={}), f)
PY
codesign --force --sign - "$APP"
xcrun simctl boot "$UDID" || true
xcrun simctl bootstatus "$UDID" -b
xcrun simctl uninstall "$UDID" "$BUNDLE" || true
xcrun simctl install "$UDID" "$APP"
CONTAINER=$(xcrun simctl get_app_container "$UDID" "$BUNDLE" data)
MARKER="$CONTAINER/Library/Caches/atomdb-smoke.txt"
rm -f "$MARKER"
xcrun simctl launch --terminate-running-process "$UDID" "$BUNDLE" | tee "$RESULT/simulator-launch.txt"
for i in $(seq 1 300); do
    if [[ -f "$MARKER" ]]; then
        grep -Fxq 'C ABI smoke passed' "$MARKER"
        grep -Fxq 'PQ-only owner C ABI smoke passed' "$MARKER"
        grep -Fxq 'Adaptive PQ C ABI exact row and anchored reopen passed' "$MARKER"
        cat "$MARKER" | tee "$RESULT/simulator-runtime.txt"
        printf 'Verified simulator: %s; architecture: %s\n' "$UDID" "$ARCH" | tee -a "$RESULT/simulator-runtime.txt"
        exit 0
    fi
    sleep 1
done
xcrun simctl spawn "$UDID" log show --last 6m --predicate 'process == "AtomDbSmoke"' > "$RESULT/simulator-errors.txt" || true
printf 'No success marker after simulator runtime test\n' >&2
exit 1
