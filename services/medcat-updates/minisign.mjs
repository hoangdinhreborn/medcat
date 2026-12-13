import {createHash, createPublicKey, verify} from 'node:crypto';
import {MAX_INSTALLER, signatureOk, versionOk} from './protocol.mjs';

// Minisign/Tauri use an Ed25519 public key with an 8-byte key ID. Current Tauri
// signatures require BLAKE2b-512 prehash (`ED`) and an additional global
// Ed25519 signature over the raw message signature plus the trusted comment.
const ed25519SpkiPrefix = Buffer.from('302a300506032b6570032100', 'hex');
const utf8 = new TextDecoder('utf-8', {fatal: true, ignoreBOM: true});
const base64 = /^[A-Za-z0-9+/]+={0,2}$/u;
const invalid = () => new Error('Bộ cài, khóa hoặc chữ ký Tauri không hợp lệ.');

function decode64(text, expected) {
  if (typeof text !== 'string' || !base64.test(text) || /\s/u.test(text) || text.length % 4 !== 0 || text.length > 2048) throw invalid();
  const bytes = Buffer.from(text, 'base64');
  if (bytes.toString('base64') !== text || (expected !== undefined && bytes.length !== expected)) throw invalid();
  return bytes;
}
function textLines(blob, count) {
  const text = utf8.decode(decode64(blob));
  const lines = text.replace(/\r\n/g, '\n').replace(/\n$/, '').split('\n');
  if (lines.length !== count || lines.some(line => /[\u0000-\u0008\u000b-\u001f\u007f]/u.test(line))) throw invalid();
  return lines;
}
export function readTrustedKey(value) {
  const [comment, line] = textLines(value, 2);
  if (!comment.startsWith('untrusted comment: ')) throw invalid();
  const key = decode64(line, 42);
  if (key.subarray(0, 2).toString('ascii') !== 'Ed') throw invalid();
  return {id: key.subarray(2, 10), key: createPublicKey({format: 'der', type: 'spki', key: Buffer.concat([ed25519SpkiPrefix, key.subarray(10)])})};
}
export function verifyInstaller(binary, signature, trustedKey, version) {
  if (!Buffer.isBuffer(binary) || binary.length < 2 || binary.length > MAX_INSTALLER || binary[0] !== 0x4d || binary[1] !== 0x5a
      || !signatureOk(signature) || !versionOk(version)) throw invalid();
  const [untrusted, line, trusted, global] = textLines(signature, 4);
  const prefix = 'trusted comment: ';
  if (!untrusted.startsWith('untrusted comment: ') || !trusted.startsWith(prefix)) throw invalid();
  const signed = decode64(line, 74);
  if (signed.subarray(0, 2).toString('ascii') !== 'ED' || !signed.subarray(2,10).equals(trustedKey.id)) throw invalid();
  const statement = trusted.slice(prefix.length);
  const messageSignature = signed.subarray(10);
  const fields = statement.split('\t').filter(field => field.startsWith('version:'));
  if (fields.length !== 1 || fields[0] !== `version:${version}`
      || !verify(null, Buffer.concat([messageSignature, Buffer.from(statement,'utf8')]), trustedKey.key, decode64(global, 64))
      || !verify(null, createHash('blake2b512').update(binary).digest(), trustedKey.key, messageSignature)) throw invalid();
  return createHash('sha256').update(binary).digest('hex');
}
