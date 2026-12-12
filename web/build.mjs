// Build one static page per language. No translation request is needed in the browser.
import { createHash } from 'node:crypto';
import { cpSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('.', import.meta.url));
const out = process.argv[2] || 'dist';
const read = file => readFileSync(join(root, file), 'utf8');
const site = 'https://www.suprowire.dev';
const path = lang => lang === 'en' ? '/' : '/' + lang;
// The local emulator serves the dashboard on the same origin. Published Pages
// builds link to the separate, Free-only Cloud service.
const cloudOrigin = process.env.SUPROWIRE_CLOUD_ORIGIN || '';
if (cloudOrigin && cloudOrigin !== 'https://cloud.suprowire.dev') {
  throw new Error('Unsupported SUPROWIRE_CLOUD_ORIGIN');
}
// Keep the standalone website usable before the documentation site goes live.
const docsBase = (process.env.SUPROWIRE_DOCS_BASE || '').replace(/\/$/, '');
if (docsBase && !['/docs', 'https://docs.suprowire.dev'].includes(docsBase)) {
  throw new Error('Unsupported SUPROWIRE_DOCS_BASE');
}
function documentation(html, lang, docsFile) {
  if (!docsBase) return html;
  const base = docsBase + (lang === 'cs' ? '/cs/' : '/');
  const recovery = lang === 'cs' ? 'deaktivace-a-obnova-účtu' : 'disable-and-recover-a-member';
  const links = {
    ['docs/' + docsFile]: '',
    'docs/start.md': 'start/',
    'docs/operations.md': 'operations/',
    'docs/operations.md#disable-and-recover-a-member': 'operations/#' + recovery,
    'docs/invitations.md': 'invitations/',
    'SECURITY.md': 'security/',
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

function versioned(html) {
  for (const file of ['site.css', 'site.js', 'assets/suprowire-share.jpg']) {
    const hash = createHash('sha256').update(readFileSync(join(root, file))).digest('hex').slice(0, 12);
    html = html.replaceAll('/' + file + '"', '/' + file + '?v=' + hash + '"');
  }
  return html;
}

const template = versioned(read('index.html')).replace(
  /<!-- preview-billing -->([\s\S]*?)<!-- \/preview-billing -->/g,
  cloudOrigin ? '' : '$1'
);
if (template.includes('preview-billing')) throw new Error('Unmatched preview billing block');
const alternates = [...languages, 'x-default'].map(lang =>
  `<link rel="alternate" hreflang="${lang}" href="${site}${lang === 'x-default' ? '/' : path(lang)}">`
).join('\n  ');
const languageScript = read('language.js').trim();
mkdirSync(out, { recursive: true });
for (const lang of languages) {
  const text = translations[lang];
  check(text, translations.en, lang);
  const fields = {
    ...text, lang, code: lang.toUpperCase(), canonical: site + path(lang),
    cloudUrl: cloudOrigin + '/cloud?lang=' + lang,
    ...(cloudOrigin && {
      pricing: { ...text.pricing, intro: text.freeOnly.pricing },
      cloud: { ...text.cloud, organizationsAnswer: text.freeOnly.organizationsAnswer },
      filesAnswer: text.freeOnly.filesAnswer,
    }),
    docsFile: lang === 'cs' ? 'cesky.md' : 'agents.md',
  };
  const markup = {
    alternates, languageScript,
    options: languages.map(code =>
      `<option lang="${code}" value="${code}"${lang === code ? ' selected' : ''}>${escape(translations[code].name)}</option>`
    ).join('\n            '),
    links: languages.map(code =>
      `<a href="${path(code)}" lang="${code}">${escape(translations[code].name)}</a>`
    ).join(' '),
    messages: JSON.stringify(text.ui).replaceAll('<', '\\u003c'),
  };
  const html = template.replace(/{{([\w.]+)}}/g, (_, key) => {
    if (Object.hasOwn(markup, key)) return markup[key];
    const value = key.split('.').reduce((obj, name) => obj?.[name], fields);
    if (typeof value !== 'string') throw new Error('Unknown field: ' + key);
    return escape(value);
  });
  // Cloudflare Pages serves cs.html at /cs, without a trailing slash.
  writeFileSync(join(out, lang === 'en' ? 'index.html' : lang + '.html'), documentation(html, lang, fields.docsFile));
}
writeFileSync(join(out, '404.html'), versioned(read('404.html')));
for (const file of ['site.css', 'site.js', 'assets']) {
  cpSync(join(root, file), join(out, file), { recursive: true });
}
