#!/usr/bin/env node
import {execFileSync} from 'node:child_process';
import {createHash, randomUUID} from 'node:crypto';
import {lstat, mkdir, mkdtemp, open, readFile, readdir, rename, rm, unlink, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {basename, join, resolve} from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';
import {compareVersions, FEED_PATH, HISTORY_PATH, INSTALLER, LEGACY_HISTORY, MAX_INSTALLER, MAX_MANIFEST, ORIGIN, parseHistory, parseManifest, PLATFORM, releasePath, validManifest, versionOk} from './protocol.mjs';
import {readTrustedKey, verifyInstaller} from './minisign.mjs';

const REPO = 'hoangdinhreborn/medcat';
const serviceDir = fileURLToPath(new URL('.', import.meta.url));
const stageDir = resolve(serviceDir, 'stage');
const feedOnDisk = path => join(path,'assets','updates','latest.json');
const historyOnDisk = path => join(path,'assets','updates','history.json');
const releaseDir = path => join(path,'assets','updates','releases');
const sigDir = path => join(path,'signatures');
const fileInStage = (path, version) => join(releaseDir(path),version,INSTALLER);
const sigInStage = (path, version) => join(sigDir(path),`${version}.sig`);
const sha = bytes => createHash('sha256').update(bytes).digest('hex');
const usage = 'Dùng: node promote.mjs <version> [--bootstrap] [--notes <tệp-đã-duyệt>], --check [--bootstrap|--published] hoặc --restore-live (chỉ với staging mới).';
function command(args) {
  // gh uses the owner's preconfigured login or GH_TOKEN. Never pass or print it.
  try { return execFileSync('gh', args, {encoding:'utf8', stdio:['ignore','pipe','pipe'], windowsHide:true, timeout:120_000, maxBuffer:512*1024}); }
  catch { throw new Error('GitHub CLI không truy cập được đúng release hoặc biến khóa công khai. Kiểm tra đăng nhập và quyền truy cập repo.'); }
}
export function argumentsFor(argv) {
  const [first, ...rest] = argv;
  if (first === '--help' && rest.length === 0) return {help:true};
  if (first === '--restore-live' && rest.length === 0) return {restore:true};
  const check = first === '--check';
  if (!check && !versionOk(first)) throw new Error(usage);
  const result = {check, version: check ? null : first, bootstrap: false, published: false, notes: null};
  for (let i=0; i<rest.length; i++) {
    if (rest[i] === '--bootstrap' && !result.bootstrap && !result.published) result.bootstrap=true;
    else if (rest[i] === '--published' && check && !result.published && !result.bootstrap) result.published=true;
    else if (rest[i] === '--notes' && !check && !result.notes && rest[i+1] && !rest[i+1].startsWith('-')) result.notes=rest[++i];
    else throw new Error(usage);
  }
  return result;
}

async function readRegular(path, max, optional = false) {
  const stat = await lstat(path).catch(error => optional && error.code === 'ENOENT' ? null : Promise.reject(error));
  if (!stat) return null;
  if (!stat.isFile() || stat.size > max || stat.size === 0) throw new Error(`Tệp không hợp lệ: ${basename(path)}`);
  const bytes = await readFile(path);
  if (bytes.length !== stat.size) throw new Error(`Tệp đã đổi trong khi đọc: ${basename(path)}`);
  return bytes;
}
async function mkdirChecked(path) {
  await mkdir(path,{recursive:true});
  if (!(await lstat(path)).isDirectory()) throw new Error('Thư mục staging không hợp lệ.');
}
async function readHTTPS(url, max, fetcher = fetch, optional404 = false) {
  const response = await fetcher(url, {redirect:'manual',cache:'no-store',signal:AbortSignal.timeout(30_000)});
  if (response.status === 404 && optional404) return null;
  if (response.status !== 200 || !response.body) throw new Error(`Không đọc được kênh cập nhật HTTPS (${response.status}).`);
  const len = response.headers.get('content-length');
  if (len !== null && (!/^\d+$/u.test(len) || Number(len) > max)) throw new Error('Tệp trên kênh cập nhật vượt giới hạn.');
  const reader = response.body.getReader();
  const parts = [];
  let bytes = 0;
  try {
    for (;;) {
      const {value,done} = await reader.read();
      if (done) break;
      bytes += value.byteLength;
      if (bytes > max) throw new Error('Tệp trên kênh cập nhật vượt giới hạn.');
      parts.push(value);
    }
    return Buffer.concat(parts,bytes);
  } finally { await reader.cancel().catch(() => {}); }
}
export async function getLive({fetcher = fetch, bootstrap = false} = {}) {
  const bytes = await readHTTPS(ORIGIN + FEED_PATH, MAX_MANIFEST, fetcher, bootstrap);
  return bytes === null ? null : parseManifest(bytes);
}
export function checkAdvance(version, live, staged, check) {
  if (!versionOk(version)) throw new Error('Phiên bản không hợp lệ.');
  if (live && (compareVersions(version,live.version) < (check ? 0 : 1))) throw new Error('Không hạ phiên bản hay ghi đè release đang phục vụ.');
  if (staged && compareVersions(staged.version,version) > 0) throw new Error('Không hạ phiên bản đã staging.');
  if (!check && staged && staged.version !== version && (!live || compareVersions(staged.version,live.version)>0)) {
    throw new Error('Có phiên bản khác đã staging nhưng chưa công bố. Hãy hoàn tất hoặc khôi phục staging trước.');
  }
}
function verifyBound(binary, signature, key, version) {
  const text = signature.toString('latin1').replace(/\r?\n$/u,'');
  const digest = verifyInstaller(binary, text, key, version);
  return {text, digest};
}
async function verifyStage(path, key, allowPartialVersion) {
  // Restrict the upload tree to the exact allowlist, not just the HTTP routing rules.
  const root = join(path,'assets');
  const updates = join(root,'updates');
  const roots = await readdir(root);
  if (roots.length !== 1 || roots[0] !== 'updates') throw new Error('Tệp ngoài allowlist trong thư mục assets.');
  const children = await readdir(updates);
  if (children.some(name => !['latest.json','history.json','releases'].includes(name))) throw new Error('Tệp ngoài allowlist trong assets/updates.');
  const versions = new Map();
  for (const dir of await readdir(releaseDir(path),{withFileTypes:true})) {
    if (!versionOk(dir.name) || !dir.isDirectory()) throw new Error('Thư mục phiên bản không hợp lệ.');
    const children = await readdir(join(releaseDir(path),dir.name));
    if (children.length === 0 && dir.name === allowPartialVersion) continue;
    if (children.length !== 1 || children[0] !== INSTALLER) throw new Error('Tệp ngoài allowlist trong thư mục phiên bản.');
    const signature = await readRegular(sigInStage(path,dir.name),2048,dir.name === allowPartialVersion);
    if (!signature && dir.name === allowPartialVersion) continue;
    versions.set(dir.name, verifyBound(await readRegular(fileInStage(path,dir.name),MAX_INSTALLER),signature,key,dir.name));
  }
  return versions;
}
async function verifyLive(live, versions, fetcher) {
  if (!live) return;
  const entry = versions.get(live.version);
  if (!entry || live.platforms[PLATFORM].signature !== entry.text) throw new Error('Staging không có release online khớp chữ ký. Không được thay thư mục assets bằng bản lưu chưa đủ.');
  const data = await readHTTPS(ORIGIN + releasePath(live.version), MAX_INSTALLER, fetcher);
  if (sha(data) !== entry.digest) throw new Error('Nội dung bộ cài đang phục vụ không khớp bản lưu; dừng phát hành.');
}
function checkCandidate(feed, versions) {
  const entry = versions.get(feed.version);
  if (!entry || entry.text !== feed.platforms[PLATFORM].signature) throw new Error('Manifest staging không khớp chữ ký bộ cài.');
  if ([...versions.keys()].some(version => compareVersions(version,feed.version)>0)) throw new Error('Staging có file của phiên bản mới hơn manifest.');
}
async function putImmutable(path, bytes, max) {
  try { await writeFile(path,bytes,{flag:'wx'}); }
  catch (error) {
    if (error.code !== 'EEXIST') throw error;
    if (!(await readRegular(path,max)).equals(bytes)) throw new Error(`Từ chối ghi đè tệp phiên bản: ${basename(path)}`);
  }
}
async function download(version) {
  const tag = `medcat-v${version}`;
  const release = JSON.parse(command(['release','view',tag,'-R',REPO,'--json','tagName,isDraft,isPrerelease,publishedAt,assets']));
  if (release.tagName !== tag || release.isDraft !== false || release.isPrerelease !== false || !Array.isArray(release.assets)) throw new Error('Chỉ dùng release ổn định đã công bố từ đúng tag.');
  const exe = release.assets.filter(item => item.name === INSTALLER);
  const sig = release.assets.filter(item => item.name === INSTALLER+'.sig');
  if (exe.length !== 1 || sig.length !== 1 || !Number.isSafeInteger(exe[0].size) || exe[0].size < 2 || exe[0].size > MAX_INSTALLER
      || !Number.isSafeInteger(sig[0].size) || sig[0].size < 1 || sig[0].size > 2048) throw new Error('Release thiếu bộ cài/chữ ký hoặc có kích thước sai.');
  const temporary = await mkdtemp(join(tmpdir(),'medcat-release-'));
  try {
    command(['release','download',tag,'-R',REPO,'--pattern',INSTALLER,'--pattern',INSTALLER+'.sig','--dir',temporary]);
    const binary=await readRegular(join(temporary,INSTALLER),MAX_INSTALLER);
    const signature=await readRegular(join(temporary,INSTALLER+'.sig'),2048);
    if (binary.length !== exe[0].size || signature.length !== sig[0].size) throw new Error('Kích thước file tải không khớp release.');
    for (const [item,data] of [[exe[0],binary],[sig[0],signature]]) if (item.digest && item.digest !== `sha256:${sha(data)}`) throw new Error('SHA-256 không khớp release.');
    return {signature,binary,publishedAt:release.publishedAt};
  } finally { await rm(temporary,{recursive:true,force:true}); }
}

async function historyFromWire(live, fetcher) {
  const bytes = await readHTTPS(ORIGIN+HISTORY_PATH, MAX_MANIFEST, fetcher, true);
  if (!bytes) {
    // One-time migration only. A missing history after the migration must not prune releases.
    if (!LEGACY_HISTORY.includes(live.version)) throw new Error('Kênh live thiếu danh mục lịch sử; không triển khai.');
    return LEGACY_HISTORY.filter(version => compareVersions(version,live.version) <= 0);
  }
  const versions = parseHistory(bytes);
  if (versions.at(-1) !== live.version || LEGACY_HISTORY.some(version => compareVersions(version,live.version) <= 0 && !versions.includes(version))) {
    throw new Error('Danh mục live không khớp phiên bản hoặc thiếu bản phát hành đã lưu.');
  }
  return versions;
}

export async function restoreLive({path=stageDir, trustedKey, fetcher=fetch, source=download} = {}) {
  // Only run with a fresh staging directory on the CI runner; never replace a local backup.
  await mkdir(path);
  const live = await getLive({fetcher});
  const versions = await historyFromWire(live,fetcher);
  await mkdirChecked(sigDir(path));
  for (const version of versions) {
    const {binary,signature} = await source(version);
    const {text,digest} = verifyBound(binary,signature,trustedKey,version);
    const served = await readHTTPS(ORIGIN+releasePath(version), MAX_INSTALLER, fetcher);
    if (sha(served) !== digest || (version === live.version && live.platforms[PLATFORM].signature !== text)) {
      throw new Error(`Bộ cài live ${version} không khớp bản đã ký; không triển khai.`);
    }
    await mkdirChecked(join(releaseDir(path),version));
    await putImmutable(sigInStage(path,version),signature,2048);
    await putImmutable(fileInStage(path,version),binary,MAX_INSTALLER);
  }
  await putImmutable(feedOnDisk(path),Buffer.from(JSON.stringify(live)+'\n'),MAX_MANIFEST);
  await putImmutable(historyOnDisk(path),Buffer.from(JSON.stringify({versions})+'\n'),MAX_MANIFEST);
  return {active:live.version,existing:versions.length};
}

async function writeMetadata(path, target, bytes) {
  const temp = join(path,`.metadata-${randomUUID()}.json`);
  await writeFile(temp,bytes,{flag:'wx'});
  try { await rename(temp,target); } finally { await rm(temp,{force:true}); }
}

export async function stageRelease(options, {path=stageDir, trustedKey, fetcher=fetch, source=download} = {}) {
  await mkdirChecked(path);
  const lockPath = join(path,'.lock');
  const lock = await open(lockPath,'wx');
  try {
    for (const dir of [join(path,'assets'),join(path,'assets','updates'),releaseDir(path),sigDir(path)]) await mkdirChecked(dir);
    const prevBytes = await readRegular(feedOnDisk(path),MAX_MANIFEST,true);
    const staged = prevBytes && parseManifest(prevBytes);
    const live = await getLive({fetcher,bootstrap:options.bootstrap});
    const version = options.check ? staged?.version : options.version;
    checkAdvance(version,live,staged,options.check);
    const versions = await verifyStage(path,trustedKey,options.check ? null : version);
    await verifyLive(live,versions,fetcher);
    if (live && (await historyFromWire(live,fetcher)).some(version => !versions.has(version))) {
      throw new Error('Staging thiếu bản cũ đang phục vụ; không triển khai.');
    }
    const history = await readRegular(historyOnDisk(path),MAX_MANIFEST,true);
    const historyVersions = history && parseHistory(history);
    if (historyVersions && (historyVersions.at(-1) !== staged?.version || historyVersions.some(v => !versions.has(v)))) {
      throw new Error('Staging thiếu bộ cài trong danh mục đã lưu.');
    }
    if (options.check) {
      checkCandidate(staged,versions);
      if (historyVersions && historyVersions.length !== versions.size) throw new Error('Danh mục staging thiếu phiên bản.');
      if (options.published && historyVersions) {
        const served = parseHistory(await readHTTPS(ORIGIN+HISTORY_PATH,MAX_MANIFEST,fetcher));
        if (JSON.stringify(served) !== JSON.stringify(historyVersions)) throw new Error('Danh mục Cloudflare chưa khớp staging.');
      }
      if (options.published && live?.version !== version) throw new Error('Manifest live chưa công bố đúng phiên bản staging.');
      if (live?.version === version && JSON.stringify(live) !== JSON.stringify(staged)) throw new Error('Không ghi đè manifest cùng phiên bản.');
      return {version,existing:versions.size,active:live?.version ?? null};
    }
    const {binary,signature,publishedAt} = await source(version);
    const {text,digest} = verifyBound(binary,signature,trustedKey,version);
    // Release body is private by default; only an explicitly reviewed file can be published as notes.
    const notes = options.notes ? new TextDecoder('utf-8',{fatal:true}).decode(await readRegular(resolve(options.notes),8000)).replaceAll('\r\n','\n') : 'Có phiên bản MedCat mới cho Windows.';
    const feed = {version,notes,pub_date:publishedAt,platforms:{[PLATFORM]:{signature:text,url:ORIGIN+releasePath(version)}}};
    const json = Buffer.from(JSON.stringify(feed)+'\n');
    if (!validManifest(feed) || json.byteLength > MAX_MANIFEST) throw new Error('Manifest hoặc ghi chú phát hành không hợp lệ.');
    if (staged?.version === version && JSON.stringify(staged) !== JSON.stringify(feed)) throw new Error('Không thay đổi manifest đã staging cùng phiên bản.');
    await mkdirChecked(join(releaseDir(path),version));
    await putImmutable(sigInStage(path,version),signature,2048);
    await putImmutable(fileInStage(path,version),binary,MAX_INSTALLER);
    // Installers are immutable; latest.json is the only mutable upload asset.
    const next = await verifyStage(path,trustedKey);
    checkCandidate(feed,next);
    const historyJson = Buffer.from(JSON.stringify({versions:[...next.keys()].sort(compareVersions)})+'\n');
    parseHistory(historyJson);
    await writeMetadata(path,historyOnDisk(path),historyJson);
    await writeMetadata(path,feedOnDisk(path),json);
    return {version,sha256:digest,active:live?.version ?? null};
  } finally {
    await lock.close();
    await unlink(lockPath);
  }
}
async function cli() {
  const options = argumentsFor(process.argv.slice(2));
  if (options.help) { console.log(usage); return; }
  const raw = process.env.TAURI_UPDATER_PUBLIC_KEY ?? command(['variable','get','TAURI_UPDATER_PUBLIC_KEY','-R',REPO]);
  const trustedKey = readTrustedKey(raw.trim());
  const result = options.restore ? await restoreLive({trustedKey}) : await stageRelease(options,{trustedKey});
  console.log(JSON.stringify(result));
  console.log(options.check ? 'Đã kiểm tra staging; Wrangler chưa chạy.' : 'Đã staging; kiểm tra lại bằng --check ngay trước khi deploy.');
}
if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  cli().catch(error=>{ console.error(error instanceof Error ? error.message : 'Không staging được.'); process.exitCode=1; });
}
