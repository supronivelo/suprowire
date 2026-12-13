const ui = JSON.parse(document.querySelector('#messages').textContent);
const menu = document.querySelector('#menu');
const nav = document.querySelector('#nav');
function toggleMenu(show) {
  menu.setAttribute('aria-expanded', String(show));
  nav.classList.toggle('open', show);
}
document.addEventListener('click', event => {
  const open = menu.contains(event.target) && !nav.classList.contains('open');
  toggleMenu(open);
  if (open && event.detail === 0) nav.querySelector('a').focus();
});
document.addEventListener('focusin', event => {
  if (!nav.contains(event.target) && event.target !== menu) toggleMenu(false);
});
document.addEventListener('keydown', event => {
  if (event.key === 'Escape' && nav.classList.contains('open')) {
    toggleMenu(false);
    menu.focus();
  }
});

// The illustration and walkthrough are simulations. No messages leave the page.
function animateConversation() {
  const art = document.querySelector('.art');
  const image = art.querySelector('.computers');
  const motion = art.querySelector('.motion');
  const question = art.querySelector('.ask > span');
  const answer = art.querySelector('.answer > span');
  const codex = art.querySelector('.codex .reaction');
  const claude = art.querySelector('.claude .reaction');
  const reactions = [
    { claude: 'happy', codex: 'delighted' },
    { claude: 'wink', codex: 'happy', offline: true },
    { claude: 'puzzled', codex: 'surprised' },
    { claude: 'thinking', codex: 'wink' }
  ];
  const reduced = window.matchMedia('(prefers-reduced-motion: reduce)');
  let index = 0;
  let paused = false;
  let visible = true;

  function showMessage(i) {
    index = i;
    const reaction = reactions[i];
    const [ask, reply] = ui.exchanges[i];
    question.textContent = ask;
    answer.textContent = reply;
    codex.setAttribute('href', '#' + reaction.codex);
    claude.setAttribute('href', '#' + reaction.claude);
    art.classList.toggle('offline', Boolean(reaction.offline));
  }

  function playback() {
    art.classList.toggle('frozen', paused || !visible || document.hidden);
    motion.title = paused ? ui.resumeAnimation : ui.pauseAnimation;
    motion.setAttribute('aria-label', motion.title);
    motion.querySelector('use').setAttribute('href', paused ? '#play' : '#pause');
  }

  function enableMotion() {
    const enabled = !reduced.matches && image.naturalWidth > 0;
    motion.hidden = !enabled;
    art.classList.toggle('live', enabled);
    if (!enabled) showMessage(0);
    playback();
  }

  // The question text keeps the same beat even when the server holds a message.
  question.addEventListener('animationiteration', () => {
    showMessage((index + 1) % reactions.length);
  });
  motion.addEventListener('click', () => {
    paused = !paused;
    playback();
  });
  new IntersectionObserver(([entry]) => {
    visible = entry.isIntersecting;
    playback();
  }).observe(art);
  document.addEventListener('visibilitychange', playback);
  reduced.addEventListener('change', enableMotion);
  if (image.complete) enableMotion();
  else image.addEventListener('load', enableMotion, { once: true });
}
animateConversation();

// Replay a fictional conversation locally. Keep the final state without JS.
function messageExample() {
  const replay = document.querySelector('#replay-message');
  const label = document.querySelector('.receipt-chat .sw-receipt');
  const reply = document.querySelector('.receipt-reply');
  const steps = document.querySelectorAll('.receipt-key dt');
  let timer;
  function show(index) {
    const step = steps[Math.min(index, steps.length - 1)];
    label.dataset.status = step.dataset.status;
    label.textContent = step.textContent;
    reply.setAttribute('aria-hidden', String(index < steps.length));
    if (index < steps.length) timer = setTimeout(() => show(index + 1), 1300);
  }
  replay.hidden = false;
  let observer;
  function play() {
    observer?.disconnect();
    clearTimeout(timer);
    show(0);
  }
  replay.addEventListener('click', play);
  if (!window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
    observer = new IntersectionObserver(entries => {
      if (entries.at(-1).intersectionRatio >= .6) play();
    }, { threshold: .6 });
    observer.observe(document.querySelector('.receipt-chat'));
  }
}
messageExample();

// Keep typing, message delivery and the simulator on a single clock.
function animateHandoff() {
  const stage = document.querySelector('#handoff');
  const controls = stage.querySelector('.chapters');
  const toggle = stage.querySelector('#run-handoff');
  const lockScreen = stage.querySelector('.lock-screen');
  const taskDetail = stage.querySelector('.task-detail');
  const tap = stage.querySelector('#tap-alert');
  const chapters = [...controls.querySelectorAll('[data-start]')];
  const reduced = window.matchMedia('(prefers-reduced-motion: reduce)');
  const end = 46;
  const cues = [...stage.querySelectorAll('[data-at], [data-until]')].map(element => ({
    element, start: Number(element.dataset.at || 0), stop: Number(element.dataset.until || Infinity)
  }));
  const prompts = [...stage.querySelectorAll('[data-type]')].map(element => ({
    element, text: element.textContent, duration: Number(element.dataset.type),
    start: Number(element.closest('[data-at]')?.dataset.at || 0)
  }));
  const starts = chapters.map(button => Number(button.dataset.start));
  let time = reduced.matches ? end : 0;
  let visible = false;
  let paused = false;
  let frame;
  let previous;

  function draw() {
    const alertFocused = lockScreen.contains(document.activeElement);
    for (const { element, start, stop } of cues) {
      element.toggleAttribute('hidden', time < start || time >= stop);
    }
    const taskOpen = taskDetail.querySelector('.task-card:not([hidden])') !== null;
    lockScreen.toggleAttribute('hidden', taskOpen);
    taskDetail.toggleAttribute('hidden', !taskOpen);
    if (alertFocused && taskOpen) tap.focus({ preventScroll: true });
    for (const { element, text, duration, start } of prompts) {
      const progress = Math.max(0, Math.min(1, (time - start) / duration));
      const count = Math.floor(text.length * progress);
      if (element.textContent.length !== count) element.textContent = text.slice(0, count);
      element.classList.toggle('writing', count < text.length);
    }
    const index = starts.findLastIndex(start => time >= start);
    const stop = starts[index + 1] ?? end;
    const active = chapters[index];
    if (!active.hasAttribute('aria-current')) {
      controls.querySelector('[aria-current]')?.removeAttribute('aria-current');
      active.setAttribute('aria-current', 'step');
    }
    const progress = (time - starts[index]) / (stop - starts[index]);
    active.style.setProperty('--progress', progress * 100 + '%');
  }

  function tick(now) {
    time = Math.min(end, time + Math.max(0, now - previous) / 1000);
    previous = now;
    draw();
    if (time < end) frame = requestAnimationFrame(tick);
    else playback();
  }

  function playback() {
    cancelAnimationFrame(frame);
    const running = !paused && time < end && visible && !document.hidden && !reduced.matches;
    stage.classList.toggle('stopped', !running);
    toggle.hidden = reduced.matches;
    toggle.querySelector('use').setAttribute('href', time === end ? '#replay' : paused ? '#play' : '#pause');
    toggle.querySelector('span').textContent = time === end ? ui.replay
      : paused ? ui.resume : ui.pause;
    if (running) {
      previous = performance.now();
      frame = requestAnimationFrame(tick);
    }
  }

  function restart() {
    paused = false;
    time = reduced.matches ? end : 0;
    draw();
    playback();
  }

  chapters.forEach((button, i) => button.addEventListener('click', () => {
    // When reading at rest, show the complete step including its result.
    if (paused || reduced.matches) time = i + 1 < starts.length ? starts[i + 1] - .01 : end;
    else time = starts[i];
    draw();
    playback();
  }));
  // Each alert ends at the instant its own task opens in the simulation.
  for (const alert of lockScreen.querySelectorAll('.task-alert')) {
    alert.addEventListener('click', () => {
      time = Number(alert.dataset.until);
      draw();
      playback();
    });
  }
  toggle.addEventListener('click', () => {
    if (time === end) return restart();
    paused = !paused;
    playback();
  });
  document.querySelector('#watch').addEventListener('click', restart);
  reduced.addEventListener('change', restart);
  document.addEventListener('visibilitychange', playback);
  new IntersectionObserver(entries => {
    visible = entries.at(-1).intersectionRatio >= .35;
    playback();
  }, { threshold: .35 }).observe(stage.querySelector('.workspace'));
  controls.hidden = false;
  draw();
  playback();
}
animateHandoff();

const scenarios = [
  { from: 'alice/shop/ui', peer: 'bob/shop/api', owner: 'Bob', tool: 'Claude Code', story: ui.team },
  { from: 'alice/dev', peer: 'alice/qa', owner: 'Alice', tool: 'Claude Code', story: ui.tests },
  { from: 'alice/shop/ui', peer: 'bob/shop/api', owner: 'Bob', tool: 'Codex', story: ui.away, offline: true }
];

const choices = document.querySelectorAll('.scenarios button');
const player = document.querySelector('#playback');
const demo = document.querySelector('#demo');
const peer = document.querySelector('#peer');
const [outbound, inbound] = demo.querySelectorAll('.wire');
const steps = scenarios[0].story.map((_, i) => {
  const button = document.createElement('button');
  button.type = 'button';
  button.addEventListener('click', () => showStep(i, false));
  document.querySelector('.steps').append(button);
  return button;
});
let scene = scenarios[0];
let step = 0;
let timer;

function showStep(index, playing) {
  clearTimeout(timer);
  step = index;
  const ended = step === steps.length - 1;
  const offline = scene.offline && step < 2;
  const [title, detail] = scene.story[step];

  outbound.classList.toggle('active', step === 0 || ended);
  inbound.classList.toggle('active', !offline && (step === 1 || step === 2));
  demo.classList.toggle('running', playing && !ended);
  demo.classList.toggle('returning', step >= 2);
  demo.classList.toggle('arrived', playing && ended);
  peer.classList.toggle('offline', Boolean(offline));
  peer.querySelector('code').textContent = offline ? 'offline' : scene.peer;
  document.querySelector('#caption').textContent = title;
  document.querySelector('#detail').textContent = detail;
  document.querySelector('#counter').textContent = '0' + (step + 1) + ' / 0' + steps.length;
  steps.forEach((button, i) => {
    button.setAttribute('aria-current', i === step ? 'step' : 'false');
    button.setAttribute('aria-label', ui.step + ' ' + (i + 1) + ' — ' + scene.story[i][0]);
    button.classList.toggle('complete', i <= step);
  });

  const icon = ended ? 'replay' : playing ? 'pause' : 'play';
  player.querySelector('use').setAttribute('href', '#' + icon);
  player.querySelector('span').textContent = ended ? ui.replay
    : playing ? ui.pause : ui.play;
  if (playing && !ended) {
    timer = setTimeout(() => showStep(step + 1, true), 4200);
  }
}

function showScenario(index, playing) {
  scene = scenarios[index];
  choices.forEach((button, i) => button.setAttribute('aria-pressed', String(i === index)));
  document.querySelector('.diagram .node code').textContent = scene.from;
  peer.querySelector('strong').textContent = scene.tool;
  peer.querySelector('img').src = '/assets/marks/' + (scene.tool === 'Codex' ? 'codex' : 'claude') + '-color.svg';
  const portrait = peer.querySelector('.owner');
  portrait.src = '/assets/' + scene.owner.toLowerCase() + '.svg';
  portrait.alt = scene.owner;
  showStep(0, playing);
}

choices.forEach((button, i) => button.addEventListener('click', () => showScenario(i, true)));
player.addEventListener('click', () => {
  showStep(step === steps.length - 1 ? 0 : step, !demo.classList.contains('running'));
});
showScenario(0, false);

// Only accept a server origin. Never insert an arbitrary URL or invitation into the prompt.
function serverOrigin(value) {
  if (!/^https?:\/\/(?:[a-z0-9_-]+(?:\.[a-z0-9_-]+)*|\[[0-9a-f:]+\])(?::\d+)?\/?$/i.test(value)) return null;
  try {
    const url = new URL(value);
    const loopback = /^(localhost|127(?:\.\d+){3}|\[::1\])$/i.test(url.hostname);
    if (url.port === '0' || (url.protocol === 'http:' && !loopback)) return null;
    // Reject shorthand IPv4, octal, or other silent changes of destination.
    const host = value.slice(value.indexOf('://') + 3).replace(/(:\d+)?\/?$/, '');
    if (host.toLowerCase() !== url.hostname && !host.startsWith('[')) return null;
    return { origin: url.origin, loopback };
  } catch {
    return null;
  }
}

const input = document.querySelector('#origin');
const snippet = document.querySelector('#snippet');
const copy = document.querySelector('#copy-prompt');
const hint = document.querySelector('#hint');
const hintText = hint.textContent;

function enableCopy(button, feedback, success = '') {
  const source = document.getElementById(button.getAttribute('aria-controls'));
  const label = button.querySelector('span');
  const icon = button.querySelector('use');
  const initial = label.textContent;
  let timer;
  function reset() {
    clearTimeout(timer);
    feedback.textContent = '';
    icon.setAttribute('href', '#copy');
    label.textContent = initial;
  }
  button.addEventListener('click', async () => {
    reset();
    try {
      await navigator.clipboard.writeText(source.textContent);
      icon.setAttribute('href', '#check');
      label.textContent = ui.copied;
      feedback.textContent = success;
    } catch {
      window.getSelection().selectAllChildren(source);
      feedback.textContent = ui.manualCopy;
    }
    timer = setTimeout(reset, 4500);
  });
  return reset;
}
const resetFeedback = enableCopy(copy, document.querySelector('#feedback'), ui.paste);
document.querySelectorAll('.example').forEach(example => {
  enableCopy(example.querySelector('button'), example.querySelector('[role=status]'));
});

function updatePrompt() {
  resetFeedback();
  const docker = document.querySelector('[name="mode"]:checked').value === 'docker';
  document.querySelector('#docker').hidden = !docker;
  document.querySelector('#remote').hidden = docker;
  const server = serverOrigin(docker ? 'http://127.0.0.1:8787' : input.value.trim());
  const invalid = !server && input.value.length > 0;
  input.setAttribute('aria-invalid', String(invalid));
  hint.textContent = invalid ? ui.invalid : server?.loopback ? ui.localOnly : hintText;
  copy.disabled = !server;

  const address = document.createElement('span');
  address.textContent = server?.origin || ui.serverURL;
  const instructions = [
    ui.follow,
    docker && ui.install,
    ui.setup,
    ui.account,
    ui.keys
  ].filter(Boolean).join('\n');
  snippet.replaceChildren(ui.connect + ' ', address, '\n' + instructions);
}

document.querySelectorAll('[name="mode"]').forEach(radio => radio.addEventListener('change', updatePrompt));
input.addEventListener('input', updatePrompt);
updatePrompt();

// Keep previews and self-hosted copies out of the public site's traffic.
if (!redirecting && location.origin === 'https://www.suprowire.dev') {
  const beacon = document.createElement('script');
  beacon.type = 'module';
  beacon.src = 'https://static.cloudflareinsights.com/beacon.min.js';
  beacon.dataset.cfBeacon = JSON.stringify({ token: '86113d4ae78c4a659f43530b101828b3', spa: false });
  document.head.append(beacon);
}
