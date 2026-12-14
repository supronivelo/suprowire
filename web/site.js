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

// Seal the request before it reaches the relay and open it only at the
// recipient. Drive the wipe and the labels from the same clock, including
// when jumping to a chapter or pausing partway through the animation.
function showTransfer(card) {
  const { at, until } = card.dataset;
  const server = card.querySelector('.relay-name').dataset;
  const ramp = value => Math.max(0, Math.min(1, value));
  return time => {
    if (time < at || time >= until) return;
    const sealed = ramp(Math.min(time - server.at + 1.4, server.until - time + 1.1));
    const visible = ramp(Math.min(time - at, until - time) * 3);
    card.style.setProperty('--sealed', sealed);
    card.style.setProperty('--visible', visible);
    card.style.setProperty('--shift', ramp(time - server.until + .4) - ramp(server.at - time + .4));
  };
}

// Keep each reader's place across new messages and viewport resizes. An
// explicit chapter selection or replay always shows the latest message.
function followConversation(chat) {
  let following = true;
  let autoPosition;
  chat.tabIndex = 0;
  chat.addEventListener('scroll', () => {
    // Arriving rows briefly extend the scrollable area during their slide.
    // A scroll event we caused ourselves is not the reader moving away.
    if (chat.scrollTop === autoPosition) return;
    autoPosition = undefined;
    following = chat.scrollHeight - chat.clientHeight - chat.scrollTop <= 8;
  });
  function update(reset = false, animate = false) {
    if (reset) following = true;
    if (!following) return;
    const before = chat.scrollTop;
    chat.scrollTop = chat.scrollHeight;
    autoPosition = chat.scrollTop;
    // Slide earlier lines up as the new message settles. Native scrolling
    // remains under the reader's control throughout the animation.
    const offset = autoPosition - before;
    if (animate && offset > 0) {
      for (const row of chat.children) {
        if (!row.hidden) row.animate(
          [{ translate: '0 ' + offset + 'px' }, { translate: '0 0' }],
          { id: 'chat-slide', duration: 320, easing: 'cubic-bezier(.2,.8,.25,1)' }
        );
      }
    }
  }
  // A wrapping draft shrinks the conversation between playback cues.
  new ResizeObserver(() => update()).observe(chat);
  return update;
}

// Show a chapter's history immediately. Finishing the entry animations keeps
// them from replaying on resume and leaves the packet and thinking cues alone.
function finishChatEntries(workspace) {
  for (const animation of workspace.getAnimations({ subtree: true })) {
    if (animation.id === 'chat-slide' || animation.animationName === 'receive' ||
        animation.animationName === 'reveal-line') animation.finish();
  }
}

// Both desktops, code edits, tests and message receipts share one timeline.
// Without scripts the two conversations show the completed exchange.
function animateHandoff() {
  const stage = document.querySelector('#handoff');
  const workspace = stage.querySelector('.workspace');
  const transfer = showTransfer(workspace.querySelector('.transfer'));
  const conversations = [...workspace.querySelectorAll('.conversation')].map(followConversation);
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
  const drafts = cues.filter(cue => cue.element.classList.contains('draft'))
    .map(cue => ({ ...cue, text: cue.element.textContent }));
  const packets = cues.filter(cue => cue.element.classList.contains('packet'));
  let time = reduced.matches ? end : 0;
  let visible = false;
  let paused = false;
  let announce = false;
  let state, previous, frame, lastCue;
  const times = [...new Set(cues.flatMap(cue => [cue.start, cue.stop]).concat(end))].sort((a, b) => a - b);

  function draw(reset = false) {
    const index = chapters.findLastIndex(button => time >= Number(button.dataset.start));
    const active = chapters[index];
    const start = Number(active.dataset.start);
    const stop = Number(chapters[index + 1]?.dataset.start ?? end);
    if (!active.hasAttribute('aria-current')) {
      controls.querySelector('[aria-current]')?.removeAttribute('aria-current');
      active.setAttribute('aria-current', 'step');
    }
    active.style.setProperty('--progress', (time - start) / (stop - start) * 100 + '%');
    transfer(time);
    for (const { element, start, stop } of packets) {
      if (time >= start && time < stop) element.style.animationDelay = (start - time) / (stop - start) + 's';
    }

    // Keep the typing effect on the playback clock so a pause freezes it.
    for (const draft of drafts) {
      if (time < draft.start || time >= draft.stop) continue;
      const progress = (time - draft.start) / (draft.stop - draft.start - .2);
      const part = draft.text.slice(0, Math.ceil(progress * draft.text.length));
      if (draft.element.textContent !== part) draft.element.textContent = part;
    }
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
    if (reset && time > 0) finishChatEntries(workspace);
    for (const update of conversations) update(reset, !reset && !reduced.matches);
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

  function seek(seconds, pause, reset = true) {
    paused = pause;
    time = seconds;
    lastCue = undefined;
    draw(reset);
    playback();
  }
  function configureMotion() {
    watchLabel.textContent = reduced.matches ? ui.watchSteps : playLabel;
    seek(reduced.matches ? end : 0, false);
  }
  function showStep() {
    if (controls.getBoundingClientRect().top < 0 || narration.getBoundingClientRect().bottom > innerHeight) {
      controls.scrollIntoView({ block: 'start' });
    }
  }
  // Scrolling into the autoplay demo should never interrupt a screen reader.
  chapters.forEach(button => button.addEventListener('click', () => {
    announce = true;
    seek(Number(button.dataset.seek), true);
    showStep();
  }));
  toggle.addEventListener('click', () => {
    announce = true;
    if (!state.running) showStep();
    if (time === end) seek(0, false);
    else seek(time, state.running, false);
  });
  watch.addEventListener('click', event => {
    announce = true;
    seek(reduced.matches ? Number(chapters[0].dataset.seek) : 0, reduced.matches);
    // Keep the active chat and its caption together on short screens.
    const height = narration.getBoundingClientRect().bottom - stage.getBoundingClientRect().top;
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
    for (const update of conversations) update();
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
  // Existing documentation and bookmarks can still open the setup tool.
  if (!redirecting && ['#start', '#invite', '#join'].includes(hash)) {
    const lang = document.documentElement.lang;
    const suffix = lang === 'en' ? '?lang=en' : '-' + lang;
    location.replace('/self-hosted' + suffix + hash);
    return;
  }
  document.getElementById(hash.slice(1))?.closest('details')?.setAttribute('open', '');
}
revealGuide(location.hash);
window.addEventListener('hashchange', () => revealGuide(location.hash));
document.querySelectorAll('a[href^="#"]').forEach(link => {
  link.addEventListener('click', () => revealGuide(link.hash));
});

// Keep previews and self-hosted copies out of the public site's traffic.
if (!redirecting && location.origin === 'https://www.suprowire.dev') {
  const beacon = document.createElement('script');
  beacon.type = 'module';
  beacon.src = 'https://static.cloudflareinsights.com/beacon.min.js';
  beacon.dataset.cfBeacon = JSON.stringify({ token: '86113d4ae78c4a659f43530b101828b3', spa: false });
  document.head.append(beacon);
}
