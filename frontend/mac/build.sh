#!/bin/zsh
# Builds the window for the Mac, with the engine inside: .generated/COMSOL runner.app
#
#   frontend/mac/build.sh            quick to build, for work on it
#   frontend/mac/build.sh release    quick to run, for use
#
# With `--args --example` after `open "…/COMSOL runner.app"` it shows an afternoon that never happened.
set -euo pipefail

mac="${0:A:h}"
root="${mac:h:h}"
made="$mac/.generated"
app="$made/COMSOL runner.app"
if (( $# > 1 )); then
  print -u2 "Usage: frontend/mac/build.sh [debug|release]"
  exit 2
fi
profile="${1:-debug}"
case "$profile" in
  -h|--help) print "Usage: frontend/mac/build.sh [debug|release]"; exit 0 ;;
  debug) cargo_profile=dev ;;
  release) cargo_profile=release ;;
  *) print -u2 "debug or release, not \"$profile\""; exit 2 ;;
esac
# General and the host regression already record this step.
if [[ ! ${RUN_HISTORY_PARENT_ID:-} =~ '^[a-zA-Z0-9_-]{1,96}$' ]]; then
  exec python3 -B "$root/tools/run_history.py" --root "$root" --project comsolrunner \
    --kind build --module "mac-$profile" -- zsh "$mac/build.sh" "$profile"
fi
rust="${CARGO_TARGET_DIR:-$root/target}/$profile"
library="$rust/libcomsol_runner_mac.a"
framework="$made/BackendFFI.xcframework"
# The oldest macOS it runs on, as in Package.swift, Info.plist and .cargo/config.toml.
export MACOSX_DEPLOYMENT_TARGET=15.0

# Copies a file only if it is another one, so that Swift builds no more than it has to.
place() {
  cmp -s "$1" "$2" || cp "$1" "$2"
}

cd "$root"
mkdir -p "$made/Backend" "$made/include" "$made/new"

print "▸ engine and pages"
cargo build --profile "$cargo_profile" -p comsolq-engine
cargo build --profile "$cargo_profile" -p comsol-runner-mac --lib

print "▸ their Swift side"
cargo run --quiet -p comsol-runner-mac --features bindgen --bin uniffi-bindgen -- \
  generate --library "$library" --language swift --config "$mac/bridge/binding.toml" --out-dir "$made/new"
cat > "$made/new/module.modulemap" <<'END'
module BackendFFI {
    header "pagesFFI.h"
    header "bridgeFFI.h"
    export *
}
END
for name in pages bridge; do
  place "$made/new/$name.swift" "$made/Backend/$name.swift"
  place "$made/new/${name}FFI.h" "$made/include/${name}FFI.h"
done
place "$made/new/module.modulemap" "$made/include/module.modulemap"
packed="$framework/macos-$(uname -m)"
if ! cmp -s "$library" "$packed/${library:t}" || ! diff -rq "$made/include" "$packed/Headers" &>/dev/null; then
  rm -rf "$framework"
  xcodebuild -create-xcframework -library "$library" -headers "$made/include" -output "$framework" >/dev/null
fi

print "▸ window"
swift build --package-path "$mac" --configuration "$profile" --product COMSOLRunner
window="$(swift build --package-path "$mac" --configuration "$profile" --show-bin-path)/COMSOLRunner"

print "▸ app"
version="${$(cargo pkgid -p comsol-runner-mac)##*[@#]}"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$mac/App/Info.plist" "$app/Contents/Info.plist"
plutil -replace CFBundleShortVersionString -string "$version" "$app/Contents/Info.plist"
cp "$mac/App/icon.icns" "$app/Contents/Resources/icon.icns"
# `install` writes new files. One that runs would be ended if it was written over.
install -m 755 "$window" "$rust/comsolq-engine" "$app/Contents/MacOS/"
codesign --force --sign - "$app/Contents/MacOS/comsolq-engine"
codesign --force --sign - "$app"
print "$app"
