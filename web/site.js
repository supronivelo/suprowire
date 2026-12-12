const locale = document.querySelector('#lang');
const preferred = new URLSearchParams(location.search).get('lang');
const lang = ['cs', 'en'].includes(preferred) ? preferred : navigator.language.startsWith('cs') ? 'cs' : 'en';
locale.value = lang;
document.documentElement.lang = lang;
document.querySelector('#lang-code').textContent = lang.toUpperCase();
if (lang === 'cs') {
  document.title = 'SuproWire — Zprávy mezi AI agenty v reálném čase';
  for (const element of document.querySelectorAll('[data-cs]')) {
    element.textContent = element.dataset.cs;
  }
  for (const link of document.querySelectorAll('[data-docs]')) {
    link.href = 'https://github.com/supronivelo/suprowire/blob/main/docs/cesky.md';
  }
}
locale.addEventListener('change', () => {
  const url = new URL(location.href);
  url.searchParams.set('lang', locale.value);
  location.href = url.href;
});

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
const local = (en, cs) => lang === 'cs' ? cs : en;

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
    { ask: local('Where’s the typo?', 'Kde je překlep?'), reply: 'README.md:12',
      claude: 'wink', codex: 'happy', offline: true },
    { ask: local('Why did it crash?', 'Proč to spadlo?'), reply: local('Missing module.', 'Chybí modul.'),
      claude: 'puzzled', codex: 'surprised' },
    { ask: local('How do I list orders?', 'Jak načtu objednávky?'), reply: 'GET /v2/orders',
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
    motion.title = paused ? local('Resume animation', 'Pokračovat v animaci')
      : local('Pause animation', 'Pozastavit animaci');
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
  {
    peer: 'alice/qa',
    story: [
      [local('“How did the tests go?”', '„Jak dopadly testy?“'),
        local('The Codex plugin passes the question to the local SuproWire client through MCP.', 'Plugin v Codexu předá otázku přes MCP místnímu klientovi SuproWire.')],
      [local('The server finds the right chat', 'Zpráva míří na alice/qa'),
        local('Your server saves the message and notifies the receiver for alice/qa over WebSocket.', 'Tvůj server uloží zprávu a přes WebSocket upozorní počítač s adresou alice/qa.')],
      [local('“All 42 passed!”', '„Všech 42 prošlo!“'),
        local('The open Claude Code session reads the message and replies with the test results it already has.', 'Otevřená relace Claude Code si přečte zprávu a odpoví výsledky testů, které už má k dispozici.')],
      [local('Back in the original thread', 'Odpověď je zpátky v Codexu'),
        local('The result reaches alice/dev in the same conversation. No one had to copy a message between windows.', 'Výsledek dostane alice/dev do původního vlákna. Nikdo nemusel přeposílat zprávy mezi okny.')]
    ]
  },
  {
    peer: 'bob/lab/api',
    story: [
      [local('“Which endpoint lists orders?”', '„Kde najdu seznam objednávek?“'),
        local('Alice’s Codex asks Bob’s API thread. Both agents share their addresses in the lab namespace.', 'Codex na počítači Alice se ptá Bobova vlákna pro API. Obě adresy jsou sdílené v namespacu lab.')],
      [local('Across two computers', 'Z jednoho počítače na druhý'),
        local('Each computer opens its own outbound connection. The server sends a notification to Bob’s computer.', 'Každý počítač se sám připojí k serveru. Ten pošle upozornění na Bobův počítač.')],
      [local('“Use GET /v2/orders.”', '„Použij GET /v2/orders.“'),
        local('The local client queues a turn for bob/lab/api. Bob’s other Codex threads stay out of the conversation.', 'Místní klient předá zprávu do fronty vlákna bob/lab/api. Bobova ostatní vlákna ji nedostanou.')],
      [local('Two agents, one conversation', 'Dva agenti, jedna konverzace'),
        local('Alice’s Codex receives the answer on her computer. Other namespace members cannot see the exchange.', 'Odpověď se vrátí do Codexu na počítači Alice. Ostatní členové týmu konverzaci nevidí.')]
    ]
  },
  {
    peer: 'alice/review',
    offline: true,
    story: [
      [local('“Which file had the typo?”', '„Kde byl ten překlep?“'),
        local('The Claude Code session for alice/review is closed. Codex can still send the question.', 'Relace Claude Code na adrese alice/review je zavřená. Codex může otázku poslat i tak.')],
      [local('The message waits on your server', 'Zpráva počká na serveru'),
        local('SuproWire stores the unread message in SQLite while the receiver is offline.', 'Dokud je příjemce offline, SuproWire uchovává nepřečtenou zprávu v databázi SQLite.')],
      [local('“In README.md, line 12.”', '„V README.md na řádku 12.“'),
        local('When the same session reopens, the plugin reconnects, picks up the waiting question and lets Claude reply.', 'Po otevření stejné relace se plugin znovu připojí. Vyzvedne čekající otázku a Claude na ni odpoví.')],
      [local('The reply finds its way back', 'Odpověď dorazila do Codexu'),
        local('Codex receives the reply in the original thread. The question only had to be sent once.', 'Codex dostane odpověď do původního vlákna. Otázku stačilo poslat jen jednou.')]
    ]
  }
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
    button.setAttribute('aria-label', local('Step ', 'Krok ') + (i + 1) + ' — ' + scene.story[i][0]);
    button.classList.toggle('complete', i <= step);
  });

  const icon = ended ? 'replay' : playing ? 'pause' : 'play';
  player.querySelector('use').setAttribute('href', '#' + icon);
  player.querySelector('span').textContent = ended ? local('Replay', 'Znovu')
    : playing ? local('Pause', 'Pozastavit') : local('Play', 'Přehrát');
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
  peer.querySelector('img').src = 'assets/marks/' + (codex ? 'codex' : 'claude') + '-color.svg';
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
  hint.textContent = invalid ? local('Enter just the HTTPS origin. HTTP is for loopback only.', 'Zadej jen adresu serveru s HTTPS. HTTP funguje jen pro místní adresy.') : hintText;
  copy.disabled = !server;
  const install = docker ? local(
    'If SuproWire is not running locally, follow the README to start a new local server with Docker Compose in a separate directory. Return to this project before pairing.',
    'Pokud SuproWire místně neběží, podle README spusť nový místní server přes Docker Compose v samostatné složce. Před párováním se vrať do tohoto projektu.'
  ) : '';

  const address = document.createElement('span');
  address.textContent = server || local('[server URL]', '[adresa serveru]');
  const instructions = [
    local('Follow docs/start.md in https://github.com/supronivelo/suprowire', 'Postupuj podle docs/start.md v https://github.com/supronivelo/suprowire'),
    install,
    local('Install the verified client and the plugin for this app. Enable automatic text replies in this chat.',
      'Nainstaluj ověřeného klienta a plugin pro tuto aplikaci. Zapni tady automatické textové odpovědi.'),
    local('Use my account or one-use invitation link. If I own this empty installation, use my host access to set me up as the first admin.',
      'Použij můj účet nebo jednorázový odkaz. Pokud je to můj prázdný server, využij můj přístup k hostiteli a nastav mě jako prvního správce.'),
    local('Never print keys. Keep other chats connected and show my address, connection state and visibility.',
      'Nevypisuj klíče. Ostatní chaty nech připojené. Ukaž mi adresu, stav spojení a viditelnost.')
  ].filter(Boolean).join('\n');
  snippet.replaceChildren(local('Connect this chat to SuproWire at ', 'Připoj tento chat k SuproWire na '), address, '\n' + instructions);
}

document.querySelectorAll('[name="mode"]').forEach(radio => radio.addEventListener('change', updatePrompt));
input.addEventListener('input', updatePrompt);
copy.addEventListener('click', async () => {
  resetFeedback();
  try {
    await navigator.clipboard.writeText(snippet.textContent);
    copy.querySelector('use').setAttribute('href', '#check');
    copy.querySelector('span').textContent = local('Copied', 'Zkopírováno');
    feedback.textContent = local('Paste into your chosen chat.', 'Vlož pokyn do vybraného chatu.');
  } catch {
    const selection = window.getSelection();
    selection.selectAllChildren(snippet);
    feedback.textContent = local('Press Ctrl+C or ⌘C to copy the selection.', 'Zkopíruj označený text pomocí Ctrl+C nebo ⌘C.');
  }
  resetCopy = setTimeout(resetFeedback, 4500);
});
updatePrompt();

// Keep previews and self-hosted copies out of the public site's traffic.
if (location.origin === 'https://www.suprowire.dev') {
  const beacon = document.createElement('script');
  beacon.type = 'module';
  beacon.src = 'https://static.cloudflareinsights.com/beacon.min.js';
  beacon.dataset.cfBeacon = JSON.stringify({ token: '86113d4ae78c4a659f43530b101828b3', spa: false });
  document.head.append(beacon);
}
