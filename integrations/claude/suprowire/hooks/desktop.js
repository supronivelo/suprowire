import { clearReceipts, renderReceipt } from './receipts.js'

// Each loaded mod belongs to one Claude Code session. The Rust client owns the
// WebSocket, pairing and pending messages. Its stdout only signals a queue change.
let active

function stopReceiver() {
  const receiver = active
  active = undefined
  if (receiver) clearReceipts(receiver)
  if (receiver?.stream) void receiver.stream.return().catch(() => {})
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
        [receiver.bin, 'desktop-next', ...receiver.receipt, '--ready'],
        { env: receiver.env },
      )
      if (read.exitCode !== 0) throw new Error('SuproWire queue read failed')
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
        await $.process.run([receiver.bin, 'desktop-next', '--blocked'], { env: receiver.env })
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
        argv: [receiver.bin, 'monitor', '--desktop'],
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
  stopReceiver()
  const receiver = {
    id, bin: home + '/.local/bin/suprowire', env: { CLAUDE_CODE_SESSION_ID: id },
    views: new Map(), receipt: [], signalled: false, draining: false, paused: false, retryScheduled: false,
  }
  active = receiver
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
  on('session.end', ($, e, next) => {
    stopReceiver()
    return next(e)
  })
  on('turn.complete', ($, e, next) => {
    if (active?.paused && !e.agentId && !e.isAborted) {
      active.paused = false
      void drain($, active)
    }
    return next(e)
  })
}
