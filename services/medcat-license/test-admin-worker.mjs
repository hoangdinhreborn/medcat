import {strict as assert} from 'node:assert';
import {test} from 'node:test';
import {accessConfig, accessCredential, authorized, ORIGIN, LEGACY_ORIGIN} from './admin-worker.mjs';
import worker from './unified-worker.mjs';
import {confirmEdge} from './configure-admin-access.mjs';

const aud = 'a'.repeat(64);
const env = {MEDCAT_ADMIN_ACCESS: JSON.stringify({team:'example', aud, email:'owner@example.test'})};
const cfg = accessConfig(env);
const now = 1_700_000_000;
const claims = {iss:cfg.issuer,aud:[aud],type:'app',email:cfg.email,sub:'test-user',iat:now,nbf:now,exp:now+60};
const pair = await crypto.subtle.generateKey({name:'RSASSA-PKCS1-v1_5',hash:'SHA-256',modulusLength:2048,publicExponent:new Uint8Array([1,0,1])},true,['sign','verify']);
const jwk = {...await crypto.subtle.exportKey('jwk',pair.publicKey), kid:'key'};
const encode = obj => Buffer.from(JSON.stringify(obj)).toString('base64url');
async function sign(data = claims, head = {alg:'RS256',kid:'key'}) {
  const input = `${encode(head)}.${encode(data)}`;
  const sign = await crypto.subtle.sign('RSASSA-PKCS1-v1_5',pair.privateKey,new TextEncoder().encode(input));
  return `${input}.${Buffer.from(sign).toString('base64url')}`;
}
const lookup = async () => [jwk];

test('setup requires an anonymous login redirect to the exact configured team', async () => {
  const redirect = location => async (url, options) => {
    assert.equal(url,`${ORIGIN}/admin/`);
    assert.equal(options.redirect,'manual');
    return Response.redirect(location);
  };
  assert.equal(await confirmEdge(cfg,redirect(`${cfg.issuer}/cdn-cgi/access/login/admin`)),true);
  assert.equal(await confirmEdge(cfg,redirect('https://other.cloudflareaccess.com/cdn-cgi/access/login/admin')),false);
  assert.equal(await confirmEdge(cfg,redirect(`${cfg.issuer}/other`)),false);
  assert.equal(await confirmEdge(cfg,async () => new Response('',{status:503})),false);
});

test('only a signed application assertion for the configured owner and audience passes', async () => {
  assert.equal(await authorized(await sign(),cfg,lookup,now),true);
  for (const change of [{iss:'https://wrong.test'},{aud:['b'.repeat(64)]},{email:'other@example.test'},{sub:''},{type:'org'},{exp:now},{nbf:now+1}]) {
    assert.equal(await authorized(await sign({...claims,...change}),cfg,lookup,now),false);
  }
  assert.equal(await authorized(await sign(claims,{alg:'none',kid:'key'}),cfg,lookup,now),false);
  const [h,,s] = (await sign()).split('.');
  assert.equal(await authorized(`${h}.${encode({...claims,exp:now+3600})}.${s}`,cfg,lookup,now),false);
});

test('unconfigured and anonymous routes cannot access D1 or static assets', async () => {
  const poison = new Proxy({}, {get(){throw new Error('unexpected binding access');}});
  for (const path of ['/admin/', '/admin/_next/static/chunks/app.js','/admin/_next/static/chunks/style.css','/admin/api/licenses','/admin/api/analytics']) {
    for (const method of path.endsWith('/api/licenses') ? ['GET','POST'] : ['GET']) {
      const request = new Request(ORIGIN+path,{method});
      assert.equal((await worker.fetch(request,{ASSETS:poison,DB:poison})).status,503);
      const rejected = await worker.fetch(request,{...env, ASSETS:poison,DB:poison});
      assert.equal(rejected.status,403);
      assert.equal(rejected.headers.get('Cache-Control'),'no-store');
    }
  }
  const redirect = await worker.fetch(new Request(ORIGIN+'/admin'),{});
  assert.equal(redirect.status,308);
  assert.equal(redirect.headers.get('Location'),'/admin/');
  assert.equal(redirect.headers.get('Cache-Control'),'no-store');
  for (const path of ['/index.html', '/app.js', '/style.css', '/api/licenses', '/admin/index.html', '/cdn-cgi/access/logout']) {
    assert.equal((await worker.fetch(new Request(ORIGIN+path),{...env, ASSETS:poison, DB:poison})).status,404);
  }
  // The root now serves the anonymous homepage; it must never reach D1 or admin state.
  for (const path of ['/', '/_home/index.html', '/_home/icon.png']) {
    const response = await worker.fetch(new Request(ORIGIN+path),{...env, ASSETS:poison, DB:poison});
    assert.equal(response.status,503);
  }
  for (const origin of [LEGACY_ORIGIN,'https://other.example.test']) {
    for (const path of ['/admin','/admin/','/admin/_next/static/chunks/app.js','/admin/_next/static/chunks/style.css','/admin/api/licenses','/admin/api/analytics']) {
      assert.equal((await worker.fetch(new Request(origin+path),{...env, ASSETS:poison, DB:poison})).status,404);
    }
  }
});

test('valid owner reaches static assets and API, with security headers on both', async () => {
  const now = Math.floor(Date.now()/1000);
  const token = await sign({...claims,iat:now,nbf:now,exp:now+60});
  const previousFetch = globalThis.fetch;
  const openedAssets = [];
  const db = {withSession(mode) {
    assert.equal(mode,'first-primary');
    return {prepare(sql) {
      assert.match(sql,/SELECT/);
      return {bind() {return this;}, async first() {return null;}, async all() {return {success:true,results:[]};}};
    }};
  }};
  globalThis.fetch = async (url, options) => {
    assert.equal(url,`${cfg.issuer}/cdn-cgi/access/certs`);
    assert.equal(options.redirect,'manual');
    return Response.json({keys:[jwk]});
  };
  try {
    const bindings = {...env, DB:db, ASSETS:{async fetch(request) {
      openedAssets.push(new URL(request.url).pathname);
      return new Response('protected asset');
    }}};
    const get = (path, headers = {'Cf-Access-Jwt-Assertion':token}) => worker.fetch(new Request(ORIGIN+path,{headers}),bindings);
    assert.equal(accessCredential(new Headers({Cookie:`CF_Authorization=${token}; CF_Authorization=${token}`})),null);
    assert.equal((await get('/admin/',{Cookie:`CF_Authorization=${token}`})).status,200);
    assert.equal((await get('/admin/',{Cookie:`CF_Authorization=${token}`,'Cf-Access-Jwt-Assertion':'invalid'})).status,403);
    assert.equal((await get('/admin/',{Cookie:'CF_Authorization=invalid'})).status,403);
    openedAssets.length = 0;
    for (const path of ['/admin/', '/admin/_next/static/chunks/app.js', '/admin/_next/static/chunks/style.css']) {
      const response = await get(path);
      assert.equal(await response.text(),'protected asset');
      assert.match(response.headers.get('Content-Security-Policy'),/frame-ancestors 'none'/);
      assert.equal(response.headers.get('Cache-Control'),'no-store');
    }
    assert.deepEqual(openedAssets,['/index.html','/_next/static/chunks/app.js','/_next/static/chunks/style.css']);
    const response = await get('/admin/api/licenses');
    assert.equal(response.status,200);
    assert.deepEqual(await response.json(),{activationRequired:false,licenses:[]});
  } finally {
    globalThis.fetch = previousFetch;
  }
});
