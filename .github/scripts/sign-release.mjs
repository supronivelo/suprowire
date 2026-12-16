// Only the protected release job has the key. Keep the existing signature on
// the exact checksum bytes and bind their digest to the source separately.
import { createHash, createPrivateKey, createPublicKey, sign, verify } from 'node:crypto';
import { lstatSync, readFileSync, writeFileSync } from 'node:fs';

const { GITHUB_REPOSITORY: repository, VERSION: version, GITHUB_SHA: commit, GITHUB_RUN_ID: run } = process.env;
if (repository !== 'supronivelo/suprowire' ||
    !/^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(version) ||
    !/^[0-9a-f]{40}$/.test(commit) || commit === '0'.repeat(40) ||
    !/^[1-9]\d{0,15}$/.test(run) || !Number.isSafeInteger(Number(run))) {
  throw new Error('Invalid release repository, version, commit or run ID');
}
const path = 'dist/archives/SHA256SUMS';
const sums = readFileSync(path);
const notesPath = `.github/release-notes/v${version}.md`;
const info = lstatSync(notesPath, { throwIfNoEntry: false });
if (info && !info.isFile()) throw new Error('Expected a regular release notes file');
const notes = info ? readFileSync(notesPath, 'utf8') : '';
if (/<!--\s*suprowire-source|suprowire-source-v1:/i.test(notes)) {
  throw new Error('Release notes already contain a reserved source marker');
}

const key = createPrivateKey(process.env.SUPROWIRE_RELEASE_KEY);
const pinned = readFileSync('src/bin/suprowire/release.pub', 'utf8').trim();
const publicKey = createPublicKey(key);
if (key.asymmetricKeyType !== 'ed25519' || publicKey.export({format: 'jwk'}).x !== pinned) {
  throw new Error('Release key does not match the client trust anchor');
}
function signature(bytes) {
  const result = sign(null, bytes, key);
  if (!verify(null, bytes, publicKey, result)) throw new Error('Signature verification failed');
  return result;
}

// Field order, string run ID and absence of a trailing newline are part of v1.
const checksums = createHash('sha256').update(sums).digest('hex');
const payload = JSON.stringify({ service: 'suprowire-source-v1', repository, version, commit, run, checksums });
const proof = signature(Buffer.from(payload, 'utf8')).toString('base64url');
const link = `Source build [${run}](https://github.com/${repository}/actions/runs/${run})`;
const marker = `<!-- suprowire-source-v1:${run}:${proof} -->`;
writeFileSync(path + '.sig', signature(sums), {flag: 'wx'});
// Keep the proof in the notes, outside the seven assets expected by clients.
writeFileSync('dist/release.md', [notes, link + '\n' + marker].filter(Boolean).join('\n\n') + '\n', {flag: 'wx'});
