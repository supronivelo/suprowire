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
        if (receipt) {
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
