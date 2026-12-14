// The iframe has no network access. Only its host can look up an exact receipt.
(() => {
  const select = selector => document.querySelector(selector);
  const incoming = bubble('#incoming');
  const outgoing = bubble('#outgoing', select('#to'));
  const receipt = select('.sw-receipt');
  const words = {
    en: { you: 'You', sent: 'Sent', delivered: 'Delivered', read: 'Read', refresh: 'Refresh status', more: 'Show more', less: 'Show less' },
    cs: { you: 'Ty', sent: 'Odesláno', delivered: 'Doručeno', read: 'Přečteno', refresh: 'Obnovit stav', more: 'Zobrazit více', less: 'Skrýt' },
    de: { you: 'Du', sent: 'Gesendet', delivered: 'Zugestellt', read: 'Gelesen', refresh: 'Status aktualisieren', more: 'Mehr anzeigen', less: 'Weniger anzeigen' },
  };
  let language = words.en;
  let ready = false;
  let canRefresh = false;
  let intersecting = false;
  let visible = false;
  let retryAfter = 0;
  let lastCheck = 0;
  let status;
  let sequence = 1;
  let pending, timer;
  // Use the original send time so replaying a transcript cannot start a
  // fresh two-minute polling period.
  const offsets = [1000, 3000, 7000, 15000, 30000, 60000, 120000];
  let checks = [];
  const readHistory = 'suprowire:read:v1';
  const readLimit = 1024;

  function post(method, params, id) {
    parent.postMessage({ jsonrpc: '2.0', method, params, ...(id ? { id } : {}) }, '*');
  }

  function context(ctx) {
    const style = document.documentElement.style;
    if (ctx?.theme === 'light' || ctx?.theme === 'dark') {
      style.colorScheme = ctx.theme;
      style.backgroundColor = '';
    }
    // Apply just the host's canvas color, never arbitrary styles or URLs.
    const canvas = ctx?.styles?.variables?.['--color-background-primary'];
    if (typeof canvas === 'string') style.backgroundColor = canvas;
    if (!ctx?.locale && (incoming.item || outgoing.item)) return;
    const lang = String(ctx?.locale || navigator.language).split('-')[0].toLowerCase();
    document.documentElement.lang = Object.hasOwn(words, lang) ? lang : 'en';
    language = words[document.documentElement.lang];
    incoming.localize();
    outgoing.localize();
    if (outgoing.item) update({});
  }

  function bubble(selector, to) {
    const root = select(selector);
    const body = select(selector + ' .sw-words');
    const more = select(selector + ' .sw-more');
    const name = select(selector + ' strong');
    const from = select(selector + ' .sw-address');
    const ref = select(selector + ' .sw-ref');
    const stamp = select(selector + ' time');
    let item;

    function localize() {
      stamp.textContent = time(item?.created_at);
      if (!item) return;
      more.textContent = body.classList.contains('collapsed') ? language.more : language.less;
      if (to) name.textContent = language.you;
    }

    more.onclick = () => {
      const collapsed = body.classList.toggle('collapsed');
      more.setAttribute('aria-expanded', String(!collapsed));
      localize();
      size();
    };

    function render(next, reference) {
      if (!next && !item) return;
      if (next?.id !== item?.id || next?.thread_id !== item?.thread_id) {
        body.classList.add('collapsed');
        more.setAttribute('aria-expanded', 'false');
      }
      item = next;
      root.hidden = !item;
      const agent = item?.sender.split('/').pop() || '';
      name.textContent = agent.charAt(0).toUpperCase() + agent.slice(1);
      from.textContent = item?.sender || '';
      if (to) to.textContent = item ? '→ ' + item.recipient : '';
      // Never interpret mail, including filenames, as HTML or Markdown.
      body.textContent = item?.body.replace(/[\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, '') || '';
      const files = item?.attachments?.length ?? item?.attachment_count;
      ref.textContent = item ? [
        to ? '' : 'SuproWire', typeof reference === 'string' ? reference : '',
        Number.isSafeInteger(files) && files > 0 ? '📎 ' + files : '',
      ].filter(Boolean).join(' · ') : '';
      localize();
    }

    function fit() {
      if (item) more.hidden = body.classList.contains('collapsed') && body.scrollHeight <= body.clientHeight + 1;
    }
    return { root, get item() { return item; }, render, localize, fit };
  }

  function size() {
    if (!ready || (!incoming.item && !outgoing.item)) return;
    incoming.fit();
    outgoing.fit();
    post('ui/notifications/size-changed', { height: Math.ceil(document.body.getBoundingClientRect().height) });
  }
  const resize = new ResizeObserver(size);

  function time(value) {
    if (typeof value !== 'string' || !/^\d{4}-\d{2}-\d{2}T/.test(value) || !Number.isFinite(Date.parse(value))) return '';
    return new Date(value).toLocaleTimeString(document.documentElement.lang, { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' });
  }

  // The host may recreate this frame from the original Sent result. Keep
  // only bounded, opaque markers for terminal reads, never mail or addresses.
  async function readMarker(item, save) {
    try {
      const store = window.localStorage;
      if (!store) return;
      const bytes = new TextEncoder().encode(JSON.stringify([item.thread_id, item.id]));
      const hash = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes));
      const key = Array.from(hash, b => b.toString(16).padStart(2, '0')).join('');
      let keys = [];
      // Other frames may share the origin. Bound the input before parsing.
      const raw = store.getItem(readHistory);
      // Each JSON entry takes 64 hex digits, two quotes and a separator.
      if (raw && raw.length <= 1 + 67 * readLimit) {
        try {
          const parsed = JSON.parse(raw);
          if (Array.isArray(parsed) && parsed.length <= readLimit) {
            keys = parsed.filter(k => typeof k === 'string' && /^[a-f0-9]{64}$/.test(k));
          }
        } catch { /* Ignore malformed local data. */ }
      }
      if (save) {
        if (!keys.includes(key)) store.setItem(readHistory, JSON.stringify([...keys.slice(1 - readLimit), key]));
      } else if (ready && keys.includes(key) && item.id === outgoing.item?.id && item.thread_id === outgoing.item.thread_id) {
        update({}, true);
      }
    } catch {
      // Sandboxed frames can deny storage. A visible view still asks the host.
    }
  }

  function update(report, restored = false) {
    // A reply is not a read receipt. A read may arrive without a host handoff.
    if (status !== 'read' && (restored || time(report.read_at))) {
      status = 'read';
      clearTimeout(timer);
      pending = null;
      if (!restored) void readMarker(outgoing.item, true);
    } else if (time(report.delivered_at) && status !== 'read') status = 'delivered';
    receipt.dataset.status = status;
    receipt.textContent = language[status];
    receipt.disabled = !canRefresh || status === 'read' || !!pending;
    receipt.title = receipt.disabled ? '' : language.refresh;
    receipt.setAttribute('aria-label', receipt.disabled ? language[status] : language[status] + '. ' + language.refresh);
  }

  function schedule(appeared = false) {
    clearTimeout(timer);
    if (ready && outgoing.item && !receipt.disabled && visible) {
      const now = Date.now();
      if (now < retryAfter) return;
      while (checks[0] <= now) checks.shift();
      // Skip fast scrolls. A regular check due within a second also covers
      // this appearance. Otherwise check once, even for an old transcript.
      let delay = checks.length ? checks[0] - now : Infinity;
      if (appeared && delay > 1000) {
        // Stagger a screenful of frames sharing one MCP connection.
        const wait = Math.max(250, lastCheck + 1000 - now);
        delay = Math.min(delay, wait + Math.floor(Math.random() * 500));
      }
      if (Number.isFinite(delay)) timer = setTimeout(refresh, delay);
    }
  }

  function refresh() {
    if (!ready || !outgoing.item || receipt.disabled || document.hidden || !visible) return;
    clearTimeout(timer);
    pending = ++sequence;
    receipt.disabled = true;
    post('tools/call', { name: 'suprowire_delivery', arguments: { message_id: outgoing.item.id } }, pending);
    timer = setTimeout(() => finish(null, true), 15000);
  }

  function finish(report, temporary = false) {
    clearTimeout(timer);
    pending = null;
    if (report?.message_id === outgoing.item.id && report.thread_id === outgoing.item.thread_id) {
      retryAfter = 0;
      lastCheck = Date.now();
      update(report);
      schedule();
    } else {
      // No automatic retry in place. Only a later appearance may retry a
      // transient failure. Denials and mismatches require a manual refresh.
      retryAfter = temporary ? Date.now() + 30000 : Infinity;
      checks.length = 0;
      update({});
    }
  }

  receipt.onclick = refresh;
  const onVisibility = new IntersectionObserver(entries => {
    intersecting = entries.at(-1).isIntersecting;
    visibility();
  });
  function visibility() {
    const next = intersecting && !document.hidden && !!outgoing.item;
    if (next === visible) return;
    visible = next;
    if (!pending) schedule(visible);
  }

  function valid(item) {
    return [item?.id, item?.thread_id, item?.body, item?.sender, item?.recipient].every(v => typeof v === 'string' && v);
  }

  function show(result) {
    const { message: item, presentation, message_id } = result?.structuredContent || {};
    const ok = !result?.isError && valid(item);
    const sent = ok && presentation?.direction === 'outgoing' ? item : null;
    const original = presentation?.incoming;
    // The host may show only the final reply. Pair it with this exact incoming
    // message, never with a previous result left in the frame.
    if (sent && valid(original) && original.id === message_id && original.id !== sent.id &&
        original.thread_id === sent.thread_id && original.sender === sent.recipient && original.recipient === sent.sender) {
      incoming.render(original, original.reference);
    } else {
      const received = ok && presentation?.direction === 'incoming' && (message_id === undefined || message_id === item.id);
      incoming.render(received ? item : null, presentation?.reference);
    }
    const previous = outgoing.item;
    outgoing.render(sent, presentation?.reference);
    // Hosts can replay the original result. Never downgrade a newer receipt.
    if (sent && previous && sent.id === previous.id && sent.thread_id === previous.thread_id) {
      update(sent);
      size();
      return;
    }
    clearTimeout(timer);
    pending = null;
    visible = false;
    retryAfter = 0;
    lastCheck = 0;
    if (!incoming.item && !sent) {
      post('ui/notifications/size-changed', { height: 0 });
      return;
    }
    if (sent) {
      status = 'sent';
      const start = Math.min(Date.parse(sent.created_at), Date.now());
      checks = Number.isFinite(start) ? offsets.map(offset => start + offset) : [];
      update(sent);
      if (status !== 'read') void readMarker(sent, false);
      onVisibility.observe(outgoing.root);
    }
    resize.observe(document.body);
    size();
    visibility();
  }

  function receive(event) {
    const rpc = event.data;
    if (event.source !== parent || rpc?.jsonrpc !== '2.0') return;
    if (!ready) {
      if (rpc.id !== 1 || !rpc.result) return;
      ready = true;
      context(rpc.result.hostContext);
      canRefresh = !!rpc.result.hostCapabilities?.serverTools;
      post('ui/notifications/initialized', {});
      return;
    }
    if (pending && rpc.id === pending && !rpc.method) {
      const result = rpc.result;
      const busy = rpc.error?.code === -32000 && rpc.error.message === 'Too many pending calls';
      const code = result?.isError && result.structuredContent?.error?.code;
      finish(rpc.error || result?.isError ? null : result?.structuredContent,
        busy || code === 'network_error' || code === 'storage_unavailable');
    } else if (rpc.method === 'ui/notifications/tool-result') {
      show(rpc.params);
    } else if (rpc.method === 'ui/notifications/host-context-changed') {
      context(rpc.params);
    } else if (rpc.method === 'ui/resource-teardown' || rpc.method === 'ui/notifications/tool-cancelled') {
      if (rpc.method === 'ui/notifications/tool-cancelled') show(null);
      ready = false;
      clearTimeout(timer);
      resize.disconnect();
      onVisibility.disconnect();
      document.removeEventListener('visibilitychange', visibility);
      window.removeEventListener('message', receive);
      if (rpc.method === 'ui/resource-teardown') parent.postMessage({ jsonrpc: '2.0', id: rpc.id, result: {} }, '*');
    }
  }

  document.addEventListener('visibilitychange', visibility);
  window.addEventListener('message', receive);
  post('ui/initialize', {
    protocolVersion: '2026-01-26', appInfo: { name: 'SuproWire', version: '1' },
    appCapabilities: { availableDisplayModes: ['inline'] },
  }, 1);
})();
