import { cpSync, existsSync, mkdirSync, rmSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const outDir = resolve(here, '../../apps/admin/out');
const stageDir = resolve(here, './admin-dist');

if (!existsSync(outDir)) {
  throw new Error('Missing Next.js build output in apps/admin/out. Run `npm --prefix apps/admin run build` first.');
}

rmSync(stageDir, { recursive: true, force: true });
mkdirSync(stageDir, { recursive: true });
cpSync(outDir, stageDir, { recursive: true });
console.log('Staged Next.js admin export into services/medcat-license/admin-dist');
