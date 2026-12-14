import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {existsSync} from 'node:fs';
import {mkdtemp, readFile, rm} from 'node:fs/promises';
import {createServer} from 'node:http';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import vm from 'node:vm';

const source = await readFile(new URL('../extension/core.js', import.meta.url), 'utf8');
const host = 'https://quanlyskcd.medinet.org.vn';
const legacy = '/nav_group/kskdk_thongtinkham/app/main/dynamicform/viewer/KSKDK_TTHC/41?cdId=71&phieukhamId=41&MauKham=mauphieudk';
const modern = '/nav_group/kskdk_NguoiCaoTuoi/app/main/dynamicform/viewer/KNCT_TTHC/41?cdId=71&phieukhamId=41&MauKham=mauphieunct';
const lab = modern.replace('KNCT_TTHC', 'KNCT_PhieuCLS_CanLamSang');

function load() {
  const realm = {URL};
  vm.runInNewContext(source, realm);
  return realm.MedinetQuickFillCore;
}

test('production origin and sourced record routes only; API is frozen', () => {
  const core = load();
  assert.ok(Object.isFrozen(core));
  for (const page of [legacy, modern, lab, modern.replace('cdId=71', 'cdId=00000000-0000-4000-8000-000000000071')]) {
    assert.ok(core.supports({href: host + page}));
  }
  for (const href of [null, `${host}/`, `${host}/account/login`, `${host}${legacy}#not-a-record`, `${host}${legacy}#`,
    `${host}${modern}&cdId=71`, `${host}${modern}&s=1`, `${host}${modern.replace('=41&', '=42&')}`,
    `${host}${modern.replace('mauphieunct', 'mauphieudk')}`, `${host}${legacy.replace('KSKDK_TTHC', 'KSKDK_Phieu_CanLamSang')}`,
    `${host}${legacy.replace('/41?', '/41/more?')}`, `${host}${legacy.replace('cdId=71', 'cdId=-1')}`,
    `${host}:8443${legacy}`, `${host}.test${legacy}`, `https://u:p@quanlyskcd.medinet.org.vn${legacy}`,
    `${host.replace('https:', 'http:')}${modern}`, `${host}${legacy.replace('/41?', '/0?')}`,
  ]) assert.equal(core.supports({href}), false, String(href));
  assert.equal(core.capture(null, {href: host + modern}), null);
  assert.equal(core.isCurrent({}, {href: host + modern}), false);
  assert.throws(() => core.prepare({}, 'đã nhập'), /chọn lại ô/);
  assert.throws(() => core.apply({}, {href: host + modern}), /chọn lại ô/);
});

// Use a real DOM on loopback only. The fixture changes the single hard-coded origin;
// pure tests above exercise the unchanged source's real origin configuration.
function browserCases(legacy, modern, lab) {
  const core = globalThis.MedinetQuickFillCore;
  const mount = document.querySelector('#fixture');
  const completed = [];
  const check = (result, message) => { if (!result) throw Error(message); };
  const eq = (actual, expected, message) => check(JSON.stringify(actual) === JSON.stringify(expected), `${message}: ${String(actual)}`);
  const throws = (run, pattern) => {
    try { run(); } catch (error) { check(pattern.test(error.message), error.message); return; }
    throw Error('expected a rejection');
  };
  const stale = /chọn lại ô/i;
  const invalid = /không hợp lệ/i;
  const route = (next = modern) => history.pushState(null, '', next);
  const page = (markup, next = modern) => {
    route(next);
    mount.innerHTML = `<form><input type="hidden" name="phieukhamId" value="41"><input type="hidden" name="cdId" value="71">${markup}</form>`;
    return mount.querySelector('#field');
  };
  const capture = node => core.capture(node, location);
  const prepare = (node, value) => {
    const target = capture(node);
    check(target, 'expected safe target');
    return core.prepare(target, value);
  };
  const run = (name, body) => { body(); completed.push(name); };
  try {
    run('text capture and untouched one-field preview', () => {
      const node = page('<label for="field">Địa chỉ thử</label><input id="field" name="DiaChiHienTai" maxlength="16" value="Nơi cũ"><input name="SDT" value="0000"><button>Lưu</button>', legacy);
      let submits = 0;
      let clicks = 0;
      const events = [];
      node.form.addEventListener('submit', e => { e.preventDefault(); submits++; });
      node.form.addEventListener('click', () => clicks++);
      node.form.addEventListener('input', e => events.push([e.type,e.target === node]));
      node.form.addEventListener('change', e => events.push([e.type,e.target === node]));
      const target = capture(node);
      check(Object.isFrozen(target) && Object.isFrozen(target.options), 'target frozen');
      eq([target.fieldKey,target.label,target.kind,target.value], ['DiaChiHienTai','Địa chỉ thử','text','Nơi cũ'], 'target');
      for (const bad of ['', '  ', 'x\ny', 'x'.repeat(17), 12]) throws(() => core.prepare(target,bad), invalid);
      throws(() => core.prepare(target, 'Nơi cũ'), /giống/);
      const plan = core.prepare(target, 'Nơi mới');
      check(Object.isFrozen(plan), 'plan frozen');
      eq(plan, {label:'Địa chỉ thử',before:'Nơi cũ',after:'Nơi mới'}, 'safe preview');
      eq([node.value,events.length], ['Nơi cũ',0], 'preview has no writes');
      throws(() => core.apply({...plan}, location), stale);
      check(core.apply(plan, location), 'apply verified');
      eq([node.value,node.form.elements.SDT.value,submits,clicks], ['Nơi mới','0000',0,0], 'applied only target');
      eq(events, [['input',true],['change',true]], 'exact expected events');
      throws(() => core.apply(plan, location), stale);
    });
    run('numeric and date constraints; explicit textarea', () => {
      const num = page('<input id="field" name="SinhHoaMau_Creatinin" type="number" min="0" max="30" step="0.5" value="1">', lab);
      const target = capture(num);
      eq(target.kind, 'number', 'numeric kind');
      for (const value of ['NaN','2,5','-1','100','2.6','1e1',' 2 ']) throws(() => core.prepare(target,value), invalid);
      check(core.apply(core.prepare(target,'2.5'), location), 'number apply');
      const date = page('<input id="field" name="NgayKham" type="date" min="2026-01-01" value="2026-12-05">');
      for (const value of ['05/12/2026','2026-02-30','2025-12-31']) throws(() => core.prepare(capture(date),value), invalid);
      check(core.apply(prepare(date,'2026-12-15'), location), 'date apply');
      const note = page('<textarea id="field" name="NguonKhac_GhiRo" minlength="4">Ghi chú</textarea>');
      throws(() => prepare(note,'AB'), invalid);
      check(core.apply(prepare(note,'Dòng a\r\nDòng b'), location), 'textarea apply');
      eq(note.value,'Dòng a\nDòng b','textarea explicit normalization');
    });
    run('native select labels and exact unambiguous options', () => {
      const node = page('<select id="field" name="HinhThucChiTraKhamSK"><option value="">Chọn</option><option selected value="1">Loại một</option><option value="2">Loại hai</option><optgroup disabled><option value="3">Không chọn</option></optgroup></select>');
      const target = capture(node);
      eq(target.options,[{value:'1',label:'Loại một'},{value:'2',label:'Loại hai'}],'available labels');
      throws(() => core.prepare(target,'Loại hai'),invalid);
      throws(() => core.prepare(target,'3'),invalid);
      const plan = core.prepare(target,'2');
      eq([plan.before,plan.after],['Loại một','Loại hai'],'select preview labels');
      node.options[2].label = 'Đã đổi';
      throws(() => core.apply(plan,location),stale);
      check(core.apply(prepare(node,'2'),location),'select apply');
      eq(node.value,'2','select value');
      node.add(new Option('Mơ hồ','2'));
      eq(capture(node),null,'duplicate options fail');
    });
    run('reject credentials, controls, roles, opaque widgets and unknown form fields', () => {
      for (const type of ['password','hidden','button','file','checkbox','radio','submit','search','color']) {
        eq(capture(page(`<input id="field" name="SDT" type="${type}">`)),null,`blocked ${type}`);
      }
      for (const extra of ['disabled','readonly','aria-hidden="true"','hidden','autocomplete="username"','onchange="x()"','oninput="x()"','list="suggestions"','role="combobox"','style="opacity:0"']) {
        eq(capture(page(`<input id="field" name="SDT" ${extra}>`)),null,`blocked ${extra}`);
      }
      for (const markup of ['<div role="toolbar"><input id="field" name="SDT"></div>','<dx-number-box><input id="field" name="SDT"></dx-number-box>',
        '<dx-select-box><input id="field" name="SDT"></dx-select-box>','<div data-autosave><input id="field" name="SDT"></div>',
        '<fieldset disabled><input id="field" name="SDT"></fieldset>','<input id="field" name="userLogin">','<input id="field" name="CCCD">',
        '<input id="field" name="SDT" data-field="DiaChiHienTai">']) eq(capture(page(markup)),null,markup);
      eq(capture(page('<input id="field" name="SDT">','/login')),null,'login excludes');
      eq(capture(page('<input id="field" name="NuocTieu_BC">')),null,'CLS cannot fill admin route');
      eq(capture(page('<input id="field" name="SDT">',lab)),null,'admin cannot fill CLS route');
      const node = page('<input id="field" name="SDT">');
      mount.append(node);
      eq(capture(node),null,'non-form controls cannot bind');
    });
    run('only explicitly known DevExtreme native text controls', () => {
      const supported = page('<div class="DiaChiHienTai"><dx-text-box><input id="field" class="dx-texteditor-input" value="mẫu cũ"></dx-text-box></div>');
      const wrapper = supported.closest('.DiaChiHienTai');
      mount.append(wrapper);
      eq(capture(supported).fieldKey,'DiaChiHienTai','business wrapper');
      check(core.apply(prepare(supported,'mẫu mới'),location),'native text widget');
      wrapper.append(document.createElement('input'));
      eq(capture(supported),null,'ambiguous widget');
    });
    run('stale SPA route, form markers, exact identity, label, value and constraints', () => {
      for (const change of [node => route(modern + '#route'), node => { route(legacy); route(modern); }, node => { node.value = 'Chỗ khác'; },
        node => node.replaceWith(node.cloneNode()), node => { node.form.elements.cdId.value = '72'; },
        node => { node.labels[0].textContent = 'Đổi nhãn'; }, node => { node.maxLength = 7; }, node => { node.disabled = true; },
        node => { const div = document.createElement('div'); node.form.append(div); div.append(node); }]) {
        const node = page('<label for="field">Giả</label><input id="field" name="DiaChiHienTai" value="mẫu cũ">');
        const target = capture(node);
        const plan = core.prepare(target,'mẫu mới');
        change(node);
        check(!core.isCurrent(target,location),'stale target rejected');
        throws(() => core.apply(plan,location),stale);
        check(node.value !== 'mẫu mới','stale plan has no writes');
      }
    });
    run('page handling can cancel verification without a second dispatch', () => {
      const node = page('<input id="field" name="DiaChiHienTai" value="mẫu cũ">');
      let changes = 0;
      node.addEventListener('input', () => { node.value = 'mẫu cũ'; });
      node.addEventListener('change', () => changes++);
      eq(core.apply(prepare(node,'mẫu mới'),location),false,'page reverted');
      eq([node.value,changes],['mẫu cũ',0],'no change after failed input');
    });
    document.querySelector('#result').textContent = `PASS:${completed.length}`;
  } catch (error) {
    document.querySelector('#result').textContent = `FAIL: ${error.stack}`;
  }
}

const chromium = [process.env.MEDINET_TEST_CHROMIUM, 'C:/Program Files/Google/Chrome/Application/chrome.exe',
  'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe', '/usr/bin/chromium', '/usr/bin/google-chrome',
  '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'].find(candidate => candidate && existsSync(candidate));

test('isolated browser fixture tests real DOM only on loopback', {skip: !chromium && 'Set MEDINET_TEST_CHROMIUM to a Chromium executable'}, async () => {
  const server = createServer((request,response) => {
    response.writeHead(200, {'Content-Type':'text/html; charset=utf-8', 'Content-Security-Policy':"default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'"});
    response.end(`<!doctype html><meta charset="utf-8"><div id="fixture"></div><pre id="result">PENDING</pre><script>
${source.replace(host, localOrigin)}
(${browserCases})(${JSON.stringify(legacy)},${JSON.stringify(modern)},${JSON.stringify(lab)});</script>`);
  });
  await new Promise((resolve,reject) => server.once('error',reject).listen(0,'127.0.0.1',resolve));
  const localOrigin = `http://127.0.0.1:${server.address().port}`;
  const profile = await mkdtemp(path.join(os.tmpdir(),'medinet-core-test-'));
  try {
    const child = spawn(chromium, ['--headless=new','--disable-gpu','--disable-background-networking','--disable-component-update','--no-first-run','--no-default-browser-check',
      '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1',`--user-data-dir=${profile}`,'--dump-dom',localOrigin + modern],{stdio:['ignore','pipe','pipe']});
    let stdout = '', stderr = '';
    child.stdout.setEncoding('utf8').on('data',value => stdout += value);
    child.stderr.setEncoding('utf8').on('data',value => stderr += value);
    const timer = setTimeout(() => child.kill(), 20000);
    const code = await new Promise((resolve,reject) => { child.on('error',reject); child.on('close',resolve); }).finally(() => clearTimeout(timer));
    assert.equal(code,0,stderr);
    const actual = stdout.match(/<pre id="result">([^]*?)<\/pre>/)?.[1];
    assert.equal(actual,'PASS:7');
  } finally {
    server.close();
    await rm(profile,{recursive:true,force:true,maxRetries:3,retryDelay:100});
  }
});
