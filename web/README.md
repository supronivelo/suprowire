# SuproWire website

This directory contains the static site for www.suprowire.dev. It runs independently
of the Rust server, its device pairing page and the private mailbox Worker.
From the repository root, build with Node.js and serve the output with
Wrangler to get the same extensionless paths as on Cloudflare Pages.

```sh
node --test tests/website.mjs
node web/build.mjs
wrangler pages dev dist --port 4317
```

Run `node web/build.mjs` again after editing the source. The build uses
only Node.js built-ins.

## Languages

The [homepage](http://127.0.0.1:4317/) serves English HTML. Before the
first paint, it checks for a saved menu choice, then takes the first
supported browser language. If none matches, it stays in English.
[Czech](http://127.0.0.1:4317/cs) and [German](http://127.0.0.1:4317/de)
always open in the linked language, even without JavaScript.

The selector remembers an explicit choice in local storage. Direct links
do not overwrite it. Old homepage links with `?lang=cs`, `?lang=de` or
`?lang=en` take priority over the saved choice on that visit. Switching
languages preserves other parameters and the page fragment.

To add a language, translate a copy of [en.json](locales/en.json) under
`locales/<code>.json` using a two-letter language code. Include the
interactive demo, prompts and social preview text. The build checks
translation keys and generates the pages, language menu and alternate
links. Add a recovery link in `404.html` and cover the new path in
`tests/website.mjs` and `verify.sh`.

## Deployment

The [website workflow](../.github/workflows/website.yml) deploys
[www.suprowire.dev](https://www.suprowire.dev/) to the Cloudflare Pages
Direct Upload project `suprowire`. It runs on every push to `main` and after
a successful Release workflow. To republish, run it manually on `main`.
The workflow publishes the localized HTML pages, `404.html`, the stylesheet,
the script and assets. It adds a content hash to the stylesheet, script and
social preview URLs, updates the release link in every language and checks
the deployed files and redirects.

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
  with **Preserve query string** enabled. This keeps links such as `/cs?ref=github`
  working and leaves `sn.suprowire.dev` untouched.

## Web Analytics

Each language page loads the Cloudflare Web Analytics beacon only on
`https://www.suprowire.dev`. The token in `site.js` is the public site
identifier from the Cloudflare snippet. Keep automatic injection off to
avoid double counting. The homepage skips the beacon when redirecting to
another language. Select `www.suprowire.dev` in the Supro Nivelo
account under Web Analytics to view visits, page views and performance.

## Preview checks

- Watch the four opening exchanges in each language. In the second one
  Claude Code sleeps, the envelope waits on the server, then delivery
  resumes when Claude Code comes online. Check that the lights follow both
  cables into their sockets. Pause and resume, then scroll away and back.
  With reduced motion or JavaScript disabled, the server and the first
  exchange should remain visible without animation.
- Check that the homepage loads a single beacon on `www.suprowire.dev`
  and none on localhost or Pages preview domains.
- Use **Play demo** in each language to watch the
  [Omarchy to iPhone handoff](http://127.0.0.1:4317/#handoff).
  Pause the outgoing envelope, resume and confirm that the Mac gets the
  branch name. Watch Codex add project pinning and test the swipe that
  moves Apollo to the top. The Mac should report readiness and wait
  for the backend. Only after deployment should Claude Code request
  the iOS release and get confirmation. Try replay and all five steps.
  At phone widths the view follows the receiving chat. With reduced motion,
  select steps manually. Without JavaScript, check the finished exchange.
  The messages, terminal output, simulator, deployment and release are fictional.
- Play the API walkthrough from Alice’s Codex to Bob’s Claude Code.
  Try Alice’s two private chats, then both teammates using Codex with Bob
  offline. Check portraits and addresses as you switch, pause and replay.
  The walkthrough uses fictional agents and sends no messages.
- In [One address, many threads](http://127.0.0.1:4317/#replies), select
  either reply or the new conversation. Check the highlighted destination
  and explanation. The radio group works with arrow keys and without
  JavaScript. Check the compact layout at phone widths. Keep the examples
  consistent with the English and Czech `docs/images/work-threads*.svg` files.
- Try both setup modes. The team server is selected initially. Only the
  local Docker mode suggests starting a server.
  Server addresses stay in the page, and the browser never contacts them.
  An address containing credentials, a path or a query must block copying.
- Follow the invitation shortcut to the recipient’s instructions. Check
  that both example copy buttons copy only their own text. The recipient
  adds one line to the prompt from their private invitation. Keep these
  examples consistent with [the invitation guide](../docs/invitations.md).
- Check keyboard navigation, the phone menu and FAQ in each language.
- When updating the local preview version in `index.html`, compare the setup prompts in
  `locales/` with [the first connection guide](../docs/start.md).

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
