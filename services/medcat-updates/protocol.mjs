export const ORIGIN = 'https://medcat.maintaindev.id.vn';
export const FEED_PATH = '/updates/latest.json';
export const HISTORY_PATH = '/updates/history.json';
// The existing channel served these before it had a machine-readable inventory.
export const LEGACY_HISTORY = Object.freeze(['3.0.12','3.0.13','3.0.14','3.0.15','3.0.16','3.0.17']);
export const INSTALLER = 'MedCat-Windows-x64.exe';
export const PLATFORM = 'windows-x86_64';
export const MAX_INSTALLER = 25 * 1024 * 1024;
export const MAX_MANIFEST = 32768;
const numeric = '(?:0|[1-9][0-9]{0,8})';
const versionPattern = new RegExp(`^${numeric}\\.${numeric}\\.${numeric}$`, 'u');
export const versionOk = value => typeof value === 'string' && versionPattern.test(value) && !/\s/u.test(value);
export function compareVersions(a, b) {
  if (!versionOk(a) || !versionOk(b)) throw new Error('Phiên bản không hợp lệ.');
  const x = a.split('.').map(Number), y = b.split('.').map(Number);
  return x[0] - y[0] || x[1] - y[1] || x[2] - y[2];
}
export const releasePath = version => {
  if (!versionOk(version)) throw new Error('Phiên bản không hợp lệ.');
  return `/updates/releases/${version}/${INSTALLER}`;
};
const isoPattern = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d{3})?Z$/u;
const utf8 = new TextEncoder();
const base64 = /^[A-Za-z0-9+/]+={0,2}$/u;
export const signatureOk = value => typeof value === 'string' && value.length >= 200 && value.length <= 2048
  && value.length % 4 === 0 && base64.test(value) && !/\s/u.test(value);
const exact = (value, expected) => value !== null && typeof value === 'object' && !Array.isArray(value)
  && Object.keys(value).length === expected.length && expected.every(key => Object.hasOwn(value, key));
export function validManifest(value) {
  if (!exact(value, ['version', 'notes', 'pub_date', 'platforms']) || !versionOk(value.version)
      || typeof value.notes !== 'string' || utf8.encode(value.notes).length > 8000
      || /[\u0000-\u0008\u000b-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/u.test(value.notes)
      || typeof value.pub_date !== 'string' || !isoPattern.test(value.pub_date)
      || !Number.isFinite(Date.parse(value.pub_date))) return false;
  const date = new Date(value.pub_date).toISOString();
  if (date !== value.pub_date && date.replace('.000Z', 'Z') !== value.pub_date) return false;
  if (!exact(value.platforms, [PLATFORM])) return false;
  const entry = value.platforms[PLATFORM];
  return exact(entry, ['signature', 'url']) && signatureOk(entry.signature)
    && entry.url === ORIGIN + releasePath(value.version);
}
export function parseHistory(bytes) {
  if (bytes.byteLength > MAX_MANIFEST) throw new Error('Danh mục bản cập nhật vượt giới hạn.');
  const value = JSON.parse(new TextDecoder('utf-8', {fatal:true}).decode(bytes));
  if (!exact(value, ['versions']) || !Array.isArray(value.versions) || value.versions.length === 0
      || !value.versions.every((version, i, list) => versionOk(version) && (i === 0 || compareVersions(list[i-1], version) < 0))) {
    throw new Error('Danh mục bản cập nhật không hợp lệ.');
  }
  return value.versions;
}
export function parseManifest(bytes) {
  if (bytes.byteLength > MAX_MANIFEST) throw new Error('Manifest vượt giới hạn.');
  const text = new TextDecoder('utf-8', {fatal: true}).decode(bytes);
  const feed = JSON.parse(text);
  if (!validManifest(feed)) throw new Error('Manifest không hợp lệ.');
  return feed;
}
