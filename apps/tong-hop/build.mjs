import { spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, readdirSync, statSync } from 'node:fs';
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
if (mode === 'test') run('cargo', ['test', '--locked', '--no-default-features']);
else {
  run(process.execPath, [join(here, 'build-ui.mjs')]);
  run('cargo', ['build', '--release', '--locked']);
  const target = env.CARGO_TARGET_DIR ? resolve(base, env.CARGO_TARGET_DIR) : join(base, 'target');
  const binary = join(target, 'release', 'medinet-tong-hop.exe');
  if (mode === 'run') run(binary, []);
  else {
    const dir = resolve(here, '../../dist/tong-hop');
    mkdirSync(dir, { recursive: true });
    const filename = join(dir, 'Medinet-Tong-Hop-Windows-x64.exe');
    copyFileSync(binary, filename);
    console.log(`${basename(filename)} — ${(statSync(filename).size / 1024 / 1024).toFixed(1)} MiB`);
  }
}
