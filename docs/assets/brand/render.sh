#!/usr/bin/env bash
# Render the icons of the app, the site and the README from the SVGs here.
# Needs rsvg-convert, magick and oxipng. Look at each image before committing.
#
#   icon           the app icon
#   icon-small     the same with a wider gap and a larger eye, up to 64 px
#   icon-square    no rounded corners: iOS rounds them itself
#   icon-maskable  no corners, and Lizzy inside the circle Android may crop to
set -euo pipefail
cd "$(dirname "$0")/../../.."
src=docs/assets/brand

png() { # svg, width, file
  rsvg-convert -w "$2" "$src/$1.svg" -o "$3"
  oxipng -q -o 4 --strip safe "$3"
}
opaque() {
  png "$@"
  magick "$3" -alpha off "$3"
  oxipng -q -o 4 --strip safe "$3"
}

png icon 192 web/public/icon-192.png
png icon 512 web/public/icon-512.png
opaque icon-maskable 512 web/public/icon-maskable-512.png
opaque icon-square 180 web/public/apple-touch-icon.png
png icon-small 64 web/public/favicon.png
png icon-small 64 site/app/icon.png
opaque icon-square 180 site/app/apple-icon.png

tmp=$(mktemp -d)
trap 'rm -r "$tmp"' EXIT
for size in 16 32 48; do rsvg-convert -w $size $src/icon-small.svg -o "$tmp/$size.png"; done
magick "$tmp/16.png" "$tmp/32.png" "$tmp/48.png" site/app/favicon.ico
rsvg-convert -w 256 $src/icon-small.svg -o "$tmp/logo.png"
magick "$tmp/logo.png" -define webp:lossless=true -define webp:method=6 web/public/logo.webp
cp web/public/logo.webp site/public/logo.webp
cp web/public/logo.webp promo/public/logo.webp

# The app draws her as a mask, at this size, on its empty lists.
png lizzy-sleeping 1000 web/public/LizzySleep2.png

png lockup-on-dark 564 docs/assets/readme-logo-dark.png
png lockup-on-light 564 docs/assets/readme-logo-light.png
git status --short
