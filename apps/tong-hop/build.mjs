import { spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const base = join(here, 'src-tauri');
const mode = process.argv[2] || 'build';
if (!['build', 'test', 'run'].includes(mode)) throw Error(`Chế độ build không hợp lệ: ${mode}`);
const env = { ...process.env };
function run(program, args, opts = {}) {
  const result = spawnSync(program, args, { cwd: base, env, stdio: 'inherit', ...opts });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
  return result.stdout;
}
const triple = /^host: (.+)$/m.exec(run('rustc', ['-vV'], { stdio: ['ignore', 'pipe', 'inherit'], encoding: 'utf8' }))?.[1]?.trim();
if (!/^x86_64-pc-windows-(gnu|msvc)$/.test(triple ?? '')) throw Error(`Cần Rust Windows x64, hiện có: ${triple ?? 'không xác định'}`);
if (triple.endsWith('-gnu') && !env.CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER) {
  const locations = (env.Path || env.PATH || '').split(';').filter(entry => /WinLibs|msys64/i.test(entry));
  if (env.LOCALAPPDATA) {
    const packages = join(env.LOCALAPPDATA, 'Microsoft', 'WinGet', 'Packages');
    if (existsSync(packages)) for (const item of readdirSync(packages)) {
      if (item.startsWith('BrechtSanders.WinLibs.')) locations.push(join(packages, item, 'mingw64', 'bin'));
    }
  }
  const bin = locations.find(location => existsSync(join(location, 'gcc.exe')));
  if (bin) { env.CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = join(bin, 'gcc.exe'); env.Path = `${bin};${env.Path || env.PATH || ''}`; }
}
const target = env.CARGO_TARGET_DIR ? resolve(base, env.CARGO_TARGET_DIR) : join(base, 'target');
const root = resolve(here, '../..');
const assetName = 'MedCat-Windows-x64.exe';
const feed = 'https://medcat.maintaindev.id.vn/updates/latest.json';
// Do not pass private keys to Cargo, Tauri's bundler, or any build script.
for (const key of Object.keys(env)) {
  if (/^TAURI_SIGNING_PRIVATE_KEY(?:_PATH|_PASSWORD)?$/i.test(key)) delete env[key];
}
if (mode === 'test') run('cargo', ['test', '--locked', '--no-default-features']);
else if (mode === 'run') {
  run(process.execPath, [join(here, 'build-ui.mjs')]);
  run('cargo', ['build', '--release', '--locked']);
  run(join(target, 'release', 'medinet-tong-hop.exe'), []);
} else {
  const version = JSON.parse(readFileSync(join(base, 'tauri.conf.json'), 'utf8')).version;
  if (!/^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(version)) throw Error('Phiên bản bộ cài không hợp lệ.');
  const args = [join(root, 'node_modules/@tauri-apps/cli/tauri.js'), 'build', '--ci', '--no-sign', '--bundles', 'nsis', '--target', triple];
  const requireLicense = env.MEDCAT_REQUIRE_LICENSE === '1';
  for (const key of Object.keys(env)) {
    if (/^MEDCAT_(?:ENABLE_UPDATER|OPEN_PREVIEW|REQUIRE_LICENSE)$/i.test(key)) delete env[key];
  }
  let pubkey;
  if (env.MEDINET_PUBLISH_UPDATER === '1') {
    // A trusted release always records which key must verify the separately signed installer.
    pubkey = env.TAURI_UPDATER_PUBLIC_KEY?.trim() ?? '';
    const decoded = Buffer.from(pubkey, 'base64');
    const lines = decoded.toString('utf8').trimEnd().split(/\r?\n/);
    if (!pubkey || decoded.toString('base64') !== pubkey || lines.length !== 2 || !lines[0].startsWith('untrusted comment: ') || !/^[A-Za-z0-9+/=]+$/.test(lines[1])) {
      throw Error('Thiếu hoặc sai định dạng TAURI_UPDATER_PUBLIC_KEY.');
    }
    if (env.GITHUB_REF_NAME !== `medcat-v${version}`) throw Error('Tag phát hành không khớp tauri.conf.json.');
    env.MEDCAT_ENABLE_UPDATER = '1';
    if (requireLicense) env.MEDCAT_REQUIRE_LICENSE = '1';
  }
  // Only a trusted tagged build embeds the cloud channel and public verification key.
  const updater = pubkey ? { pubkey, endpoints: [feed], requireSignedVersion: true, windows: { installMode: 'passive' } } : null;
  args.push('--config', JSON.stringify({ plugins: { updater } }));
  args.push('--', '--locked');
  run(process.execPath, [join(here, 'build-ui.mjs')]);
  const started = Date.now();
  run(process.execPath, args);
  const bundles = join(target, triple, 'release', 'bundle', 'nsis');
  const installers = readdirSync(bundles).filter(name => name.endsWith(`_${version}_x64-setup.exe`));
  if (installers.length !== 1) throw Error('Không tìm thấy đúng một bộ cài NSIS Windows x64.');
  const installer = join(bundles, installers[0]);
  const built = statSync(installer);
  if (!built.isFile() || !built.size || built.mtimeMs < started - 2_000) throw Error('Bộ cài NSIS bị thiếu hoặc không phải bản vừa tạo.');
  const dir = join(root, 'dist/tong-hop');
  mkdirSync(dir, { recursive: true });
  const filename = join(dir, assetName);
  copyFileSync(installer, filename);
  // Stage the exact release verification key so verification cannot silently switch after rotation.
  if (pubkey) writeFileSync(join(dir, 'tauri-updater.pub'), pubkey, 'utf8');
  console.log(`${basename(filename)} — ${(statSync(filename).size / 1024 / 1024).toFixed(1)} MiB`);
}
