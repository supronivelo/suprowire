// Build static pages per language. No translation request is needed in the browser.
import { createHash } from 'node:crypto';
import { cpSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('.', import.meta.url));
const out = process.argv[2] || 'dist';
const read = file => readFileSync(join(root, file), 'utf8');
const site = 'https://www.suprowire.dev';
const home = lang => lang === 'en' ? '/' : '/' + lang;
const setup = lang => lang === 'en' ? '/self-hosted' : '/self-hosted-' + lang;
// Only an explicit production origin can produce a publishable build.
// The local emulator serves the dashboard and simulated billing on its own origin.
const cloudOrigin = process.env.SUPROWIRE_CLOUD_ORIGIN || '';
if (cloudOrigin && cloudOrigin !== 'https://cloud.suprowire.dev') {
  throw new Error('Unsupported SUPROWIRE_CLOUD_ORIGIN');
}
const publicDocs = 'https://docs.suprowire.dev';
const docsBase = (process.env.SUPROWIRE_DOCS_BASE || (cloudOrigin ? publicDocs : '')).replace(/\/$/, '');
const allowedDocs = cloudOrigin ? [publicDocs] : ['', '/docs', publicDocs];
if (!allowedDocs.includes(docsBase)) {
  throw new Error('Unsupported SUPROWIRE_DOCS_BASE');
}
function documentation(html, lang) {
  if (!docsBase) return html;
  // Only the quickstart is translated. Other pages show English under /cs/ and /de/.
  const base = docsBase + (lang === 'en' ? '/' : '/' + lang + '/');
  const links = {
    'README.md#documentation': '',
    'docs/quickstart.md': 'quickstart/',
    'docs/concepts.md': 'concepts/',
    'docs/self-host.md': 'self-host/',
    'docs/self-host.md#connect-the-first-admin': 'self-host/#connect-the-first-admin',
    'docs/self-host.md#invite-a-teammate': 'self-host/#invite-a-teammate',
    'SECURITY.md': 'security/',
    'SECURITY.md#end-to-end-encryption': 'security/#end-to-end-encryption',
    'SECURITY.md#agent-keys': 'security/#agent-keys',
  };
  for (const [source, target] of Object.entries(links)) {
    html = html.replaceAll(`href="https://github.com/supronivelo/suprowire/blob/main/${source}"`, `href="${base}${target}"`);
  }
  return html;
}
const escape = text => text.replaceAll('&', '&amp;').replaceAll('<', '&lt;')
  .replaceAll('>', '&gt;').replaceAll('"', '&quot;');

const languages = ['en', ...readdirSync(join(root, 'locales'))
  .filter(file => file !== 'en.json' && file.endsWith('.json')).sort().map(file => file.slice(0, -5))];
const translations = {};
for (const lang of languages) {
  if (!/^[a-z]{2}$/.test(lang)) throw new Error('Invalid locale name: ' + lang);
  translations[lang] = JSON.parse(read('locales/' + lang + '.json'));
}

// Check dynamic labels and every step of each demo as well as static text.
function check(text, source, key) {
  if (typeof source === 'string') {
    if (typeof text !== 'string' || !text.trim()) throw new Error('Missing translation: ' + key);
    return;
  }
  if (!text || typeof text !== 'object' || Array.isArray(text) !== Array.isArray(source)
      || Object.keys(text).length !== Object.keys(source).length) {
    throw new Error('Translation structure differs from English: ' + key);
  }
  for (const name of Object.keys(source)) check(text[name], source[name], key + '.' + name);
}

const shareFile = lang => 'assets/suprowire-share' + (lang === 'en' ? '' : '-' + lang) + '.jpg';
function assetUrl(file) {
  const hash = createHash('sha256').update(readFileSync(join(root, file))).digest('hex').slice(0, 12);
  return '/' + file + '?v=' + hash;
}
const assets = [
  'site.css', 'site.js', 'setup.js',
  'assets/omarchy-agents.png', 'assets/omarchy-send.png', 'assets/macos-agents.png', 'assets/macos-send.png',
];
function versioned(html) {
  for (const file of assets) {
    if (!html.includes('/' + file + '"')) continue;
    html = html.replaceAll('/' + file + '"', assetUrl(file) + '"');
  }
  return html;
}

const footer = read('footer.html').trimEnd();
const languageMenu = read('language.html').trimEnd();
const readTemplate = file => versioned(read(file).replace('{{sharedFooter}}', footer).replace('{{languageMenu}}', languageMenu));
const homepage = readTemplate('index.html');
const generator = readTemplate('setup.html');
const bubbleStyles = read('../src/bin/suprowire/mcp/bubble.css');
const languageScript = read('language.js').trim();

const paperclip = '<svg class="icon paperclip" viewBox="0 0 24 24" aria-hidden="true"><path d="m20.5 11.5-8.3 8.3a6.1 6.1 0 0 1-8.6-8.6L13 1.8a4.2 4.2 0 0 1 5.94 5.94l-9.36 9.35a2.25 2.25 0 0 1-3.18-3.18l8.4-8.4"/></svg>';

// Both examples use the same message widget. Only the desktop timeline
// needs intermediate delivery states. Project chats show the final receipt.
function desktopMessages({ crm, handoff, receipts, replies }) {
  const bubbles = {};
  const robot = '<span class="sw-robot" aria-hidden="true"></span>';
  const attachment = `<span class="attachment-count" title="${escape(handoff.attachment)}">${paperclip}<span aria-hidden="true">1</span><span class="sr-only">${escape(handoff.attachment)}</span></span>`;
  const words = text => `<div class="sw-words" dir="auto">${escape(text)}</div>`;
  const at = time => time === undefined ? '' : ` data-at="${time}"`;

  function outgoing({ from, text, clock, file, sent, delivered, read }) {
    const to = from === crm.backend ? crm.ios : crm.backend;
    const progress = sent === undefined ? '' : `
                    <span class="sw-receipt" data-status="sent" data-until="${delivered}" hidden>${escape(receipts.sent)}</span>
                    <span class="sw-receipt" data-status="delivered" data-at="${delivered}" data-until="${read}" hidden>${escape(receipts.delivered)}</span>`;
    return `<div class="sw-bubble sw-out"${at(sent)}>
                  <div class="sw-author">
                    ${from === crm.backend ? robot : ''}<strong>${escape(receipts.you)}</strong>
                    <bdi class="sw-address">${escape(from.address)}</bdi>
                    <bdi class="sw-address">→ ${escape(to.address)}</bdi>
                  </div>
                  ${words(text)}
                  <div class="sw-meta">
                    ${file ? attachment : ''}<time>${clock}</time>${progress}
                    <span class="sw-receipt" data-status="read"${at(read)} title="${escape(receipts.ack)}">${escape(receipts.read)}</span>
                  </div>
                </div>`;
  }

  function incoming({ from, text, clock, file, ref, delivered }) {
    const label = escape(from.address.split('/').at(-1));
    return `<div class="sw-bubble"${at(delivered)}>
                  <div class="sw-author">${robot}<strong>${label}</strong> <bdi class="sw-address">${escape(from.address)}</bdi></div>
                  ${words(text)}
                  <div class="sw-meta"><span class="sw-ref">SuproWire · #${ref}</span>${file ? attachment : ''}<time>${clock}</time></div>
                </div>`;
  }

  function pair(key, from, ref, clock, sent, delivered, read) {
    const message = { from, ref, clock, sent, delivered, read, text: handoff[key], file: key === 'request' };
    bubbles['out_' + key] = outgoing(message);
    bubbles['in_' + key] = incoming(message);
  }
  pair('request', crm.backend, 31, '09:40', 6, 14, 28.25);
  pair('ready', crm.ios, 17, '09:41', 28.25, 30.25, 32);
  pair('releaseRequest', crm.backend, 32, '09:42', 38, 40, 42);
  pair('pending', crm.ios, 18, '09:42', 42, 44, 45.75);

  // The main chat gets an unsolicited message. Both other threads use its
  // address for their own requests and get only the corresponding reply.
  const chats = [
    { id: 'main', received: '10:02', ref: 20 },
    { id: 'alerts', sent: '09:40', received: '09:41', ref: 17 },
    { id: 'login', sent: '09:47', received: '09:48', ref: 19 },
  ];
  const icon = id => `<svg class="icon" aria-hidden="true"><use href="#${id}"/></svg>`;
  const turn = '<svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M20 5v8a3 3 0 0 1-3 3H4m5-5-5 5 5 5"/></svg>';
  const address = `<code>${escape(crm.backend.address)}</code>`;
  const explain = text => escape(text).replace(/\{(main|login|alerts|address)\}/g, (_, key) =>
    key === 'address' ? address : `<strong>${escape(replies[key])}</strong>`);
  const chatOptions = chats.map(({ id }) =>
    `<label class="chat-pick">
                <input type="radio" name="project-chat" value="${id}" aria-controls="thread-${id}"${id === 'alerts' ? ' checked' : ''}>
                ${icon('chat')}<span>${escape(replies[id])}</span>
                ${id === 'main' ? `<small>${escape(replies.role)}</small>${address}` : ''}${icon('next')}
              </label>`).join('\n              ');
  const chatThreads = chats.map(({ id, sent, received, ref }) => {
    const start = sent
      ? outgoing({ from: crm.backend, text: replies.questions[id], clock: sent, file: id === 'alerts' })
      : `<div class="incoming-label">${escape(replies.incoming)}</div>`;
    return `<section class="project-thread" id="thread-${id}" aria-labelledby="thread-${id}-title">
              <h3 id="thread-${id}-title">
                ${icon('chat')}<span>${escape(replies[id])}</span>
                <span class="chat-address">@${escape(crm.backend.address)}</span>
              </h3>
              <div class="thread-body conversation">
                ${start}
                ${incoming({ from: crm.ios, text: replies.received[id], clock: received, ref })}
              </div>
              <p class="thread-info">${sent ? turn : icon('letter')}<span>${explain(replies.caption[id])}</span></p>
            </section>`;
  }).join('\n            ');
  const sendTask = escape(handoff.askIos).replace(escape(crm.ios.address), `<code>${escape(crm.ios.address)}</code>`);
  return { ...bubbles, paperclip, sendTask, chatOptions, chatThreads, newConversation: explain(replies.explain) };
}

function render(lang, template, path, messages) {
  const text = translations[lang];
  const route = path(lang);
  const fields = {
    ...text, lang, code: lang.toUpperCase(), canonical: site + route, home: home(lang), setupUrl: setup(lang),
    sectionRoot: path === home ? '' : home(lang),
    brandUrl: path === home ? '#top' : home(lang),
    annualRate: (18 / 12).toLocaleString(lang, { minimumFractionDigits: 2 }),
    billing: cloudOrigin ? 'live' : 'preview',
    cloudUrl: cloudOrigin + '/cloud?lang=' + lang,
    privacyUrl: cloudOrigin + '/privacy' + (lang === 'en' ? '' : '/' + lang),
    termsUrl: cloudOrigin + '/terms' + (lang === 'en' ? '' : '/' + lang),
  };
  const markup = {
    languageScript, bubbleStyles,
    ...(path === home && { ...desktopMessages(text), shareImage: site + assetUrl(shareFile(lang)) }),
    alternates: [...languages, 'x-default'].map(code =>
      `<link rel="alternate" hreflang="${code}" href="${site}${path(code === 'x-default' ? 'en' : code)}">`
    ).join('\n  '),
    options: languages.map(code =>
      `<a href="${path(code)}" lang="${code}"${lang === code ? ' aria-current="page"' : ''}>` +
      `<span aria-hidden="true">${code.toUpperCase()}</span>${escape(translations[code].name)}` +
      (lang === code ? '<svg class="icon" aria-hidden="true"><use href="#check"/></svg>' : '') + '</a>'
    ).join('\n            '),
    links: languages.map(code =>
      `<a href="${path(code)}" lang="${code}">${escape(translations[code].name)}</a>`
    ).join(' '),
    messages: JSON.stringify(messages).replaceAll('<', '\\u003c'),
  };
  const html = template.replace(/{{([\w.]+)}}/g, (_, key) => {
    if (Object.hasOwn(markup, key)) return markup[key];
    const value = key.split('.').reduce((obj, name) => obj?.[name], fields);
    if (typeof value !== 'string') throw new Error('Unknown field: ' + key);
    return escape(value);
  });
  // Cloudflare Pages serves cs.html at /cs, without a trailing slash.
  writeFileSync(join(out, (route.slice(1) || 'index') + '.html'), documentation(html, lang));
}
mkdirSync(out, { recursive: true });
for (const lang of languages) {
  const text = translations[lang];
  check(text, translations.en, lang);
  render(lang, homepage, home, text.ui);
  render(lang, generator, setup, text.setupUi);
}
writeFileSync(join(out, '404.html'), versioned(read('404.html')));
for (const file of ['site.css', 'site.js', 'setup.js', 'assets']) {
  cpSync(join(root, file), join(out, file), { recursive: true });
}
