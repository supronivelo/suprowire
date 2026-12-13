// The iframe has no network access. Only its host can look up an exact receipt.
(() => {
  const select = selector => document.querySelector(selector);
  const bubble = select('.sw-bubble');
  const receipt = select('.sw-receipt');
  const body = select('#body');
  const more = select('#more');
  const words = {
    en: { you: 'You', sent: 'Sent', delivered: 'Delivered', read: 'Read', refresh: 'Refresh status', more: 'Show more', less: 'Show less' },
    cs: { you: 'Ty', sent: 'Odesláno', delivered: 'Doručeno', read: 'Přečteno', refresh: 'Obnovit stav', more: 'Zobrazit více', less: 'Skrýt' },
    de: { you: 'Du', sent: 'Gesendet', delivered: 'Zugestellt', read: 'Gelesen', refresh: 'Status aktualisieren', more: 'Mehr anzeigen', less: 'Weniger anzeigen' },
  };
  let language = words.en;
  let ready = false;
  let canRefresh = false;
  let visible = false;
  let message, outgoing, status;
  let sequence = 1;
  let pending, timer;
  // Use the original send time so replaying a transcript cannot start a
  // fresh two-minute polling period. No cross-chat browser storage needed.
  const offsets = [1000, 3000, 7000, 15000, 30000, 60000, 120000];
  let checks = [];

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
    if (!ctx?.locale && message) return;
    const lang = String(ctx?.locale || navigator.language).split('-')[0].toLowerCase();
    document.documentElement.lang = Object.hasOwn(words, lang) ? lang : 'en';
    language = words[document.documentElement.lang];
    if (message) {
      more.textContent = body.classList.contains('collapsed') ? language.more : language.less;
      select('time').textContent = time(message.created_at);
      if (outgoing) {
        select('#name').textContent = language.you;
        update({});
      }
    }
  }

  function size() {
    if (!ready || !message) return;
    more.hidden = body.classList.contains('collapsed') && body.scrollHeight <= body.clientHeight + 1;
    post('ui/notifications/size-changed', { height: Math.ceil(document.body.getBoundingClientRect().height) });
  }
  const resize = new ResizeObserver(size);
  more.onclick = () => {
    const collapsed = body.classList.toggle('collapsed');
    more.setAttribute('aria-expanded', String(!collapsed));
    more.textContent = collapsed ? language.more : language.less;
    size();
  };

  function time(value) {
    if (typeof value !== 'string' || !/^\d{4}-\d{2}-\d{2}T/.test(value) || !Number.isFinite(Date.parse(value))) return '';
    return new Date(value).toLocaleTimeString(document.documentElement.lang, { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' });
  }

  function update(report) {
    // A reply is not a read receipt. A read may arrive without a host handoff.
    if (time(report.read_at)) status = 'read';
    else if (time(report.delivered_at) && status !== 'read') status = 'delivered';
    receipt.dataset.status = status;
    receipt.textContent = language[status];
    receipt.disabled = !canRefresh || status === 'read' || !!pending;
    receipt.title = receipt.disabled ? '' : language.refresh;
    receipt.setAttribute('aria-label', receipt.disabled ? language[status] : language[status] + '. ' + language.refresh);
  }

  function schedule() {
    clearTimeout(timer);
    if (ready && outgoing && !receipt.disabled && visible && !document.hidden) {
      const now = Date.now();
      while (checks[0] <= now) checks.shift();
      if (checks.length) timer = setTimeout(refresh, checks[0] - now);
    }
  }

  function refresh(manual = false) {
    if (!ready || !outgoing || receipt.disabled || document.hidden || !visible) return;
    clearTimeout(timer);
    if (!manual) checks.shift();
    pending = ++sequence;
    receipt.disabled = true;
    post('tools/call', { name: 'suprowire_delivery', arguments: { message_id: message.id } }, pending);
    timer = setTimeout(() => finish(null), 15000);
  }

  function finish(report) {
    clearTimeout(timer);
    pending = null;
    if (report?.message_id === message.id && report.thread_id === message.thread_id) {
      update(report);
      schedule();
    } else {
      // Do not repeatedly prompt after a denial, timeout, or invalid response.
      checks.length = 0;
      update({});
    }
  }

  receipt.onclick = () => refresh(true);
  const onVisibility = new IntersectionObserver(([entry]) => {
    visible = entry.isIntersecting;
    if (!pending) schedule();
  });
  function visibility() {
    if (!pending) schedule();
  }

  function show(result) {
    const { message: item, presentation } = result?.structuredContent || {};
    // Hosts can replay the original result. Never downgrade a newer receipt.
    if (!result?.isError && outgoing && presentation?.direction === 'outgoing' &&
        item?.id === message.id && item.thread_id === message.thread_id) {
      update(item);
      if (status === 'read') {
        clearTimeout(timer);
        pending = null;
      }
      return;
    }
    clearTimeout(timer);
    pending = null;
    bubble.hidden = true;
    message = null;
    outgoing = false;
    if (result?.isError || !['outgoing', 'incoming'].includes(presentation?.direction) ||
        ![item?.id, item?.thread_id, item?.body, item?.sender, item?.recipient].every(v => typeof v === 'string' && v)) {
      post('ui/notifications/size-changed', { height: 0 });
      return;
    }
    message = item;
    outgoing = presentation.direction === 'outgoing';
    bubble.classList.toggle('sw-out', outgoing);
    const agent = item.sender.split('/').pop();
    select('#name').textContent = outgoing ? language.you : agent.charAt(0).toUpperCase() + agent.slice(1);
    select('#from').textContent = item.sender;
    select('#to').hidden = !outgoing;
    select('#to').textContent = outgoing ? '→ ' + item.recipient : '';
    // Never interpret mail, including filenames, as HTML or Markdown.
    body.textContent = item.body.replace(/[\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, '');
    body.classList.add('collapsed');
    more.setAttribute('aria-expanded', 'false');
    more.textContent = language.more;
    const files = item.attachments?.length;
    select('.sw-ref').textContent = [outgoing ? '' : 'SuproWire', presentation.reference, files ? '📎 ' + files : ''].filter(Boolean).join(' · ');
    select('time').textContent = time(item.created_at);
    receipt.hidden = !outgoing;
    status = 'sent';
    if (outgoing) {
      const sent = Math.min(Date.parse(item.created_at), Date.now());
      checks = Number.isFinite(sent) ? offsets.map(offset => sent + offset) : [];
      update(item);
    }
    bubble.hidden = false;
    resize.observe(document.body);
    onVisibility.observe(bubble);
    size();
    schedule();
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
      finish(rpc.result?.isError ? null : rpc.result?.structuredContent);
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
