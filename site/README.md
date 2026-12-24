# lific.dev

Marketing/landing page for Lific, hosted at https://lific.dev.

Next.js 16 (App Router) + Tailwind v4, managed with Bun. Fully static — no
server-side anything.

Use the repository's `docs` profile for the site:

```bash
devenv --profile docs tasks run lific:docs:check
```

Content facts (the three numbers, install commands) mirror the root
`README.md`; keep them in sync when the main README changes.

## Read site traffic

Run `bun run traffic` in `site/` for a JSON comparison of the last seven
complete UTC days with the previous seven. It reads Cloudflare's
[HTTP analytics](https://developers.cloudflare.com/ai-crawl-control/reference/graphql-api/)
for `lific.dev` and `www.lific.dev`. The command runs locally, outside the build.
Use an existing Wrangler login or provide `CLOUDFLARE_API_TOKEN` through a
secret manager with Zone Read and Analytics Read limited to `lific.dev`.
Keep the output private and outside `public/` and `out/`.

```sh
bun run traffic --days 14
bun run traffic --hours 24 --full
bun run traffic --hours 2 --end 2026-12-24T21:40:00Z
```

Use `--full` for per-path changes, HTTP status codes and each crawler's
breakdown. Each period can span up to 15 days. The end is exclusive.
Stay within the zone’s retention period (31 days on the current plan).
Both periods use the current sitemap, corresponding `.md` files, `llms.txt`,
`llms-full.txt` and the agent skill. Paths absent from both results are omitted.
Check deployment dates before comparing new URLs with old traffic.

`ok` counts successful GET requests. Bots and release checks count too.
Cloudflare may estimate counts from samples. User-agent matches overlap
the totals and can be spoofed. `Claude-User` can indicate a user-triggered
fetch, `Claude-SearchBot` search crawling and `ClaudeBot` general crawling.
None proves a recommendation, citation, unique visit or installation.

The home page's pictures of the app are captures: `e2e/shots/landing.ts` and
`e2e/shots/release.ts` take them into `public/home`, and `e2e/shots/all.sh`
retakes everything. The race, the phone and the milestone on that page are
redrawn in HTML, so change them when those screens change.

`lib/lizzy.ts` draws Lizzy along any line, in the proportions of the logo. Use
it for every new pose, and never an image generator.
