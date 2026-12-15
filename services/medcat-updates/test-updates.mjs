import {strict as assert} from 'node:assert';
import {createHash, generateKeyPairSync, randomBytes, sign} from 'node:crypto';
import {mkdtemp, readFile, rm, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {test} from 'node:test';
import {argumentsFor, checkAdvance, restoreLive, stageRelease} from './promote.mjs';
import {readTrustedKey, verifyInstaller} from './minisign.mjs';
import {FEED_PATH, HISTORY_PATH, INSTALLER, LEGACY_HISTORY, ORIGIN, PLATFORM, parseHistory, releasePath, validManifest} from './protocol.mjs';
import worker from './worker.mjs';

const keypair = generateKeyPairSync('ed25519');
const id = randomBytes(8);
const publicBytes = keypair.publicKey.export({type:'spki',format:'der'}).subarray(-32);
const trustedKey = readTrustedKey(Buffer.from(`untrusted comment: test\n${Buffer.concat([Buffer.from('Ed'),id,publicBytes]).toString('base64')}\n`).toString('base64'));
const signer = (binary, statement, mode = 'ED') => {
  const sig = sign(null,createHash('blake2b512').update(binary).digest(),keypair.privateKey);
  const wrapped = Buffer.concat([Buffer.from(mode),id,sig]).toString('base64');
  const global = sign(null,Buffer.concat([sig,Buffer.from(statement)]),keypair.privateKey).toString('base64');
  return Buffer.from(`untrusted comment: test\n${wrapped}\ntrusted comment: ${statement}\n${global}\n`).toString('base64');
};
const makeRelease = version => {
  const binary = Buffer.from(`MZ fake executable for ${version}`);
  return {binary,signature:Buffer.from(signer(binary,`timestamp:1700000000\tversion:${version}`)+'\n'),publishedAt:'2026-12-01T00:00:00Z'};
};
const buildFeed = version => ({version,notes:'MedCat',pub_date:'2026-12-01T00:00:00Z',platforms:{[PLATFORM]:{signature:makeRelease(version).signature.toString().trim(),url:ORIGIN+releasePath(version)}}});

test('verify file, global version signature, algorithm, and key', () => {
  const one = makeRelease('3.0.12');
  const signature = one.signature.toString().trim();
  assert.equal(verifyInstaller(one.binary,signature,trustedKey,'3.0.12'),createHash('sha256').update(one.binary).digest('hex'));
  assert.throws(()=>verifyInstaller(Buffer.concat([one.binary,Buffer.from('tampered')]),signature,trustedKey,'3.0.12'));
  assert.throws(()=>verifyInstaller(one.binary,signature,trustedKey,'3.0.13'));
  assert.throws(()=>verifyInstaller(one.binary,signature,{...trustedKey,id:Buffer.alloc(8)},'3.0.12'));
  assert.throws(()=>verifyInstaller(one.binary,signer(one.binary,'version:3.0.12','Ed'),trustedKey,'3.0.12'));
  assert.throws(()=>verifyInstaller(one.binary,signer(one.binary,'version:3.0.12\tversion:3.0.12'),trustedKey,'3.0.12'));
  const tampered = Buffer.from(Buffer.from(signature,'base64').toString().replace('timestamp:1700000000','timestamp:1799999999')).toString('base64');
  assert.throws(()=>verifyInstaller(one.binary,tampered,trustedKey,'3.0.12'));
});

test('manifest and arguments strictly pin format, version, URL and field set', () => {
  const good = buildFeed('3.0.12');
  assert.equal(validManifest(good),true);
  for (const bad of [{...good,pub_date:'2026-02-31T00:00:00Z'},{...good,extra:true},{...good,version:'03.0.12'},
    {...good,notes:'no\u0000'}, {...good,platforms:{[PLATFORM]:{...good.platforms[PLATFORM],url:'https://example.test/abc'}}}]) assert.equal(validManifest(bad),false);
  assert.throws(()=>argumentsFor(['../tag']));
  assert.throws(()=>argumentsFor(['--check','--notes','a.md']));
  assert.throws(()=>argumentsFor(['3.0.12','--bootstrap','--bootstrap']));
  assert.equal(argumentsFor(['3.0.12','--bootstrap']).bootstrap,true);
  assert.throws(()=>checkAdvance('3.0.12',{version:'3.0.13'},null,false));
});

test('Worker routes only feed, history and exact installer, strips credentials and sets cache controls',async()=>{
  const expectPaths = [];
  const env = {ASSETS:{async fetch(request) {
    expectPaths.push(new URL(request.url).pathname);
    for (const header of ['Cookie','Authorization','Range']) assert.equal(request.headers.get(header),null);
    if (request.url.endsWith(FEED_PATH)) return Response.json(buildFeed('3.0.12'));
    if (request.url.endsWith(HISTORY_PATH)) return Response.json({versions:['3.0.12']});
    return new Response(request.method==='HEAD'?null:'MZ test',{headers:{'Content-Length':'7'}});
  }}};
  const url = ORIGIN+FEED_PATH;
  let r = await worker.fetch(new Request(url,{headers:{Cookie:'secret',Authorization:'Bearer token'}}),env);
  assert.equal(r.status,200);
  assert.equal(r.headers.get('cache-control'),'no-store');
  assert.equal((await r.json()).version,'3.0.12');
  r = await worker.fetch(new Request(url,{method:'HEAD'}),env);
  assert.equal(await r.text(),'');
  assert.ok(Number(r.headers.get('content-length'))>200);
  const exe = ORIGIN+releasePath('3.0.12');
  r = await worker.fetch(new Request(exe,{method:'HEAD',headers:{Range:'bytes=0-100'}}),env);
  assert.match(r.headers.get('cache-control'),/immutable/u);
  assert.match(r.headers.get('content-disposition'),/MedCat-Windows-x64\.exe/u);
  assert.equal(await r.text(),'');
  r = await worker.fetch(new Request(url,{method:'POST'}),env);
  assert.equal(r.status,405);
  assert.equal(r.headers.get('allow'),'GET, HEAD');
  for (const bad of [url+'?foo=1',url+'?',ORIGIN+'/admin/',exe+'.sig',exe.replace('/3.0.12/','/03.0.12/'),'https://elsewhere.test'+FEED_PATH]) {
    assert.equal((await worker.fetch(new Request(bad),env)).status,404);
  }
  const history = await worker.fetch(new Request(ORIGIN+HISTORY_PATH),env);
  assert.equal(history.headers.get('cache-control'),'no-store');
  assert.deepEqual(await history.json(),{versions:['3.0.12']});
  assert.deepEqual(expectPaths,[FEED_PATH,FEED_PATH,releasePath('3.0.12'),HISTORY_PATH]);
  assert.equal((await worker.fetch(new Request(url),{ASSETS:{fetch:()=>Response.redirect('https://example.test/')}})).status,503);
  assert.equal((await worker.fetch(new Request(url),{ASSETS:{fetch:()=>Response.json({version:'3.0.12'})}})).status,503);
});

test('CI restores all historical binaries before advancing; rejects missing, mutated or malformed history', async()=>{
  const parent = await mkdtemp(join(tmpdir(),'medcat-restore-test-'));
  let live = buildFeed('3.0.17');
  let versions = null;
  let bad = null;
  const fetcher = async url => {
    if (url === ORIGIN+FEED_PATH) return Response.json(live);
    if (url === ORIGIN+HISTORY_PATH) return versions ? Response.json({versions}) : new Response(null,{status:404});
    const version = url.split('/').at(-2);
    return new Response(bad === version ? 'corrupt' : makeRelease(version).binary);
  };
  const opts = {path:join(parent,'good'),trustedKey,fetcher,source:async v=>makeRelease(v)};
  try {
    assert.deepEqual(await restoreLive(opts),{active:'3.0.17',existing:6});
    await assert.rejects(()=>restoreLive(opts), {code:'EEXIST'});
    await stageRelease({version:'3.0.18'},opts);
    const updates = join(opts.path,'assets','updates');
    const raw = await readFile(join(updates,'history.json'));
    assert.deepEqual(parseHistory(raw),[...LEGACY_HISTORY,'3.0.18']);
    assert.deepEqual(await readFile(join(updates,'releases','3.0.12',INSTALLER)),makeRelease('3.0.12').binary);
    live = JSON.parse(await readFile(join(updates,'latest.json'),'utf8'));
    versions = parseHistory(raw);
    assert.equal((await stageRelease({check:true,published:true},opts)).existing,7);
    assert.deepEqual(await restoreLive({...opts,path:join(parent,'fresh')}),{active:'3.0.18',existing:7});
    bad='3.0.12';
    await assert.rejects(()=>restoreLive({...opts,path:join(parent,'corrupt')}),/không khớp bản đã ký/u);
    bad=null; versions = ['3.0.12','3.0.18'];
    await assert.rejects(()=>restoreLive({...opts,path:join(parent,'pruned')}),/thiếu bản phát hành/u);
    versions = null;
    await assert.rejects(()=>restoreLive({...opts,path:join(parent,'missing')}),/thiếu danh mục lịch sử/u);
    assert.throws(()=>parseHistory(Buffer.from('{"versions":["3.0.18","3.0.18"]}')));
    assert.throws(()=>parseHistory(Buffer.from('{"versions":["3.0.18","3.0.17"]}')));
  } finally { await rm(parent,{recursive:true,force:true}); }
});

test('staging retains prior immutable release and refuses stale, corrupted or unknown staging',async()=>{
  const path = await mkdtemp(join(tmpdir(),'medcat-stage-test-'));
  let live = null;
  const fetcher = async (url, opts) => {
    assert.equal(opts.redirect,'manual');
    if (url === ORIGIN+FEED_PATH) return live ? Response.json(live) : new Response(null,{status:404});
    if (url === ORIGIN+HISTORY_PATH) return Response.json({versions:live.version === '3.0.12' ? ['3.0.12'] : ['3.0.12','3.0.13']});
    assert.equal(url,ORIGIN+releasePath(live.version));
    return new Response(makeRelease(live.version).binary);
  };
  const opts = {path,trustedKey,fetcher,source:async version=>makeRelease(version)};
  try {
    await assert.rejects(()=>stageRelease({version:'3.0.12'},opts));
    await stageRelease({version:'3.0.12',bootstrap:true},opts);
    const manifestPath = join(path,'assets','updates','latest.json');
    const one = join(path,'assets','updates','releases','3.0.12',INSTALLER);
    const initial = await readFile(one);
    live = JSON.parse(await readFile(manifestPath,'utf8'));
    await assert.rejects(()=>stageRelease({version:'3.0.12'},opts));
    await stageRelease({version:'3.0.13'},opts);
    assert.deepEqual(await readFile(one),initial);
    assert.equal((await stageRelease({check:true},opts)).existing,2);
    await assert.rejects(()=>stageRelease({check:true,published:true},opts));
    await assert.rejects(()=>stageRelease({version:'3.0.14'},opts));
    live = JSON.parse(await readFile(manifestPath,'utf8'));
    assert.equal((await stageRelease({check:true,published:true},opts)).active,'3.0.13');
    await assert.rejects(()=>stageRelease({version:'3.0.13'},opts));
    await writeFile(one,Buffer.from('MZ tampered optional archive'));
    await assert.rejects(()=>stageRelease({check:true},opts));
  } finally { await rm(path,{recursive:true,force:true}); }
});
