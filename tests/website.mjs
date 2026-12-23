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

test('the English homepage explains the benefit before the Codex to Claude Code exchange', () => {
  const html = page('en');
  const heading = html.match(/<h1>(.*?)<\/h1>/)[1].replace(/<[^>]+>/g, '');
  assert.equal(heading, 'Stop being the messenger between AI agents.');
  assert.match(html, /<p>Send a task and attachments.*same thread/);
});

test('the 404 footer credits the site owner', () => {
  assert.match(readFileSync(join(out, '404.html'), 'utf8'), /<footer>.*© 2026 Supro Nivelo s\.r\.o\./);
});

function checkPricing(html, lang, url) {
  const { pricing, cloud, filesAnswer } = JSON.parse(readFileSync('web/locales/' + lang + '.json', 'utf8'));
  const section = html.split('id="pricing"')[1].split('</section>')[0];
  assert.equal(section.match(/<article\b/g).length, 1);
  assert.doesNotMatch(html, /#billing|>Free<|5 USD|25 MiB|preview-billing|trial-preview/);
  assert.ok(section.includes(`href="${url}">${pricing.cta}`));
  assert.ok(section.includes(`href="${setupPath(lang)}">${pricing.server}`));
  assert.ok(section.includes(`role="radiogroup" aria-label="${pricing.cycle}"`));
  assert.match(section, /name="billing-cycle" value="month" checked[\s\S]*name="billing-cycle" value="year"/);
  assert.match(section, /−25 %/);
  const [monthly, yearly] = section.split('class="monthly-rate"')[1].split('class="annual-rate"');
  assert.ok(monthly.includes('<strong>2 <span>USD</span></strong>'));
  assert.ok(yearly.includes(`<strong>${lang === 'en' ? '1.50' : '1,50'} <span>USD</span></strong>`));
  assert.ok(monthly.includes(pricing.unit) && monthly.includes(pricing.monthly));
  assert.ok(yearly.includes(pricing.unit) && yearly.includes(pricing.yearly));
  assert.match(pricing.unit, /per month before tax|měsíčně bez DPH|Monat zzgl\. Steuern/);
  assert.match(pricing.yearly, /18 USD/);
  assert.match(pricing.cta, /14/);
  assert.match(pricing.hint, /5/);
  assert.match(pricing.hint, /card|karty|Kreditkarte/i);
  assert.match(pricing.messages, /10[., ]000/);
  assert.match(pricing.storage, /1 GB/);
  assert.match(pricing.history, /^30 /);
  for (const value of Object.values(pricing)) assert.ok(section.includes(value), value);
  assert.match(cloud.firstAnswer, /14/);
  assert.match(cloud.cancellationAnswer, /14/);
  assert.ok(section.includes(cloud.cancellationAnswer));
  assert.match(filesAnswer, /Cloud.*256 MB.*16 MiB/);
  assert.ok(html.includes(filesAnswer));
}

test('only the production build offers live checkout and public links in each language', () => {
  const cloudOrigin = 'https://cloud.suprowire.dev';
  const target = join(out, 'production');
  execFileSync(process.execPath, ['web/build.mjs', target], {
    env: { ...localEnv, SUPROWIRE_CLOUD_ORIGIN: cloudOrigin },
  });
  for (const lang of Object.keys(routes)) {
    const html = readFileSync(join(target, lang === 'en' ? 'index.html' : lang + '.html'), 'utf8');
    const { cloud, footer } = JSON.parse(readFileSync('web/locales/' + lang + '.json', 'utf8'));
    const suffix = lang === 'en' ? '' : '/' + lang;
    const url = cloudOrigin + '/cloud?lang=' + lang;
    assert.ok(html.includes('<meta name="suprowire-billing" content="live">'));
    assert.ok(html.includes('<meta name="suprowire-pricing" content="trial-v1">'));
    assert.ok(html.includes(`href="${url}">${cloud.signIn}</a>`));
    assert.equal(html.split(`href="${url}"`).length - 1, 4);
    assert.ok(html.includes(`href="https://docs.suprowire.dev${suffix}/"`));
    assert.ok(html.includes(`href="${cloudOrigin}/terms${suffix}">${footer.terms}</a>`));
    assert.ok(html.includes(`href="${cloudOrigin}/privacy${suffix}">${footer.privacy}</a>`));
    assert.doesNotMatch(html, /href="\/(?:cloud|terms|privacy|docs)|preview-billing|{{/);
    checkPricing(html, lang, url);
    const setup = setupPage(lang, target);
    assert.ok(setup.includes(`href="${cloudOrigin}/terms${suffix}">${footer.terms}</a>`));
    assert.ok(setup.includes(`href="${cloudOrigin}/privacy${suffix}">${footer.privacy}</a>`));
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
    // Untranslated pages keep their English anchors under /cs/ and /de/.
    for (const suffix of ['', 'quickstart/', 'security/', 'security/#end-to-end-encryption', 'security/#agent-keys']) {
      assert.ok(html.includes(`href="${root}${suffix}"`), lang + suffix);
    }
    const setup = setupPage(lang, target);
    for (const suffix of ['', 'self-host/', 'self-host/#connect-the-first-admin', 'self-host/#invite-a-teammate']) {
      assert.ok(setup.includes(`href="${root}${suffix}"`), lang + suffix);
    }
    assert.ok(!(html + setup).includes('/blob/main/docs/'));
    assert.ok(!(html + setup).includes('/blob/main/README.md'));
    assert.ok(html.includes('href="https://github.com/supronivelo/suprowire/releases/latest"'));
  }
});

function handoffDemo(lang) {
  const html = page(lang);
  const { handoff, receipts, ui } = JSON.parse(readFileSync('web/locales/' + lang + '.json', 'utf8'));
  const section = html.split('id="handoff"')[1].split('</section>')[0];
  const [header, linux, mac] = section.split(/<div class="session \w+">/);
  return { html, handoff, receipts, ui, section, header, linux, mac };
}

// Check the statically rendered widgets, including which receipt is visible
// without JavaScript. The same fields appear in the live MCP App.
function bubbles(chat) {
  const rows = chat.matchAll(/class="sw-bubble( sw-out)?"([^>]*)>([\s\S]*?)class="sw-meta">([\s\S]*?)<\/div>/g);
  return Array.from(rows, ([, outgoing, attrs, body, meta]) => ({
    outgoing: Boolean(outgoing),
    at: Number(attrs.match(/data-at="([\d.]+)"/)?.[1] ?? 0),
    author: body.match(/<strong>([^<]+)<\/strong>/)[1],
    addresses: [...body.matchAll(/class="sw-address"[^>]*>([^<]+)</g)].map(row => row[1]),
    text: body.match(/class="sw-words"[^>]*>([^<]+)</)[1],
    ref: meta.match(/class="sw-ref">([^<]*)</)?.[1] ?? '',
    time: meta.match(/<time[^>]*>([^<]+)</)[1],
    checks: [...meta.matchAll(/data-status="(\w+)"([^>]*)>([^<]+)</g)].map(([, status, data, label]) => ({
      status, label, hidden: /\bhidden\b/.test(data),
      at: Number(data.match(/data-at="([\d.]+)"/)?.[1] ?? 0),
      until: Number(data.match(/data-until="([\d.]+)"/)?.[1] ?? Infinity)
    }))
  }));
}

function transcript(chat) {
  const plain = chat.split('class="composer"')[0]
    .replace(/<svg\b[\s\S]*?<\/svg>|<\/?(?:span|code|mark)\b[^>]*>/g, '');
  const rows = [...plain.matchAll(/<(p|div)\b([^>]*)>([^<]+)<\/\1>/g)].map(([, , attrs, text]) => ({
    text, at: Number(attrs.match(/data-at="([\d.]+)"/)?.[1] ?? 0)
  }));
  const time = text => {
    const row = rows.find(row => row.text === text);
    assert.ok(row, text);
    return row.at;
  };
  return { messages: bubbles(chat), time };
}

for (const [lang, path] of Object.entries(routes)) {
  const [backend, ios] = lang === 'cs' ? ['Jarda', 'Chose'] : ['Bob', 'Alice'];
  const apiAddress = backend.toLowerCase() + '/crm/api';
  const iosAddress = ios.toLowerCase() + '/crm/ios';
  const backendBadge = `<b class="initial backend" aria-hidden="true">${backend[0]}</b>`;
  const iosBadge = `<b class="initial ios" aria-hidden="true">${ios[0]}</b>`;

  test(path + ' uses only the local CRM names and addresses', () => {
    // The independent Omarchy and macOS screenshots use Alice and Bob in every language.
    const html = page(lang)
      .replace(/<section id="desktop"[\s\S]*?<\/section>/g, '');
    if (lang === 'cs') {
      assert.doesNotMatch(html, /(?:alice|bob)\/crm\//i);
      assert.doesNotMatch(html + setupPage(lang), /\b(?:Alice|Bob)/i);
    } else {
      assert.doesNotMatch(html + setupPage(lang), /\b(?:Jard\p{L}*|Chose\b|(?:jarda|chose)\/crm\/)/u);
    }
  });

  test(path + ' leads with Cloud and keeps desktop panels and self-hosting secondary', () => {
    const html = page(lang);
    const text = readFileSync('web/locales/' + lang + '.json', 'utf8');
    const { pricing, omarchy, macos } = JSON.parse(text);
    const primary = [...html.matchAll(/class="btn primary" href="([^"]+)"/g)].map(match => match[1]);
    assert.ok(primary.length >= 1);
    assert.deepEqual(new Set(primary), new Set([`/cloud?lang=${lang}`]));
    const sections = ['how', 'demo', 'direct', 'connect', 'replies', 'encryption', 'desktop', 'omarchy', 'macos', 'pricing', 'faq'].map(id => html.indexOf('id="' + id + '"'));
    assert.ok(sections.every((offset, i) => offset > (sections[i - 1] ?? 0)));
    assert.match(pricing.server, /^(?:Also runs on your server|Běží i na vlastním serveru|Läuft auch auf deinem Server)$/);
    for (const note of [omarchy.requires, macos.requires]) assert.doesNotMatch(note, /\d+\.\d+\.\d+/);
    assert.doesNotMatch(text, /namespace|Namensraum|jmenný prostor|onboard|pair-device/i);
  });

  for (const platform of ['omarchy', 'macos']) {
    test(path + ' includes ' + platform + ' installation links and both views in the shared gallery', () => {
      const html = page(lang);
      const { panel, [platform]: app } = JSON.parse(readFileSync('web/locales/' + lang + '.json', 'utf8'));
      const section = html.split('id="desktop"')[1].split('</section>')[0];
      assert.equal(html.match(/class="plugin-preview"/g).length, 1);
      assert.ok(html.split('<footer>')[1].includes(`href="#${platform}">${app.link}</a>`));
      assert.ok(section.includes(`href="https://github.com/supronivelo/${platform}-suprowire#install">${app.guide || app.install}</a>`));
      const external = platform === 'macos'
        ? 'https://github.com/supronivelo/macos-suprowire/releases/latest'
        : 'https://plugins.omarchy.org/plugin.html?id=supronivelo.suprowire';
      assert.ok(section.includes(`href="${external}"`));
      assert.ok(section.includes(app.requires) && section.includes(panel.caption));
      for (const label of [panel.platform, panel.preview]) {
        assert.ok(section.includes(`role="radiogroup" aria-label="${label}"`));
      }
      assert.match(section, /name="platform" value="omarchy" checked[\s\S]*name="platform" value="macos"/);
      assert.match(section, /name="plugin-view" value="agents" checked[\s\S]*name="plugin-view" value="send"/);
      for (const view of ['agents', 'send']) {
        const file = 'assets/' + platform + '-' + view + '.png';
        const url = '/' + file + '?v=' + digest(file);
        assert.ok(section.includes(`class="${platform} ${view}" href="${url}"`));
        const png = readFileSync(join(out, file));
        const dimensions = `width="${png.readUInt32BE(16)}" height="${png.readUInt32BE(20)}"`;
        assert.ok(section.includes(`src="${url}" ${dimensions} loading="lazy" alt="${app[view + 'Alt']}"`));
      }
    });
  }

  test(path + ' links to the encrypted message and attachment from navigation and pricing without scripts', () => {
    const html = page(lang);
    const { encryption, handoff, accessAnswer, pricing } = JSON.parse(readFileSync('web/locales/' + lang + '.json', 'utf8'));
    const hero = html.split('<section class="hero">')[1].split('</section>')[0];
    const plans = html.split('id="pricing"')[1].split('</section>')[0];
    assert.ok(html.split('</header>')[0].includes(`href="#encryption">${encryption.nav}</a>`));
    assert.ok(hero.includes(handoff.encryption));
    assert.ok(plans.includes(`href="#encryption">${pricing.protect}</a>`));
    const example = html.split('id="encryption"')[1].split('</section>')[0];
    assert.match(handoff.encryption, /post[- ]?quantum|postkvantové|post-quanten/i);
    assert.ok(example.includes(encryption.label));
    assert.ok(example.includes(encryption.title) && example.includes(encryption.accent));
    assert.ok(example.includes('SECURITY.md#end-to-end-encryption'));
    assert.ok(example.includes('https://github.com/supronivelo/suprowire/tree/main/src/bin/suprowire/encryption'));
    assert.ok(example.includes('role="radiogroup" aria-labelledby="mail-views"'));
    assert.match(example, /name="mail-view" value="chat"[\s\S]*name="mail-view" value="server" checked/);
    const route = example.split('class="mail-route">')[1].split('</div>')[0];
    assert.deepEqual(route.split('<span>→</span>').map(side => side.trim()), [
      backendBadge + apiAddress, iosBadge + iosAddress
    ]);
    const [chat, server] = example.split('class="chat-view"')[1].split('class="server-view"');
    assert.ok(chat.includes(`<strong>${encryption.chat}</strong>`));
    assert.ok(server.includes(`<strong>${encryption.server}</strong>`));
    assert.ok(chat.includes(handoff.request) && chat.includes('taskEvents.ts'));
    assert.ok(chat.includes(encryption.file) && chat.includes('class="mail-file-title"'));
    assert.ok(server.includes(encryption.sealed) && server.includes('sw1.bin') && server.includes(encryption.sealedFile));
    assert.ok(!server.includes(handoff.request) && !server.includes('taskEvents.ts'));
    assert.ok(html.includes(accessAnswer));
    assert.match(accessAnswer, /end-to-end|koncově|Ende-zu-Ende/);
    assert.doesNotMatch(accessAnswer, /\d+\.\d+/);
  });

  test(path + ' offers one Cloud plan and links to the open source implementation', () => {
    const html = page(lang);
    const { cloud, pricing, footer, trial, trialTerms } = JSON.parse(readFileSync('web/locales/' + lang + '.json', 'utf8'));
    const header = html.split('</header>')[0];
    const hosted = `href="/cloud?lang=${lang}"`;
    assert.ok(html.includes('<meta name="suprowire-billing" content="preview">'));
    assert.ok(!html.includes('https://cloud.suprowire.dev'));
    for (const id of ['how', 'direct', 'replies', 'desktop', 'faq']) assert.ok(header.includes(`href="#${id}"`));
    assert.ok(header.includes('aria-label="GitHub"'));
    assert.ok(html.includes('class="cloud-plan" id="cloud"'));
    assert.ok(header.includes('href="#encryption"'));
    assert.ok(header.includes(`href="#pricing">${pricing.title}</a>`));
    assert.ok(header.includes(`${hosted}>${cloud.signIn}</a>`));
    const hero = html.split('<section class="hero">')[1].split('</section>')[0];
    assert.ok(hero.includes(`${hosted}><span>${trial}</span>`));
    assert.ok(hero.includes(trialTerms));
    assert.match(trial, /14/);
    assert.match(trialTerms, /14.*5/);
    assert.match(trialTerms, /card|karty|Kreditkarte/i);
    assert.ok(html.includes('href="' + setupPath(lang) + '"'));
    assert.match(html, /Open source/);
    const main = html.replace(/<noscript>[\s\S]*?<\/noscript>/g, '');
    assert.doesNotMatch(main, /href="#start"|#join"|class="setup"|Docker|setup\.js|id="origin"/i);
    const bookmarks = html.match(/<noscript>\s*<div class="setup-bookmarks">([\s\S]*?)<\/div>/)[1];
    for (const id of ['start', 'invite', 'join']) {
      assert.ok(bookmarks.includes(`id="${id}" href="${setupPath(lang)}#${id}"`));
    }
    assert.equal(html.split('id="faq"')[1].match(/<summary>/g).length, 18);
    checkPricing(html, lang, '/cloud?lang=' + lang);
    assert.equal(main.split(`href="${setupPath(lang)}"`).length - 1, 1);
    for (const key of ['organizations', 'manage', 'invite', 'seats', 'upgrade', 'cancellation']) {
      assert.ok(html.includes(`<summary>${cloud[key]}</summary>`));
      assert.ok(html.includes(`<p>${cloud[key + 'Answer']}</p>`));
    }
    assert.match(cloud.inviteAnswer, /e-?mail/i);
    assert.match(cloud.manageAnswer, /suprowire cloud login/);
    assert.doesNotMatch(cloud.manageAnswer, /MCP|\[/);
    assert.match(cloud.cancellationAnswer, /14/);
    assert.doesNotMatch(cloud.cancellationAnswer, /inactive|deaktiv/i);
    // Cloudflare rewrites literal email addresses on the custom domain.
    // Keep FAQ examples identical on Pages and on the production site.
    assert.doesNotMatch(html, /[\w.+-]+@[\w.-]+\.[a-z]{2,}/i);
    assert.match(cloud.inviteAnswer, /Connect a chat|Připojit chat|Chat verbinden/);
    assert.match(cloud.seatsAnswer, /20 USD.*180 USD.*100[., ]000.*10 GB/);
    const bottom = html.split('<footer>')[1].split('</footer>')[0];
    const setupFooter = setupPage(lang).split('<footer>')[1].split('</footer>')[0];
    const grid = section => section.split('<noscript>')[0];
    assert.equal(grid(setupFooter), grid(bottom)
      .replace('href="#top"', `href="${path}"`).replaceAll('href="#', `href="${path}#`));

    assert.ok(bottom.includes('© 2026 Supro Nivelo s.r.o.'));
    for (const [heading, links] of [
      [footer.product, [hosted, 'href="#pricing"', 'href="#encryption"']],
      [footer.help, ['/blob/main/README.md#documentation', 'href="#faq"', '/blob/main/SECURITY.md']],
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
    for (const localized of [html, setupPage(lang)]) {
      assert.ok(localized.includes('<details class="locale">'));
      assert.doesNotMatch(localized, /<select\b/);
      assert.ok(localized.includes(`lang="${lang}" aria-current="page"><span aria-hidden="true">${lang.toUpperCase()}</span>${text.name}`));
    }
    assert.doesNotMatch(html, /{{|data-cs=/);
    const messages = html.match(/id="messages">(.+?)<\/script>/)[1];
    assert.deepEqual(JSON.parse(messages), text.ui);
    for (const file of ['site.js', 'site.css']) assert.ok(html.includes(`"/${file}?v=${digest(file)}"`));
    const image = 'assets/suprowire-share' + (lang === 'en' ? '' : '-' + lang) + '.jpg';
    const jpeg = readFileSync(join(out, image));
    const start = jpeg.indexOf(Buffer.from([0xff, 0xc0]));
    assert.ok(start > 0);
    assert.equal(jpeg.readUInt16BE(start + 5), 630);
    assert.equal(jpeg.readUInt16BE(start + 7), 1200);
    assert.match(text.imageAlt, /Codex.*Claude Code/);
    assert.ok(html.includes(`property="og:image:alt" content="${text.imageAlt}"`));
    assert.ok(html.includes(`name="twitter:image:alt" content="${text.imageAlt}"`));
    for (const tag of ['property="og:image"', 'name="twitter:image"']) {
      assert.ok(html.includes(`${tag} content="${origin}/${image}?v=${digest(image)}"`));
    }
  });

  test(path + ' uses one six-step player for autoplay and the reduced-motion reply', () => {
    const { headline, accent, intro, watch, handoff } = JSON.parse(readFileSync('web/locales/' + lang + '.json', 'utf8'));
    const html = page(lang);
    const hero = html.split('<section class="hero">')[1].split('</section>')[0];
    assert.doesNotMatch(html, /agents\.webp|server\.svg|id="play-preview"|class="preview"/);
    assert.ok(hero.includes(`<h1><span>${headline}</span> <em>${accent}</em></h1>`));
    assert.ok(hero.includes(`<p>${intro}</p>`));
    assert.equal(html.match(/class="session (?:linux|mac)"/g).length, 2);
    assert.equal(hero.match(/class="sw-bubble(?: sw-out)?"/g).length, 8);
    assert.equal(html.match(/id="run-handoff"/g).length, 1);
    assert.ok(hero.includes(`id="run-handoff" aria-controls="demo" hidden>`));
    assert.ok(hero.includes(`<span>${watch}</span>`));
    for (const side of ['linux', 'mac']) {
      assert.ok(hero.includes(`data-side="${side}" aria-controls="${side}-chat" disabled`));
      assert.ok(hero.includes(`id="${side}-chat" class="conversation"`));
    }
    const [, at, reply] = hero.match(/data-overview data-start="[\d.]+" data-seek="([\d.]+)">([^<]+)/);
    assert.equal(reply, handoff.reply);
    assert.ok(hero.includes(handoff.summary));
    const { linux, mac } = handoffDemo(lang);
    for (const chat of [linux, mac]) {
      const shown = bubbles(chat).filter(row => row.at <= Number(at));
      assert.deepEqual(shown.map(row => row.text), [handoff.request, handoff.ready]);
    }
    assert.ok(hero.includes('NotificationRouter.swift') && hero.includes('xcodebuild test'));
  });

  test(path + ' illustrates direct communication and three setup steps with the same project', () => {
    const html = page(lang);
    const { journey, handoff, connect } = JSON.parse(readFileSync('web/locales/' + lang + '.json', 'utf8'));
    const direct = html.split('id="direct"')[1].split('</section>')[0];
    for (const value of [...Object.values(journey), backend, ios, 'Codex', 'Claude Code']) assert.ok(direct.includes(value));
    const legend = direct.split('<figcaption')[1].split('</figcaption>')[0];
    assert.ok(legend.includes(journey.from) && legend.includes(journey.direct));
    assert.doesNotMatch(direct, /Slack|<button|class="session/);
    const setup = html.split('id="connect"')[1].split('</section>')[0];
    assert.equal(setup.match(/<li>/g).length, 3);
    for (const text of [...Object.values(connect), apiAddress, iosAddress, handoff.rules, handoff.approvalRule]) {
      assert.ok(setup.includes(text), text);
    }
    assert.ok(setup.replace(/<\/?code>/g, '').includes(handoff.askIos));
    assert.match(setup, /taskEvents\.ts/);
  });

  test(`${path} shows ${backend}’s Codex and ${ios}’s Claude Code desktop sessions`, () => {
    const { html, handoff, receipts, ui, section, header, linux, mac } = handoffDemo(lang);
    const [, apiPerson, iosPerson] = header.split('class="person"');
    for (const [person, chat, name, role, app] of [
      [apiPerson, linux, backend, 'Backend', 'Codex Desktop'],
      [iosPerson, mac, ios, 'iOS', 'Claude Code'],
    ]) {
      assert.ok(person.includes(`<strong>${name} <span>${role}</span></strong>`) && person.includes(app));
      const avatar = `assets/${name.toLowerCase()}.svg`;
      const profile = chat.match(/class="profile">([\s\S]*?)<\/div>/)[1];
      assert.ok(person.includes(`src="/${avatar}"`), `${name} route avatar`);
      assert.ok(profile.includes(name) && profile.includes(`src="/${avatar}"`), `${name} sidebar profile`);
      assert.match(readFileSync(join(out, avatar), 'utf8'), /<svg\b/);
    }
    const { automaticAnswer } = JSON.parse(readFileSync('web/locales/' + lang + '.json', 'utf8'));
    assert.ok(automaticAnswer.includes(ios) && html.includes(automaticAnswer));
    assert.match(html, /href="#how"/);
    assert.ok(html.includes(`<a href="https://omarchy.org/">Omarchy Linux</a> ${handoff.favorite}`));
    assert.doesNotMatch(html.split('id="faq"')[0], /\/orders|class="scenarios"|class="team-example"/);
    for (const label of ['play', 'resume', 'pause', 'replay', 'watchSteps', 'next']) assert.ok(ui[label]);
    assert.match(header, /class="desktops"/);
    assert.doesNotMatch(section, /iPhone|class="(?:phones|status-bar|notice)"|suprowire_(?:send|incoming|respond|reply)/i);
    assert.match(handoff.example, /desktop/i);
    assert.ok(header.includes(handoff.example));
    assert.ok(handoff.summary.includes(backend) && handoff.summary.includes('Claude Code'));

    const backendTitle = { en: 'Implement alerts', de: 'Hinweise einbauen', cs: 'Implementace upozornění' }[lang];
    for (const [chat, label, title, folder, placeholder] of [
      [linux, `${backend} · Codex Desktop`, backendTitle, 'crm-api', handoff.composerCodex],
      [mac, `${ios} · Claude Code`, '@' + iosAddress, 'crm-ios', handoff.composerClaude],
    ]) {
      assert.ok(chat.includes(`role="region" aria-label="${label}"`));
      assert.ok(chat.match(/<h3\b[^>]*>([\s\S]*?)<\/h3>/)[1].includes(title));
      const sidebar = chat.split('class="sidebar"')[1].split('<h3>')[0];
      assert.ok(sidebar.includes(title) && sidebar.includes(folder) && sidebar.includes(handoff.search));
      const composer = chat.split('class="composer" aria-hidden="true"')[1];
      assert.ok(composer.includes(placeholder) && composer.includes(handoff.model));
    }
    for (const [chat, address] of [[linux, apiAddress], [mac, iosAddress]]) {
      assert.ok(chat.split('class="threads"')[1].split('</div>')[0].includes('@' + address));
      assert.ok(chat.split('<h3>')[1].split('</h3>')[0].includes('@' + address));
    }
    assert.ok(linux.includes('href="#omarchy">Omarchy Linux') && mac.includes('href="#macos">Mac mini'));
    assert.ok(linux.includes(handoff.modelEffort));
    assert.ok(html.includes(readFileSync('src/bin/suprowire/mcp/bubble.css', 'utf8')));
    assert.match(html, /id="receipts"/);
    assert.ok(html.includes(`<summary>${receipts.title}</summary>`));
    for (const label of Object.values(receipts)) assert.ok(html.includes(`>${label}<`), label);
  });

  test(path + ' pairs four desktop messages and shows delivery checks only to the sender', () => {
    const { handoff, receipts, linux, mac } = handoffDemo(lang);
    assert.ok(handoff.askIos.includes(iosAddress));
    for (const key of ['releasePrompt', 'releaseRequest', 'pending']) assert.ok(handoff[key].includes(ios), key);
    const codex = bubbles(linux);
    const claude = bubbles(mac);
    const texts = [handoff.request, handoff.ready, handoff.releaseRequest, handoff.pending];
    for (const messages of [codex, claude]) {
      assert.deepEqual(messages.map(row => row.text), texts);
      // Short references are local to the receiving chat.
      const codes = messages.filter(row => !row.outgoing).map(({ ref }) => {
        assert.match(ref, /^SuproWire · #[1-9]\d*$/);
        return Number(ref.split('#')[1]);
      });
      assert.equal(codes[1], codes[0] + 1);
    }
    for (let i = 0; i < texts.length; i++) {
      const [from, to, sender, receiver] = i % 2 === 0
        ? [apiAddress, iosAddress, codex[i], claude[i]]
        : [iosAddress, apiAddress, claude[i], codex[i]];
      assert.ok(sender.outgoing && !receiver.outgoing);
      assert.equal(sender.author, receipts.you);
      assert.equal(receiver.author, from === apiAddress ? 'api' : 'ios');
      assert.deepEqual(sender.addresses, [from, '→ ' + to]);
      assert.deepEqual(receiver.addresses, [from]);
      assert.match(sender.time, /^\d{2}:\d{2}$/);
      assert.equal(sender.time, receiver.time);
      assert.equal(sender.ref, '');
      assert.deepEqual(receiver.checks, []);
      const [sent, delivered, read] = sender.checks;
      assert.deepEqual(sender.checks.map(check => check.status), ['sent', 'delivered', 'read']);
      assert.deepEqual(sender.checks.map(check => check.label), [receipts.sent, receipts.delivered, receipts.read]);
      assert.deepEqual(sender.checks.map(check => check.hidden), [true, true, false]);
      assert.ok(sent.at <= sender.at && sender.at < receiver.at);
      assert.equal(sent.until, receiver.at);
      assert.equal(delivered.at, receiver.at);
      assert.ok(delivered.at < read.at);
      assert.equal(delivered.until, read.at);
      assert.equal(read.until, Infinity);
    }
    assert.ok(!linux.includes(handoff.rules) && !linux.includes(handoff.approval));
    assert.ok(!mac.includes(handoff.prompt) && !mac.includes(handoff.releasePrompt));
  });

  test(path + ' shows both edits, notification targets and readable captions in the active chat', () => {
    const { handoff, section, linux, mac } = handoffDemo(lang);
    const steps = [...section.matchAll(/data-start="([\d.]+)" data-seek="([\d.]+)">([^<]+)<\/button>/g)];
    assert.deepEqual(steps.map(step => step[3]), ['Backend', handoff.privacy, 'iOS', handoff.tests, handoff.reply, handoff.release]);
    assert.equal(handoff.privacy, { cs: 'Šifrování', de: 'Verschlüsselung', en: 'Encryption' }[lang]);
    assert.match(section, /class="chapters" role="group" aria-labelledby="workflow-title"/);
    assert.doesNotMatch(section, /class="simulator"|class="narration" aria-live/);
    assert.match(section, /class="announcement" aria-live="polite" aria-atomic="true"><\/span>/);
    for (const key of ['prompt', 'edited', 'prepared', 'askIos', 'releasePrompt']) {
      assert.ok(linux.includes(handoff[key]), key);
    }
    for (const key of ['rules', 'approvalRule', 'understood', 'parse', 'running', 'passed', 'approval']) {
      assert.ok(mac.includes(handoff[key]), key);
    }
    assert.match(linux, /taskEvents\.ts[\s\S]*task\.assigned[\s\S]*task\.overdue/);
    assert.match(mac, /NotificationRouter\.swift[\s\S]*\.assigned, \.overdue:[\s\S]*openTask\(alert\.taskId\)[\s\S]*xcodebuild test/);
    const rows = [...mac.matchAll(/>([^<]+) → (#\d+ · [^<]+)<\/div>/g)];
    assert.deepEqual(rows.map(row => row.slice(1)), [
      [handoff.assigned, '#42 · ' + handoff.task], [handoff.overdue, '#37 · ' + handoff.lateTask]
    ]);

    const timings = [...section.matchAll(/<p data-view="(\w+)"(?: data-at="([\d.]+)")?(?: data-until="([\d.]+)")?[^>]*>([^<]+)<\/p>/g)];
    const end = Number(steps.at(-1)[2]);
    assert.deepEqual(timings.map(row => row[4]), handoff.captions);
    assert.deepEqual(timings.map(row => row[1]), ['linux', 'linux', 'linux', 'mac', 'mac', 'mac', 'linux', 'linux', 'mac']);
    assert.equal(timings[0][2], undefined);
    assert.equal(timings.at(-1)[3], undefined);
    for (const [i, [, , start, stop, caption]] of timings.entries()) {
      if (i) assert.equal(start, timings[i - 1][3]);
      assert.ok(Number(stop ?? end) - Number(start ?? 0) >= 2.5, caption);
      assert.ok(caption.length <= 16 * (Number(stop ?? end) - Number(start ?? 0)), caption);
    }
  });

  test(path + ' follows the same encrypted task through delivery and links to the full project', () => {
    const { handoff, section, header } = handoffDemo(lang);
    const transfer = header.split('class="transfer"')[1];
    assert.ok(transfer.includes(handoff.request) && transfer.includes(handoff.server));
    assert.ok(transfer.includes(handoff.encryption));
    assert.match(transfer, /class="transfer-file".*taskEvents\.ts/);
    assert.equal(section.match(/class="attachment-count"/g).length, 2);
    assert.equal(section.split(`title="${handoff.attachment}"`).length, 3);
    assert.equal((header.match(/class="packet(?: back)?"[^>]*><svg [^>]+><use href="#lock"/g) || []).length, 4);
    const source = page(lang).split('id="faq"')[1].split('class="release"')[1].split('</a>')[0];
    assert.ok(source.includes('https://github.com/supronivelo/suprowire/releases/tag/'));
    assert.match(source, /Open source .*Apache 2\.0/);
    assert.ok(page(lang).includes('href="https://github.com/supronivelo/suprowire"'));
  });

  test(path + ' shares one project address and returns each reply to the originating chat without scripts', () => {
    const html = page(lang);
    const { replies, receipts } = JSON.parse(readFileSync('web/locales/' + lang + '.json', 'utf8'));
    assert.ok(handoffDemo(lang).linux.split('class="threads"')[1].split('</div>')[0].includes(replies.main));
    assert.equal(html.match(/id="replies"/g).length, 1);
    const project = html.split('id="replies"')[1].split('id="encryption"')[0];
    const faq = html.split('id="faq"')[1];
    assert.ok(faq.includes(`<summary>${replies.faq}</summary>`));
    assert.ok(faq.includes(`href="#replies">${replies.example}`));
    assert.ok(project.includes(replies.lead) && project.includes(replies.back));
    assert.ok(project.includes(`<small>${replies.role}</small><code>${apiAddress}</code>`));
    assert.doesNotMatch(project, /\{(?:main|alerts|login|address)\}|data-at=|<script/);
    assert.equal(project.match(/name="project-chat"/g).length, 3);
    assert.equal(project.match(/ checked>/g).length, 1);
    for (const id of ['main', 'alerts', 'login']) {
      const radio = `name="project-chat" value="${id}" aria-controls="thread-${id}"`;
      assert.ok(project.includes(radio + (id === 'alerts' ? ' checked>' : '>')));
      const chat = project.split(`id="thread-${id}"`)[1].split('</section>')[0];
      const title = chat.split('</h3>')[0];
      assert.ok(title.includes(replies[id]) && title.includes('@' + apiAddress));
      const messages = bubbles(chat);
      assert.equal(messages.length, id === 'main' ? 1 : 2);
      const received = messages.at(-1);
      assert.deepEqual(received.addresses, [iosAddress]);
      assert.equal(received.text, replies.received[id]);
      assert.match(received.ref, /^SuproWire · #\d+$/);
      assert.equal(received.checks.length, 0);
      if (id === 'main') {
        assert.ok(chat.includes(replies.incoming));
      } else {
        const sent = messages[0];
        assert.deepEqual(sent.addresses, [apiAddress, '→ ' + iosAddress]);
        assert.equal(sent.text, replies.questions[id]);
        assert.equal(sent.author, receipts.you);
        assert.equal(sent.checks.length, 1);
        assert.equal(sent.checks[0].status, 'read');
        assert.equal(chat.includes('class="attachment-count"'), id === 'alerts');
      }
    }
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
    const [invite, join] = setup.split('class="teammates"')[1].split('<article id="join">');
    assert.ok(invite.includes(iosBadge) && invite.includes(`<h3>${ios} · Claude Code</h3><code>${iosAddress}</code>`));
    assert.ok(join.includes(backendBadge) && join.includes(`<h3>${backend} · Codex</h3><code>${apiAddress}</code>`));
    assert.ok(join.includes(iosAddress));
    assert.doesNotMatch(setup, /@\w+\/crm\/ios/);
    assert.match(setup, /name="mode" value="remote" checked/);
    assert.match(setup, /name="mode" value="docker"/);
    assert.match(setup, /href="#join"/);
    const visibility = {
      en: /team can contact [^<]* by default[^<]*private address/,
      cs: /kolegové z týmu [^<]*rovnou psát[^<]*soukromou adresu/,
      de: /Team [^<]*standardmäßig anschreiben[^<]*private Adresse/,
    };
    assert.match(setup.split('id="invite"')[1].split('class="teammates"')[0], visibility[lang]);
    const prompt = invite.split('id="invite-prompt">')[1].split('</p>')[0];
    assert.match(prompt, /\bcrm\b.*\bios\b/);
    assert.ok(prompt.includes(lang === 'cs' ? 'Jardu' : backend));
    assert.match(join, /id="join-prompt">[^<]*\bapi\b/);
    assert.doesNotMatch(setup, /id="(?:invite|join)-prompt">[^<]*(?:\bshare\b|zpřístupni|gib [^<]*frei)/i);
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

test('Bob sends the release request only after the results and Alice retains the decision', () => {
  const { handoff, section, linux, mac } = handoffDemo('en');
  const steps = [...section.matchAll(/data-start="([\d.]+)" data-seek="([\d.]+)"/g)];
  const [, , , tests, reply, release] = steps.map(row => Number(row[2]));
  const views = [...section.matchAll(/<p data-view="(\w+)"(?: data-at="([\d.]+)")?/g)];
  const active = time => views.findLast(row => Number(row[2] ?? 0) <= time)[1];
  assert.deepEqual(steps.map(row => active(Number(row[2]))), ['linux', 'linux', 'mac', 'mac', 'linux', 'mac']);

  const codex = transcript(linux);
  const claude = transcript(mac);
  const [send, result, ask, pending] = codex.messages.map(row => row.at);
  const [request, respond, decision, wait] = claude.messages.map(row => row.at);

  // A draft disappears from the composer at the same moment it enters the transcript.
  const drafts = [...linux.matchAll(/<span class="draft" data-at="([\d.]+)" data-until="([\d.]+)" hidden>([^<]+)<\/span>/g)];
  assert.deepEqual(drafts.map(row => row[3]), [handoff.askIos, handoff.releasePrompt]);
  for (const [, start, stop, text] of drafts) {
    assert.ok(Number(start) < Number(stop));
    assert.equal(Number(stop), codex.time(text));
    assert.equal(active(Number(start)), 'linux');
  }
  assert.ok(codex.time(handoff.prepared) < Number(drafts[0][1]));
  assert.ok(codex.time(handoff.askIos) < send);
  assert.equal(Number(drafts[1][1]), Number(steps.at(-1)[1]));

  // The lock travels only while the matching message is in transit.
  const packets = [...section.matchAll(/class="packet( back)?"[^>]*data-at="([\d.]+)" data-until="([\d.]+)"/g)];
  const deliveries = [
    ['linux', send, request],
    ['mac', respond, result],
    ['linux', ask, decision],
    ['mac', wait, pending]
  ];
  assert.equal(packets.length, deliveries.length);
  for (const [i, [sender, start, arrival]] of deliveries.entries()) {
    const [, back, from, until] = packets[i];
    assert.equal(back ? 'mac' : 'linux', sender);
    assert.equal(Number(from), start);
    assert.equal(Number(until), arrival);
    assert.ok(start < arrival);
    assert.equal(active(start), sender);
  }

  // Keep the receiver on screen for each handoff, ending on Alice’s approval.
  assert.equal(active(request), 'mac');
  assert.equal(active(result), 'linux');
  assert.equal(active(decision), 'mac');

  // Alice’s earlier instructions are visible before Bob’s first request.
  assert.equal(claude.time(handoff.rules + ' ' + handoff.approvalRule), 0);
  assert.equal(claude.time(handoff.understood), 0);
  assert.ok(mac.indexOf(handoff.rules) < mac.indexOf(handoff.understood));
  assert.ok(mac.indexOf(handoff.understood) < mac.indexOf(handoff.request));
  const firstIosView = Number(views.find(row => row[1] === 'mac')[2]);
  assert.ok(send < firstIosView && firstIosView < request);
  const parse = claude.time(handoff.parse);
  const edit = claude.time('NotificationRouter.swift');
  const run = claude.time('xcodebuild test');
  const first = Number(mac.match(/class="test-run" data-at="([\d.]+)"/)[1]);
  const second = claude.time(handoff.overdue + ' → #37 · ' + handoff.lateTask);
  assert.ok(request < parse && parse <= edit && edit < run);
  assert.ok(run < first && first < second && second <= claude.time(handoff.passed));
  assert.ok(claude.time(handoff.passed) <= tests && tests < respond);
  // A reply acknowledges the original request. Bob acknowledges both
  // responses without sending extra messages into the conversation.
  const readAt = message => message.checks.find(check => check.status === 'read').at;
  assert.equal(readAt(codex.messages[0]), respond);
  assert.ok(result < readAt(claude.messages[1]) && readAt(claude.messages[1]) <= reply);
  assert.ok(reply < Number(drafts[1][1]) && codex.time(handoff.releasePrompt) < ask);
  assert.ok(decision < wait);
  assert.equal(readAt(codex.messages[2]), wait);
  assert.ok(pending < readAt(claude.messages[3]) && readAt(claude.messages[3]) <= release);
  const approval = claude.time(handoff.approval);
  assert.ok(pending <= approval && approval <= release);
  assert.equal(active(approval), 'mac');
});

test('reading earlier messages survives new cues and resizing until the reader returns or seeks', () => {
  const script = readFileSync('web/site.js', 'utf8');
  const helper = script.match(/function followConversation\([\s\S]*?\n}/)[0];
  class ResizeObserver {
    constructor(callback) { this.callback = callback; }
    observe(element) { element.resize = () => this.callback([{ target: element }]); }
  }
  const follow = runInNewContext('(' + helper + ')', { ResizeObserver });
  let position = 400;
  const chat = {
    scrollHeight: 710, clientHeight: 310,
    get scrollTop() { return position; },
    set scrollTop(value) { position = Math.min(value, this.scrollHeight - this.clientHeight); },
    addEventListener(event, handler) { this[event] = handler; }
  };
  const update = follow(chat);
  assert.equal(chat.tabIndex, 0);
  // The programmatic scroll event can arrive while a sliding row extends
  // the scroll area. The next wrapped line in the draft must stay pinned.
  chat.scrollHeight += 60;
  update();
  chat.scrollHeight += 45;
  chat.scroll();
  chat.scrollHeight -= 45;
  chat.clientHeight -= 22;
  chat.resize();
  assert.equal(chat.scrollTop, chat.scrollHeight - chat.clientHeight);

  chat.scrollTop = 90;
  chat.scroll();
  chat.scrollHeight += 180;
  update();
  assert.equal(chat.scrollTop, 90);
  chat.clientHeight -= 40;
  chat.resize();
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

test('the encryption chapter stops with the lock beside the relay and only ciphertext visible', () => {
  const { header } = handoffDemo('en');
  const [, at, until] = header.match(/class="transfer" data-at="([\d.]+)" data-until="([\d.]+)"/);
  const [, start, stop] = header.match(/class="relay-name" data-at="([\d.]+)" data-until="([\d.]+)"/);
  const steps = [...header.matchAll(/data-start="([\d.]+)" data-seek="([\d.]+)"/g)];
  const seek = Number(steps[1][2]);
  assert.ok(Number(start) <= seek && seek < Number(stop));
  // The keyframe at 65% puts the fully visible lock just beyond the logo.
  const [, sent, delivered] = header.match(/class="packet"[^>]+data-at="([\d.]+)" data-until="([\d.]+)"/);
  const progress = (seek - Number(sent)) / (Number(delivered) - Number(sent));
  assert.ok(Math.abs(progress - .65) < .001);
  const helper = readFileSync('web/site.js', 'utf8').match(/function showTransfer\([\s\S]*?\n}/)[0];
  const values = {};
  const draw = runInNewContext('(' + helper + ')')({
    dataset: { at, until },
    querySelector: () => ({ dataset: { at: start, until: stop } }),
    style: { setProperty: (key, value) => { values[key] = value; } }
  });
  for (const time of [seek, Number(start), Number(stop) - .01]) {
    draw(time);
    assert.equal(values['--sealed'], 1);
    assert.equal(values['--visible'], 1);
  }
  for (const time of [Number(until) - .35, Number(at) + .35]) {
    draw(time);
    assert.equal(values['--sealed'], 0);
    assert.equal(values['--visible'], 1);
  }
});

test('playback works in a landscape viewport shorter than the chats', () => {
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
});

test('the last frame loops only during active playback and still accepts a manual pause', () => {
  const script = readFileSync('web/site.js', 'utf8');
  const helper = script.match(/function handoffState\([\s\S]*?\n}/)[0];
  const state = runInNewContext('(' + helper + ')');
  const waiting = state(47, 47, false, true);
  assert.equal(waiting.running, true);
  assert.equal(waiting.action, 'pause');
  const paused = state(47, 47, true, true);
  assert.equal(paused.running, false);
  assert.equal(paused.action, 'replay');
  assert.equal(state(47, 47, false, false).running, false);
  assert.equal(state(47, 47, true, false).running, false);
});

// Run the actual early language selector with browser preferences and a simulated menu.
function navigate(path, languages, saved, choice) {
  const lang = Object.keys(routes).find(key => routes[key] === new URL(path, origin).pathname);
  const html = page(lang);
  const links = Array.from(html.matchAll(/hreflang="(.*?)" href="(.*?)"/g), ([, hreflang, href]) => ({ hreflang, href }));
  let result = new URL(path, origin);
  const goto = url => { result = url; };
  const menu = {
    querySelector: () => ({ focus() {} }),
    querySelectorAll: () => [],
    addEventListener(event, fn) {
      if (choice && event === 'click') fn({ preventDefault() {}, target: { closest: () => ({ lang: choice }) } });
    },
  };
  runInNewContext(html.match(/<script>([\s\S]*?)<\/script>/)[1], {
    URL, navigator: { languages },
    location: { href: result.href, replace: goto, assign: goto },
    history: { replaceState: (state, title, url) => goto(url) },
    localStorage: saved === false ? null : { getItem: () => saved, setItem: (key, value) => { saved = value; } },
    window: { addEventListener() {} },
    document: {
      documentElement: { lang }, querySelectorAll: () => links, querySelector: () => menu,
      addEventListener(event, fn) { if (event === 'DOMContentLoaded') fn(); },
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

test('chapter jumps finish chat entries and scrolling without disturbing live cues', () => {
  const script = readFileSync('web/site.js', 'utf8');
  const helper = script.match(/function finishChatEntries\([\s\S]*?\n}/)[0];
  const finishEntries = runInNewContext('(' + helper + ')');
  const finished = [];
  finishEntries({
    getAnimations({ subtree }) {
      assert.equal(subtree, true);
      return [
        { animationName: 'receive' }, { animationName: 'reveal-line' },
        { animationName: 'pulse' }, { animationName: 'handoff' }, { id: 'chat-slide' },
      ].map(animation => ({ ...animation, finish() { finished.push(this.animationName ?? this.id); } }));
    },
  });
  assert.deepEqual(finished, ['receive', 'reveal-line', 'chat-slide']);
});
