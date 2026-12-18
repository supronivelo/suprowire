import { clearReceipts, renderReceipt } from './receipts.js'

// Each loaded mod belongs to one Claude Code session. The Rust client owns the
// WebSocket, pairing and pending messages. Its stdout only signals a queue change.
let active

// Claude's session.state and session.info().state describe activity, including
// a native input request. Never infer it from the socket, prompts or tool use.
// Serialize writes across /clear and /resume, separately from delivery. A
// superseded snapshot or timer must never overwrite a newer observation.
let reporting = Promise.resolve()

function reportActivity($, receiver, status) {
  const revision = ++receiver.revision
  try { receiver.timer?.cancel() } catch { /* Optional on older hosts. */ }
  receiver.timer = undefined
  const ended = status === null
  reporting = reporting.then(async () => {
    if (receiver.unsupported || receiver.unpaired || receiver.revision !== revision) return
    if (ended) {
      if (!receiver.reported) return
    } else {
      if (status === undefined) {
        try { status = (await $.session.info()).state?.status }
        catch { if (!receiver.reported) return }
      }
      if (await $.session.id() !== receiver.id || active !== receiver || receiver.revision !== revision) return
    }
    const state = status === 'busy' ? 'working' :
      status === 'waiting' || status === 'idle' ? status : 'unknown'
    receiver.reported = true
    let exitCode
    try {
      const result = await $.process.run(
        [receiver.bin, 'internal', 'desktop-activity', state],
        { env: receiver.env, timeoutMs: 600 },
      )
      exitCode = result.exitCode
    } catch { /* A timeout may reject instead of returning an exit code. */ }
    if (exitCode === 2) receiver.unsupported = true // Old CLI without the command.
    if (exitCode === 3 && receiver.revision === revision) receiver.unpaired = true
    if (receiver.unsupported || receiver.unpaired || state === 'unknown' ||
        active !== receiver || receiver.revision !== revision) return
    // Re-read Claude's state halfway through the client's 90-second TTL,
    // even after a timeout or temporary write error. Never replay old state.
    receiver.timer = $.clock.after(45000, () => {
      if (active === receiver && receiver.revision === revision) void reportActivity($, receiver)
    })
  }).catch(() => {}) // A missing client or API must not block a turn or its mail.
  return reporting
}

function stopReceiver($) {
  const receiver = active
  active = undefined
  if (!receiver) return
  clearReceipts(receiver)
  if (receiver.stream) void receiver.stream.return().catch(() => {})
  return reportActivity($, receiver, null)
}

async function drain($, receiver) {
  receiver.signalled = true
  if (receiver.draining || receiver.paused || active !== receiver) return
  receiver.draining = true
  try {
    while (active === receiver && !receiver.paused && receiver.signalled) {
      receiver.signalled = false
      if (await $.session.id() !== receiver.id || active !== receiver) return
      // Claude permits direct host API calls only. The session round trip
      // verifies the hook without submitting a synthetic prompt.
      const read = await $.process.run(
        [receiver.bin, 'internal', 'desktop-next', ...receiver.receipt, '--ready'],
        { env: receiver.env },
      )
      if (read.exitCode !== 0) throw new Error('SuproWire queue read failed')
      // Pairing can happen after the plugin loads. A successful queue
      // handshake may even arrive before our first write returns. Check
      // after that write, without holding up delivery of the notice.
      void reporting.then(() => {
        if (receiver.unpaired && active === receiver) {
          receiver.unpaired = false
          void reportActivity($, receiver)
        }
      })
      receiver.receipt = []
      const notice = JSON.parse(read.stdout)
      if (!notice || active !== receiver) continue
      if (await $.session.id() !== receiver.id) return

      // The quote is untrusted. Pass the prompt through unchanged and confirm
      // only the separate generation and message ID returned by the local CLI.
      let accepted
      try {
        accepted = await $.prompt.submit({ text: notice.prompt })
      } catch {
        accepted = undefined
      }
      if (active !== receiver || await $.session.id() !== receiver.id) return
      if (accepted?.text !== notice.prompt) {
        receiver.paused = true
        await $.process.run([receiver.bin, 'internal', 'desktop-next', '--blocked'], { env: receiver.env })
        // turn.complete can unpause and signal us while --blocked is running.
        continue
      }
      receiver.receipt = ['--accepted', notice.generation, notice.message_id]
      receiver.signalled = true
    }
  } catch {
    if (active === receiver && !receiver.retryScheduled) {
      receiver.retryScheduled = true
      $.clock.after(2000, () => {
        receiver.retryScheduled = false
        return drain($, receiver)
      })
    }
  } finally {
    receiver.draining = false
  }
}

async function listen($, receiver) {
  let delay = 2000
  while (active === receiver) {
    try {
      const stream = $.process.spawn({
        argv: [receiver.bin, 'internal', 'monitor', '--desktop'],
        env: receiver.env,
      })
      receiver.stream = stream
      for await (const chunk of stream) {
        if (active !== receiver) break
        if (chunk.stream === 'stdout') {
          delay = 2000
          await drain($, receiver)
        }
      }
    } catch {
      // Claude also closes the stream when it unloads the plugin.
    } finally {
      receiver.stream = undefined
    }
    if (active === receiver) {
      if (delay === 4000 && typeof console !== 'undefined') {
        console.warn?.('SuproWire monitor unavailable. Check the installed CLI and reload the plugin.')
      }
      await $.clock.sleep(delay)
      delay = Math.min(delay * 2, 60000)
    }
  }
}

async function startReceiver($) {
  if (await $.env.get('CLAUDE_CODE_ENTRYPOINT') !== 'claude-desktop') return
  const id = await $.session.id()
  const home = await $.env.get('HOME')
  if (!id || !home || active?.id === id) return
  void stopReceiver($)
  const receiver = {
    revision: 0,
    id, bin: home + '/.local/bin/suprowire', env: { CLAUDE_CODE_SESSION_ID: id },
    views: new Map(), receipt: [], signalled: false, draining: false, paused: false, retryScheduled: false,
  }
  active = receiver
  void reportActivity($, receiver)
  void listen($, receiver).catch(() => {})
  // Desktop can draw a resumed transcript before session.start finishes.
  try { $.ui.invalidate('ui.render') } catch { /* Older hosts lack the render API. */ }
}

export function register(on) {
  on('ui.render', { component: 'ToolUse', surface: 'desktop' }, ($, e, next) => {
    return renderReceipt($, e, active) ?? next(e)
  })
  on('ui.render', { component: 'ToolGroup', surface: 'desktop' }, async ($, e, next) => {
    // Code skips ToolUse for calls folded into a command summary. Keep its
    // disclosure control and show only the outgoing messages below it.
    if (!active || e.props.isExpanded) return next(e)
    const cards = e.props.calls.map(call => renderReceipt($, e, active, call)).filter(Boolean)
    if (!cards.length) return next(e)
    const { Box } = $.ui.resolve(e)
    return Box({ flexDirection: 'column', children: [await next(e), ...cards] })
  })
  on('session.start', async ($, e, next) => {
    const result = await next(e)
    await startReceiver($)
    return result
  })
  // /clear and /resume can change the session ID within one host process.
  on('classic.SessionStart', async ($, e, next) => {
    const result = await next(e)
    await startReceiver($)
    return result
  })
  on('session.end', async ($, e, next) => {
    await stopReceiver($)
    return next(e)
  })
  try {
    on('session.state', ($, e, next) => {
      if (active) void reportActivity($, active, e.status)
      return next(e)
    })
  } catch { /* Older Claude versions may not know this event. */ }
  on('turn.complete', ($, e, next) => {
    if (active?.paused && !e.agentId && !e.isAborted) {
      active.paused = false
      void drain($, active)
    }
    return next(e)
  })
}
