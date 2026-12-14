import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import assert from 'node:assert/strict';
import test from 'node:test';
const read = path => readFileSync(new URL(`../extension/${path}`,import.meta.url),'utf8');

test('the unpacked extension has only isolated, top-level Medinet content scripts', () => {
  const m = JSON.parse(read('manifest.json'));
  assert.equal(m.manifest_version,3);
  assert.equal(m.content_scripts.length,1);
  assert.deepEqual(m.content_scripts[0],{
    matches:['https://quanlyskcd.medinet.org.vn/*'],
    js:['core.js','presets.js','panel.js'],run_at:'document_idle',all_frames:false,world:'ISOLATED',
  });
  for(const field of ['permissions','optional_permissions','host_permissions','background','web_accessible_resources','externally_connectable','update_url']) {
    assert.equal(m[field],undefined,field);
  }
});

test('old configured values are opt-in suggestions bound to one exact field', () => {
  const context=vm.createContext({});
  vm.runInContext(read('presets.js'),context);
  const {suggest}=context.MedinetQuickFillPresets;
  assert.equal(suggest({fieldKey:'TMH_TaiTrai_NoiTham',kind:'number'}),'0.5');
  assert.equal(suggest({fieldKey:'NuocTieu_BC',kind:'text'}),'Negative');
  assert.equal(suggest({fieldKey:'XN_Heroin',kind:'select',options:[{label:'Âm tính',value:'a'}]}),'a');
  assert.equal(suggest({fieldKey:'XN_Heroin',kind:'select',options:[{label:'Âm tính',value:'a'},{label:'Âm tính',value:'b'}]}),null);
  assert.equal(suggest({fieldKey:'Other_NuocTieu_BC',kind:'text'}),null);
  assert.equal(suggest({fieldKey:null,kind:'text'}),null);
});
