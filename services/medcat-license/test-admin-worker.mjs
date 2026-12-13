import {strict as assert} from 'node:assert';
import {test} from 'node:test';
import worker, {accessConfig, authorized, ORIGIN} from './admin-worker.mjs';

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
  for (const path of ['/', '/index.html','/app.js','/style.css','/api/licenses']) {
    for (const method of ['GET','POST']) {
      const request = new Request(ORIGIN+path,{method});
      assert.equal((await worker.fetch(request,{ASSETS:poison,DB:poison})).status,503);
      const rejected = await worker.fetch(request,{...env, ASSETS:poison,DB:poison});
      assert.equal(rejected.status,403);
      assert.equal(rejected.headers.get('Cache-Control'),'no-store');
    }
  }
  assert.equal((await worker.fetch(new Request('https://other.example.test/'),env)).status,404);
});
