import assert from 'node:assert/strict'
import { PassThrough } from 'node:stream'
import { setImmediate } from 'node:timers/promises'
import test from 'node:test'
import { register } from '../integrations/claude/suprowire/hooks/desktop.js'

test('Desktop starts one listener and keeps dropped prompts for the next eligible turn', async () => {
  const hooks = new Map()
  register((name, handler) => hooks.set(name, handler))
  const notices = ['first', 'second']
  const requests = []
  let blocked = 0
  const signals = new PassThrough({ objectMode: true })
  let entrypoint = 'cli'
  let starts = 0
  let stopped = true
  const host = {
    env: { get: key => key === 'HOME' ? '/local' : entrypoint },
    session: { id: () => 'current-session' },
    process: {
      spawn({ argv, env }) {
        assert.deepEqual(argv, ['/local/.local/bin/suprowire', 'internal', 'monitor', '--desktop'])
        assert.equal(env.CLAUDE_CODE_SESSION_ID, 'current-session')
        starts++
        return signals[Symbol.asyncIterator]()
      },
      run([, internal, command, receipt, generation, id]) {
        assert.equal(internal, 'internal')
        assert.equal(command, 'desktop-next')
        if (receipt === '--blocked') {
          blocked++
          return { exitCode: 0, stdout: 'null' }
        }
        if (receipt !== '--ready') {
          assert.equal(receipt, '--accepted')
          assert.equal(generation, 'binding')
          assert.equal(id, notices.shift())
        }
        const notice = notices[0]
        return { exitCode: 0, stdout: JSON.stringify(notice
          ? { message_id: notice, generation: 'binding', prompt: notice }
          : null) }
      },
    },
    prompt: {
      submit({ text }) {
        requests.push(text)
        return stopped ? { drop: 'the session was stopped' } : { text }
      },
    },
  }
  const fire = (name, event = {}) => hooks.get(name)(host, event, e => e)
  await fire('session.start')
  assert.equal(starts, 0)
  entrypoint = 'claude-desktop'
  await fire('session.start')
  await fire('classic.SessionStart')
  assert.equal(starts, 1)

  const signal = () => signals.write({ stream: 'stdout', data: 'inbox\n' })
  signal()
  await setImmediate()
  assert.deepEqual(requests, ['first'])
  assert.equal(blocked, 1)
  assert.deepEqual(notices, ['first', 'second'])
  signal()
  await fire('turn.complete', { isAborted: true })
  await fire('turn.complete', { agentId: 'subagent' })
  await setImmediate()
  assert.deepEqual(requests, ['first'])

  stopped = false
  await fire('turn.complete')
  await setImmediate()
  assert.deepEqual(requests, ['first', 'first', 'second'])
  assert.deepEqual(notices, [])
  await fire('session.end')
  signals.end()
})


test('Desktop resumes when a turn completes during the blocked report', async () => {
  const hooks = new Map()
  register((name, handler) => hooks.set(name, handler))
  const signals = new PassThrough({ objectMode: true })
  const blocked = Promise.withResolvers()
  const calls = []
  let attempts = 0
  const host = {
    env: { get: key => key === 'HOME' ? '/local' : 'claude-desktop' },
    session: { id: () => 'current' },
    process: {
      spawn: () => signals[Symbol.asyncIterator](),
      run([, , , flag]) {
        calls.push(flag)
        if (flag === '--blocked') return blocked.promise
        const notice = { prompt: 'alice/team/review · SuproWire  📎 2\n„Two comments.“  #abcdef', generation: 'gen', message_id: 'test' }
        return { exitCode: 0, stdout: JSON.stringify(flag === '--accepted' ? null : notice) }
      },
    },
    prompt: { submit: ({ text }) => ++attempts === 1 ? undefined : { text } },
  }
  const fire = name => hooks.get(name)(host, {}, e => e)
  await fire('session.start')
  signals.write({ stream: 'stdout' })
  await setImmediate()
  assert.deepEqual(calls, ['--ready', '--blocked'])
  await fire('turn.complete')
  blocked.resolve({ exitCode: 0 })
  await setImmediate()
  assert.deepEqual(calls, ['--ready', '--blocked', '--ready', '--accepted'])
  await fire('session.end')
  signals.end()
})

test('Desktop warns once and backs off when the monitor cannot start', async t => {
  const warning = t.mock.method(console, 'warn', () => {})
  const hooks = new Map()
  register((name, handler) => hooks.set(name, handler))
  const waits = []
  const host = {
    env: { get: key => key === 'HOME' ? '/local' : 'claude-desktop' },
    session: { id: () => 'current' },
    process: { spawn() { throw new Error('Missing CLI') } },
    clock: { sleep(ms) {
      waits.push(ms)
      if (waits.length === 7) hooks.get('session.end')(host, {}, e => e)
    } },
  }
  await hooks.get('session.start')(host, {}, e => e)
  await setImmediate()
  assert.deepEqual(waits, [2000, 4000, 8000, 16000, 32000, 60000, 60000])
  assert.equal(warning.mock.callCount(), 1)
  assert.match(warning.mock.calls[0].arguments[0], /SuproWire monitor unavailable/)
})

test('Desktop verifies the session without a prompt and never confirms altered or misrouted text', async () => {
  for (const mode of ['empty', 'changed', 'switched', 'missing']) {
    const hooks = new Map()
    register((name, handler) => hooks.set(name, handler))
    const signals = new PassThrough({ objectMode: true })
    let session = 'one'
    const calls = []
    let submitted = 0
    const host = {
      env: { get: key => key === 'HOME' ? '/local' : 'claude-desktop' },
      session: { id: () => session },
      process: {
        spawn: () => signals[Symbol.asyncIterator](),
        run([, internal, command, flag]) {
          assert.equal(internal, 'internal')
          calls.push([command, flag])
          return { exitCode: 0, stdout: JSON.stringify(mode === 'empty' || flag === '--blocked'
            ? null : { prompt: 'alice/team/review · SuproWire  📎 2\n„Two comments.“  #abcdef', generation: 'gen', message_id: 'test' }) }
        },
      },
      prompt: mode === 'missing' ? undefined : {
        submit({ text }) {
          submitted++
          if (mode === 'switched') session = 'two'
          return { text: mode === 'changed' ? 'different' : text }
        },
      },
    }
    const fire = name => hooks.get(name)(host, {}, e => e)
    await fire('session.start')
    signals.write({ stream: 'stdout', data: 'inbox\n' })
    await setImmediate()
    assert.equal(submitted, ['empty', 'missing'].includes(mode) ? 0 : 1)
    assert.deepEqual(calls[0], ['desktop-next', '--ready'])
    assert.equal(calls.some(([, flag]) => flag === '--accepted'), false)
    if (mode === 'changed' || mode === 'missing') assert.equal(calls[1][1], '--blocked')
    await fire('session.end')
    signals.end()
  }
})

const at = '2026-03-03T10:23:00Z'
const message = {
  id: '00000000-0000-4000-8000-000000000001', thread_id: '00000000-0000-4000-8000-000000000002',
  sender: 'alice/shop/claude', recipient: 'alice/shop/ui', created_at: at, body: '<b>literal</b>\u202e',
}
const report = { message_id: message.id, thread_id: message.thread_id }
const tool = 'mcp__plugin_suprowire_suprowire__suprowire_'
const output = m => JSON.stringify({
  message: m, presentation: { direction: 'outgoing' }, message_id: 'incoming', read_at: at,
})

async function desktop(t) {
  const hooks = new Map()
  register((name, ...args) => hooks.set(args[0].component ?? name, args.at(-1)))
  const stream = new PassThrough({ objectMode: true })
  let now = Date.parse(at)
  t.mock.method(Date, 'now', () => now)
  t.mock.method(Intl.DateTimeFormat.prototype, 'resolvedOptions', () => ({ locale: 'en-GB' }))
  const timers = new Map()
  const answers = []
  const saved = new Map()
  const calls = []
  const host = {
    env: { get: key => key === 'HOME' ? '/local' : 'claude-desktop' },
    session: { id: () => 'current' },
    process: { spawn: () => stream[Symbol.asyncIterator]() },
    clock: { after(ms, fn) {
      timers.set(fn, ms)
      return { cancel: () => timers.delete(fn) }
    } },
    state: {
      get: ref => ({ value: saved.get(ref.id) }),
      set(ref, value, options) {
        assert.deepEqual(options, { lasts: 'transcript' })
        saved.set(ref.id, value)
      },
    },
    ui: {
      resolve: () => ({ Box: p => p.children, Text: p => p.children, Button: p => p }),
      invalidate: t.mock.fn(),
    },
    mcp: { call(...args) { calls.push(args); return answers.shift() } },
  }
  const fire = (name, e = {}) => hooks.get(name)(host, e, () => 'default')
  await fire('session.start')
  t.after(() => { fire('session.end'); stream.end() })
  return {
    timers, calls, host, answers, fire, saved,
    draw(props = {}, surface = 'desktop') {
      const row = fire('ToolUse', { surface, props: { tool: tool + 'respond', output: output(message), ...props } })
      return row === 'default' ? row : row.flat(Infinity)
    },
    elapse(ms) { now += ms },
    tick(delay) {
      assert.equal(timers.size, 1)
      const [[fn, ms]] = timers
      assert.equal(ms, delay)
      timers.delete(fn)
      now += delay
      return fn()
    },
  }
}

test('Code draws just the paired outgoing tool rows and never trusts mail or the outer ack', async t => {
  const app = await desktop(t)
  for (const props of [
    { tool: tool + 'incoming' }, { tool: 'mcp__suprowire__suprowire_send' }, { isErrored: true },
    { isRunning: true }, { isInterrupted: true }, { isExpanded: true }, { output: '{' },
    { output: '{"replied":false}' }, { output: output({ ...message, id: 'bad' }) },
    { output: JSON.stringify({ message, presentation: { direction: 'incoming' } }) },
  ]) assert.equal(app.draw(props), 'default')
  assert.equal(app.draw({}, 'terminal'), 'default')
  assert.equal(app.timers.size, 0)
  for (const name of ['send', 'respond', 'reply']) {
    const row = app.draw({ tool: tool + name })
    assert.ok(row.includes('<b>literal</b>'))
    assert.ok(row.some(c => c.label === 'Sent ✓'))
  }
  assert.equal(app.timers.size, 1)
  app.answers.push(
    { content: [{ text: JSON.stringify({ ...report, reply_in_thread_at: at, read_at: '1' }) }] },
    { structuredContent: { ...report, delivered_at: at } },
    { content: [{ text: JSON.stringify({ ...report, read_at: at }) }] },
  )
  await app.tick(1000)
  assert.ok(app.draw().some(c => c.label === 'Sent ✓'))
  await app.tick(2000)
  assert.ok(app.draw().some(c => c.label === 'Delivered ✓✓'))
  await app.tick(4000)
  assert.ok(app.draw().includes('Read ✓✓'))
  assert.equal(app.timers.size, 0)
  assert.equal(app.host.ui.invalidate.mock.callCount(), 4)
  assert.deepEqual(app.calls, Array(3).fill([
    'plugin:suprowire:suprowire', 'suprowire_delivery', { message_id: message.id },
  ]))
})

test('Code skips expired and offscreen checks, supports manual refresh and stops after two minutes', async t => {
  const app = await desktop(t)
  app.draw()
  app.draw({ onScreen: null })
  assert.equal(app.timers.size, 0)
  app.elapse(45000)
  app.draw()
  app.answers.push({ structuredContent: report }, { structuredContent: report })
  await app.tick(15000)
  await app.tick(60000)
  const long = { output: output({ ...message, body: 'x'.repeat(500) }) }
  app.draw(long).find(c => c.key === 'more-' + message.id).onPress()
  assert.ok(app.draw(long).includes('x'.repeat(500)))
  assert.equal(app.timers.size, 0)
  assert.equal(app.calls.length, 2)
  app.answers.push({ structuredContent: { ...report, read_at: at } })
  await app.draw().find(c => c.key === 'receipt-' + message.id).onPress()
  assert.ok(app.draw().includes('Read ✓✓'))
  const another = { ...message, id: message.thread_id }
  assert.ok(app.draw({ output: output(another) }).some(c => c.label === 'Sent ✓'))
  assert.equal(app.timers.size, 0)
})

test('Code stops on mismatched receipts, errors and timeouts and discards late answers', async t => {
  const app = await desktop(t)
  for (const answer of [
    { structuredContent: { ...report, thread_id: 'other', read_at: at } },
    { structuredContent: { ...report, message_id: 'other', read_at: at } },
    { isError: true, structuredContent: { ...report, read_at: at } },
    { content: [{ text: 'not JSON' }] },
  ]) {
    app.answers.push(answer)
    await app.draw().find(c => c.key === 'receipt-' + message.id).onPress()
    assert.equal(app.timers.size, 0)
    assert.ok(app.draw().some(c => c.label === 'Sent ✓'))
  }
  const late = Promise.withResolvers()
  app.answers.push(late.promise)
  const pending = app.draw().find(c => c.key === 'receipt-' + message.id).onPress()
  await setImmediate()
  app.tick(15000)
  late.resolve({ structuredContent: { ...report, read_at: at } })
  await pending
  assert.ok(app.draw().some(c => c.label === 'Sent ✓'))
  assert.equal(app.timers.size, 0)
})

test('Code leaves no pending checks or buttons across session changes', async t => {
  const app = await desktop(t)
  const button = app.draw().find(c => c.key === 'receipt-' + message.id)
  app.host.session.id = () => 'another'
  await app.tick(1000)
  assert.equal(app.calls.length, 0)
  assert.equal(app.timers.size, 0)
  app.fire('session.end')
  await button.onPress()
  assert.equal(app.draw(), 'default')
  assert.equal(app.calls.length, 0)
})

test('Code keeps the command summary and renders outgoing receipts below a folded group just once', async t => {
  const app = await desktop(t)
  const send = { tool: tool + 'reply', output: output(message) }
  const other = { tool: 'Bash', output: output(message) }
  const ack = { tool: tool + 'respond', output: '{"replied":false}' }
  const group = props => app.fire('ToolGroup', { surface: 'desktop', props })
  assert.equal(await group({ calls: [other, ack] }), 'default')
  assert.equal(await group({ calls: [send], isExpanded: true }), 'default')
  const calls = [other, send, ack]
  const row = await group({ calls, onScreen: null })
  assert.equal(row[0], 'default')
  assert.equal(row.length, 2)
  assert.equal(app.timers.size, 0)
  await group({ calls })
  assert.equal(app.timers.size, 1)
  app.answers.push({ structuredContent: { ...report, read_at: at } })
  await app.tick(1000)
  assert.ok((await group({ calls })).flat(Infinity).includes('Read ✓✓'))
  assert.ok(app.draw().includes('Read ✓✓'))
  assert.equal(app.calls.length, 1)
})

test('Code redraws on startup and restores confirmed state without rechecking the transcript', async t => {
  const app = await desktop(t)
  app.draw()
  app.answers.push({ structuredContent: { ...report, read_at: at } })
  await app.tick(1000)
  assert.deepEqual([...app.saved], [[message.thread_id + ':' + message.id, 'Read']])
  app.fire('session.end')
  app.elapse(300000)
  assert.equal(app.draw(), 'default')
  const redraws = app.host.ui.invalidate.mock.callCount()
  await app.fire('session.start')
  assert.equal(app.host.ui.invalidate.mock.callCount(), redraws + 1)
  app.draw()
  await setImmediate()
  assert.ok(app.draw().includes('Read ✓✓'))
  assert.equal(app.timers.size, 0)
  assert.equal(app.calls.length, 1)
})

test('a successful manual refresh re-enables only unexpired checks after a failure', async t => {
  const app = await desktop(t)
  app.draw()
  app.answers.push({ isError: true }, { structuredContent: { ...report, delivered_at: at } },
    { structuredContent: { ...report, read_at: at } })
  await app.tick(1000)
  assert.equal(app.timers.size, 0)
  await app.draw().find(c => c.key === 'receipt-' + message.id).onPress()
  await app.tick(2000)
  assert.ok(app.draw().includes('Read ✓✓'))
})

test('missing optional APIs still leave a readable Code bubble', async t => {
  const app = await desktop(t)
  delete app.host.state
  delete app.host.clock
  const row = app.draw()
  assert.ok(row.includes('<b>literal</b>'))
  assert.equal(app.timers.size, 0)
  await row.find(c => c.key === 'receipt-' + message.id).onPress()
  assert.equal(app.calls.length, 0)
})

async function activityDesktop(t, options = {}) {
  const hooks = new Map()
  register((name, ...args) => {
    if (name === 'session.state' && options.legacy) throw new Error('Unsupported event')
    hooks.set(name, args.at(-1))
  })
  const stream = new PassThrough({ objectMode: true })
  const timers = new Map(), writes = [], reads = [], notices = []
  const host = {
    env: { get: key => key === 'HOME' ? '/local' : 'claude-desktop' },
    session: { id: () => 'desktop', info: () => ({ state: { status: 'idle' } }) },
    clock: { after(ms, callback) {
      timers.set(callback, ms)
      return { cancel() { timers.delete(callback) } }
    } },
    process: {
      spawn: () => stream[Symbol.asyncIterator](),
      run(argv, init) {
        if (argv[2] === 'desktop-next') {
          notices.push(argv[3])
          return { exitCode: 0, stdout: 'null' }
        }
        writes.push([argv, init])
        return options.run?.() ?? { exitCode: 0 }
      },
    },
  }
  if (options.legacy) delete host.session.info
  const fire = (name, event = {}) => hooks.get(name)(host, event, e => e)
  const change = status => fire('session.state', {
    status,
    get waitingFor() { reads.push('reason') },
    get text() { reads.push('text') },
  })
  const tick = () => {
    assert.equal(timers.size, 1)
    const [[callback, ms]] = timers
    assert.equal(ms, 45000)
    timers.delete(callback)
    callback()
  }
  t.after(async () => {
    await fire('session.end')
    stream.end()
    assert.deepEqual(reads, [])
    assert.equal(timers.size, 0)
  })
  return { host, stream, timers, writes, reads, notices, fire, change, tick,
    states: () => writes.map(([argv]) => argv[3]) }
}

test('Desktop reports only session state and refreshes it from live metadata', async t => {
  const app = await activityDesktop(t)
  app.host.session.info = () => ({
    get transcriptPath() { app.reads.push('path') },
    state: { status: 'busy', get waitingFor() { app.reads.push('reason') } },
  })
  app.host.session.messages = () => app.reads.push('messages')
  await app.fire('session.start')
  await setImmediate()
  assert.deepEqual(app.writes, [[
    ['/local/.local/bin/suprowire', 'internal', 'desktop-activity', 'working'],
    { env: { CLAUDE_CODE_SESSION_ID: 'desktop' }, timeoutMs: 600 },
  ]])
  app.change('waiting')
  await setImmediate()
  await app.fire('turn.complete', { agentId: 'child', get answer() { app.reads.push('answer') } })
  await setImmediate()
  assert.deepEqual(app.states(), ['working', 'waiting'])
  app.host.session.info = () => ({ state: { status: 'idle' } })
  app.tick()
  await setImmediate()
  assert.deepEqual(app.states(), ['working', 'waiting', 'idle'])
  app.host.session.info = () => ({})
  app.tick()
  await setImmediate()
  assert.deepEqual(app.states(), ['working', 'waiting', 'idle', 'unknown'])
  assert.equal(app.timers.size, 0)
  app.change('unrecognized status')
  await setImmediate()
  assert.equal(app.states().at(-1), 'unknown')
  app.change('idle')
  await setImmediate()
  await app.fire('session.end')
  assert.deepEqual(app.states().slice(-2), ['idle', 'unknown'])
})

test('Desktop serializes activity changes without delaying notices or session startup', async t => {
  const stalled = Promise.withResolvers()
  let started = false
  const app = await activityDesktop(t, { run() {
    if (!started) {
      started = true
      return stalled.promise
    }
  } })
  await app.fire('session.start')
  await setImmediate()
  app.change('busy')
  app.change('waiting')
  app.stream.write({ stream: 'stdout' })
  await setImmediate()
  assert.deepEqual(app.notices, ['--ready'])
  assert.deepEqual(app.states(), ['idle'])
  stalled.resolve({ exitCode: 0 })
  await setImmediate()
  assert.deepEqual(app.states(), ['idle', 'waiting'])
  const stale = [...app.timers.keys()][0]
  app.change('busy')
  stale()
  await setImmediate()
  assert.deepEqual(app.states(), ['idle', 'waiting', 'working'])
  assert.equal(app.timers.size, 1)
})

test('Desktop discards stale snapshots, clears the previous session and scopes resumed activity', async t => {
  const app = await activityDesktop(t)
  await app.fire('session.start')
  await setImmediate()
  const pending = Promise.withResolvers()
  app.host.session.info = () => pending.promise
  app.tick()
  await setImmediate()
  app.change('waiting')
  pending.resolve({ state: { status: 'busy' } })
  await setImmediate()
  assert.deepEqual(app.states(), ['idle', 'waiting'])
  app.host.session.id = () => 'other'
  app.change('busy')
  await setImmediate()
  assert.deepEqual(app.states(), ['idle', 'waiting'])
  await app.fire('classic.SessionStart')
  await setImmediate()
  assert.deepEqual(app.writes.slice(-2).map(([args, init]) => [init.env.CLAUDE_CODE_SESSION_ID, args[3]]),
    [['desktop', 'unknown'], ['other', 'working']])
})

test('Desktop does not synthesize idle or poll an unsupported Claude or CLI', async t => {
  const legacy = await activityDesktop(t, { legacy: true })
  await legacy.fire('session.start')
  legacy.stream.write({ stream: 'stdout' })
  await setImmediate()
  assert.deepEqual(legacy.notices, ['--ready'])
  assert.deepEqual(legacy.writes, [])
  await legacy.fire('session.end')

  const app = await activityDesktop(t, { run: () => ({ exitCode: 2 }) })
  await app.fire('session.start')
  await setImmediate()
  app.change('busy')
  app.stream.write({ stream: 'stdout' })
  await setImmediate()
  await app.fire('session.end')
  assert.deepEqual(app.states(), ['idle'])
  assert.deepEqual(app.notices, ['--ready'])
  assert.equal(app.timers.size, 0)
})

test('Desktop refreshes live activity after transient write errors and timeouts', async t => {
  const failures = [
    () => { throw new Error('process timeout') },
    () => ({ exitCode: 1 }),
    () => Promise.reject(new Error('process timeout')),
    () => ({ exitCode: 124 }),
  ]
  const app = await activityDesktop(t, { run: () => failures.shift()?.() })
  await app.fire('session.start')
  await setImmediate()
  for (const status of ['busy', 'waiting', 'busy', 'idle']) {
    app.host.session.info = () => ({ state: { status } })
    app.tick()
    await setImmediate()
  }
  assert.deepEqual(app.states(), ['idle', 'working', 'waiting', 'working', 'idle'])
  assert.equal(app.timers.size, 1)
})

test('Desktop retries activity when an unpaired session connects and stops refreshing on API failure', async t => {
  let paired = false
  const app = await activityDesktop(t, { run: () => ({ exitCode: paired ? 0 : 3 }) })
  await app.fire('session.start')
  await setImmediate()
  app.change('busy')
  await setImmediate()
  assert.deepEqual(app.states(), ['idle'])
  assert.equal(app.timers.size, 0)
  paired = true
  app.host.session.info = () => ({ state: { status: 'waiting' } })
  app.stream.write({ stream: 'stdout' })
  await setImmediate()
  assert.deepEqual(app.states(), ['idle', 'waiting'])
  app.host.session.info = () => { throw new Error('Host closed') }
  app.tick()
  await setImmediate()
  assert.deepEqual(app.states(), ['idle', 'waiting', 'unknown'])
  assert.equal(app.timers.size, 0)
})

test('Desktop retries after pairing even if the handshake overtakes the first write', async t => {
  const started = Promise.withResolvers()
  let paired = false
  const app = await activityDesktop(t, { run: () => paired ? { exitCode: 0 } : started.promise })
  await app.fire('session.start')
  await setImmediate()
  paired = true
  app.host.session.info = () => ({ state: { status: 'busy' } })
  app.stream.write({ stream: 'stdout' })
  await setImmediate()
  assert.deepEqual(app.notices, ['--ready'])
  assert.deepEqual(app.states(), ['idle'])
  started.resolve({ exitCode: 3 })
  await setImmediate()
  assert.deepEqual(app.states(), ['idle', 'working'])
  assert.equal(app.timers.size, 1)
})
