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
- `preview/` is a separate build with the `/docs/` prefix. Serve this directory under `/docs/` on the same origin as the [local website](../web/README.md) to check links between the two sites.
- `npm run dev` is useful when editing the layout. Search requires a build. After changing the source Markdown, run `node prepare.mjs` again or restart the dev server to import it.
- `npm test` checks `dist/` and, if present, `preview/` for missing pages, broken local links, anchors, assets, search indexes and accidental inclusion of internal preview guides.

## Authoring

Edit the original Markdown in the repository. The build regenerates `src/content/docs/` and `public/`. Keep hand-written content outside those directories.

1. List each page in [navigation.mjs](navigation.mjs) with its slug, English source path and three sidebar labels. Add the slug to the route list in [test/site.test.mjs](test/site.test.mjs).
2. Only pages marked `translated` have Czech and German sources in `translations/cs/` and `translations/de/`. Today that is the Cloud quickstart. A missing translation of such a page fails the build. Other pages show the English text with a language notice under `/cs/` and `/de/`.
3. Use relative Markdown links to repository files. A translation can link to an English-only page and gets its localized fallback route. [prepare.mjs](prepare.mjs) resolves links for both builds, sends other repository files to GitHub and includes only the referenced SVG diagrams. Keep local setup and provider notes out of the published selection.

## Publishing

The [Pages workflow](../.github/workflows/website.yml) builds this site
after each successful stable Release. It uploads only `dist/` to the
`suprowire-docs` production branch on Cloudflare Pages. The workflow verifies
all three language homepages, quickstarts, upgrade versions and search indexes at
`docs.suprowire.dev` before publishing the main website. For a retry, follow
the [manual publication instructions](../web/README.md#publish-the-website).

The [marketing website](../web/README.md) links to the localized documentation in production and falls back to GitHub in standalone local builds. Both sites build from this repository without a Cloud account.
