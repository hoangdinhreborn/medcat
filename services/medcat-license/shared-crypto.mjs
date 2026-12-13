// Shared-code cryptography. Never put invite plaintext in a D1 binding or log.
const encoder = new TextEncoder();
const decoder = new TextDecoder('utf-8', {fatal: true});
const trialCodePattern = /^mci_[A-Za-z0-9_-]{43}$/u;
const codePattern = /^[A-Za-z0-9_-]{12,64}$/u;

export const isTrialCode = code => typeof code === 'string' && trialCodePattern.test(code) && code.length === 47;
export const isActivationCode = code => typeof code === 'string' && !/[^A-Za-z0-9_-]/u.test(code) && codePattern.test(code);
export const isSharedCode = code => isActivationCode(code) && !isTrialCode(code);
export const toHex = bytes => Array.from(bytes, byte => byte.toString(16).padStart(2, '0')).join('');

function fromHex(value, min, max = min) {
  if (typeof value !== 'string' || value.length % 2 !== 0 || value.length < min * 2 || value.length > max * 2 || /[^a-f0-9]/iu.test(value)) throw new Error('hex');
  return Uint8Array.from({length: value.length / 2}, (_, i) => Number.parseInt(value.slice(i * 2, i * 2 + 2), 16));
}

export const rootKey = value => crypto.subtle.importKey('raw', fromHex(value, 32), {name: 'HMAC', hash: 'SHA-256'}, false, ['sign']);
export const tag = async (key, context, value) => new Uint8Array(await crypto.subtle.sign('HMAC', key, encoder.encode(`${context}\0${value}`)));
export const sharedCodeHash = async (key, code) => toHex(await tag(key, 'medcat.shared.invite.v1', code));

async function cipherKey(root) {
  return crypto.subtle.importKey('raw', await tag(root, 'medcat.shared.aes-gcm-key.v1', ''), {name: 'AES-GCM'}, false, ['encrypt', 'decrypt']);
}
const extra = (id, hash) => encoder.encode(`medcat.shared.invite.ciphertext.v1\0${id}\0${hash}`);

export async function encryptSharedCode(root, id, code, hash) {
  if (!isSharedCode(code)) throw new Error('code');
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const ciphertext = await crypto.subtle.encrypt({name: 'AES-GCM', iv, additionalData: extra(id, hash)}, await cipherKey(root), encoder.encode(code));
  return {iv: toHex(iv), ciphertext: toHex(new Uint8Array(ciphertext))};
}

export async function decryptSharedCode(root, row) {
  const plaintext = await crypto.subtle.decrypt({name: 'AES-GCM', iv: fromHex(row.code_iv, 12), additionalData: extra(row.id, row.code_hmac)},
    await cipherKey(root), fromHex(row.code_ciphertext, 28, 80));
  const code = decoder.decode(plaintext);
  if (!isSharedCode(code)) throw new Error('code');
  return code;
}
