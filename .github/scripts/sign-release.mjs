// Only the release environment has the private key. Sign exactly the bytes
// that the clients will verify, including each versioned archive name.
import { createPrivateKey, createPublicKey, sign, verify } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';

const key = createPrivateKey(process.env.SUPROWIRE_RELEASE_KEY);
const pinned = readFileSync('src/bin/suprowire/release.pub', 'utf8').trim();
const publicKey = createPublicKey(key);
if (key.asymmetricKeyType !== 'ed25519' || publicKey.export({format: 'jwk'}).x !== pinned) {
  throw new Error('Release key does not match the client trust anchor');
}
const path = 'dist/archives/SHA256SUMS';
const checksums = readFileSync(path);
const signature = sign(null, checksums, key);
if (!verify(null, checksums, publicKey, signature)) throw new Error('Signature verification failed');
writeFileSync(path + '.sig', signature, {flag: 'wx'});
