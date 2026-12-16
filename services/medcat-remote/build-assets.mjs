import {copyFile, mkdir, readdir, stat} from 'node:fs/promises';
import {pathToFileURL} from 'node:url';

const DIRECTORY = new URL('./.assets/', import.meta.url);
const SHARED = new URL('../../apps/tong-hop/src-tauri/src/mobile_remote_web/', import.meta.url);
export const FILES = ['index.html', 'style.css', 'app.js'];

export async function buildAssets() {
  await mkdir(DIRECTORY, {recursive: true});
  const existing = await readdir(DIRECTORY, {withFileTypes: true});
  if (existing.some((entry) => !FILES.includes(entry.name) || !entry.isFile())) {
    throw new Error('Refusing to stage unexpectedly named files or symlinks in the relay assets directory');
  }
  for (const name of FILES) {
    const source = new URL(name, SHARED);
    const info = await stat(source);
    if (!info.isFile() || !info.size || info.size > 256 * 1024) throw new Error(`Invalid shared asset: ${name}`);
    await copyFile(source, new URL(name, DIRECTORY));
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  await buildAssets();
  console.log('Staged exactly three shared MedCat mobile assets');
}
