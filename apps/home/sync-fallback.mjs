#!/usr/bin/env node
import { writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { parseManifest } from './src/release.ts';

// Refreshes release-fallback.json from the live update feed. Run after a new
// version is promoted to the Cloudflare channel so the static HTML fallback
// matches the newest signed release.
const url = process.argv[2] ?? 'https://medcat.maintaindev.id.vn/updates/latest.json';
const response = await fetch(url, { redirect: 'manual', signal: AbortSignal.timeout(15_000) });
if (response.status !== 200) {
  console.error(`Không đọc được manifest (${response.status}).`);
  process.exit(1);
}
const release = parseManifest(JSON.parse(await response.text()));
if (!release) {
  console.error('Manifest không hợp lệ; giữ nguyên release-fallback.json.');
  process.exit(1);
}
const target = fileURLToPath(new URL('./release-fallback.json', import.meta.url));
writeFileSync(target, `${JSON.stringify(release, null, 2)}\n`, 'utf8');
console.log(`Đã cập nhật fallback: MedCat v${release.version}`);
