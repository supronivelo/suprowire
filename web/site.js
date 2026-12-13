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

// Both desktop chats, the delivery checks and the phone use the same timeline.
// Without scripts the two conversations show the completed exchange.
function animateHandoff() {
  const stage = document.querySelector('#handoff');
  const workspace = stage.querySelector('.workspace');
  const controls = stage.querySelector('.chapters');
  const toggle = stage.querySelector('#run-handoff');
  const lockScreen = stage.querySelector('.lock-screen');
  const taskDetail = stage.querySelector('.task-detail');
  const simulator = stage.querySelector('.phone');
  const back = stage.querySelector('#back-alerts');
  const phone = stage.querySelector('#tap-alert');
  const chapters = [...controls.querySelectorAll('[data-start]')];
  const reduced = window.matchMedia('(prefers-reduced-motion: reduce)');
  const end = Number(chapters.at(-1).dataset.seek);
  const cues = [...stage.querySelectorAll('[data-at], [data-until]')].map(element => ({
    element, start: Number(element.dataset.at || 0), stop: Number(element.dataset.until || Infinity)
  }));
  let time = reduced.matches ? end : 0;
  let visible = false;
  let paused = false;
  let previous, frame, lastCue;
  const times = [...new Set(cues.flatMap(cue => [cue.start, cue.stop]).concat(end))].sort((a, b) => a - b);

  function draw() {
    const index = chapters.findLastIndex(button => time >= Number(button.dataset.start));
    const active = chapters[index];
    const start = Number(active.dataset.start);
    const stop = Number(chapters[index + 1]?.dataset.start ?? end);
    if (!active.hasAttribute('aria-current')) {
      controls.querySelector('[aria-current]')?.removeAttribute('aria-current');
      active.setAttribute('aria-current', 'step');
    }
    active.style.setProperty('--progress', (time - start) / (stop - start) * 100 + '%');

    // Only the progress bar needs to update between message and phone events.
    const cue = times.findLast(at => time >= at);
    if (cue === lastCue) return;
    lastCue = cue;
    const focused = document.activeElement;
    for (const { element, start, stop } of cues) {
      // Return to both tappable notifications after the simulated test.
      const showAgain = time === end && element.classList.contains('task-alert');
      element.toggleAttribute('hidden', !showAgain && (time < start || time >= stop));
    }
    const taskOpen = taskDetail.querySelector('.task-card:not([hidden])') !== null;
    lockScreen.toggleAttribute('hidden', taskOpen);
    taskDetail.toggleAttribute('hidden', !taskOpen);

    // A small screen follows the reply from the Mac back to the original chat.
    workspace.dataset.view = stage.querySelector('.narration p:not([hidden])').dataset.view;
    if (simulator.contains(focused) && (focused.closest('[hidden]') || workspace.dataset.view !== 'phone')) {
      phone.focus({ preventScroll: true });
    }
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

  function seek(seconds, pause = true) {
    paused = pause;
    time = seconds;
    draw();
    playback();
  }
  function restart() {
    seek(reduced.matches ? end : 0, false);
  }
  chapters.forEach(button => button.addEventListener('click', () => seek(Number(button.dataset.seek))));
  for (const alert of lockScreen.querySelectorAll('.task-alert')) {
    alert.addEventListener('click', () => {
      seek(Number(alert.dataset.until));
      back.focus({ preventScroll: true });
    });
  }
  back.addEventListener('click', () => {
    seek(Number(phone.dataset.seek));
    lockScreen.querySelector('.task-alert').focus({ preventScroll: true });
  });
  toggle.addEventListener('click', () => {
    if (time === end) return restart();
    paused = !paused;
    playback();
  });
  document.querySelector('#watch').addEventListener('click', restart);
  reduced.addEventListener('change', restart);
  document.addEventListener('visibilitychange', playback);
  new IntersectionObserver(entries => {
    visible = entries.at(-1).intersectionRatio >= .45;
    playback();
  }, { threshold: .45 }).observe(workspace);
  controls.hidden = false;
  back.hidden = false;
  draw();
  playback();
}
animateHandoff();

// Open the matching guide even when a visitor follows a saved link or a
// browser doesn't automatically reveal a fragment inside closed details.
function revealGuide(hash) {
  document.getElementById(hash.slice(1))?.closest('details')?.setAttribute('open', '');
}
revealGuide(location.hash);
window.addEventListener('hashchange', () => revealGuide(location.hash));
document.querySelectorAll('a[href^="#"]').forEach(link => {
  link.addEventListener('click', () => revealGuide(link.hash));
});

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
