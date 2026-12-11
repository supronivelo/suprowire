# SuproWire website

This directory contains the static site for www.suprowire.dev. It runs independently
of the Rust server, its device pairing page and the private mailbox Worker. Open
`index.html` directly or serve just this directory from the repository root.

```sh
python3 -m http.server 4317 --directory web --bind 127.0.0.1
```

Open [Czech](http://127.0.0.1:4317/?lang=cs) or
[English](http://127.0.0.1:4317/?lang=en). Without an override, Czech browsers
see Czech and other browsers see English. No build or external runtime is needed.

## Deployment

The [website workflow](../.github/workflows/website.yml) publishes
[www.suprowire.dev](https://www.suprowire.dev/) through GitHub Pages on every push to
`main` and after the Release workflow succeeds. To republish the current site,
run the website workflow manually on `main`.
The workflow copies only the entry page, stylesheet, script and assets. It
updates the version badge in the published copy from the latest GitHub release.

The `github-pages` environment accepts deployments from `main`. Keep the Pages
custom domain empty so [the origin](https://supronivelo.github.io/suprowire/)
serves the files directly. Setting a custom domain there would cause a redirect
back to the public site. The workflow only uses GitHub's built-in credentials.

## Public domains

The separate Cloudflare Worker [suprowire-website](edge.mjs) handles HTTPS
for both public hostnames. It redirects the apex and plain HTTP to
`https://www.suprowire.dev` with a single 301, preserving the path and query.
It fetches public files from GitHub Pages over HTTPS. The browser handles
`?lang=cs` and `?lang=en` locally. Cloudflare manages both DNS records and
certificates through the [custom domains](wrangler.toml).

Site content updates automatically through the website workflow, which also
checks the public URL and redirects. For changes to the routing code itself,
run `wrangler deploy --config web/wrangler.toml` from the repository root
with the website's Cloudflare account selected. The Worker has no bindings
to the private instance.

## Preview checks

- Try the three sample conversations, pause, skip a step and replay.
  The walkthrough uses fictional agents and sends no messages.
- Try both setup modes. Only the local Docker mode suggests starting a server.
  Server addresses stay in the page, and the browser never contacts them.
  An address containing credentials, a path or a query must block copying.
- Check keyboard navigation, the phone menu and FAQ in both languages.
- When updating the local preview version in `index.html`, compare both setup prompts in
  `site.js` with [the first connection guide](../docs/start.md).

## Assets

- The project mark comes from [docs/images](../docs/images/suprowire.svg).
  The illustration was generated for this site and encoded as WebP.
- [Geist and Geist Mono](https://vercel.com/font) are served locally from
  Fontsource. The OFL licenses are in `assets/fonts/`.
- [Codex](https://lobehub.com/icons/codex) and
  [Claude](https://lobehub.com/icons/claude) icons come from Lobe Icons
  1.107.0 under the [MIT license](assets/marks/lobe-icons-LICENSE.txt).
- GitHub, MCP, Rust, Docker and Cloudflare marks come from
  [Simple Icons](https://simpleicons.org/) 16.40.0 (CC0).
  Trademarks belong to their respective owners.
