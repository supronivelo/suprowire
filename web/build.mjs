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

// Generate both views of each message together. Only the receiver has a
// local reference, and only the sender tracks delivery and acknowledgment.
function desktopMessages({ crm, handoff, receipts }) {
  const bubbles = {};
  function pair(key, from, ref, clock, sent, delivered, read) {
    const to = from === crm.backend ? crm.ios : crm.backend;
    const sender = escape(from.address);
    const label = escape(from.address.split('/').at(-1));
    const robot = '<span class="sw-robot" aria-hidden="true"></span>';
    const words = `<div class="sw-words" dir="auto">${escape(handoff[key])}</div>`;
    bubbles['out_' + key] = `<div class="sw-bubble sw-out" data-at="${sent}">
                  <div class="sw-author">
                    ${from === crm.backend ? robot : ''}<strong>${escape(receipts.you)}</strong>
                    <bdi class="sw-address">${sender}</bdi>
                    <bdi class="sw-address">→ ${escape(to.address)}</bdi>
                  </div>
                  ${words}
                  <div class="sw-meta">
                    <time>${clock}</time>
                    <span class="sw-receipt" data-status="sent" data-until="${delivered}" hidden>${escape(receipts.sent)}</span>
                    <span class="sw-receipt" data-status="delivered" data-at="${delivered}" data-until="${read}" hidden>${escape(receipts.delivered)}</span>
                    <span class="sw-receipt" data-status="read" data-at="${read}" title="${escape(receipts.ack)}">${escape(receipts.read)}</span>
                  </div>
                </div>`;
    bubbles['in_' + key] = `<div class="sw-bubble" data-at="${delivered}">
                  <div class="sw-author">${robot}<strong>${label}</strong> <bdi class="sw-address">${sender}</bdi></div>
                  ${words}
                  <div class="sw-meta"><span class="sw-ref">SuproWire · #${ref}</span><time>${clock}</time></div>
                </div>`;
  }
  pair('request', crm.backend, 31, '09:40', 6, 14, 28.25);
  pair('ready', crm.ios, 17, '09:41', 28.25, 30.25, 32);
  pair('releaseRequest', crm.backend, 32, '09:42', 38, 40, 42);
  pair('pending', crm.ios, 18, '09:42', 42, 44, 45.75);
  return bubbles;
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
