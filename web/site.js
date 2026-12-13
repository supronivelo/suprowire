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

// In landscape, the workspace can be taller than the entire viewport.
function handoffThreshold(height, viewport) {
  return .45 * Math.min(1, viewport / height);
}

// While the demo is below the visibility threshold the first click must play it.
function handoffState(time, end, paused, canPlay) {
  if (time === end) return { running: false, action: 'replay' };
  if (canPlay && !paused) return { running: true, action: 'pause' };
  return { running: false, action: time ? 'resume' : 'play' };
}

// Both desktop chats, code edits, tests and delivery checks share one timeline.
// Without scripts the two conversations show the completed exchange.
function animateHandoff() {
  const stage = document.querySelector('#handoff');
  const workspace = stage.querySelector('.workspace');
  const controls = stage.querySelector('.chapters');
  const toggle = stage.querySelector('#run-handoff');
  const watch = document.querySelector('#watch');
  const watchLabel = watch.querySelector('span');
  const playLabel = watchLabel.textContent;
  const narration = stage.querySelector('.narration');
  const announcement = stage.querySelector('.announcement');
  const chapters = [...controls.querySelectorAll('[data-start]')];
  const reduced = window.matchMedia('(prefers-reduced-motion: reduce)');
  const end = Number(chapters.at(-1).dataset.seek);
  const cues = [...stage.querySelectorAll('[data-at], [data-until]')].map(element => ({
    element, start: Number(element.dataset.at || 0), stop: Number(element.dataset.until || Infinity)
  }));
  let time = reduced.matches ? end : 0;
  let visible = false;
  let paused = false;
  let announce = false;
  let state, previous, frame, lastCue;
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

    // Only the progress bar needs to update between cues.
    const cue = times.findLast(at => time >= at);
    if (cue === lastCue) return;
    lastCue = cue;
    for (const { element, start, stop } of cues) {
      element.toggleAttribute('hidden', time < start || time >= stop);
    }
    const caption = narration.querySelector('p:not([hidden])');
    if (caption) {
      workspace.dataset.view = caption.dataset.view;
      if (announce && announcement.textContent !== caption.textContent) {
        // After manual interaction, expose only the live copy to screen readers.
        narration.setAttribute('aria-hidden', 'true');
        announcement.textContent = caption.textContent;
      }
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
    state = handoffState(time, end, paused, visible && !document.hidden && !reduced.matches);
    stage.classList.toggle('stopped', !state.running);
    toggle.hidden = reduced.matches;
    toggle.querySelector('use').setAttribute('href', state.action === 'resume' ? '#play' : '#' + state.action);
    toggle.querySelector('span').textContent = ui[state.action];
    if (state.running) {
      previous = performance.now();
      frame = requestAnimationFrame(tick);
    }
  }

  function seek(seconds, pause) {
    paused = pause;
    time = seconds;
    lastCue = undefined;
    draw();
    playback();
  }
  function configureMotion() {
    watchLabel.textContent = reduced.matches ? ui.watchSteps : playLabel;
    seek(reduced.matches ? end : 0, false);
  }
  // Scrolling into the autoplay demo should never interrupt a screen reader.
  chapters.forEach(button => button.addEventListener('click', () => {
    announce = true;
    seek(Number(button.dataset.seek), true);
  }));
  toggle.addEventListener('click', () => {
    announce = true;
    if (!visible) controls.scrollIntoView({ block: 'start' });
    seek(time === end ? 0 : time, state.running);
  });
  watch.addEventListener('click', event => {
    announce = true;
    seek(reduced.matches ? Number(chapters[0].dataset.seek) : 0, reduced.matches);
    // Keep the final reply in view when the full introduction won't fit.
    const height = workspace.getBoundingClientRect().bottom - stage.getBoundingClientRect().top;
    if (height + parseFloat(getComputedStyle(stage).scrollMarginTop) > innerHeight) {
      event.preventDefault();
      controls.querySelector('[aria-current]').focus({ preventScroll: true });
      controls.scrollIntoView({ block: 'start' });
    }
  });
  reduced.addEventListener('change', configureMotion);
  document.addEventListener('visibilitychange', playback);
  let observer;
  function observeWorkspace() {
    const threshold = handoffThreshold(workspace.offsetHeight, innerHeight);
    observer?.disconnect();
    observer = new IntersectionObserver(entries => {
      visible = entries.at(-1).intersectionRatio >= threshold;
      playback();
    }, { threshold });
    observer.observe(workspace);
  }
  window.addEventListener('resize', observeWorkspace);
  new ResizeObserver(observeWorkspace).observe(workspace);
  controls.hidden = false;
  configureMotion();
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
