# SuproWire documentation

[Starlight](https://starlight.astro.build/) turns the repository's Markdown into static pages for [SuproWire Docs](https://docs.suprowire.dev/). English lives at `/`, Czech at [`/cs/`](https://docs.suprowire.dev/cs/) and German at [`/de/`](https://docs.suprowire.dev/de/). The language selector keeps the current article open. The browser searches the generated [Pagefind](https://starlight.astro.build/guides/site-search/) index for the selected language on demand.

## Build and check

From this directory, use Node.js 24 or 26 and npm.

```sh
npm ci --ignore-scripts
npm run build
npm run build:preview
npm test
```

- `dist/` is the standalone site. Run `npm run preview` to inspect it locally with search.
- `preview/` is a separate build with the `/docs/` prefix for the existing local website and Cloud emulator. Start or restart the [local app](../docs/cloud-local.md) after the first preview build. Check [English](http://127.0.0.1:8788/docs/) or [Czech](http://127.0.0.1:8788/docs/cs/). The emulator reads subsequent builds from disk.
- `npm run dev` is useful when editing the layout. Search requires a build. After changing the source Markdown, run `node prepare.mjs` again or restart the dev server to import it.
- `npm test` checks `dist/` and, if present, `preview/` for missing pages, broken local links, anchors, assets, search indexes and accidental inclusion of internal preview guides.

## Authoring

Edit the original Markdown in the repository. The build regenerates `src/content/docs/` and `public/`. Keep hand-written content outside those directories.

1. List each page in [navigation.mjs](navigation.mjs) with its slug, English source path and three sidebar labels. Add the slug to the route list in [test/site.test.mjs](test/site.test.mjs).
2. Keep the matching Markdown files in `translations/cs/` and `translations/de/` up to date. The [Czech overview](../docs/cesky.md) and [Czech Cloud guide](../docs/cloud.cs.md) also serve as GitHub guides and live under `docs/`. Missing translations fail the build.
3. Use relative Markdown links in articles. For example, `./agents.md` in a translation links to the agent guide in the same language. [prepare.mjs](prepare.mjs) resolves links for both builds, maps Czech overview anchors and includes only the referenced SVG diagrams. Keep local setup and provider notes out of the published selection.

## Publishing

The [Pages workflow](../.github/workflows/website.yml) builds this site
after each successful stable Release. It uploads only `dist/` to the
`suprowire-docs` production branch on Cloudflare Pages. The workflow verifies
all three language homepages, upgrade versions and search indexes at
`docs.suprowire.dev` before publishing the main website. For a retry, follow
the [manual publication instructions](../web/README.md#publish-the-website).

The Cloud Worker uses `SUPROWIRE_DOCS_BASE=https://docs.suprowire.dev/` with a trailing slash. The emulator uses `preview/` when present. The [marketing website](../web/README.md) links to the localized documentation in production and falls back to GitHub in standalone local builds.
