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
  const messages = [
    { ask: question.textContent, reply: answer.textContent, claude: 'happy', codex: 'delighted' },
    { ask: ui.typo, reply: 'README.md:12',
      claude: 'wink', codex: 'happy', offline: true },
    { ask: ui.crash, reply: ui.missing,
      claude: 'puzzled', codex: 'surprised' },
    { ask: ui.orders, reply: 'GET /v2/orders',
      claude: 'thinking', codex: 'wink' }
  ];
  const reduced = window.matchMedia('(prefers-reduced-motion: reduce)');
  let index = 0;
  let paused = false;
  let visible = true;

  function showMessage(i) {
    index = i;
    const message = messages[i];
    question.textContent = message.ask;
    answer.textContent = message.reply;
    codex.setAttribute('href', '#' + message.codex);
    claude.setAttribute('href', '#' + message.claude);
    art.classList.toggle('offline', Boolean(message.offline));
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
    showMessage((index + 1) % messages.length);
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

const scenarios = [
  { peer: 'alice/qa', story: ui.tests },
  { peer: 'bob/lab/api', story: ui.team },
  { peer: 'alice/review', offline: true, story: ui.away }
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
  const codex = index === 1;
  document.querySelector('.diagram .node code').textContent = codex ? 'alice/lab/dev' : 'alice/dev';
  peer.querySelector('strong').textContent = codex ? 'Codex' : 'Claude Code';
  peer.querySelector('img').src = '/assets/marks/' + (codex ? 'codex' : 'claude') + '-color.svg';
  showStep(0, playing);
}

choices.forEach((button, i) => button.addEventListener('click', () => showScenario(i, true)));
player.addEventListener('click', () => {
  showStep(step === steps.length - 1 ? 0 : step, !demo.classList.contains('running'));
});
document.querySelector('#watch').addEventListener('click', () => showScenario(0, true));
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
    return url.origin;
  } catch {
    return null;
  }
}

const input = document.querySelector('#origin');
const snippet = document.querySelector('#snippet');
const copy = document.querySelector('#copy-prompt');
const feedback = document.querySelector('#feedback');
const hint = document.querySelector('#hint');
const hintText = hint.textContent;
const copyText = copy.querySelector('span').textContent;
let resetCopy;

function resetFeedback() {
  clearTimeout(resetCopy);
  feedback.textContent = '';
  copy.querySelector('use').setAttribute('href', '#copy');
  copy.querySelector('span').textContent = copyText;
}

function updatePrompt() {
  resetFeedback();
  const docker = document.querySelector('[name="mode"]:checked').value === 'docker';
  document.querySelector('#docker').hidden = !docker;
  document.querySelector('#remote').hidden = docker;
  const server = docker ? 'http://127.0.0.1:8787' : serverOrigin(input.value.trim());
  const invalid = !server && input.value.length > 0;
  input.setAttribute('aria-invalid', String(invalid));
  hint.textContent = invalid ? ui.invalid : hintText;
  copy.disabled = !server;

  const address = document.createElement('span');
  address.textContent = server || ui.serverURL;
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
copy.addEventListener('click', async () => {
  resetFeedback();
  try {
    await navigator.clipboard.writeText(snippet.textContent);
    copy.querySelector('use').setAttribute('href', '#check');
    copy.querySelector('span').textContent = ui.copied;
    feedback.textContent = ui.paste;
  } catch {
    const selection = window.getSelection();
    selection.selectAllChildren(snippet);
    feedback.textContent = ui.manualCopy;
  }
  resetCopy = setTimeout(resetFeedback, 4500);
});
updatePrompt();

// Keep previews and self-hosted copies out of the public site's traffic.
if (!redirecting && location.origin === 'https://www.suprowire.dev') {
  const beacon = document.createElement('script');
  beacon.type = 'module';
  beacon.src = 'https://static.cloudflareinsights.com/beacon.min.js';
  beacon.dataset.cfBeacon = JSON.stringify({ token: '86113d4ae78c4a659f43530b101828b3', spa: false });
  document.head.append(beacon);
}
