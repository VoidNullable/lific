#!/usr/bin/env bash
# Render the icons of the app and the site, and the PNGs in this folder, from
# the SVGs here. Needs rsvg-convert, magick and oxipng. Look at each image
# before committing.
#
#   icon           the app icon
#   icon-small     the same with a wider gap and a larger eye, up to 64 px
#   icon-square    no rounded corners: iOS and avatars get theirs elsewhere
#   icon-maskable  no corners, and Lizzy inside the circle Android may crop to
set -euo pipefail
cd "$(dirname "$0")/../../.."
brand=docs/assets/brand

png() { # svg, width, file
  rsvg-convert -w "$2" "$brand/$1.svg" -o "$3"
  oxipng -q -o 4 --strip safe "$3"
}
opaque() {
  png "$@"
  magick "$3" -alpha off "$3"
  oxipng -q -o 4 --strip safe "$3"
}

png logo/icon 192 web/public/icon-192.png
png logo/icon 512 web/public/icon-512.png
opaque logo/icon-maskable 512 web/public/icon-maskable-512.png
opaque logo/icon-square 180 web/public/apple-touch-icon.png
png logo/icon-small 64 web/public/favicon.png
png logo/icon-small 64 site/app/icon.png
opaque logo/icon-square 180 site/app/apple-icon.png

tmp=$(mktemp -d)
trap 'rm -r "$tmp"' EXIT
for size in 16 32 48; do rsvg-convert -w $size $brand/logo/icon-small.svg -o "$tmp/$size.png"; done
magick "$tmp/16.png" "$tmp/32.png" "$tmp/48.png" site/app/favicon.ico
rsvg-convert -w 256 $brand/logo/icon-small.svg -o "$tmp/logo.png"
magick "$tmp/logo.png" -define webp:lossless=true -define webp:method=6 web/public/logo.webp
cp web/public/logo.webp site/public/logo.webp
cp web/public/logo.webp promo/public/logo.webp

# The app draws her as a mask, at this size, on its empty lists.
png logo/lizzy-sleeping 1000 web/public/LizzySleep2.png

# For places that don't take SVG.
opaque logo/icon-square 1024 $brand/avatar.png
png logo/icon 1024 $brand/logo/icon.png
png logo/logo-on-dark 2000 $brand/logo/logo-on-dark.png
png logo/logo-on-light 2000 $brand/logo/logo-on-light.png
png logo/lizzy-sleeping 2000 $brand/logo/lizzy-sleeping.png
png 4.0/wordmark-on-dark 2000 $brand/4.0/wordmark-on-dark.png
png 4.0/wordmark-on-green 2000 $brand/4.0/wordmark-on-green.png
sed 's/currentColor/#fff/' $brand/logo/lizzy.svg | rsvg-convert -w 1000 -o $brand/logo/lizzy-white.png
oxipng -q -o 4 --strip safe $brand/logo/lizzy-white.png
git status --short
