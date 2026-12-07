#!/usr/bin/env bash
# Fetch the Transcendence (Nusa) framework at the pinned commit into android/nusa-framework.
# The framework repository uses SHA-256 object ids, which Cargo's git dependencies cannot
# read, so it is cloned with the git CLI and used as a path dependency.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
rev="$(tr -d '[:space:]' < "$here/nusa-framework.rev")"
dir="$here/nusa-framework"
url="${NUSA_FRAMEWORK_URL:-https://github.com/hlwone999-cmd/nusa-framework-.git}"
if [ -d "$dir/.git" ] && [ "$(git -C "$dir" rev-parse HEAD)" = "$rev" ]; then
  echo "framework already at $rev"
else
  rm -rf "$dir"
  git clone --quiet "$url" "$dir"
  git -C "$dir" checkout --quiet "$rev"
  echo "framework at $(git -C "$dir" rev-parse HEAD)"
fi
# Tidemark has no INTERNET permission, so the framework's optional native HTTP
# client (feature "http": ureq + rustls + aws-lc) is switched off in this local
# copy. That keeps TLS code out of the APK and avoids cross-compiling aws-lc.
native="$dir/crates/transcendence-native/Cargo.toml"
sed -i.bak 's/^default = \["http"\]/default = []/' "$native" && rm -f "$native.bak"
grep -q '^default = \[\]' "$native" && echo "framework: http feature off"
