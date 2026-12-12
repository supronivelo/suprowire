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

The [website workflow](../.github/workflows/website.yml) deploys
[www.suprowire.dev](https://www.suprowire.dev/) to the Cloudflare Pages
Direct Upload project `suprowire`. It runs on every push to `main` and after
a successful Release workflow. To republish, run it manually on `main`.
The workflow stages only `index.html`, `404.html`, the stylesheet, the script
and assets. It adds a content hash to the stylesheet, script and social
preview URLs, links to the latest published GitHub release and checks the
deployed files and redirects.

The GitHub environment `suprowire-website` only allows the `main` branch.
It holds the variable `CLOUDFLARE_ACCOUNT_ID` and the encrypted secret
`CLOUDFLARE_API_TOKEN`. To rotate the token, create a replacement with
only `Pages Write` on the Supro Nivelo account, update the environment secret,
verify a manual run and revoke the previous token. This permission covers
all Pages projects on that account. The private mailbox has its own environment.

## Public domains

Cloudflare manages HTTPS and the following settings independently of the workflow.

- `www.suprowire.dev` is a Pages custom domain with a proxied CNAME to
  `suprowire.pages.dev`.
- `suprowire.dev` uses a proxied AAAA record pointing to `100::` for redirects only.
- The Single Redirect rule **SuproWire — canonical HTTPS www** matches
  `(http.host eq "suprowire.dev") or (http.host eq "www.suprowire.dev" and not ssl)`.
  It sends a 301 to `concat("https://www.suprowire.dev", http.request.uri.path)`
  with **Preserve query string** enabled. This keeps links such as `/?lang=cs`
  working and leaves `sn.suprowire.dev` untouched.

## Web Analytics

The homepage loads the Cloudflare Web Analytics beacon only on
`https://www.suprowire.dev`. The token in `site.js` is the public site
identifier from the Cloudflare snippet. Keep automatic injection off to
avoid double counting. Select `www.suprowire.dev` in the Supro Nivelo
account under Web Analytics to view visits, page views and performance.

## Preview checks

- Watch the four opening exchanges in both languages. In the second one
  Claude Code sleeps, the envelope waits on the server, then delivery
  resumes when Claude Code comes online. Check that the lights follow both
  cables into their sockets. Pause and resume, then scroll away and back.
  With reduced motion or JavaScript disabled, the server and the first
  exchange should remain visible without animation.
- Check that the homepage loads a single beacon on `www.suprowire.dev`
  and none on localhost or Pages preview domains.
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
  The inline SVG adds facial expressions and connects the two computers
  to the [server](assets/server.svg). The cables and moving lights share
  the same path in the illustration's 1536 × 1024 coordinate system.
- The [link preview](assets/suprowire-share.jpg) is a 1200 × 630 JPEG of
  the wordmark, both computers and the server. Both READMEs and the
  Open Graph and X card tags use this file. When replacing it, also
  upload the JPEG under **Settings → General → Social preview** on GitHub.
- [Geist and Geist Mono](https://vercel.com/font) are served locally from
  Fontsource. The OFL licenses are in `assets/fonts/`.
- [Codex](https://lobehub.com/icons/codex) and
  [Claude](https://lobehub.com/icons/claude) icons come from Lobe Icons
  1.107.0 under the [MIT license](assets/marks/lobe-icons-LICENSE.txt).
- GitHub, MCP, Rust, Docker and Cloudflare marks come from
  [Simple Icons](https://simpleicons.org/) 16.40.0 (CC0).
  Trademarks belong to their respective owners.
