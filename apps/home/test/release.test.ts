import assert from 'node:assert/strict';
import test from 'node:test';
import {
  FALLBACK_VERSION,
  MANIFEST_ORIGIN,
  compareVersions,
  formatDate,
  parseHistory,
  parseManifest,
  parseNotes,
  releaseUrl,
  validVersion,
} from '../src/release.ts';

const signature = Buffer.from(
  'untrusted comment: signature from tauri secret key\n' +
  `${'A'.repeat(100)}\n` +
  'trusted comment: timestamp:123\tfile:MedCat-Windows-x64.exe\tversion:3.0.23\n' +
  `${'B'.repeat(88)}\n`,
  'utf8',
).toString('base64');

function manifest(version = '3.0.23'): Record<string, unknown> {
  return {
    version,
    notes: '## MedCat 3.0.23 · Giao diện mới\n- Dùng bộ biểu tượng **Lucide** thống nhất.\n- Mục thứ hai',
    pub_date: '2026-12-21T12:38:02Z',
    platforms: {
      'windows-x86_64': {
        url: `${MANIFEST_ORIGIN}/updates/releases/${version}/MedCat-Windows-x64.exe`,
        signature,
      },
    },
  };
}

test('fallback version and release URLs stay on the fixed installer path', () => {
  assert.equal(validVersion(FALLBACK_VERSION), true);
  assert.equal(releaseUrl('3.0.23'), '/updates/releases/3.0.23/MedCat-Windows-x64.exe');
  for (const bad of ['3.01.0', 'v3.0.23', '3.0.23/..', '3.0', '3.0.23-rc', '', null]) {
    assert.equal(validVersion(bad), false);
    assert.throws(() => releaseUrl(bad as string));
  }
  assert.equal(compareVersions('3.10.0', '3.9.9') > 0, true);
});

test('accepts the public feed proof and rejects malformed manifests', () => {
  const release = parseManifest(manifest());
  assert.equal(release?.version, '3.0.23');
  assert.equal(release?.pubDate, '2026-12-21T12:38:02Z');

  const wrongUrl = manifest();
  (wrongUrl.platforms as Record<string, Record<string, unknown>>)['windows-x86_64']!.url =
    `${MANIFEST_ORIGIN}/updates/releases/3.0.23/../3.0.22/MedCat-Windows-x64.exe`;
  assert.equal(parseManifest(wrongUrl), null);

  const foreignOrigin = manifest();
  (foreignOrigin.platforms as Record<string, Record<string, unknown>>)['windows-x86_64']!.url =
    'https://example.invalid/updates/releases/3.0.23/MedCat-Windows-x64.exe';
  assert.equal(parseManifest(foreignOrigin), null);

  const extraPlatform = manifest();
  (extraPlatform.platforms as Record<string, unknown>)['linux-x86_64'] = {};
  assert.equal(parseManifest(extraPlatform), null);

  const badSignature = manifest();
  (badSignature.platforms as Record<string, Record<string, unknown>>)['windows-x86_64']!.signature = 'not-a-signature';
  assert.equal(parseManifest(badSignature), null);

  const badDate = manifest();
  badDate.pub_date = 'not a date';
  assert.equal(parseManifest(badDate), null);

  const bidiNotes = manifest();
  bidiNotes.notes = 'Tiếng Việt\u202e\u0000';
  assert.equal(parseManifest(bidiNotes), null);

  assert.equal(parseManifest({ ...manifest(), extra: true }), null);
  assert.equal(parseManifest(null), null);
  assert.equal(parseManifest(manifest('3.01.0')), null);
});

test('history must be a strictly ascending list and is returned newest-first', () => {
  assert.deepEqual(parseHistory({ versions: ['3.0.12', '3.0.13', '3.0.23'] }), ['3.0.23', '3.0.13', '3.0.12']);
  assert.equal(parseHistory({ versions: [] }), null);
  assert.equal(parseHistory({ versions: ['3.0.23', '3.0.13'] }), null);
  assert.equal(parseHistory({ versions: ['3.0.13', '3.0.13'] }), null);
  assert.equal(parseHistory({ versions: ['3.0.13', 'bad'] }), null);
  assert.equal(parseHistory({ versions: ['3.0.13'], extra: [] }), null);
});

test('release notes become safe plain-text blocks', () => {
  const release = parseManifest(manifest());
  assert.ok(release);
  const blocks = parseNotes(release.notes);
  assert.deepEqual(blocks, [
    { kind: 'heading', text: 'MedCat 3.0.23 · Giao diện mới' },
    { kind: 'item', text: 'Dùng bộ biểu tượng Lucide thống nhất.' },
    { kind: 'item', text: 'Mục thứ hai' },
  ]);
  assert.deepEqual(parseNotes('## [Liên kết](https://example.invalid)\n`code`\r\nĐoạn\u202e văn'), [
    { kind: 'heading', text: 'Liên kết' },
    { kind: 'text', text: 'code' },
    { kind: 'text', text: 'Đoạn văn' },
  ]);
});

test('dates are shown in Vietnam time with two-digit parts', () => {
  assert.equal(formatDate('2026-12-21T12:38:02Z'), '21/12/2026');
  assert.equal(formatDate('2026-12-31T18:00:00Z'), '01/01/2027');
  assert.equal(formatDate('invalid'), '');
});
