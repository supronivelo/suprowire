import assert from 'node:assert/strict';
import { createHash, webcrypto } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { runInNewContext } from 'node:vm';

const script = readFileSync('src/bin/suprowire/mcp/message.js', 'utf8');
const at = '2026-03-03T10:23:00Z';
const message = {
  id: 'm', thread_id: 't', sender: 'alice/shop/ui', recipient: 'bob/shop/api',
  created_at: at, body: '<b>literal</b>\u202e', attachments: [{ filename: 'private' }],
};

const original = {
  id: 'q', thread_id: message.thread_id, sender: message.recipient, recipient: message.sender,
  body: '<em>Question?</em>\u202e', created_at: at, attachment_count: 2, reference: '#123abc',
};

// Run the embedded script with a sandbox parent, controllable visibility and clock.
function mount(serverTools = true, age = 0, storage, random = 0) {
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
  const hashes = [];
  function digest(...args) {
    const hash = webcrypto.subtle.digest(...args);
    hashes.push(hash);
    return hash;
  }
  class Observer { observe() {} disconnect() {} }
  let intersection;
  runInNewContext(script, {
    document, parent, window: { ...listeners, localStorage: storage }, navigator: { language: 'en' },
    TextEncoder, crypto: { subtle: { digest } },
    Math: Object.assign(Object.create(Math), { random: () => random }),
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
    async settled() { await Promise.all(hashes); },
    show(direction, data = message) {
      const presentation = direction && { direction, reference: direction === 'incoming' ? '#123abc' : null };
      receive({ method: 'ui/notifications/tool-result', params: { structuredContent: { message: data, presentation } } });
    },
    reply(incoming) {
      const structuredContent = {
        message_id: original.id, read_at: at, replied: true, message,
        presentation: { direction: 'outgoing', incoming },
      };
      receive({ method: 'ui/notifications/tool-result', params: { structuredContent } });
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
    assert.equal(app.select('#incoming').hidden, false);
  }
});

test('only visible outgoing mail can refresh and only explicit timestamps advance the checks', () => {
  const app = mount();
  app.show('outgoing');
  assert.equal(app.select('#outgoing .sw-words').textContent, '<b>literal</b>');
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
  app.tick(1000);
  app.report({ delivered_at: at });
  assert.equal(app.receipt.textContent, 'Doručeno');
  app.show('outgoing');
  app.tick(1000);
  app.report({ read_at: at });
  app.show('outgoing');
  assert.equal(app.receipt.textContent, 'Přečteno');
  assert.ok(app.receipt.disabled);
  assert.equal(app.timers.size, 0);
});

test('hidden previews, incoming mail and hosts without server tools never request receipts', () => {
  const app = mount();
  app.show();
  assert.ok(app.select('#incoming').hidden);
  assert.equal(app.sent.at(-1).params.height, 0);
  app.show('incoming');
  app.visible(true);
  assert.equal(app.select('#incoming').hidden, false);
  assert.equal(app.select('#incoming .sw-ref').textContent, 'SuproWire · #123abc · 📎 1');
  assert.ok(app.select('#outgoing').hidden);
  assert.equal(app.timers.size, 0);
  const offline = mount(false);
  offline.show('outgoing', { ...message, delivered_at: at });
  offline.visible(true);
  assert.equal(offline.receipt.dataset.status, 'delivered');
  assert.ok(offline.receipt.disabled);
  assert.equal(offline.timers.size, 0);
});

test('Codex can show incoming mail from the final ack_only result alone', () => {
  const app = mount();
  const { reference, ...incoming } = original;
  const structuredContent = {
    message_id: original.id, read_at: at, replied: false, message: incoming,
    presentation: { direction: 'incoming', reference },
  };
  app.receive({ method: 'ui/notifications/tool-result', params: { structuredContent } });
  app.visible(true);
  assert.equal(app.select('#incoming').hidden, false);
  assert.equal(app.select('#incoming .sw-address').textContent, original.sender);
  assert.equal(app.select('#incoming .sw-words').textContent, '<em>Question?</em>');
  assert.equal(app.select('#incoming .sw-ref').textContent, 'SuproWire · #123abc · 📎 2');
  assert.ok(app.sent.at(-1).params.height > 0);
  assert.ok(app.select('#outgoing').hidden);
  assert.equal(app.timers.size, 0);
});

test('a reply shows the question above the answer and refreshes only the answer receipt', () => {
  const app = mount();
  app.reply(original);
  app.visible(true);
  assert.equal(app.select('#incoming').hidden, false);
  assert.equal(app.select('#incoming .sw-address').textContent, original.sender);
  assert.equal(app.select('#incoming .sw-words').textContent, '<em>Question?</em>');
  assert.equal(app.select('#incoming .sw-ref').textContent, 'SuproWire · #123abc · 📎 2');
  assert.equal(app.select('#outgoing').hidden, false);
  assert.equal(app.select('#outgoing .sw-words').textContent, '<b>literal</b>');
  assert.equal(app.select('#outgoing .sw-ref').textContent, '📎 1');
  assert.equal(app.receipt.textContent, 'Odesláno');
  app.tick(1000);
  app.report({ read_at: at });
  assert.equal(app.receipt.textContent, 'Přečteno');
  assert.equal(app.timers.size, 0);
});

test('both bubbles expand independently and keep their state across locale changes', () => {
  const app = mount();
  const question = app.select('#incoming .sw-more');
  const answer = app.select('#outgoing .sw-more');
  app.select('#incoming .sw-words').scrollHeight = 100;
  app.select('#outgoing .sw-words').scrollHeight = 100;
  app.reply(original);
  assert.equal(question.hidden, false);
  assert.equal(answer.hidden, false);
  question.onclick();
  assert.equal(question.textContent, 'Skrýt');
  assert.equal(answer.textContent, 'Zobrazit více');
  app.receive({ method: 'ui/notifications/host-context-changed', params: { locale: 'en-US' } });
  assert.equal(question.textContent, 'Show less');
  assert.equal(answer.textContent, 'Show more');
  assert.equal(app.select('#outgoing strong').textContent, 'You');
  answer.onclick();
  question.onclick();
  assert.equal(question['aria-expanded'], 'false');
  assert.equal(answer['aria-expanded'], 'true');
  answer.onclick();
  assert.equal(answer.textContent, 'Show more');
});

test('replays clear unrelated or omitted questions without losing newer receipts', () => {
  const app = mount();
  app.reply(original);
  app.visible(true);
  app.tick(1000);
  app.report({ delivered_at: at });
  for (const mismatch of [
    { id: 'other' }, { thread_id: 'other' }, { sender: 'other' }, { recipient: 'other' }, { body: '' }, null,
  ]) {
    app.reply(original);
    assert.equal(app.select('#incoming').hidden, false);
    app.reply(mismatch ? { ...original, ...mismatch } : undefined);
    assert.ok(app.select('#incoming').hidden);
    assert.equal(app.select('#incoming .sw-words').textContent, '');
    assert.equal(app.select('#outgoing').hidden, false);
    assert.equal(app.receipt.textContent, 'Doručeno');
  }
  app.tick(2000);
  app.report({ read_at: at });
  assert.equal(app.receipt.textContent, 'Přečteno');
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
    app.visible(false);
    app.visible(true);
    assert.equal(app.timers.size, 0);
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

test('a visible receipt gets one check without restarting its original polling window', () => {
  const app = mount(true, 45000);
  app.show('outgoing');
  app.visible(true);
  app.tick(250);
  app.report({});
  app.tick(14750);
  app.report({});
  app.hidden(true);
  app.elapse(70000);
  app.hidden(false);
  app.tick(250);
  app.report({});
  assert.equal(app.timers.size, 0);

  const replay = mount(true, 130000);
  replay.reply(original);
  assert.equal(replay.timers.size, 0);
  replay.visible(true);
  replay.visible(false);
  assert.equal(replay.timers.size, 0);
  replay.visible(true);
  replay.tick(250);
  replay.visible(false);
  replay.visible(true);
  replay.report({ delivered_at: at });
  replay.visible(true);
  replay.reply(original);
  assert.equal(replay.timers.size, 0);
  assert.equal(replay.receipt.dataset.status, 'delivered');
  replay.visible(false);
  replay.visible(true);
  replay.tick(1000);
  replay.report({ read_at: at });
  replay.hidden(true);
  replay.hidden(false);
  assert.equal(replay.receipt.dataset.status, 'read');
  assert.equal(replay.timers.size, 0);
  assert.equal(replay.sent.filter(r => r.method === 'tools/call').length, 2);
});

test('stagger old receipts and retry a transient failure only on a later appearance', () => {
  for (const reason of ['denied', 'busy', 'timeout', 'network_error', 'storage_unavailable']) {
    const app = mount(true, 180000, undefined, 0.5);
    app.reply(original);
    app.visible(true);
    app.tick(500);
    const id = app.sent.at(-1).id;
    if (reason === 'timeout') app.tick(15000);
    else if (reason === 'denied') app.receive({ id, error: { code: -32601 } });
    else if (reason === 'busy') app.receive({ id, error: { code: -32000, message: 'Too many pending calls' } });
    else app.receive({ id, result: { isError: true, structuredContent: { error: { code: reason } } } });
    app.visible(false);
    app.visible(true);
    assert.equal(app.timers.size, 0);
    app.elapse(30000);
    assert.equal(app.timers.size, 0);
    app.hidden(true);
    app.hidden(false);
    if (reason === 'denied') assert.equal(app.timers.size, 0);
    else {
      app.tick(500);
      app.report({ read_at: at });
      assert.equal(app.receipt.dataset.status, 'read');
    }
  }
});

test('remember only a confirmed outgoing Read across mounts, scoped to message and thread', async () => {
  const saved = new Map();
  const storage = {
    getItem: k => saved.get(k) ?? null,
    setItem: (k, v) => saved.set(k, v),
  };
  const first = mount(true, 180000, storage);
  first.reply(original);
  first.visible(true);
  first.tick(250);
  first.report({ delivered_at: at });
  await first.settled();
  assert.equal(saved.size, 0);
  first.receipt.onclick();
  first.report({ read_at: at });
  await first.settled();
  assert.equal(saved.size, 1);
  const expected = createHash('sha256').update(JSON.stringify([message.thread_id, message.id])).digest('hex');
  assert.deepEqual(JSON.parse([...saved.values()][0]), [expected]);
  const again = mount(true, 190000, storage);
  again.reply(original);
  again.visible(true);
  await again.settled();
  assert.equal(again.receipt.dataset.status, 'read');
  assert.equal(again.timers.size, 0);
  assert.equal(again.sent.some(r => r.method === 'tools/call'), false);
  for (const change of [{ thread_id: 'other' }, { id: 'other' }]) {
    const other = mount(true, 190000, storage);
    other.reply(original);
    other.show('outgoing', { ...message, ...change });
    other.visible(true);
    await other.settled();
    assert.equal(other.receipt.dataset.status, 'sent');
    other.tick(250);
    assert.equal(other.sent.at(-1).params.arguments.message_id, change.id ?? message.id);
  }
});

test('only a matching read can persist, and history stays bounded even on replay', async () => {
  let saved = JSON.stringify(Array.from({ length: 1024 }, (_, n) => n.toString(16).padStart(64, '0')));
  const storage = { getItem: () => saved, setItem: (_, value) => { saved = value; } };
  const app = mount(true, 180000, storage);
  app.reply(original);
  app.visible(true);
  app.tick(250);
  app.report({ thread_id: 'another-thread', read_at: at });
  await app.settled();
  assert.equal(app.receipt.dataset.status, 'sent');
  assert.equal(JSON.parse(saved)[0], '0'.repeat(64));
  app.show('outgoing', { ...message, read_at: at });
  app.reply(original);
  await app.settled();
  assert.equal(app.receipt.dataset.status, 'read');
  assert.equal(JSON.parse(saved).length, 1024);
  assert.equal(JSON.parse(saved)[0], '1'.padStart(64, '0'));
  assert.equal(app.timers.size, 0);
});

test('denied, corrupt or oversized storage does not prevent an old reply from refreshing', async () => {
  const hash = createHash('sha256').update(JSON.stringify([message.thread_id, message.id])).digest('hex');
  for (const getItem of [
    () => { throw Error('denied'); },
    () => 'not JSON',
    () => JSON.stringify([hash, ...Array(1024).fill('')]),
    () => JSON.stringify([hash, 'x'.repeat(70000)]),
  ]) {
    const app = mount(true, 180000, { getItem, setItem() { throw Error('quota'); } });
    app.reply(original);
    app.visible(true);
    await app.settled();
    assert.equal(app.receipt.dataset.status, 'sent');
    app.tick(250);
    app.report({ read_at: at });
    await app.settled();
    assert.equal(app.receipt.dataset.status, 'read');
    assert.equal(app.timers.size, 0);
  }
});

test('non-message results and cancelled calls leave the view collapsed', () => {
  for (const result of [{ isError: true }, { structuredContent: { already_read: true } },
    { structuredContent: { replied: false } }, null]) {
    const app = mount();
    app.reply(original);
    app.visible(true);
    app.receive(result ? { method: 'ui/notifications/tool-result', params: result }
      : { method: 'ui/notifications/tool-cancelled' });
    assert.ok(app.select('#incoming').hidden);
    assert.ok(app.select('#outgoing').hidden);
    assert.equal(app.sent.at(-1).params.height, 0);
    assert.equal(app.timers.size, 0);
  }
});
