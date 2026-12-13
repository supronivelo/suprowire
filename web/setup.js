const ui = JSON.parse(document.querySelector('#messages').textContent);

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
