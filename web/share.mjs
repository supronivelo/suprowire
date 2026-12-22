// Optional development tool. Capture the built homepage on localhost.
// Ordinary site builds only need the resulting JPEGs, not Playwright.
import { createRequire } from 'node:module';
import { readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const locales = readdirSync(new URL('locales/', import.meta.url)).filter(file => /^[a-z]{2}\.json$/.test(file));
const { chromium } = createRequire(import.meta.url)('playwright');
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM_PATH });
try {
  const page = await browser.newPage({ viewport: { width: 1200, height: 630 }, locale: 'en', reducedMotion: 'reduce' });
  for (const file of locales) {
    const lang = file.slice(0, 2);
    await page.goto('http://127.0.0.1:4317/' + (lang === 'en' ? '?lang=en' : lang));
    // Keep the task, the returned reply and both test results from the
    // opening frame. Leave room for legible text at social preview sizes.
    await page.addStyleTag({ content: `
      .site-header { border: 0 }
      .site-header .bar { height: 94px; justify-content: center }
      .bar .brand { font-size: 34px; gap: 12px }
      .bar .brand img { width: 48px; height: 48px }
      .bar .actions, .bar nav, .intro p, #handoff > :not(.workspace), main > :not(.hero),
      footer, .person > img, .person strong, .session .sidebar, .composer, .environment,
      .conversation > :not(.sw-bubble, .test-run, .instruction:first-child),
      .conversation > .sw-out, .mac .instruction, .sw-meta { display: none }
      .hero { padding: 0; height: 536px; background: linear-gradient(white, #e2edff) }
      .intro h1 { font-size: 63px; line-height: 1.03 }
      .intro h1 span, .intro h1 em { display: block }
      #handoff { width: 1080px }
      #handoff::before { mask-image: linear-gradient(transparent, black 64%) }
      .route { padding: 18px 24px 14px; gap: 36px }
      .route .person small { gap: 10px; font-size: 25px; letter-spacing: -.03em; font-weight: 640; color: var(--ink) }
      .route .person small img, .route .relay img { width: 36px; height: 36px }
      .desktops { gap: 28px }
      .workspace[data-view] .session { border-radius: 18px; font-size: 21px; height: auto; grid-template: 44px auto / minmax(0, 1fr) }
      .collapsed { display: flex; align-items: center }
      .session h3 { font-size: 18px; padding-inline: 22px }
      .workspace[data-overview] .conversation { gap: 14px; padding: 16px 21px 19px; justify-content: center }
      .workspace[data-view] .conversation :is(.instruction, .sw-bubble) { padding: 10px 16px; max-width: 100%; line-height: 1.34 }
      .sw-author { font-size: 16px; gap: 8px; margin-bottom: 5px }
      .sw-address { font-size: 15px }
      .sw-robot { transform: none; margin: 0 }
      .test-run { font-size: 19px; margin-left: 9px }
      .test-run .icon { width: 23px; height: 23px }
    ` });
    await page.evaluate(async () => {
      await document.fonts.ready;
      await Promise.all([...document.querySelectorAll('.brand img, #demo img')].map(img => img.decode()));
    });
    const demo = page.locator('#demo[data-overview]');
    const bottom = await demo.evaluate(el => el.getBoundingClientRect().bottom);
    if (bottom > 610 || await page.locator('html').getAttribute('lang') !== lang) {
      throw new Error('Review the card layout or language for ' + lang + ' (' + bottom + 'px)');
    }
    const card = await page.locator('meta[property="og:image"]').getAttribute('content');
    const filename = new URL(card).pathname.split('/').at(-1);
    if (!/^suprowire-share(-[a-z]{2})?\.jpg$/.test(filename)) throw new Error('Unexpected image name');
    const path = fileURLToPath(new URL('assets/' + filename, import.meta.url));
    await page.screenshot({ path, type: 'jpeg', quality: 94 });
    console.log(filename, '1200 × 630');
  }
} finally {
  await browser.close();
}
