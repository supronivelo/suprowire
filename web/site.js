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
