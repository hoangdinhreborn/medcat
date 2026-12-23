import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const here = name => fileURLToPath(new URL(name, import.meta.url));
const output = name => here(`./ui-build/${name}`);
mkdirSync(output(''), { recursive: true });
execFileSync(process.execPath, [require.resolve('typescript/bin/tsc'), '-p', here('./ui/tsconfig.json')], { stdio: 'inherit' });
// The WebView has no module resolver, so bundle zod's bare import into one browser ESM file.
const { buildSync } = require('esbuild');
const bundled = buildSync({
  entryPoints: [here('./ui/zod.mts')], bundle: true, format: 'esm', platform: 'browser',
  target: 'es2023', minify: true, write: false,
});
writeFileSync(output('zod.mjs'), bundled.outputFiles[0].text);
for (const asset of ['index.html', 'app.css', 'vietqr-mbbank.svg']) copyFileSync(here(`./ui/${asset}`), output(asset));
copyFileSync(here('./src-tauri/icons/icon.png'), output('app-icon.png'));

const data = JSON.parse(readFileSync(here('../../docs/design-token.json'), 'utf8'));
const props = [];
const css = value => {
  if (Array.isArray(value)) return value.map(font => /^[a-z][a-z0-9-]*$/i.test(font) ? font : JSON.stringify(font)).join(', ');
  if (typeof value === 'string' && /^\{[\w.-]+\}$/.test(value)) return `var(--${value.slice(1, -1).replaceAll('.', '-')})`;
  if (typeof value === 'number' || (typeof value === 'string' && !/[;{}]/.test(value))) return String(value);
  return '';
};
function visit(node, parts = []) {
  if (!node || typeof node !== 'object' || Array.isArray(node)) return;
  if ('$value' in node) {
    const name = parts.join('-'), value = css(node.$value);
    if (value && /^[\w-]+$/.test(name)) props.push(`  --${name}: ${value};`);
  } else for (const [key, item] of Object.entries(node)) if (!key.startsWith('$')) visit(item, [...parts, key]);
}
visit(data);
for (const name of ['main', 'sub', 'mono']) props.push(`  --font-${name}: var(--font-family-${name});`);
writeFileSync(output('tokens.css'), `/* Generated from docs/design-token.json. */\n:root {\n${props.join('\n')}\n}\n`);
