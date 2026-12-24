import { cpSync, existsSync, mkdirSync, rmSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const adminOut = resolve(here, '../../apps/admin/out');
const homeOut = resolve(here, '../../apps/home/dist');
const stageDir = resolve(here, './admin-dist');
const homeOnly = process.argv.includes('--home-only');

if (!existsSync(resolve(homeOut, 'index.html'))) {
  throw new Error('Missing public homepage build in apps/home/dist. Run `npm --prefix apps/home run build` first.');
}

if (homeOnly) {
  if (!existsSync(stageDir)) {
    throw new Error('Chưa có admin-dist. Chạy `npm --prefix services/medcat-license run build:admin` trước.');
  }
  rmSync(resolve(stageDir, '_home'), { recursive: true, force: true });
  cpSync(homeOut, resolve(stageDir, '_home'), { recursive: true });
  console.log('Replaced only the public homepage under admin-dist/_home');
} else {
  if (!existsSync(adminOut)) {
    throw new Error('Missing Next.js build output in apps/admin/out. Run `npm --prefix apps/admin run build` first.');
  }
  rmSync(stageDir, { recursive: true, force: true });
  mkdirSync(stageDir, { recursive: true });
  cpSync(adminOut, stageDir, { recursive: true });
  // The public homepage lives beside the admin export under /_home/ so the same
  // private assets binding serves both; home-worker.mjs allowlists the paths.
  cpSync(homeOut, resolve(stageDir, '_home'), { recursive: true });
  console.log('Staged Next.js admin export and public homepage into services/medcat-license/admin-dist');
}
