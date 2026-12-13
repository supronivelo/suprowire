// The Code tab cannot route a plugin iframe's tools/call. Draw only our own
// outgoing tool results and ask the same session's paired server directly.
const tools = new Set([
  'mcp__plugin_suprowire_suprowire__suprowire_send',
  'mcp__plugin_suprowire_suprowire__suprowire_reply',
  'mcp__plugin_suprowire_suprowire__suprowire_respond',
])
const uuid = /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/
const offsets = [1000, 3000, 7000, 15000, 30000, 60000, 120000]
const labels = {
  cs: { You: 'Ty', Sent: 'Odesláno', Delivered: 'Doručeno', Read: 'Přečteno', more: 'Zobrazit více', less: 'Skrýt' },
  de: { You: 'Du', Sent: 'Gesendet', Delivered: 'Zugestellt', Read: 'Gelesen', more: 'Mehr anzeigen', less: 'Weniger anzeigen' },
  en: { You: 'You', Sent: 'Sent', Delivered: 'Delivered', Read: 'Read', more: 'Show more', less: 'Show less' },
}

function timestamp(s) {
  return typeof s === 'string' && /^\d{4}-\d{2}-\d{2}T/.test(s) && Number.isFinite(Date.parse(s))
}

function cancelTimer(view) {
  view.timer?.cancel()
  view.timer = undefined
}

function advance(view, status) {
  if (status === 'Read') view.status = 'Read'
  else if (status === 'Delivered' && view.status === 'Sent') view.status = 'Delivered'
  if (view.status === 'Read') {
    cancelTimer(view)
    view.pending = undefined
  }
}

function statusOf(report) {
  if (timestamp(report.read_at)) return 'Read'
  if (timestamp(report.delivered_at)) return 'Delivered'
  return 'Sent'
}

// Keep only the last confirmed state with the transcript. Loading history
// must not generate a burst of delivery calls or restart the polling budget.
async function restore($, views, view) {
  const { value } = await $.state.get({ plugin: 'suprowire', key: 'receipt', id: view.key })
  if (views.get(view.id) !== view) return
  const before = view.status
  advance(view, value)
  if (before !== view.status) $.ui.invalidate('ui.render')
}

async function remember($, view) {
  await $.state.set({ plugin: 'suprowire', key: 'receipt', id: view.key }, view.status, { lasts: 'transcript' })
}

export function clearReceipts(receiver) {
  for (const view of receiver.views.values()) cancelTimer(view)
  receiver.views.clear()
}

function schedule($, views, view) {
  if (!view.visible || view.stopped || view.pending || view.status === 'Read') return
  const age = Date.now() - view.sent
  while (offsets[view.index] <= age) view.index++
  if (view.index < offsets.length) {
    try {
      view.timer = $.clock.after(offsets[view.index] - age, () => {
        view.index++
        return refresh($, views, view)
      })
    } catch {
      view.stopped = true
    }
  }
}

async function refresh($, views, view) {
  if (views.get(view.id) !== view || !view.visible || view.pending || view.status === 'Read') return
  cancelTimer(view)
  const request = {}
  view.pending = request
  const finish = report => {
    if (views.get(view.id) !== view || view.pending !== request) return
    cancelTimer(view)
    view.pending = undefined
    view.stopped = report?.message_id !== view.id || report.thread_id !== view.thread
    if (!view.stopped) {
      const before = view.status
      advance(view, statusOf(report))
      if (before !== view.status) void remember($, view).catch(() => {})
    }
    $.ui.invalidate('ui.render')
    schedule($, views, view)
  }
  try {
    view.timer = $.clock.after(15000, () => finish(null))
    if (await $.session.id() !== view.session || views.get(view.id) !== view || view.pending !== request) {
      return finish(null)
    }
    const result = await $.mcp.call('plugin:suprowire:suprowire', 'suprowire_delivery', { message_id: view.id })
    if (result.isError || await $.session.id() !== view.session) return finish(null)
    // Some Desktop builds return just the MCP text block.
    finish(result.structuredContent ?? JSON.parse(result.content[0].text))
  } catch {
    finish(null)
  }
}

export function renderReceipt($, e, receiver, p = e.props) {
  if (!receiver || e.surface !== 'desktop' || !tools.has(p.tool) || p.isRunning || p.isErrored ||
      p.isInterrupted || p.isExpanded || typeof p.output !== 'string') return
  let data
  try { data = JSON.parse(p.output) } catch { return }
  // For respond, the outer read_at and message_id belong to the incoming mail.
  const m = data?.message
  if (data?.presentation?.direction !== 'outgoing' || !m ||
      ![m.id, m.thread_id].every(v => typeof v === 'string' && uuid.test(v)) ||
      ![m.body, m.sender, m.recipient].every(v => typeof v === 'string' && v) || !timestamp(m.created_at)) return

  const views = receiver.views
  let view = views.get(m.id)
  if (!view) {
    view = { id: m.id, thread: m.thread_id, session: receiver.id, status: statusOf(m), index: 0,
      key: m.thread_id + ':' + m.id, sent: Math.min(Date.now(), Date.parse(m.created_at)) }
    views.set(m.id, view)
    if (view.status !== 'Read') void restore($, views, view).catch(() => {})
  }
  if (view.thread !== m.thread_id) return
  advance(view, statusOf(m))
  // Older surfaces report no onScreen value. Do not start a new two-minute
  // window on redraw, on scroll or when an old transcript is opened.
  const visible = e.props.onScreen !== null
  if (visible !== view.visible) {
    view.visible = visible
    if (!view.pending) {
      cancelTimer(view)
      schedule($, views, view)
    }
  }

  return bubble($, e, m, views, view)
}

function bubble($, e, m, views, view) {
  const { Box, Text, Button } = $.ui.resolve(e)
  const locale = typeof Intl === 'undefined' ? 'en' : Intl.DateTimeFormat().resolvedOptions().locale
  const words = labels[locale.split('-')[0]] ?? labels.en
  const text = (value, color, bold = false) => Text({ color, bold, children: [value] })
  const body = m.body.replace(/[\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, '')
  const preview = Array.from(body.split('\n', 7).join('\n')).slice(0, 360).join('')
  const children = [
    Box({ flexDirection: 'row', flexWrap: 'wrap', gap: 1, children: [
      text(words.You, '#95f2cf', true), text(m.sender + '  →  ' + m.recipient, '#bee0d6'),
    ] }),
    text(view.expanded || preview === body ? body : preview + '…', '#f2f7f6'),
  ]
  if (preview !== body) children.push(Button({
    key: 'more-' + view.id, plain: true, label: view.expanded ? words.less : words.more,
    onPress: () => {
      view.expanded = !view.expanded
      $.ui.invalidate('ui.render')
    },
  }))
  const files = Array.isArray(m.attachments) && m.attachments.length
  const time = new Date(m.created_at).toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' })
  const read = view.status === 'Read'
  children.push(Box({ flexDirection: 'row', justifyContent: 'flex-end', alignItems: 'center', gap: 1, children: [
    text((files ? '📎 ' + files + '   ' : '') + time, '#bee0d6'),
    read ? text(words.Read + ' ✓✓', '#59ccff') : Button({
      key: 'receipt-' + view.id, plain: true, label: words[view.status] + (view.status === 'Sent' ? ' ✓' : ' ✓✓'),
      onPress: () => refresh($, views, view),
    }),
  ] }))
  return Box({ flexDirection: 'row', justifyContent: 'flex-end', paddingLeft: 3, children: [
    Box({ flexDirection: 'column', borderStyle: 'round', backgroundColor: '#075647', borderColor: '#075647',
      paddingX: 2, paddingY: 1, gap: 'xs', children }),
  ] })
}
