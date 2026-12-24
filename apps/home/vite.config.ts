import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vite';
import { formatDate, parseRelease, releaseUrl } from './src/release.ts';

function escapeHtml(value: string): string {
  return value
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;');
}

function renderNotes(notes: string): string {
  const out: string[] = [];
  let inList = false;
  const closeList = () => {
    if (inList) {
      out.push('</ul>');
      inList = false;
    }
  };
  const inline = (text: string) => escapeHtml(text.replace(/\*\*(.+?)\*\*/g, '$1').replace(/`([^`]+)`/g, '$1'));
  const lines = notes.replace(/\*\*(.+?)\*\*/g, '$1').split(/\r?\n/u);
  for (const raw of lines) {
    const line = raw.trim();
    if (!line) continue;
    const heading = /^#{1,6}\s+(.+)$/u.exec(line);
    if (heading) {
      closeList();
      out.push(`<h4>${inline(heading[1]!)}</h4>`);
      continue;
    }
    const item = /^[-*]\s+(.+)$/u.exec(line);
    if (item) {
      if (!inList) {
        out.push('<ul>');
        inList = true;
      }
      out.push(`<li>${inline(item[1]!)}</li>`);
      continue;
    }
    closeList();
    out.push(`<p>${inline(line)}</p>`);
  }
  closeList();
  return out.join('\n');
}

// The homepage is served by the medcat-license Worker from the shared assets
// binding under /_home/, next to the Next.js admin export at /_next/.
export default defineConfig({
  base: '/_home/',
  plugins: [
    {
      name: 'medcat-release-fallback',
      transformIndexHtml: {
        order: 'pre',
        handler(html) {
          const raw = JSON.parse(
            readFileSync(fileURLToPath(new URL('./release-fallback.json', import.meta.url)), 'utf8'),
          ) as unknown;
          const release = parseRelease(raw);
          if (!release) throw new Error('apps/home/release-fallback.json không phải manifest hợp lệ.');
          const values: Record<string, string> = {
            releaseHref: escapeHtml(releaseUrl(release.version)),
            releaseVersion: escapeHtml(release.version),
            releaseDate: escapeHtml(formatDate(release.pubDate)),
            releaseNotes: renderNotes(release.notes),
            releaseJson: JSON.stringify(release).replaceAll('<', '\\u003c'),
          };
          return html.replace(/\{\{(releaseHref|releaseVersion|releaseDate|releaseNotes|releaseJson)\}\}/gu,
            (_, key: string) => values[key] ?? '');
        },
      },
    },
  ],
  build: {
    target: 'es2022',
    outDir: 'dist',
    emptyOutDir: true,
    assetsInlineLimit: 0,
    sourcemap: false,
    chunkSizeWarningLimit: 1200,
  },
});
