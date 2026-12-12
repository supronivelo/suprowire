// Inlined before the first paint. Only the English homepage negotiates a language.
const redirecting = (() => {
  const current = document.documentElement.lang;
  const paths = new Map();
  for (const link of document.querySelectorAll('link[hreflang]')) {
    if (link.hreflang !== 'x-default') paths.set(link.hreflang, new URL(link.href).pathname);
  }
  const key = 'suprowire.language';
  const url = new URL(location.href);
  const legacy = url.searchParams.get('lang');
  if (legacy !== null) url.searchParams.delete('lang');

  if (current === 'en') {
    let saved;
    try {
      saved = localStorage.getItem(key);
    } catch { /* Storage is optional. */ }
    const browser = (navigator.languages || [navigator.language]).map(tag => tag.toLowerCase().split('-')[0]);
    const preferred = [legacy, saved, ...browser].find(code => paths.has(code));
    if (preferred && preferred !== current) {
      url.pathname = paths.get(preferred);
      location.replace(url);
      return true;
    }
  }
  if (legacy !== null) history.replaceState(history.state, '', url);

  document.addEventListener('DOMContentLoaded', () => {
    const select = document.querySelector('#lang');
    window.addEventListener('pageshow', () => { select.value = current; });
    select.addEventListener('change', () => {
      const next = new URL(location.href);
      next.pathname = paths.get(select.value);
      try {
        localStorage.setItem(key, select.value);
      } catch {
        // Override browser detection for this navigation even when storage is blocked.
        if (select.value === 'en') next.searchParams.set('lang', 'en');
      }
      location.assign(next);
    });
  });
  return false;
})();
