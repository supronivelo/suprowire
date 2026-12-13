import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { runInNewContext } from 'node:vm';

const script = readFileSync('src/bin/suprowire/mcp/message.js', 'utf8');
const at = '2026-03-03T10:23:00Z';
const message = {
  id: 'm', thread_id: 't', sender: 'alice/shop/ui', recipient: 'bob/shop/api',
  created_at: at, body: '<b>literal</b>\u202e', attachments: [{ filename: 'private' }],
};

// Run the embedded script with a sandbox parent, controllable visibility and clock.
function mount(serverTools = true, age = 0) {
  let now = Date.parse(at) + age;
  const events = {};
  const listeners = {
    addEventListener(name, fn) { events[name] = fn; },
    removeEventListener(name) { delete events[name]; },
  };
  const elements = {};
  function select(selector) {
    const classes = new Set();
    return elements[selector] ??= {
      hidden: true, dataset: {}, style: {}, scrollHeight: 20, clientHeight: 20,
      setAttribute(key, value) { this[key] = value; },
      classList: {
        add: name => classes.add(name), contains: name => classes.has(name),
        toggle(name, on = !classes.has(name)) {
          if (on) classes.add(name);
          else classes.delete(name);
          return on;
        },
      },
    };
  }
  const document = { ...listeners, documentElement: { style: {} }, querySelector: select,
    body: { getBoundingClientRect: () => ({ height: 100 }) } };
  const sent = [];
  const parent = { postMessage: value => sent.push(structuredClone(value)) };
  const timers = new Map();
  class Observer { observe() {} disconnect() {} }
  let intersection;
  runInNewContext(script, {
    document, parent, window: listeners, navigator: { language: 'en' },
    Date: class extends Date { static now() { return now; } },
    ResizeObserver: Observer,
    IntersectionObserver: class extends Observer { constructor(fn) { super(); intersection = fn; } },
    setTimeout(fn, delay) { timers.set(fn, delay); return fn; },
    clearTimeout(fn) { timers.delete(fn); },
  });
  const receive = (rpc, source = parent) => events.message({ data: { jsonrpc: '2.0', ...rpc }, source });
  assert.equal(sent[0].method, 'ui/initialize');
  receive({ id: sent[0].id, result: { hostCapabilities: serverTools ? { serverTools: {} } : {},
    hostContext: { locale: 'cs-CZ', theme: 'dark' } } });
  assert.equal(sent[1].method, 'ui/notifications/initialized');
  return {
    sent, receive, select, timers, root: document.documentElement, receipt: select('.sw-receipt'),
    show(direction, data = message) {
      const presentation = direction && { direction, reference: direction === 'incoming' ? '#123abc' : null };
      receive({ method: 'ui/notifications/tool-result', params: { structuredContent: { message: data, presentation } } });
    },
    visible(on) { intersection([{ isIntersecting: on }]); },
    hidden(on) { document.hidden = on; events.visibilitychange(); },
    elapse(ms) { now += ms; },
    tick(delay) {
      assert.equal(timers.size, 1);
      const [[fn, ms]] = timers;
      assert.equal(ms, delay);
      timers.delete(fn);
      now += ms;
      fn();
    },
    report(fields) {
      const request = sent.at(-1);
      assert.equal(request.method, 'tools/call');
      assert.deepEqual(request.params, { name: 'suprowire_delivery', arguments: { message_id: message.id } });
      const structuredContent = { message_id: message.id, thread_id: message.thread_id, ...fields };
      receive({ id: request.id, result: { structuredContent } });
    },
  };
}

test('host theme covers the entire frame and follows changes without replacing the message', () => {
  const app = mount(false);
  app.show('incoming');
  assert.equal(app.root.style.colorScheme, 'dark');
  app.receive({ method: 'ui/notifications/host-context-changed',
    params: { styles: { variables: { '--color-background-primary': '#282b34' } } } });
  assert.equal(app.root.style.backgroundColor, '#282b34');
  for (const [theme, expected] of [['light', 'light'], ['dark', 'dark'], ['invalid', 'dark']]) {
    app.receive({ method: 'ui/notifications/host-context-changed', params: { theme } });
    assert.equal(app.root.style.colorScheme, expected);
    assert.equal(app.root.style.backgroundColor, '');
    assert.equal(app.select('.sw-bubble').hidden, false);
  }
});

test('only visible outgoing mail can refresh and only explicit timestamps advance the checks', () => {
  const app = mount();
  app.show('outgoing');
  assert.equal(app.select('#body').textContent, '<b>literal</b>');
  assert.equal(app.receipt.textContent, 'Odesláno');
  assert.equal(app.timers.size, 0);
  app.visible(true);
  app.hidden(true);
  assert.equal(app.timers.size, 0);
  app.hidden(false);
  app.tick(1000);
  assert.ok(app.receipt.disabled);
  app.report({ reply_in_thread_at: at, read_at: '1' });
  assert.equal(app.receipt.dataset.status, 'sent');
  app.visible(false);
  assert.equal(app.timers.size, 0);
  app.visible(true);
  app.tick(2000);
  app.report({ delivered_at: at });
  assert.equal(app.receipt.textContent, 'Doručeno');
  app.show('outgoing');
  app.tick(4000);
  app.report({ read_at: at });
  app.show('outgoing');
  assert.equal(app.receipt.textContent, 'Přečteno');
  assert.ok(app.receipt.disabled);
  assert.equal(app.timers.size, 0);
});

test('hidden previews, incoming mail and hosts without server tools never request receipts', () => {
  const app = mount();
  app.show();
  assert.ok(app.select('.sw-bubble').hidden);
  assert.equal(app.sent.at(-1).params.height, 0);
  app.show('incoming');
  app.visible(true);
  assert.equal(app.select('.sw-bubble').hidden, false);
  assert.equal(app.select('.sw-ref').textContent, 'SuproWire · #123abc · 📎 1');
  assert.ok(app.receipt.hidden);
  assert.equal(app.timers.size, 0);
  const offline = mount(false);
  offline.show('outgoing', { ...message, delivered_at: at });
  offline.visible(true);
  assert.equal(offline.receipt.dataset.status, 'delivered');
  assert.ok(offline.receipt.disabled);
  assert.equal(offline.timers.size, 0);
});

test('stop on rejection, timeout or unrelated receipts and allow a deliberate retry', () => {
  for (const reason of ['denied', 'timeout', 'message_id', 'thread_id']) {
    const app = mount();
    app.show('outgoing');
    app.visible(true);
    app.tick(1000);
    const id = app.sent.at(-1).id;
    const fake = { message_id: message.id, thread_id: message.thread_id, read_at: at };
    app.receive({ id, result: { structuredContent: fake } }, {});
    if (reason === 'denied') app.receive({ id, error: { code: -32601 } });
    else if (reason === 'timeout') app.tick(15000);
    else app.report({ [reason]: 'unrelated', read_at: at });
    assert.equal(app.timers.size, 0);
    assert.equal(app.receipt.dataset.status, 'sent');
    app.receipt.onclick();
    app.report({ read_at: at });
    assert.equal(app.receipt.dataset.status, 'read');
  }
});

test('the automatic lookup budget is finite and teardown cancels outstanding work', () => {
  const app = mount();
  app.show('outgoing');
  app.visible(true);
  for (const delay of [1000, 2000, 4000, 8000, 15000, 30000, 60000]) {
    app.tick(delay);
    app.report({});
  }
  assert.equal(app.timers.size, 0);
  app.receipt.onclick();
  app.report({ delivered_at: at });
  assert.equal(app.receipt.dataset.status, 'delivered');
  assert.equal(app.timers.size, 0);
  app.receipt.onclick();
  app.receive({ method: 'ui/resource-teardown', id: 42 });
  assert.equal(app.sent.at(-1).id, 42);
  assert.equal(app.timers.size, 0);
});

test('remounts and offscreen time skip expired checks, old mail refreshes only on request', () => {
  const app = mount(true, 45000);
  app.show('outgoing');
  app.visible(true);
  app.tick(15000);
  app.report({});
  app.hidden(true);
  app.elapse(70000);
  app.hidden(false);
  assert.equal(app.timers.size, 0);

  const replay = mount(true, 130000);
  replay.show('outgoing');
  replay.visible(true);
  assert.equal(replay.timers.size, 0);
  replay.receipt.onclick();
  replay.report({ read_at: at });
  assert.equal(replay.receipt.dataset.status, 'read');
});

test('non-message results and cancelled calls leave the view collapsed', () => {
  for (const result of [{ isError: true }, { structuredContent: { already_read: true } },
    { structuredContent: { replied: false } }, null]) {
    const app = mount();
    app.show('outgoing');
    app.visible(true);
    app.receive(result ? { method: 'ui/notifications/tool-result', params: result }
      : { method: 'ui/notifications/tool-cancelled' });
    assert.ok(app.select('.sw-bubble').hidden);
    assert.equal(app.sent.at(-1).params.height, 0);
    assert.equal(app.timers.size, 0);
  }
});
