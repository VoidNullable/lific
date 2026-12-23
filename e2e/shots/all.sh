#!/usr/bin/env bash
# Retake every product image: the landing page, the README and the link preview.
#
#   LIFIC_BIN=target/debug/lific e2e/shots/all.sh
#
# Build web/dist and the server first. Needs magick, pngquant, oxipng, and
# node_modules in e2e/ and promo/. Look at each image before committing it.
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$PWD
export LIFIC_BIN=$(realpath "${LIFIC_BIN:-target/debug/lific}")
unset OUT

(cd e2e && bun shots/landing.ts)
pngquant --force --quality 85-98 --output promo/public/board.png promo/public/board.png

browser=${PLAYWRIGHT_EXECUTABLE_PATH:-$(cd e2e && bun -e 'import { chromium } from "playwright"; console.log(chromium.executablePath())')}
(cd promo && bunx remotion still Hero "$root/LificHero.png" --chrome-mode=chrome-for-testing --browser-executable="$browser")
oxipng -q -o 3 --strip safe LificHero.png
cp LificHero.png site/public/og.png
git status --short
