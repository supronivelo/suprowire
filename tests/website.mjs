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
const localEnv = { ...process.env, SUPROWIRE_DOCS_BASE: '', SUPROWIRE_CLOUD_ORIGIN: '' };
execFileSync(process.execPath, ['web/build.mjs', out], { env: localEnv });
const origin = 'https://www.suprowire.dev';
const routes = { en: '/', cs: '/cs', de: '/de' };
const page = lang => readFileSync(join(out, lang === 'en' ? 'index.html' : lang + '.html'), 'utf8');
const setupPath = lang => lang === 'en' ? '/self-hosted' : '/self-hosted-' + lang;
const setupPage = (lang, dir = out) => readFileSync(join(dir, setupPath(lang) + '.html'), 'utf8');
const digest = file => createHash('sha256').update(readFileSync(join(out, file))).digest('hex').slice(0, 12);

test('the English introduction uses the team headline and subheading verbatim', () => {
  const html = page('en');
  const heading = html.match(/<h1>(.*?)<\/h1>/)[1].replace(/<[^>]+>/g, '');
  assert.equal(heading, 'Your team’s AI agents. Connected.');
  assert.ok(html.includes('<p>Let your coding agents collaborate across people, machines and tools.</p>'));
});

test('the 404 footer credits the site owner', () => {
  assert.match(readFileSync(join(out, '404.html'), 'utf8'), /<footer>.*© 2026 Supro Nivelo s\.r\.o\./);
});

test('only the production build offers live checkout and public links in each language', () => {
  const cloudOrigin = 'https://cloud.suprowire.dev';
  const target = join(out, 'production');
  execFileSync(process.execPath, ['web/build.mjs', target], {
    env: { ...localEnv, SUPROWIRE_CLOUD_ORIGIN: cloudOrigin },
  });
  for (const lang of Object.keys(routes)) {
    const html = readFileSync(join(target, lang === 'en' ? 'index.html' : lang + '.html'), 'utf8');
    const { cloud, footer, pricing, filesAnswer } = JSON.parse(readFileSync('web/locales/' + lang + '.json', 'utf8'));
    const suffix = lang === 'en' ? '' : '/' + lang;
    const url = cloudOrigin + '/cloud?lang=' + lang;
    assert.ok(html.includes('<meta name="suprowire-billing" content="live">'));
    assert.ok(html.includes(`href="${url}">${cloud.signIn}</a>`));
    assert.equal(html.split(`href="${url}"`).length - 1, 5);
    assert.ok(html.includes(`href="https://docs.suprowire.dev${suffix}/"`));
    assert.ok(html.includes(`href="${cloudOrigin}/terms${suffix}">${footer.terms}</a>`));
    assert.ok(html.includes(`href="${cloudOrigin}/privacy${suffix}">${footer.privacy}</a>`));
    assert.doesNotMatch(html, /href="\/(?:cloud|terms|privacy|docs)|preview-billing|{{/);
    const plans = html.split('id="pricing"')[1].split('</section>')[0];
    assert.equal(plans.match(/<article\b/g).length, 2);
    assert.ok(plans.includes(`href="${url}">${cloud.start}</a>`));
    assert.ok(plans.includes(`href="${url}#billing">${pricing.team.cta}`));
    assert.ok(plans.includes(`<strong>5 USD</strong><span>${pricing.team.rate}</span>`));
    assert.match(pricing.team.rate, /per month before tax|měsíčně bez DPH|Monat zzgl\. Steuern/);
    for (const plan of [pricing.free, pricing.team]) {
      for (const value of Object.values(plan)) assert.ok(plans.includes(value), value);
    }
    assert.match(pricing.free.messages, /1[., ]000/);
    assert.match(pricing.free.storage, /25 MiB/);
    assert.match(pricing.free.history, /^7 /);
    assert.match(pricing.team.messages, /10[., ]000/);
    assert.match(pricing.team.storage, /1 GB/);
    assert.match(pricing.team.history, /^30 /);
    assert.match(pricing.team.activity, /100 .*90 /);
    assert.match(filesAnswer, /4 MiB.*16 MiB/);
    assert.ok(html.includes(filesAnswer));
    // The folded routing example mentions a 14-day invoice term, unrelated to plans.
    const faq = html.split('id="faq"')[1].replace(/<section id="replies"[\s\S]*?<\/section>/, '');
    assert.doesNotMatch(plans + faq, /trial|zkoušk|Testphase|14 (?:days|dní|Tage)/i);
    assert.ok(!html.includes('href="#start"'));
    assert.match(html, /class="release" href="https:\/\/github\.com\/supronivelo\/suprowire\/releases\/tag\/v\d+\.\d+\.\d+"/);
  }
});

test('the website build rejects untrusted origins and local docs in production', () => {
  for (const origin of ['http://cloud.suprowire.dev', 'https://cloud.suprowire.dev.example.org', 'https://cloud.suprowire.dev/other']) {
    assert.throws(() => execFileSync(process.execPath, ['web/build.mjs', join(out, 'invalid')], {
      env: { ...localEnv, SUPROWIRE_CLOUD_ORIGIN: origin }, stdio: 'pipe',
    }), /Unsupported SUPROWIRE_CLOUD_ORIGIN/);
  }
  for (const base of ['https://docs.suprowire.dev.example.org', '/docs/']) {
    assert.throws(() => execFileSync(process.execPath, ['web/build.mjs', join(out, 'invalid')], {
      env: { ...localEnv, SUPROWIRE_CLOUD_ORIGIN: 'https://cloud.suprowire.dev', SUPROWIRE_DOCS_BASE: base },
      stdio: 'pipe',
    }), /Unsupported SUPROWIRE_DOCS_BASE/);
  }
});

test('the optional hosted documentation keeps localized deep links and repository links', () => {
  const base = 'https://docs.suprowire.dev';
  const target = join(out, 'with-docs');
  execFileSync(process.execPath, ['web/build.mjs', target], { env: { ...localEnv, SUPROWIRE_DOCS_BASE: base } });
  for (const lang of ['en', 'de', 'cs']) {
    const html = readFileSync(join(target, lang === 'en' ? 'index.html' : lang + '.html'), 'utf8');
    const root = base + (lang === 'en' ? '/' : '/' + lang + '/');
    const encryption = { en: 'end-to-end-encryption', cs: 'koncové-šifrování', de: 'ende-zu-ende-verschlüsselung' }[lang];
    assert.ok(html.includes(`href="${root}security/#${encryption}"`));
    for (const suffix of ['', 'cloud/', 'security/']) {
      assert.ok(html.includes(`href="${root}${suffix}"`), lang + suffix);
    }
    const setup = setupPage(lang, target);
    for (const suffix of ['', 'start/', 'operations/', 'invitations/']) {
      assert.ok(setup.includes(`href="${root}${suffix}"`), lang + suffix);
    }
    assert.ok(!(html + setup).includes('/blob/main/docs/'));
    assert.ok(html.includes('href="https://github.com/supronivelo/suprowire/releases/latest"'));
  }
});

for (const [lang, path] of Object.entries(routes)) {
  test(path + ' links to the encryption example from the introduction and pricing without scripts', () => {
    const html = page(lang);
    const { encryption, ui, accessAnswer } = JSON.parse(readFileSync('web/locales/' + lang + '.json', 'utf8'));
    const hero = html.split('class="intro"')[1].split('class="buttons"')[0];
    const plans = html.split('id="pricing"')[1].split('class="plans"')[0];
    for (const [area, label] of [[hero, encryption.link], [plans, encryption.included]]) {
      assert.match(area, /href="#encryption"[\s\S]*href="#lock"/);
      assert.ok(area.includes(label));
    }
    const example = html.split('id="encryption"')[1].split('</section>')[0];
    assert.match(example, /post[- ]?quantum|postkvantové|post-quanten/i);
    assert.ok(example.includes(encryption.title) && example.includes(encryption.accent));
    assert.ok(example.includes('SECURITY.md#end-to-end-encryption'));
    assert.ok(example.includes('https://github.com/supronivelo/suprowire/tree/main/src/bin/suprowire/encryption'));
    assert.ok(example.includes('role="radiogroup" aria-labelledby="mail-views"'));
    assert.match(example, /name="mail-view" value="chat"[\s\S]*name="mail-view" value="server" checked/);
    const [chat, server] = example.split('class="chat-view"')[1].split('class="server-view"');
    assert.ok(chat.includes(`<strong>${encryption.chat}</strong>`));
    assert.ok(server.includes(`<strong>${encryption.server}</strong>`));
    assert.ok(chat.includes(ui.exchanges[0][0]) && chat.includes('taskEvents.ts'));
    assert.ok(server.includes(encryption.sealed) && server.includes('sw1.bin'));
    assert.ok(!server.includes(ui.exchanges[0][0]) && !server.includes('taskEvents.ts'));
    assert.ok(html.includes(accessAnswer));
    assert.match(accessAnswer, /both devices|na obou stranách|beiden Geräten/);
    assert.match(accessAnswer, /1\.0/);
  });

  test(path + ' offers the two Cloud plans and links to the open source implementation', () => {
    const html = page(lang);
    const { cloud, pricing, footer } = JSON.parse(readFileSync('web/locales/' + lang + '.json', 'utf8'));
    const header = html.split('</header>')[0];
    const hosted = `href="/cloud?lang=${lang}"`;
    assert.ok(html.includes('<meta name="suprowire-billing" content="preview">'));
    assert.ok(!html.includes('https://cloud.suprowire.dev'));
    assert.ok(header.includes('href="#cloud"'));
    assert.ok(header.includes('href="#encryption"'));
    assert.ok(header.includes(`href="#pricing">${pricing.title}</a>`));
    assert.ok(header.includes(`${hosted}>${cloud.signIn}</a>`));
    const hero = html.split('class="intro"')[1].split('class="art"')[0];
    assert.ok(hero.includes(`${hosted}><span>${cloud.start}</span>`));
    assert.ok(hero.includes('SuproWire Cloud') && hero.includes(cloud.note));
    assert.match(hero, /Open source/);
    const main = html.replace(/<noscript>[\s\S]*?<\/noscript>/g, '');
    assert.doesNotMatch(main, /href="#start"|#join"|self-hosted|class="setup"|Docker|setup\.js|id="origin"/i);
    const bookmarks = html.match(/<noscript>\s*<div class="setup-bookmarks">([\s\S]*?)<\/div>/)[1];
    for (const id of ['start', 'invite', 'join']) {
      assert.ok(bookmarks.includes(`id="${id}" href="${setupPath(lang)}#${id}"`));
    }
    const intro = html.split('id="cloud"')[1].split('</section>')[0];
    for (const step of cloud.steps) assert.ok(intro.includes(`<li>${step}</li>`));
    const plans = html.split('id="pricing"')[1].split('</section>')[0];
    assert.ok(plans.includes(hosted));
    assert.ok(plans.includes(`href="/cloud?lang=${lang}#billing"`));
    assert.equal(plans.match(/<article\b/g).length, 2);
    assert.ok(plans.includes(`<strong>5 USD</strong><span>${pricing.team.rate}</span>`));
    for (const plan of [pricing.free, pricing.team]) {
      for (const value of Object.values(plan)) assert.ok(plans.includes(value), value);
    }
    assert.ok(plans.includes(pricing.note));
    assert.match(pricing.free.organization, /^1 .*organi[sz]/i);
    for (const key of ['organizations', 'invite', 'seats', 'upgrade', 'cancellation']) {
      assert.ok(html.includes(`<summary>${cloud[key]}</summary>`));
      assert.ok(html.includes(`<p>${cloud[key + 'Answer']}</p>`));
    }
    assert.match(cloud.seatsAnswer, /50 USD.*100[., ]000.*10 GB/);
    const bottom = html.split('<footer>')[1].split('</footer>')[0];
    assert.ok(bottom.includes('© 2026 Supro Nivelo s.r.o.'));
    for (const [heading, links] of [
      [footer.product, [hosted, 'href="#pricing"', 'href="#encryption"']],
      [footer.help, ['/blob/main/docs/', 'href="#faq"', '/blob/main/SECURITY.md']],
      [footer.source, ['href="https://github.com/supronivelo/suprowire"', '/releases/latest', '/blob/main/LICENSE']],
    ]) {
      const group = bottom.split(`<h2>${heading}</h2>`)[1].split('</section>')[0];
      for (const link of links) assert.ok(group.includes(link), link);
    }
  });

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

  test(path + ' shows a handoff and a release request in the same two chats', () => {
    const html = page(lang);
    const { handoff, receipts, ui } = JSON.parse(readFileSync('web/locales/' + lang + '.json', 'utf8'));
    const demo = html.split('id="handoff"')[1].split('</section>')[0];
    const [header, linux, mac] = demo.split(/<div class="session \w+">/);
    assert.ok(html.includes(readFileSync('src/bin/suprowire/mcp/bubble.css', 'utf8')));
    assert.match(html, /href="#handoff" id="watch"/);
    assert.match(header, /Bob <span>Backend[\s\S]*Omarchy Linux[\s\S]*Alice <span>iOS[\s\S]*Mac mini/);
    assert.ok(html.includes(`<a href="https://omarchy.org/">Omarchy Linux</a> ${handoff.favorite}`));
    assert.equal(ui.exchanges.length, 4);
    for (const line of ui.exchanges[0]) assert.ok(html.includes(`<span>${line}</span>`));
    assert.doesNotMatch(html.split('id="faq"')[0], /\/orders|class="scenarios"|class="team-example"/);
    assert.match(linux, /codex-color.svg[^>]*>Codex/);
    assert.ok(linux.includes('Codex <span>ChatGPT</span>'));
    assert.ok(linux.includes(handoff.bobConnection));
    assert.ok(mac.includes(handoff.aliceConnection));
    assert.match(mac, /claude-color.svg[^>]*>Claude <span>Code/);
    assert.ok(linux.includes(handoff.prompt));
    assert.ok(handoff.prompt.includes('alice/crm/ios'));
    assert.match(linux, /class="typescript" aria-hidden="true"/);
    for (const label of ['play', 'resume', 'pause', 'replay', 'watchSteps']) assert.ok(ui[label]);
    assert.doesNotMatch(mac, /class="instruction"/);
    assert.ok(mac.includes(handoff.empty));
    assert.ok(mac.includes(handoff.rulesLabel));
    assert.ok(mac.includes(handoff.rules) && mac.indexOf(handoff.rules) < mac.indexOf(handoff.request));
    assert.ok(!linux.includes(handoff.rules));
    for (const field of ['backend', 'prepared']) assert.ok(linux.includes(handoff[field]));
    for (const field of ['parse', 'display', 'implemented', 'testing', 'passed']) assert.ok(mac.includes(handoff[field]));
    for (const chat of [linux, mac]) {
      assert.match(chat, /class="conversation" role="region" aria-label="[^"]+">/);
      assert.ok(chat.includes(handoff.composer));
      assert.ok(chat.indexOf(handoff.request) >= 0);
      assert.ok(chat.indexOf(handoff.ready) > chat.indexOf(handoff.request));
      assert.ok(chat.indexOf(handoff.releaseRequest) > chat.indexOf(handoff.ready));
      assert.ok(chat.indexOf(handoff.pending) > chat.indexOf(handoff.releaseRequest));
      assert.ok(chat.includes('bob/crm/api') && chat.includes('alice/crm/ios'));
      assert.ok(chat.includes(`>${receipts.read}</span>`));
    }
    assert.ok(linux.indexOf(handoff.releasePrompt) > linux.indexOf(handoff.ready));
    assert.ok(linux.indexOf(handoff.releasePrompt) < linux.indexOf(handoff.releaseRequest));
    assert.ok(mac.indexOf(handoff.approval) > mac.indexOf(handoff.pending));
    assert.ok(!linux.includes(handoff.approval));
    assert.ok(linux.includes('→ alice/crm/ios'));
    assert.ok(mac.includes('→ bob/crm/api'));
    assert.match(html, /id="receipts"/);
    assert.ok(html.includes(`<summary>${receipts.title}</summary>`));
  });

  test(path + ' shows each agent’s code edits and the two notification test results', () => {
    const html = page(lang);
    const { handoff } = JSON.parse(readFileSync('web/locales/' + lang + '.json', 'utf8'));
    const section = html.split('id="handoff"')[1].split('</section>')[0];
    assert.ok(section.includes(handoff.example));
    const [request, work, decision] = handoff.heading;
    assert.ok(section.includes(`<span>${request}</span> <em>${work}</em> <span>${decision}</span>`));
    assert.ok(section.includes(handoff.intro));
    assert.match(handoff.intro, /CRM/);
    assert.equal(section.match(/data-start=/g).length, 5);
    assert.ok(section.includes('>' + handoff.release + '</button>'));
    assert.match(section, /class="chapters" role="group" aria-labelledby="workflow-title"/);
    assert.doesNotMatch(section, /class="simulator"|class="narration" aria-live/);
    assert.match(section, /class="announcement" aria-live="polite" aria-atomic="true"><\/span>/);
    const [, linux, mac] = section.split(/<div class="session \w+">/);
    assert.match(linux, /taskEvents\.ts[\s\S]*task\.assigned[\s\S]*task\.overdue/);
    assert.match(mac, /NotificationRouter\.swift[\s\S]*\.assigned, \.overdue:[\s\S]*openTask\(alert\.taskId\)/);
    const rows = [...mac.matchAll(/<div data-at="[\d.]+">([^<]+)<span[^>]*>→<\/span><strong>([^<]+)<\/strong>/g)];
    assert.deepEqual(rows.map(row => row.slice(1)), [
      [handoff.assigned, '#42 · ' + handoff.task], [handoff.overdue, '#37 · ' + handoff.lateTask]
    ]);

    // Keep every translated caption readable at normal playback speed.
    const timings = [...section.matchAll(/<p data-view="\w+"(?: data-at="([\d.]+)")?(?: data-until="([\d.]+)")?[^>]*>([^<]+)<\/p>/g)];
    const end = Number([...section.matchAll(/data-seek="([\d.]+)"/g)].at(-1)[1]);
    assert.deepEqual(timings.map(row => row[3]), handoff.captions);
    for (const [, start, stop, caption] of timings) {
      assert.ok(caption.length <= 17 * (Number(stop ?? end) - Number(start ?? 0)), caption);
    }
  });

  test(path + ' shows both replies and a new conversation without JavaScript', () => {
    const html = page(lang);
    const { replies } = JSON.parse(readFileSync('web/locales/' + lang + '.json', 'utf8'));
    const map = html.split('id="replies"')[1].split('</section>')[0];
    assert.ok(map.includes(replies.intro));
    assert.match(html, /id="faq"[\s\S]+<details>\s+<summary>[^<]+<\/summary>\s+<p>[^<]+<\/p>\s+<section id="replies"/);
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

  test(setupPath(lang) + ' has a standalone prompt generator and invitation in the right language', () => {
    const html = setupPage(lang);
    const setup = html.split('<main')[1].split('</main>')[0];
    const { setupUi } = JSON.parse(readFileSync('web/locales/' + lang + '.json', 'utf8'));
    assert.deepEqual(JSON.parse(html.match(/id="messages">(.+?)<\/script>/)[1]), setupUi);
    assert.ok(html.includes(`href="${origin}${setupPath(lang)}"`));
    assert.ok(html.includes(`src="/setup.js?v=${digest('setup.js')}"`));
    assert.ok(html.includes(`class="brand" href="${path}"`));
    assert.ok(html.includes(`href="/cloud?lang=${lang}">SuproWire Cloud</a>`));
    assert.doesNotMatch(html, /{{|id="pricing"|site\.js/);
    for (const code of Object.keys(routes)) {
      assert.ok(html.includes(`hreflang="${code}" href="${origin}${setupPath(code)}"`));
    }
    assert.ok(setup.includes('id="start"'));
    assert.ok(setup.includes('id="join"'));
    for (const [name, address] of [['alice', 'ios'], ['bob', 'api']]) {
      const asset = 'assets/' + name + '.svg';
      assert.ok(readFileSync(join(out, asset), 'utf8').startsWith('<svg'));
      assert.ok(html.includes(`src="/${asset}"`));
      assert.ok(setup.includes(`<code>${name}/crm/${address}</code>`));
    }
    assert.match(setup, /name="mode" value="remote" checked/);
    assert.match(setup, /name="mode" value="docker"/);
    assert.match(setup, /href="#join"/);
    assert.match(setup, /id="invite-prompt">[^<]*crm[^<]*ios[^<]*Bob/);
    assert.match(setup, /id="join-prompt">[^<]*\bapi\b/);
  });
}

test('only known setup bookmarks open the localized tool, without forwarding private fragments', () => {
  const helper = readFileSync('web/site.js', 'utf8').match(/function revealGuide\([\s\S]*?\n}/)[0];
  for (const lang of Object.keys(routes)) {
    const destinations = [];
    const context = {
      document: { documentElement: { lang }, getElementById: () => null },
      location: { replace: url => destinations.push(url) },
      redirecting: false,
    };
    const reveal = runInNewContext('(' + helper + ')', context);
    for (const hash of ['#start', '#invite', '#join', '#join/secret', '#pricing', '#encryption']) reveal(hash);
    context.redirecting = true;
    reveal('#start');
    const target = setupPath(lang) + (lang === 'en' ? '?lang=en' : '');
    assert.deepEqual(destinations, [target + '#start', target + '#invite', target + '#join']);
  }
});

test('the standalone prompt generator rejects unsafe server URLs', () => {
  const helper = readFileSync('web/setup.js', 'utf8').match(/function serverOrigin\([\s\S]*?\n}/)[0];
  const parse = runInNewContext('(' + helper + ')', { URL });
  assert.equal(parse('https://wire.example.org/').origin, 'https://wire.example.org');
  assert.equal(parse('http://127.0.0.1:8787').loopback, true);
  for (const url of ['http://example.org', 'https://user@example.org', 'https://example.org/path',
    'https://example.org/?token', 'https://example.org/#invite', 'http://127.1']) {
    assert.equal(parse(url), null);
  }
});

test('the Mac learns about the feature on delivery and Bob requests a release only after the results', () => {
  const demo = page('en').split('id="handoff"')[1].split('</section>')[0];
  const [, linux, mac] = demo.split(/<div class="session \w+">/);
  const at = (section, name) => Number(section.match(new RegExp('class="' + name + '" data-at="([0-9.]+)"'))[1]);
  const arrival = at(mac, 'sw-bubble');
  assert.ok(at(linux, 'success') < at(linux, 'sw-bubble sw-out'));
  assert.ok(at(linux, 'sw-bubble sw-out') < arrival);
  assert.ok(mac.includes(`class="empty-chat" data-until="${arrival}"`));
  assert.ok(at(mac, 'agent-work') > arrival);
  const tests = [...mac.matchAll(/<div data-at="([\d.]+)">/g)].map(row => Number(row[1]));
  assert.equal(tests.length, 2);
  assert.ok(at(mac, 'success') < at(mac, 'test-run'));
  assert.ok(at(mac, 'test-run') < tests[0] && tests[0] < tests[1]);
  const testStep = Number(demo.match(/data-seek="([\d.]+)">Tests/)[1]);
  assert.ok(tests[1] <= testStep && testStep < at(mac, 'sw-bubble sw-out'));

  // Narrow screens switch to Alice's standing instructions before the first delivery.
  const views = [...demo.matchAll(/<p data-view="(\w+)"(?: data-at="([\d.]+)")?(?: data-until="([\d.]+)")?/g)];
  assert.equal(views[0][2], undefined);
  assert.equal(views.at(-1)[3], undefined);
  for (let i = 1; i < views.length; i++) assert.equal(views[i - 1][3], views[i][2]);
  const firstMac = views.find(([, name]) => name === 'mac');
  assert.ok(at(linux, 'sw-bubble sw-out') < Number(firstMac[2]) && Number(firstMac[2]) < arrival);
  assert.ok(at(mac, 'agent-work') < Number(firstMac[3]));
  const prompt = at(linux, 'instruction');
  const reply = at(linux, 'sw-bubble');
  const approval = at(mac, 'approval');
  const [replyStep, releaseStep] = [...demo.matchAll(/data-start="([\d.]+)" data-seek="([\d.]+)"/g)].slice(-2);
  assert.ok(reply <= Number(replyStep[2]) && Number(replyStep[2]) < prompt);
  assert.equal(Number(releaseStep[1]), prompt);
  assert.ok(approval <= Number(releaseStep[2]));
  assert.equal(views.at(-1)[1], 'mac');
  assert.ok(Number(views.at(-1)[2]) <= approval);

  function messages(chat) {
    const bubbles = chat.matchAll(/<div class="sw-bubble( sw-out)?" data-at="([\d.]+)">[\s\S]*?<div class="sw-meta">([\s\S]*?)<\/div>/g);
    const rows = Array.from(bubbles, ([, outgoing, start, meta]) => ({
      outgoing: Boolean(outgoing), start: Number(start), id: meta.match(/#\d{6}/)[0], meta
    }));
    assert.equal(rows.length, 4);
    assert.equal(new Set(rows.map(row => row.id)).size, rows.length);
    return rows;
  }
  const [request, result, release, status] = messages(linux);
  const [received, response, decision, pending] = messages(mac);
  assert.ok(prompt < release.start && decision.start < pending.start);
  assert.ok(status.start <= approval);
  for (const [sentMessage, incoming, view] of [
    [request, received, 'linux'], [response, result, 'mac'],
    [release, decision, 'linux'], [pending, status, 'mac']
  ]) {
    assert.ok(sentMessage.outgoing && !incoming.outgoing);
    assert.ok(sentMessage.start < incoming.start);
    assert.equal(sentMessage.id, incoming.id);
    const checks = [...sentMessage.meta.matchAll(/data-status="(\w+)"(?: data-at="([\d.]+)")?(?: data-until="([\d.]+)")?/g)];
    assert.deepEqual(checks.map(check => check[1]), ['sent', 'delivered', 'read']);
    const [sent, delivered, read] = checks;
    assert.equal(sent[3], delivered[2]);
    assert.equal(delivered[3], read[2]);
    assert.equal(Number(delivered[2]), incoming.start);
    assert.ok(Number(delivered[2]) < Number(read[2]));
    // The automatic response marks the original request read when Claude replies.
    if (sentMessage === request) assert.equal(Number(read[2]), response.start);
    if (sentMessage === release) assert.equal(Number(read[2]), pending.start);
    assert.ok(views.some(([, name, start, stop]) => name === view &&
      Number(start ?? 0) <= sentMessage.start && Number(stop ?? releaseStep[2]) > sentMessage.start));
  }
});

test('reading earlier messages survives new cues and resizing until the reader returns or seeks', () => {
  const script = readFileSync('web/site.js', 'utf8');
  const helper = script.match(/function followConversation\([\s\S]*?\n}/)[0];
  const follow = runInNewContext('(' + helper + ')');
  let position = 400;
  const chat = {
    scrollHeight: 710, clientHeight: 310,
    get scrollTop() { return position; },
    set scrollTop(value) { position = Math.min(value, this.scrollHeight - this.clientHeight); },
    addEventListener(event, handler) { this[event] = handler; }
  };
  const update = follow(chat);
  assert.equal(chat.tabIndex, 0);
  chat.scrollTop = 90;
  chat.scroll();
  chat.scrollHeight += 180;
  update();
  assert.equal(chat.scrollTop, 90);
  chat.clientHeight -= 40;
  update();
  assert.equal(chat.scrollTop, 90);
  chat.scrollTop = chat.scrollHeight - chat.clientHeight - 1;
  chat.scroll();
  chat.scrollHeight += 120;
  update();
  assert.equal(chat.scrollTop, chat.scrollHeight - chat.clientHeight);
  chat.scrollTop = 0;
  chat.scroll();
  update(true);
  assert.equal(chat.scrollTop, chat.scrollHeight - chat.clientHeight);
});

test('autoplay can start in a landscape viewport shorter than the chats', () => {
  const script = readFileSync('web/site.js', 'utf8');
  const helper = script.match(/function handoffThreshold\([\s\S]*?\n}/)[0];
  const threshold = runInNewContext('(' + helper + ')');
  assert.equal(threshold(525, 844), .45);
  assert.equal(threshold(525, 200) * 525, 90);
});

test('one click starts the partly visible demo and only a running demo offers pause', () => {
  const script = readFileSync('web/site.js', 'utf8');
  const helper = script.match(/function handoffState\([\s\S]*?\n}/)[0];
  const state = runInNewContext('(' + helper + ')');
  const initial = state(0, 30, false, false);
  assert.equal(initial.action, 'play');
  assert.equal(initial.running, false);
  // A click scrolls the controls into view and pauses only if already running.
  const started = state(0, 30, initial.running, true);
  assert.equal(started.action, 'pause');
  assert.equal(started.running, true);
  assert.equal(state(2, 30, started.running, true).action, 'resume');
  assert.equal(state(2, 30, false, false).action, 'resume');
  assert.equal(state(30, 30, false, true).action, 'replay');
});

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
