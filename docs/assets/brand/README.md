# Lific's logo and pictures

Everything here is ready to upload or paste. Use the PNG if a site doesn't take SVG.

## Logo

| | File | Use it for |
| --- | --- | --- |
| <img src="avatar.png" width="72" alt=""> | [avatar.png](avatar.png) | Avatars and server icons. The corners are square because the site rounds or crops them. |
| <img src="logo/icon.png" width="72" alt=""> | [icon.png](logo/icon.png) · [svg](logo/icon.svg) | The app icon, with its own round corners. |
| <picture><source media="(prefers-color-scheme: dark)" srcset="logo/logo-on-dark.png"><img src="logo/logo-on-light.png" width="190" alt=""></picture> | On light: [png](logo/logo-on-light.png) · [svg](logo/logo-on-light.svg)<br>On dark: [png](logo/logo-on-dark.png) · [svg](logo/logo-on-dark.svg) | The name beside the icon. The background is see-through. |
| <picture><source media="(prefers-color-scheme: dark)" srcset="logo/lizzy-white.png"><img src="logo/lizzy.svg" width="54" alt=""></picture> | [lizzy-white.png](logo/lizzy-white.png) · [svg](logo/lizzy.svg) | Lizzy without the tile. The PNG is white, for dark or green backgrounds. |

[Lizzy asleep](logo/lizzy-sleeping.png) ([svg](logo/lizzy-sleeping.svg)) is the one from the app's empty lists.

## Lific 4

![Lific 4 in the moonlit meadow](4.0/night.png)

For the 4.0 announcement use the [night loop](4.0/night.gif) ([video](4.0/night.mp4)) followed by [milestones](4.0/milestones.png), [MCP tool definitions](4.0/tools.png), [Insights](4.0/insights.png) and [the dock](4.0/dock.png). The [still](4.0/night.png) goes at the top of the release notes.

### Other sizes and colors

<img src="4.0/loop.gif" width="480" alt="Lizzy slithers in beside the word Lific and ties herself into a 4">

- Banner: [green](4.0/banner.png), [dark](4.0/banner-dark.png), 1600 x 900
- The loop above: [video](4.0/loop.mp4), or [GIF](4.0/loop.gif) where videos don't play by themselves
- The name with the 4, see-through: [for dark backgrounds](4.0/wordmark-on-dark.png) ([svg](4.0/wordmark-on-dark.svg)), [for green ones](4.0/wordmark-on-green.png) ([svg](4.0/wordmark-on-green.svg))
- [The 4 alone](4.0/emblem.png), square

<img src="4.0/milestones.png" width="400" alt="Milestones stay open until their checks pass"> <img src="4.0/agents.png" width="400" alt="Agents can't skip a failed check"> <img src="4.0/insights.png" width="400" alt="See what moved and what's stuck"> <img src="4.0/dock.png" width="400" alt="Pinned projects follow you to your phone">

## Link previews

[social-preview.png](social-preview.png) goes in the repository's settings on GitHub. lific.dev has its own at [site/public/og.png](../../../site/public/og.png).

## Colors

| Color | Value |
| --- | --- |
| Green | `#57FA56`, into `#4CD748` at the bottom right |
| Ink, on green | `#0C2415` |
| Night | `#0D1110` |
| Indigo | `#9287D7` |
| Sage, with a green Lizzy | `#E4EEE8` |

## A new pose

[site/lib/lizzy.ts](../../../site/lib/lizzy.ts) draws Lizzy along any line, with the logo's own head and width. The home page uses it for every snake on it. Don't let an image generator draw her.

## Changing them

The SVGs are the source. After you change one, run [render.sh](render.sh): it redraws the icons of the app and the site and the PNGs here. [e2e/shots/all.sh](../../../e2e/shots/all.sh) retakes the screenshots and redraws everything else from [promo/src/brand](../../../promo/src/brand).
