#!/usr/bin/env bash
# Retake every product image: the landing page, the README, the link preview
# and the release images.
#
#   LIFIC_BIN=target/debug/lific e2e/shots/all.sh
#
# Build web/dist and the server first. Needs magick, pngquant, ffmpeg, and
# node_modules in e2e/ and promo/. Look at each image before committing it.
#
# crates.io shows older versions with images from the default branch. That's
# why LificHero.png and docs/assets/readme-{activity,board,cards,cards-mobile,
# logo-dark,logo-light} have to stay, though the README no longer uses them.
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$PWD
export LIFIC_BIN=$(realpath "${LIFIC_BIN:-target/debug/lific}")
unset OUT

(cd e2e && bun shots/landing.ts && bun shots/release.ts)

browser=${PLAYWRIGHT_EXECUTABLE_PATH:-$(cd e2e && bun -e 'import { chromium } from "playwright"; console.log(chromium.executablePath())')}
remotion() { (cd promo && bunx remotion "$@" --chrome-mode=chrome-for-testing --browser-executable="$browser"); }
still() { remotion still "$@"; }
# Flat color and type: a palette keeps every edge at an eighth of the size.
picture() { # composition, file, options
  local file=$root/$2
  still "$1" "$file" "${@:3}"
  pngquant --force --speed 1 --quality 90-100 --output "$file" "$file"
}
tmp=$(mktemp -d)
brand=docs/assets/brand

# The README's, wide and for phones.
for part in Hero Milestone; do
  picture Readme$part docs/assets/readme-${part,,}.png
  picture Readme${part}Phone docs/assets/readme-${part,,}-phone.png
done

# What a link shows: lific.dev, GitHub (uploaded in the repository's settings)
# and anywhere that wants 16:9.
picture LinkPreview site/public/og.png --scale=2
picture LinkPreview $brand/social-preview.png --width=1280 --height=640
picture LinkPreview LificHero.png --width=1920 --height=1080

# The 4.0 release: the changelog's banner, the Discord gallery and the loop,
# as a video and as a GIF for places that only play those by themselves.
picture Banner4 $brand/4.0/banner.png
picture Banner4 $brand/4.0/banner-dark.png --props='{"dark":true}'
picture Emblem4 $brand/4.0/emblem.png
for card in Milestones Agents Insights Dock; do picture ${card}4 $brand/4.0/${card,,}.png; done
# JPEG frames, Remotion's default, would darken the green.
remotion render Loop4 "$root/$brand/4.0/loop.mp4" --image-format=png --codec=h264 --crf=14 --pixel-format=yuv420p --color-space=bt709 --muted
ffmpeg -v error -y -i $brand/4.0/loop.mp4 -vf "fps=30,scale=960:-1:flags=lanczos:in_color_matrix=bt709:in_range=tv,format=rgb24,split[a][b];[a]palettegen=max_colors=96:stats_mode=full[p];[b][p]paletteuse=dither=bayer:bayer_scale=5:diff_mode=rectangle" $brand/4.0/loop.gif

# The two terminal windows are drawn, not captured.
still AgentsStill "$tmp/agents.png" --frame=150 --props='{"freeze":true}'
magick "$tmp/agents.png" -crop 1400x270+36+30 +repage -quality 90 site/public/agents-session.webp
still EveryoneSplit "$tmp/everyone.png" --frame=130 --props='{"freeze":true}'
magick "$tmp/everyone.png" -crop 703x502+36+30 +repage -quality 90 site/public/everyone-agent.webp
rm -r "$tmp"
git status --short
