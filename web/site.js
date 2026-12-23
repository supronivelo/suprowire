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

// In landscape, the workspace can be taller than the entire viewport.
function handoffThreshold(height, viewport) {
  return .45 * Math.min(1, viewport / height);
}

// While the demo is below the visibility threshold the first click must play it.
function handoffState(time, end, paused, canPlay) {
  if (canPlay && !paused) return { running: true, action: 'pause' };
  if (time === end) return { running: false, action: 'replay' };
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

// Align the opening view to a complete row. The earlier messages stay
// available by scrolling, even on a short screen.
function alignOpening(chat) {
  chat.style.removeProperty('--inset');
  chat.scrollTop = chat.scrollHeight;
  const top = chat.getBoundingClientRect().top + 8;
  for (const row of chat.children) {
    if (row.hidden) continue;
    const gap = row.getBoundingClientRect().top - top;
    if (gap >= 0) {
      chat.style.setProperty('--inset', Math.floor(gap) + 'px');
      break;
    }
  }
}

// Keep each reader's place across new messages and viewport resizes. An
// explicit chapter selection or replay always shows the latest message.
function followConversation(chat, inOverview) {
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
    if (inOverview?.()) alignOpening(chat);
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
  new ResizeObserver(() => update()).observe(chat, { box: 'border-box' });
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
  const transferCard = workspace.querySelector('.transfer');
  const transfer = showTransfer(transferCard);
  const controls = stage.querySelector('.chapters');
  const toggle = stage.querySelector('#run-handoff');
  const label = toggle.querySelector('span');
  const playLabel = label.textContent;
  const timer = toggle.querySelector('small');
  const sides = workspace.querySelectorAll('.person');
  const mobile = window.matchMedia('(max-width: 780px)');
  const narration = stage.querySelector('.narration');
  const summary = narration.querySelector('.summary');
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
  // Reduced motion opens on the reply. Otherwise loop while in view.
  let overview = reduced.matches;
  const conversations = [...workspace.querySelectorAll('.conversation')].map(chat => followConversation(chat, () => overview));
  let time = overview ? Number(controls.querySelector('[data-overview]').dataset.seek) : 0;
  let visible = false;
  let paused = overview;
  let announce = false;
  let state, previous, frame, lastCue, restart;
  const times = [...new Set(cues.flatMap(cue => [cue.start, cue.stop]).concat(end))].sort((a, b) => a - b);

  function showSide(side) {
    workspace.dataset.view = side;
    for (const button of sides) {
      button.disabled = !mobile.matches;
      if (mobile.matches) button.setAttribute('aria-pressed', String(button.dataset.side === side));
      else button.removeAttribute('aria-pressed');
    }
  }

  function draw(reset = false) {
    const remaining = overview || time === end ? end : Math.ceil(end - time);
    const clock = '0:' + String(remaining).padStart(2, '0');
    if (timer.textContent !== clock) timer.textContent = clock;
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
    const chapter = narration.querySelector('[data-view]:not([hidden])');
    if (chapter) {
      showSide(chapter.dataset.view);
      chapter.hidden = overview;
      summary.hidden = !overview;
      const caption = overview ? summary : chapter;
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
    state = handoffState(overview ? 0 : time, end, paused, visible && !document.hidden && !reduced.matches);
    const waiting = state.running && time === end;
    stage.classList.toggle('stopped', !state.running);
    const step = reduced.matches && (overview || time !== end);
    const icon = step ? 'next' : state.action === 'resume' ? 'play' : state.action;
    toggle.querySelector('use').setAttribute('href', '#' + icon);
    label.textContent = step ? (overview ? ui.watchSteps : ui.next)
      : state.action === 'play' ? playLabel : ui[state.action];
    timer.hidden = reduced.matches || waiting;
    if (waiting) {
      // Keep the approval visible and the pause button active between loops.
      // A resize should not postpone a restart that is already scheduled.
      restart ??= setTimeout(() => {
        announce = false;
        announcement.textContent = '';
        narration.removeAttribute('aria-hidden');
        seek(0, false);
      }, 4000);
      return;
    }
    clearTimeout(restart);
    restart = undefined;
    if (state.running) {
      previous = performance.now();
      frame = requestAnimationFrame(tick);
    }
  }

  function seek(seconds, pause, reset = true) {
    overview = false;
    workspace.removeAttribute('data-overview');
    paused = pause;
    time = seconds;
    lastCue = undefined;
    draw(reset);
    playback();
  }
  function showStep() {
    if (toggle.getBoundingClientRect().top < 0 || narration.getBoundingClientRect().bottom > innerHeight) {
      toggle.scrollIntoView({ block: 'start' });
    }
  }
  chapters.forEach(button => button.addEventListener('click', () => {
    announce = true;
    seek(Number(button.dataset.seek), true);
    showStep();
  }));
  toggle.addEventListener('click', () => {
    announce = true;
    if (reduced.matches) {
      const next = overview || time === end ? chapters[0] : chapters.find(button => Number(button.dataset.seek) > time);
      seek(Number(next.dataset.seek), true);
    } else if (overview || state.action === 'replay') seek(0, false);
    else seek(time, state.running, false);
    if (!paused || reduced.matches) showStep();
  });
  for (const button of sides) {
    button.addEventListener('click', () => {
      paused = true;
      playback();
      // Let the reader inspect either chat during the encryption step.
      // Resuming playback restores the overlay at the same instant.
      transferCard.hidden = true;
      showSide(button.dataset.side);
    });
  }
  mobile.addEventListener('change', () => showSide(workspace.dataset.view));
  reduced.addEventListener('change', () => {
    paused = true;
    playback();
  });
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
  workspace.toggleAttribute('data-overview', overview);
  controls.hidden = toggle.hidden = false;
  draw(true);
  playback();
}
animateHandoff();

// Illustrate one round trip when the diagram comes into view.
new IntersectionObserver(entries => {
  for (const entry of entries) entry.target.classList.toggle('in-view', entry.intersectionRatio >= .5);
}, { threshold: .5 }).observe(document.querySelector('.journey'));

// Open the matching guide even when a visitor follows a saved link or a
// browser doesn't automatically reveal a fragment inside closed details.
function revealGuide(hash) {
  if (hash === '#macos' || hash === '#omarchy') {
    document.querySelector('input[name="platform"][value="' + hash.slice(1) + '"]').checked = true;
  }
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
