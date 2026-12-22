// Inlined before the first paint. Only the English routes negotiate a language.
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
    const menu = document.querySelector('.locale');
    const trigger = menu.querySelector('summary');
    const options = [...menu.querySelectorAll('a')];
    menu.addEventListener('click', event => {
      const option = event.target.closest('a');
      if (!option || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
      event.preventDefault();
      menu.open = false;
      trigger.focus({ preventScroll: true });
      const next = new URL(location.href);
      next.pathname = paths.get(option.lang);
      try {
        localStorage.setItem(key, option.lang);
      } catch {
        // Override browser detection for this navigation even when storage is blocked.
        if (option.lang === 'en') next.searchParams.set('lang', 'en');
      }
      if (option.lang !== current) location.assign(next);
    });
    menu.addEventListener('keydown', event => {
      if (event.key === 'Escape' && menu.open) {
        event.preventDefault();
        menu.open = false;
        trigger.focus();
        return;
      }
      if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) return;
      event.preventDefault();
      menu.open = true;
      const index = options.indexOf(event.target);
      const last = options.length - 1;
      if (event.key === 'Home') options[0].focus();
      if (event.key === 'End') options[last].focus();
      if (event.key === 'ArrowDown') options[index === last ? 0 : index + 1].focus();
      if (event.key === 'ArrowUp') options[index <= 0 ? last : index - 1].focus();
    });
    function dismiss(event) {
      if (menu.open && !menu.contains(event.target)) menu.open = false;
    }
    document.addEventListener('click', dismiss);
    document.addEventListener('focusin', dismiss);
    window.addEventListener('pageshow', () => { menu.open = false; });
  });
  return false;
})();
