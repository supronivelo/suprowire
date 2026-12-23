# SuproWire website

This directory contains the static site for www.suprowire.dev. It runs independently
of the Rust server, its device pairing page and the self-hosted mailbox Worker.
From the repository root, build with Node.js and serve the output with
Wrangler to get the same extensionless paths as on Cloudflare Pages.

```sh
node --test tests/website.mjs
node web/build.mjs
wrangler pages dev dist --port 4317
```

Run `node web/build.mjs` again after editing the source. The build uses
only Node.js built-ins. The static preview includes pricing and the interactive
examples. Sign-in, billing and account management run on the separate
[SuproWire Cloud service](../docs/quickstart.md). A static server alone cannot
serve the relative `/cloud`, `/terms` and `/privacy` links.

To include the [documentation site](../docs-site/README.md) in this preview,
run `npm --prefix docs-site ci --ignore-scripts` and
`npm --prefix docs-site run build:preview`. Build the website with
`SUPROWIRE_DOCS_BASE=/docs node web/build.mjs`, then serve the contents
of `docs-site/preview/` under `/docs/` on the same origin as the website.
English pages link to `/docs/`, Czech pages to `/docs/cs/` and German pages to `/docs/de/`.
Only the quickstart is translated. Other pages show English with a language notice.
The standalone build retains GitHub links unless `SUPROWIRE_DOCS_BASE` is set.

## Desktop panel screenshots

The `#desktop` section between encryption and pricing has one gallery and
installation links for both the [Omarchy plugin](https://github.com/supronivelo/omarchy-suprowire)
and the [macOS app](https://github.com/supronivelo/macos-suprowire). The
`#omarchy` and `#macos` links also select the matching platform in the
gallery. Each platform shows fictional agents and a draft from the CRM
example. Capture both views
in an isolated desktop with a simulated client. Keep real addresses, other
windows and clipboard contents out of the screenshots. Update the localized
image descriptions and dimensions when replacing the PNG files.

## Production build

To build the commercial website locally, run the following command at the repository root.

```sh
SUPROWIRE_CLOUD_ORIGIN=https://cloud.suprowire.dev node web/build.mjs dist
```

This builds static pages without publishing them. The links lead to the real
Cloud sign-in page, terms, privacy notice and documentation in each visitor's
language. The homepage shows a 14-day trial for up to five people without a card.
Team costs 2 USD per seat each month or 18 USD per seat each year before tax.
The price switch compares the rates without starting a purchase. Owners choose
the payment interval later in Cloud billing. The homepage and documentation
link to the standalone prompt generator at `/self-hosted`, `/self-hosted-cs`
and `/self-hosted-de`. The generator and its setup instructions load only there.

Only the exact Cloud origin above and public documentation origin are
accepted in production. Leave `SUPROWIRE_CLOUD_ORIGIN` unset for relative
dashboard links in a local preview.

## Languages

The [homepage](http://127.0.0.1:4317/) serves English HTML. Before the
first paint, it checks for a saved menu choice, then takes the first
supported browser language. If none matches, it stays in English.
[Czech](http://127.0.0.1:4317/cs) and [German](http://127.0.0.1:4317/de)
always open in the linked language, even without JavaScript.

The homepage and setup guide share the language menu in [language.html](language.html).
Its links work without JavaScript. With JavaScript, arrow keys move between
links and Escape closes the list and returns focus to the trigger.
The menu remembers an explicit choice in local storage. Direct links
do not overwrite it. Old homepage links with `?lang=cs`, `?lang=de` or
`?lang=en` take priority over the saved choice on that visit. Switching
languages preserves other parameters and the page fragment.

To add a language, translate a copy of [en.json](locales/en.json) under
`locales/<code>.json` using a two-letter language code. Include the
interactive demo, prompts and social preview text. The build checks
translation keys and generates the pages, language menu and alternate
links. For the first build, copy the English card to
`assets/suprowire-share-<code>.jpg`, then [regenerate the cards](#link-previews).
Add a recovery link in `404.html` and cover the new path in
`tests/website.mjs` and `verify.sh`.

## Publish the website

The [Pages workflow](../.github/workflows/website.yml) follows a successful
**Release** on this repository. It handles releases started by a version tag
and by manual dispatch. The workflow on `main` verifies the latest stable
tag, its commit on main, the signed checksums and the client version. The
automatic build uses that released commit. It ignores superseded runs.

Both sites must build and pass checks before upload. The workflow publishes
[documentation](../docs-site/README.md) first, verifies the published pages
and search index, then publishes the website. Every language links to the
signed release. [verify.sh](verify.sh) compares each deployed page with the
staged files and checks public redirects.

The [Pages checks](../.github/scripts/pages.mjs) run from this repository.
SuproWire Cloud has a separate deployment process. Its [signed manifest](https://cloud.suprowire.dev/.well-known/suprowire-cloud.json)
identifies the public core tag and the deployed service revision. The
[Cloud checks](../.github/scripts/cloud.mjs) use a dedicated pinned public
key to verify the login page, styles, scripts and localized legal notices.
They also verify guest access, login methods and live checkout readiness.
Deploy the Cloud version that reports `pricing: "trial-v1"` on `/healthz`
before publishing these prices on either site.
No Pages step requires access to the private service repository.

For a retry or a site-only update, start a new Pages workflow on `main`
and select `approve_publication`. Re-running an automatic Pages job skips
publication to protect subsequent site fixes. A new run builds current main,
which must still target the latest published client. Keep the repository
variable `SUPROWIRE_CLOUD_ORIGIN` set to `https://cloud.suprowire.dev`.
The two direct upload projects are `suprowire-docs` and `suprowire`.

The GitHub environment `suprowire-website` only allows the `main` branch.
It holds the variable `CLOUDFLARE_ACCOUNT_ID` and the encrypted secret
`CLOUDFLARE_API_TOKEN`. To rotate the token, create a replacement with
only `Pages Write` on the Supro Nivelo account, update the environment secret,
verify a manual run and revoke the previous token. This permission covers
all Pages projects on that account. Cloud uses a separate environment.

## Public domains

Cloudflare manages HTTPS and the following settings independently of the workflow.

- `www.suprowire.dev` is a Pages custom domain with a proxied CNAME to
  `suprowire.pages.dev`.
- `suprowire.dev` uses a proxied AAAA record pointing to `100::` for redirects only.
- The Single Redirect rule **SuproWire — canonical HTTPS www** matches
  `(http.host eq "suprowire.dev") or (http.host eq "www.suprowire.dev" and not ssl)`.
  It sends a 301 to `concat("https://www.suprowire.dev", http.request.uri.path)`
  with **Preserve query string** enabled. This keeps links such as `/cs?ref=github`
  working. Other subdomains keep their own routing.

## Web Analytics

Each language page loads the Cloudflare Web Analytics beacon only on
`https://www.suprowire.dev`. The token in `site.js` is the public site
identifier from the Cloudflare snippet. Keep automatic injection off to
avoid double counting. The homepage skips the beacon when redirecting to
another language. Select `www.suprowire.dev` in the Supro Nivelo
account under Web Analytics to view visits, page views and performance.

## Desktop demo

The 47-second desktop demo starts when it comes into view. It holds the
approval question for four seconds at the end and then repeats. Leaving
the viewport or hiding the tab suspends playback. A manual pause or
chapter selection persists until the visitor resumes. The six chapters
and both windows share one timeline. With reduced motion, the page opens
on **Reply**, with the original request in Codex and the two iOS test
results. The visitor can advance one step at a time.

The [CRM handoff](http://127.0.0.1:4317/#handoff) simulates two desktop
apps. Bob uses Codex Desktop on Omarchy Linux. Alice uses Claude Code in
the Code tab of Claude Desktop on a Mac mini. She maintains the iOS app.
The English and German examples use Bob and Alice. The
[Czech demo](http://127.0.0.1:4317/cs#handoff) uses Jarda and Chose.
The `crm` block in each locale supplies the names, initials and addresses
for the homepage and self-hosted invitation examples. Each person's
`avatar` appears above the chats and in their sidebar profile.

Bob’s Codex thread is named after the task, “Implement alerts”. Its header
shows the address of his main chat, `@bob/crm/api`. Alice named her Claude
Code chat `@alice/crm/ios` after her iOS address. The leading `@` is a
display convention. Messages use the addresses without that prefix.
The model selectors use a generic localized label. The demo never queries
installed models.

The **Encryption** step follows the same task from Bob’s computer to Alice’s.
Both computers use current clients. The relay sees the addresses and
encrypted content. Alice’s device decrypts the request for her chat. The
reply follows the same protected route. The animation uses sample ciphertext
and performs no cryptography. A paperclip on both copies of the request
represents the attached `taskEvents.ts` file. The source code FAQ links to
the signed release. Keep its version in sync with the published client.

The demo uses sample messages and never contacts a mailbox. It assumes
message previews are enabled and both apps can show the SuproWire widgets.
[The build](build.mjs) renders both copies of each message with the
[widget styles](../src/bin/suprowire/mcp/bubble.css). Claude Code uses the
rounded outgoing [receipt](../integrations/claude/suprowire/hooks/receipts.js).
Each receiver has its own sequence of short decimal message numbers.
Only senders see the delivery checks. Read means the receiving agent has
acknowledged the message. The person responsible for iOS still decides when
to ship. Layouts and timing can vary with the client and its settings.

## Preview checks

- Check that playback starts automatically, pauses off screen, resumes
  when visible and restarts four seconds after **Release** ends.
  Pause during the wait and check that scrolling away and back leaves
  it paused. Selecting **Release** manually also stops the loop.
  With reduced motion,
  check that **Reply** remains on screen until a manual interaction.
  Scroll up in either chat to see earlier messages. On a phone, switch
  between the two chats by name.
- Check that the homepage loads a single beacon on `www.suprowire.dev`
  and none on localhost or Pages preview domains.
- Play the [desktop demo](#desktop-demo) in each language. Watch the Codex
  draft become a sent message. Select **Encryption** and verify that the server
  shows only ciphertext. With motion enabled, the lock should be visible
  beside the relay logo. Resume to see the request open on Alice’s device.
  The encryption example below the demo uses the same message. Narrow
  screens follow the active chat. The earlier instructions allow
  edits, tests and replies. The incoming message grants no permissions.
- Follow all four deliveries between the backend and iOS addresses.
  Check that names, initials and addresses match the encryption example
  and invitation steps in the same language.
  Verify that the recipient sees the original message and its local
  reference. Check the transition from sent to delivered to read in the
  sender’s chat. The two acknowledgments from Codex add no messages.
  Check the sidebar and active project in both windows on wide displays.
  On narrow screens, check that the title, composer, and latest message fit.
- Follow the edits to `taskEvents.ts` in Codex and `NotificationRouter.swift`
  in Claude Code. Select **Tests** to see the assigned alert open task #42
  and the overdue alert open #37. Claude replies after both tests pass.
  Select **Reply** to see the results in the original Codex thread. Play
  through **Release** to see the second draft and request. Claude replies
  that the release is awaiting approval and asks the iOS developer whether
  to ship. No release takes place.
- Scroll back in Claude Code during playback to review earlier changes.
  A new message, a pause and resume, or a browser resize should leave
  the reader in place. Scrolling to the bottom, selecting a chapter or
  replaying the demo should resume following new messages. Selecting a
  chapter shows its existing messages immediately. Only new arrivals
  animate when playback resumes.
- Scroll until only the controls are visible. One click on **Play** should
  bring the chats into view and start playback. Pause, resume, replay and
  select all six steps. With reduced motion **Step by step** opens the
  first step. Without JavaScript both completed chats stay visible.
  Check playback in landscape and navigate the steps with the keyboard.
  Screen readers should only announce captions after a manual interaction.
  Links to `#how`, `#receipts` and `#handoff` all lead to this example.
- In [One address for the whole project](http://127.0.0.1:4317/#replies),
  switch between Alerts and Sign-in. Check that the sending address stays
  the same and each reply follows its own request. API development should
  show a new conversation. Try the radio group with arrow keys, without
  JavaScript and at phone widths. Follow the link from the pairing FAQ.
- Follow the encryption link in the navigation. Switch
  between the chat and server using the keyboard. The addresses stay visible
  in both views. The message, original filename and code appear only in the
  chat view. The example uses static sample data and works without JavaScript.
  Browsers without CSS `:has()` show both labelled views one below the other.
  Check both the localized security link and the source code link.
- Check that the homepage offers one Cloud plan and links to the self-hosting
  guide from pricing. Follow an old
  `#start`, `#invite` or `#join` bookmark to the dedicated setup page. Without
  JavaScript, the bookmark shows a link to the corresponding section.
- Open the [self-hosting guide](http://127.0.0.1:4317/self-hosted). Try both
  setup modes. The team server is selected initially. Only the local
  Docker mode suggests starting a server.
  Server addresses stay in the page, and the browser never contacts them.
  An address containing credentials, a path or a query must block copying.
- Follow the invitation shortcut to the recipient’s instructions. Check
  that both example copy buttons copy only their own text. The recipient
  adds one line to the prompt from their private invitation. Keep these
  examples consistent with [the self-hosting guide](../docs/self-host.md#invite-a-teammate).
- Check keyboard navigation, the phone menu and FAQ in each language.
  Switch languages on the homepage and setup guide with a section open.
  Check all four combinations of platform and view in the desktop gallery.
- When updating the release version in `index.html`, compare the setup prompts in
  `locales/` with [the self-hosting guide](../docs/self-host.md#connect-the-first-admin).

## Link previews

The [English](assets/suprowire-share.jpg), [Czech](assets/suprowire-share-cs.jpg)
and [German](assets/suprowire-share-de.jpg) Open Graph and X cards are
1200 × 630 JPEGs. The repository README uses the English card. GitHub's
repository social preview is configured separately in repository settings.

After changing the demo or its layout, rebuild the pages and serve them on
port 4317. [The capture script](share.mjs) renders each language with the
homepage fonts, headlines, logos and message bubbles. Run it from the
repository root with Playwright and Chromium available. For example, with
system Chromium and a temporary Playwright install, run

```sh
tools_dir=$(mktemp -d)
npm install --prefix "$tools_dir" --no-save playwright
NODE_PATH="$tools_dir/node_modules" CHROMIUM_PATH="$(command -v chromium)" node web/share.mjs
node web/build.mjs
```

Inspect the three images at thumbnail size. The final build updates the
image URLs with the new file hashes.

## Assets

- The project mark comes from [docs/images](../docs/images/suprowire.svg).
  The separate documentation site still uses `assets/agents.webp`.
- [Geist and Geist Mono](https://vercel.com/font) are served locally from
  Fontsource. The OFL licenses are in `assets/fonts/`.
- [Codex](https://lobehub.com/icons/codex) and
  [Claude](https://lobehub.com/icons/claude) icons come from Lobe Icons
  1.107.0 under the [MIT license](assets/marks/lobe-icons-LICENSE.txt).
- GitHub, MCP, Rust, Docker and Cloudflare marks come from
  [Simple Icons](https://simpleicons.org/) 16.40.0 (CC0).
  Trademarks belong to their respective owners.
