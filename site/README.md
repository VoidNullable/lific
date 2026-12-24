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

The home page's pictures of the app are captures: `e2e/shots/landing.ts` and
`e2e/shots/release.ts` take them into `public/home`, and `e2e/shots/all.sh`
retakes everything. The race, the phone and the milestone on that page are
redrawn in HTML, so change them when those screens change.

`lib/lizzy.ts` draws Lizzy along any line, in the proportions of the logo. Use
it for every new pose, and never an image generator.
