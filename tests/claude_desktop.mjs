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
        assert.deepEqual(argv, ['/local/.local/bin/suprowire', 'monitor', '--desktop'])
        assert.equal(env.CLAUDE_CODE_SESSION_ID, 'current-session')
        starts++
        return signals[Symbol.asyncIterator]()
      },
      run([, command, receipt, generation, id]) {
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
        run([, command, flag]) {
          calls.push([command, flag])
          return { exitCode: 0, stdout: JSON.stringify(mode === 'empty' || flag === '--blocked'
            ? null : { prompt: 'SuproWire ✉ test', generation: 'gen', message_id: 'test' }) }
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
    assert.deepEqual(calls[0], ['desktop-next', mode === 'missing' ? '--blocked' : '--ready'])
    assert.equal(calls.some(([, flag]) => flag === '--accepted'), false)
    if (mode === 'changed') assert.equal(calls[1][1], '--blocked')
    await fire('session.end')
    signals.end()
  }
})
