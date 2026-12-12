#!/bin/sh
# Run in the selected local project chat. Only the single-use link comes from stdin.
set -eu
umask 077
version=0.13.0
case "${1:-}" in
    join|pair-device|restore|install) ;;
    *) echo "Choose join, pair-device, restore or install." >&2; exit 1 ;;
esac
if [ -z "${CODEX_THREAD_ID:-}${CLAUDE_CODE_SESSION_ID:-}" ]; then
    echo "Open the project in local Codex or Claude Code and paste the invitation into the receiving chat." >&2
    exit 1
fi
case "$(uname -s)" in
    Linux) platform=linux-musl ;;
    Darwin) platform=macos ;;
    *) echo "Automatic pairing needs Linux or macOS." >&2; exit 1 ;;
esac
case "$(uname -m)" in
    x86_64|amd64) arch=x86_64 ;;
    aarch64|arm64) arch=aarch64 ;;
    *) echo "Unsupported CPU architecture." >&2; exit 1 ;;
esac
bundle="suprowire-$version-$arch-$platform"
archive="$bundle.tar.gz"
base="https://github.com/supronivelo/suprowire/releases/download/v$version"
tmp=$(mktemp -d)
cleanup() {
    for file in "$archive" SHA256SUMS SHA256SUMS.sig release.pem selected "$bundle/selected" "$bundle/SHA256SUMS" "$bundle/bin/suprowire"; do
        if [ -f "$tmp/$file" ]; then unlink "$tmp/$file"; fi
    done
    for dir in "$tmp/$bundle/bin" "$tmp/$bundle" "$tmp"; do
        if [ -d "$dir" ]; then rmdir "$dir"; fi
    done
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
download() {
    curl -q --proto '=https' --proto-redir '=https' --tlsv1.2 -fsSL --retry 2 "$base/$1" -o "$tmp/$1"
}
verify() {
    if command -v sha256sum >/dev/null 2>&1; then sha256sum -c "$1" >&2
    else shasum -a 256 -c "$1" >&2; fi
}
download SHA256SUMS
download SHA256SUMS.sig
(
    cd "$tmp"
    cat > "release.pem" <<'PEM'
-----BEGIN PUBLIC KEY-----
MCowBQYDK2VwAyEA/nbbNBu+9rndiN4lfPKtuOVLoBsDKObViR6MXk/umDo=
-----END PUBLIC KEY-----
PEM
    if command -v node >/dev/null 2>&1; then
        node -e 'const fs = require("node:fs"), read = fs.readFileSync
          if (!require("node:crypto").verify(null,read("SHA256SUMS"),read(process.argv[1]),read("SHA256SUMS.sig"))) process.exit(1)' "release.pem"
    else
        openssl pkeyutl -verify -rawin -pubin -inkey "release.pem" -in SHA256SUMS -sigfile SHA256SUMS.sig >&2
    fi
)
download "$archive"
(
    cd "$tmp"
    awk -v file="$archive" '$2 == file { print; n++ } END { if (n != 1) exit 1 }' SHA256SUMS > selected
    verify selected
    tar -xzf "$archive" "$bundle/bin/suprowire" "$bundle/SHA256SUMS"
    cd "$bundle"
    awk '$2 == "bin/suprowire" { print; n++ } END { if (n != 1) exit 1 }' SHA256SUMS > selected
    verify selected
)
client="$tmp/$bundle/bin/suprowire"
test "$("$client" --version)" = "suprowire $version"
"$client" "$@"
