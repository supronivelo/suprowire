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

test('the English introduction uses the team headline and subheading verbatim', () => {
  const html = page('en');
  const heading = html.match(/<h1>(.*?)<\/h1>/)[1].replace(/<[^>]+>/g, '');
  assert.equal(heading, 'Your team’s AI agents. Connected.');
  assert.ok(html.includes('<p>Let your coding agents collaborate across people, machines and tools.</p>'));
});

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

  test(path + ' links to the localized iOS handoff and shows the release after deployment', () => {
    const html = page(lang);
    const { handoff } = JSON.parse(readFileSync('web/locales/' + lang + '.json', 'utf8'));
    assert.match(html, /href="#handoff" id="watch"/);
    const section = html.split('id="handoff"')[1].split('</section>')[0];
    assert.equal(section.match(/data-start=/g).length, 5);
    for (const caption of handoff.captions) assert.ok(section.includes(caption));
    const output = [handoff.request, handoff.ready, handoff.deployed, handoff.go, handoff.live];
    let position = -1;
    for (const message of output) {
      position = section.indexOf(message, position + 1);
      assert.notEqual(position, -1, message);
    }
  });

  test(path + ' shows both replies and a new conversation without JavaScript', () => {
    const html = page(lang);
    const { replies } = JSON.parse(readFileSync('web/locales/' + lang + '.json', 'utf8'));
    const map = html.split('id="replies"')[1].split('</section>')[0];
    assert.ok(map.includes(replies.intro));
    assert.ok(html.includes('href="#replies"'));
    assert.ok(html.includes(`<summary>${replies.faq}</summary>`));
    for (const address of ['alice/shop/ui', 'bob/shop/api']) {
      assert.equal(map.split(address).length, 2);
    }
    const paths = [...map.matchAll(/<label class="reply-option (\w+)">([\s\S]*?)<\/label>/g)];
    assert.equal(paths.length, 3);
    const destinations = [
      ['checkout', replies.orders, replies.reply, 'GET /v2/orders'],
      ['invoices', replies.due, replies.reply, replies.terms],
      ['main', replies.paired, replies.fresh, replies.live],
    ];
    for (const [i, [name, question, kind, message]] of destinations.entries()) {
      const [, route, option] = paths[i];
      assert.equal(route, name);
      for (const text of [replies[name], question, kind, message]) assert.ok(option.includes(text));
      assert.ok(option.includes(`name="reply-path" value="${name}" aria-describedby="route-${name}"`));
      assert.ok(map.includes(`<p id="route-${name}">${replies.routes[i]}</p>`));
    }
    assert.equal(map.match(/ checked>/g).length, 1);
  });

  test(path + ' introduces the two teammates and their addresses before any animation', () => {
    const html = page(lang);
    const { exchanges, team, tests, away } = JSON.parse(html.match(/id="messages">(.+?)<\/script>/)[1]);
    assert.equal(exchanges.length, 4);
    for (const line of exchanges[0]) assert.ok(html.includes(`<span>${line}</span>`));
    assert.ok(html.includes(`<h3 id="caption">${team[0][0]}</h3>`));
    assert.ok(html.includes(`<p id="detail">${team[0][1]}</p>`));
    assert.ok(team[2][0].includes(exchanges[0][1]));
    for (const story of [team, tests, away]) assert.equal(story.length, 4);
    for (const [name, address] of [['alice', 'ui'], ['bob', 'api']]) {
      const asset = 'assets/' + name + '.svg';
      assert.ok(readFileSync(join(out, asset), 'utf8').startsWith('<svg'));
      assert.ok(html.includes(`src="/${asset}"`));
      const mailbox = `<code>${name}/shop/${address}</code>`;
      assert.ok(html.split('<figure id="demo"')[1].split('</figure>')[0].includes(mailbox));
      assert.ok(html.split('<section class="wrap" id="invite">')[1].includes(mailbox));
    }
    assert.match(html, /name="mode" value="remote" checked/);
    assert.match(html, /name="mode" value="docker"/);
    assert.match(html, /href="#join"/);
    assert.match(html, /id="invite-prompt">[^<]*shop[^<]*Bob/);
    assert.match(html, /id="join-prompt">[^<]*\bapi\b/);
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
