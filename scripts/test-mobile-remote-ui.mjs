import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { initMobileRemote } from '../apps/tong-hop/ui-build/mobile-remote.mjs';

const html = readFileSync(new URL('../apps/tong-hop/ui-build/index.html', import.meta.url), 'utf8');
assert.match(html, /id="mobile-pairing"[\s\S]*?Mạng riêng \(VPN\)[\s\S]*?Cloudflare Access[\s\S]*?<bdi id="mobile-pair-origin"><\/bdi>/);
assert.doesNotMatch(html, /id="mobile-pair-(?:manual|code)"/);

const elements = new Map();
function el(id) {
  if (!elements.has(id)) {
    elements.set(id, {
      listeners: new Map(), value: '', hidden: false, open: false, textContent: '',
      addEventListener(name, handler) { this.listeners.set(name, handler); },
      fire(name) { this.listeners.get(name)?.({preventDefault() {}}); },
      showModal() { this.open = true; },
      close() { this.open = false; this.fire('close'); },
      focus() {},
      removeAttribute(key) { delete this[key]; },
    });
  }
  return elements.get(id);
}
globalThis.document = {getElementById: el, querySelector: () => null};
let tick;
globalThis.window = {setInterval: callback => { tick = callback; return 1; }, addEventListener() {}};
const off = {enabled: false, pairPending: false, paired: false, startPending: false};
let server = off;
const ok = value => ({ok: true, value});
const requests = [];
const bridge = {
  mobileState: async () => ok(server),
  mobileEnable: async input => {
    requests.push(['enable', input]);
    server = {
      ...off, enabled: true, qrSvg: '<svg xmlns="http://www.w3.org/2000/svg"/>',
      pairOrigin: input.origin,
    };
    return ok(server);
  },
  mobileApprove: async input => {
    requests.push(['approve', input]);
    server = {...off, enabled: true, paired: true};
    return ok(server);
  },
  mobileDismissStart: async () => {
    requests.push(['dismiss']);
    server = {...server, startPending: false};
    return ok(server);
  },
  mobileDisable: async () => {
    requests.push(['disable']);
    server = off;
    return ok(server);
  },
  start: () => assert.fail('The mobile dialog must never call the native start command'),
  startFileQueue: () => assert.fail('The mobile dialog must never start a queue'),
};
let revoke;
const render = initMobileRemote(bridge, fn => { revoke = fn; });
const flush = () => new Promise(resolve => setImmediate(resolve));
render(true, {id: 'local-job', label: 'Lô thử nghiệm'});
await flush();
el('mobile-open').fire('click');
await flush();
assert.equal(el('mobile-dialog').open, true);
assert.equal(el('mobile-origin').value, '');
assert.deepEqual(requests, []);
assert.equal(el('mobile-pairing').hidden, true);
el('mobile-origin').value = 'https://remote.maintaindev.id.vn/';
el('mobile-setup').fire('submit');
await flush();
assert.deepEqual(requests, [['enable', {origin: 'https://remote.maintaindev.id.vn', jobId: 'local-job'}]]);
assert.equal(el('mobile-pairing').hidden, false);
assert.match(el('mobile-qr').src, /^data:image\/svg\+xml,/);
assert.equal(el('mobile-pair-origin').textContent, 'https://remote.maintaindev.id.vn');
el('mobile-close').fire('click');
assert.equal(el('mobile-pairing').hidden, true);
assert.equal(el('mobile-qr').src, undefined);
assert.equal(el('mobile-pair-origin').textContent, '');
el('mobile-open').fire('click');
await flush();
assert.equal(el('mobile-pairing').hidden, false);
assert.match(el('mobile-qr').src, /^data:image\/svg\+xml,/);
assert.equal(el('mobile-pair-origin').textContent, 'https://remote.maintaindev.id.vn');
server = {...off, enabled: true, pairPending: true, pairCheck: 'A1B2C3'};
tick();
await flush();
assert.equal(el('mobile-qr').src, undefined);
assert.equal(el('mobile-pairing').hidden, true);
assert.equal(el('mobile-pair-origin').textContent, '');
assert.equal(el('mobile-pair-check').textContent, 'A1B2C3');
el('mobile-approve').fire('click');
await flush();
assert.deepEqual(requests.at(-1), ['approve', {pairCheck: 'A1B2C3'}]);
server = {...server, startPending: true};
tick();
await flush();
assert.equal(el('mobile-open').textContent, 'Điện thoại · Có yêu cầu');
assert.equal(el('mobile-request').hidden, false);
assert.equal(requests.length, 2);
el('mobile-dismiss').fire('click');
await flush();
assert.deepEqual(requests.at(-1), ['dismiss']);
el('mobile-disable').fire('click');
await flush();
assert.equal(requests.length, 3);
revoke();
await flush();
assert.deepEqual(requests.at(-1), ['disable']);
render(false);
assert.equal(el('mobile-open').hidden, true);
assert.equal(el('mobile-origin').value, '');
console.log('PASS: QR-only grant lifecycle, Access sign-in guidance, comparison, start notice without dispatch, and explicit revocation');
