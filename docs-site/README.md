# SuproWire documentation

[Starlight](https://starlight.astro.build/) turns the repository's Markdown into static pages for `docs.suprowire.dev`. English lives at `/` and Czech at `/cs/`. The browser searches the generated [Pagefind](https://starlight.astro.build/guides/site-search/) index on demand. No running Node process, application database or hosted search service is needed to serve the build.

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

1. Add an English page to [navigation.mjs](navigation.mjs) with a route, source file and labels. For a translated file, set `translation`. Starlight shows an English fallback notice for missing translations.
2. The existing [Czech guide](../docs/cesky.md) is split by level-two headings. Assign new headings to a topic in [prepare.mjs](prepare.mjs). The build fails when a section is dropped or a new one has no destination.
3. Link to other articles using normal repository-relative Markdown paths and fragments. The importer resolves these for both builds, copies only the referenced SVG diagrams and leaves code samples alone. Internal app setup and provider notes stay outside the published selection.

## Website integration

The [website](../web/README.md) keeps its GitHub links by default. The emulator picks up `preview/` when it is present. For a standalone build, set `SUPROWIRE_DOCS_BASE=https://docs.suprowire.dev` when generating the website and configuring Cloud once the domain is live. Only `dist/` belongs on the documentation host. None of the commands above publishes a site or changes DNS.
