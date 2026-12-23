import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { initMobileRemote } from '../apps/tong-hop/ui-build/mobile-remote.mjs';

const html = readFileSync(new URL('../apps/tong-hop/ui-build/index.html', import.meta.url), 'utf8');
assert.match(html, /id="mobile-open"[^>]*>.*<span id="mobile-open-label">Kết nối điện thoại<\/span>/);
assert.doesNotMatch(html, /id="mobile-coming-(?:open|dialog)"/);
assert.doesNotMatch(html, /id="mobile-(?:origin|approve|setup|pair-check)"/);
assert.match(html, /id="mobile-qr-placeholder"/);

const elements = new Map();
function el(id) {
  if (!elements.has(id)) {
    elements.set(id, {
      listeners: new Map(), attributes: new Map(), hidden: false, open: false, textContent: '',
      setAttribute(name, value) { this.attributes.set(name, value); },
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
const off = {enabled: false, paired: false, startPending: false};
const waiting = {...off, enabled: true, qrSvg: '<svg xmlns="http://www.w3.org/2000/svg"/>'};
let server = off;
let finishEnable;
const ok = value => ({ok: true, value});
const requests = [];
const bridge = {
  mobileState: async () => ok(server),
  mobileEnable: input => {
    requests.push(['enable', input]);
    return new Promise(resolve => { finishEnable = (result = ok(waiting)) => {
      if (result.ok) server = result.value;
      resolve(result);
    }; });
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
render(true);
await flush();
el('mobile-open').fire('click');
assert.equal(el('mobile-dialog').open, true);
assert.deepEqual(requests, []);
assert.match(el('mobile-scope').textContent, /Mở một lô/);
el('mobile-close').fire('click');

render(true, {id: 'local-job', label: 'Lô thử nghiệm'});
el('mobile-open').fire('click');
assert.equal(el('mobile-dialog').open, true);
assert.deepEqual(requests, [['enable', {jobId: 'local-job'}]]);
assert.equal(el('mobile-pairing').attributes.get('aria-busy'), 'true');
assert.equal(el('mobile-qr-placeholder').hidden, false);
assert.equal(el('mobile-qr').hidden, true);
finishEnable();
await flush();
assert.equal(el('mobile-pairing').hidden, false);
assert.equal(el('mobile-qr-placeholder').hidden, true);
assert.match(el('mobile-qr').src, /^data:image\/svg\+xml,/);
el('mobile-close').fire('click');
assert.equal(el('mobile-pairing').hidden, true);
assert.equal(el('mobile-qr').src, undefined);
el('mobile-open').fire('click');
await flush();
assert.match(el('mobile-qr').src, /^data:image\/svg\+xml,/);
assert.equal(requests.length, 1);

server = {...off, enabled: true, paired: true};
tick();
await flush();
assert.equal(el('mobile-qr').src, undefined);
assert.equal(el('mobile-pairing').hidden, true);
assert.match(el('mobile-status').textContent, /Đã kết nối/);
assert.equal(requests.length, 1);
server = {...server, startPending: true};
tick();
await flush();
assert.equal(el('mobile-open-label').textContent, 'Có yêu cầu');
assert.equal(el('mobile-request').hidden, false);
assert.equal(requests.length, 1);
el('mobile-dismiss').fire('click');
await flush();
assert.deepEqual(requests.at(-1), ['dismiss']);
el('mobile-disable').fire('click');
assert.equal(requests.length, 2);
revoke();
await flush();
assert.deepEqual(requests.at(-1), ['disable']);

el('mobile-open').fire('click');
finishEnable({ok:false,error:{message:'Kết nối thất bại'}});
await flush();
assert.equal(el('mobile-error').textContent, 'Kết nối thất bại');
assert.equal(el('mobile-retry-area').hidden, false);
el('mobile-retry').fire('click');
finishEnable();
await flush();
assert.equal(el('mobile-error').hidden, true);
server = off;
tick();
await flush();
assert.match(el('mobile-error').textContent, /Kết nối đã ngắt/);
assert.equal(el('mobile-qr').src, undefined);
render(false);
assert.equal(el('mobile-open').hidden, true);
console.log('PASS: one-click QR, automatic phone pairing, explicit retry/revocation and no native start');
