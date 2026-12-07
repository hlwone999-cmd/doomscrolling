#!/usr/bin/env bash
# Build libtidemark.so for the APK with cargo-ndk, and let the wry crate write
# its Kotlin glue (WryActivity, RustWebView, ...) into app/src/main/kotlin-wry.
#
# Needs: ANDROID_NDK_HOME (or ANDROID_NDK_ROOT), cargo-ndk, and the Rust targets
#   rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
# Run scripts/fetch-framework.sh first.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
out_kt="$here/app/src/main/kotlin-wry"
out_so="$here/app/src/main/jniLibs"
mkdir -p "$out_kt" "$out_so"

export WRY_ANDROID_PACKAGE="app.tidemark"
export WRY_ANDROID_LIBRARY="tidemark"
export WRY_ANDROID_KOTLIN_FILES_OUT_DIR="$out_kt"

abis="${TIDEMARK_ABIS:-arm64-v8a armeabi-v7a x86_64}"
targets=()
for a in $abis; do targets+=(-t "$a"); done

cd "$here/rust"
cargo ndk "${targets[@]}" --platform 26 -o "$out_so" build --release --lib
echo "native libraries:"; find "$out_so" -name '*.so' -exec ls -l {} \;
echo "wry kotlin files:"; ls "$out_kt"
