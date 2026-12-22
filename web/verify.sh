#!/usr/bin/env bash
# Compare the live site with the staged copy, including the release link.
set -euo pipefail
staged=${1:?Pass the staged Pages directory}
site=https://www.suprowire.dev
body=$(mktemp)
trap 'rm -f "$body"' EXIT

check_file() {
  local url=$1 file=$2 expected=$3 status
  # A production deployment may reach different Cloudflare locations in stages.
  for attempt in {1..12}; do
    if status=$(curl -sS --max-time 10 -o "$body" -w '%{http_code}' "$url") &&
       [[ $status == "$expected" ]] && cmp -s "$staged/$file" "$body"; then
      return 0
    fi
    echo "Waiting for $url to serve $file with HTTP $expected ($attempt/12)"
    sleep 5
  done
  echo "Unexpected response from $url (HTTP $status)" >&2
  return 1
}

for origin in https://suprowire.pages.dev "$site"; do
  check_file "$origin/" index.html 200
  check_file "$origin/self-hosted" self-hosted.html 200
  assets=(site.css site.js setup.js assets/suprowire-share.jpg
    assets/omarchy-{agents,send}.png assets/macos-{agents,send}.png)
  for page in "$staged"/??.html; do
    lang=$(basename "$page" .html)
    check_file "$origin/$lang" "$lang.html" 200
    check_file "$origin/self-hosted-$lang" "self-hosted-$lang.html" 200
    assets+=("assets/suprowire-share-$lang.jpg")
  done
  for asset in "${assets[@]}"; do
    digest=$(sha256sum "$staged/$asset" | cut -c1-12)
    check_file "$origin/$asset?v=$digest" "$asset" 200
    check_file "$origin/$asset" "$asset" 200
  done
  for asset in suprowire alice bob chose jarda; do
    check_file "$origin/assets/$asset.svg" "assets/$asset.svg" 200
  done
  check_file "$origin/README.md" 404.html 404
done

for base in https://suprowire.dev http://suprowire.dev http://www.suprowire.dev; do
  for path in '/' '/cs' '/de?ref=example' '/assets/suprowire.svg?lang=cs&ref=example'; do
    actual=$(curl -sSI --retry 3 --max-time 15 -o /dev/null -w '%{http_code} %{redirect_url}' "$base$path")
    if [[ $actual != "301 $site$path" ]]; then
      echo "Unexpected redirect for $base$path ($actual)" >&2
      exit 1
    fi
  done
done
