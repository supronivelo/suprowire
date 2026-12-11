# SuproWire website

This directory is a static site for www.suprowire.dev. It runs independently of the
Rust server, its device pairing page and the Cloudflare Worker. Open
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

The `github-pages` environment accepts deployments from `main`. GitHub Pages
uses `www.suprowire.dev` as its custom domain and redirects `suprowire.dev`
to it over HTTPS. In Cloudflare, keep the DNS-only `www` CNAME pointing to
`supronivelo.github.io` and the apex A and AAAA records pointing to GitHub
Pages. The website workflow uses GitHub's built-in credentials and runs
independently of the private Worker deployment.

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
