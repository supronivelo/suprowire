import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { runInNewContext } from 'node:vm';

const out = mkdtempSync(join(tmpdir(), 'suprowire-web-'));
after(() => rmSync(out, { recursive: true, force: true }));
execFileSync(process.execPath, ['web/build.mjs', out]);
const origin = 'https://www.suprowire.dev';
const routes = { en: '/', cs: '/cs', de: '/de' };
const page = lang => readFileSync(join(out, lang === 'en' ? 'index.html' : lang + '.html'), 'utf8');
const digest = file => createHash('sha256').update(readFileSync(join(out, file))).digest('hex').slice(0, 12);

for (const [lang, path] of Object.entries(routes)) {
  test(path + ' contains localized HTML and sharing metadata without executing JavaScript', () => {
    const html = page(lang);
    const text = JSON.parse(readFileSync('web/locales/' + lang + '.json', 'utf8'));
    assert.ok(html.includes(`<html lang="${lang}">`));
    assert.ok(html.includes(`<link rel="canonical" href="${origin}${path}">`));
    for (const [code, url] of Object.entries({ ...routes, 'x-default': '/' })) {
      assert.ok(html.includes(`hreflang="${code}" href="${origin}${url}"`));
    }
    assert.ok(html.includes(`property="og:url" content="${origin}${path}"`));
    assert.ok(html.includes(`<title>${text.title}</title>`));
    assert.ok(html.includes(`<h1><span>${text.headline}</span>`));
    assert.ok(html.includes(`value="${lang}" selected>${text.name}</option>`));
    assert.doesNotMatch(html, /{{|data-cs=/);
    const messages = html.match(/id="messages">(.+?)<\/script>/)[1];
    assert.deepEqual(JSON.parse(messages), text.ui);
    for (const file of ['site.js', 'site.css']) assert.ok(html.includes(`"/${file}?v=${digest(file)}"`));
    const image = 'assets/suprowire-share.jpg';
    for (const tag of ['property="og:image"', 'name="twitter:image"']) {
      assert.ok(html.includes(`${tag} content="${origin}/${image}?v=${digest(image)}"`));
    }
  });
}

// Run the actual early language selector with browser preferences and a simulated menu.
function navigate(path, languages, saved, choice) {
  const lang = Object.keys(routes).find(key => routes[key] === new URL(path, origin).pathname);
  const html = page(lang);
  const links = Array.from(html.matchAll(/hreflang="(.*?)" href="(.*?)"/g), ([, hreflang, href]) => ({ hreflang, href }));
  let result = new URL(path, origin);
  const goto = url => { result = url; };
  const select = { value: choice, addEventListener(event, fn) { if (choice) fn(); } };
  runInNewContext(html.match(/<script>([\s\S]*?)<\/script>/)[1], {
    URL, navigator: { languages },
    location: { href: result.href, replace: goto, assign: goto },
    history: { replaceState: (state, title, url) => goto(url) },
    localStorage: saved === false ? null : { getItem: () => saved, setItem: (key, value) => { saved = value; } },
    window: { addEventListener() {} },
    document: {
      documentElement: { lang }, querySelectorAll: () => links, querySelector: () => select,
      addEventListener(event, fn) { fn(); },
    },
  });
  assert.equal(result.origin, origin);
  return [result.pathname + result.search + result.hash, saved];
}

test('the first supported browser language wins, with English as fallback', () => {
  assert.equal(navigate('/', ['fr', 'cs-CZ', 'de'])[0], '/cs');
  assert.equal(navigate('/', ['de-AT', 'en'])[0], '/de');
  assert.equal(navigate('/', ['en-GB', 'cs'])[0], '/');
  assert.equal(navigate('/', ['fr'])[0], '/');
  assert.equal(navigate('/', ['cs'], 'unknown')[0], '/cs');
});

test('direct links override preferences and old URLs retain parameters and anchors', () => {
  assert.equal(navigate('/cs?lang=de#faq', ['de'], 'en')[0], '/cs#faq');
  assert.equal(navigate('/de', ['cs'], 'cs')[0], '/de');
  assert.equal(navigate('/?lang=cs&ref=git#how', ['en'])[0], '/cs?ref=git#how');
  assert.equal(navigate('/?lang=en', ['cs'])[0], '/');
  assert.equal(navigate('/?lang=invalid', ['de'])[0], '/de');
});

test('manual choices persist and switching to English works even without storage', () => {
  assert.deepEqual(navigate('/cs?src=git#start', ['cs'], null, 'en'), ['/?src=git#start', 'en']);
  assert.equal(navigate('/', ['cs'], 'en')[0], '/');
  assert.deepEqual(navigate('/', ['en'], null, 'de'), ['/de', 'de']);
  assert.equal(navigate('/', ['en'], 'de')[0], '/de');
  const [url] = navigate('/cs', ['cs'], false, 'en');
  assert.equal(navigate(url, ['cs'], false)[0], '/');
});
