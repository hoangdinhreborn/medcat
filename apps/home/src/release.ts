// Pure release-feed parsing for the public homepage. The homepage only ever
// links to the fixed Cloudflare installer path for a validated version.

export const MANIFEST_ORIGIN = 'https://medcat.maintaindev.id.vn';
export const FALLBACK_VERSION = '3.0.23';
export const FEED_URL = '/updates/latest.json';
export const HISTORY_URL = '/updates/history.json';

export type Release = {
  version: string;
  notes: string;
  pubDate: string;
};

export type NoteBlock = {
  kind: 'heading' | 'item' | 'text';
  text: string;
};

const VERSION = /^(?:0|[1-9][0-9]{0,8})\.(?:0|[1-9][0-9]{0,8})\.(?:0|[1-9][0-9]{0,8})$/u;
const BASE64 = /^[A-Za-z0-9+/]+={0,2}$/u;
const ISO_DATE = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d{3})?Z$/u;
const UNSAFE = /[\u0000-\u0008\u000b-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/u;
const NOTES_LIMIT = 4000;

export function validVersion(value: unknown): value is string {
  return typeof value === 'string' && VERSION.test(value);
}

export function compareVersions(a: string, b: string): number {
  if (!validVersion(a) || !validVersion(b)) throw new Error('invalid version');
  const x = a.split('.').map(Number);
  const y = b.split('.').map(Number);
  return (x[0]! - y[0]!) || (x[1]! - y[1]!) || (x[2]! - y[2]!);
}

export function releaseUrl(version: string): string {
  if (!validVersion(version)) throw new Error('invalid version');
  return `/updates/releases/${version}/MedCat-Windows-x64.exe`;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function exactKeys(value: Record<string, unknown>, keys: readonly string[]): boolean {
  const own = Object.keys(value);
  return own.length === keys.length && keys.every(key => Object.hasOwn(value, key));
}

function signatureOk(value: unknown): value is string {
  return typeof value === 'string' && value.length >= 200 && value.length <= 2048
    && value.length % 4 === 0 && BASE64.test(value) && !/\s/u.test(value);
}

/**
 * Validates the same structure the desktop app accepts. Returns null for
 * anything unexpected so the page keeps its static fallback instead of
 * following a malformed feed.
 */
export function parseManifest(value: unknown): Release | null {
  if (!isRecord(value) || !exactKeys(value, ['version', 'notes', 'pub_date', 'platforms'])) return null;
  const { version, notes, pub_date: pubDate, platforms } = value;
  if (!validVersion(version)) return null;
  if (typeof notes !== 'string' || notes.length > 8000 || UNSAFE.test(notes)) return null;
  if (typeof pubDate !== 'string' || !ISO_DATE.test(pubDate) || !Number.isFinite(Date.parse(pubDate))) return null;
  if (!isRecord(platforms) || !exactKeys(platforms, ['windows-x86_64'])) return null;
  const entry = platforms['windows-x86_64'];
  if (!isRecord(entry) || !exactKeys(entry, ['url', 'signature'])) return null;
  if (entry.url !== MANIFEST_ORIGIN + releaseUrl(version) || !signatureOk(entry.signature)) return null;
  return { version, notes, pubDate };
}

/**
 * History is an ascending list of published versions. The homepage accepts only
 * a strict list and returns it newest-first for display.
 */
export function validRelease(value: unknown): value is Release {
  if (!isRecord(value) || !exactKeys(value, ['version', 'notes', 'pubDate'])) return false;
  return validVersion(value.version)
    && typeof value.notes === 'string' && value.notes.length <= 8000 && !UNSAFE.test(value.notes)
    && typeof value.pubDate === 'string' && ISO_DATE.test(value.pubDate) && Number.isFinite(Date.parse(value.pubDate));
}

export function parseRelease(value: unknown): Release | null {
  return validRelease(value) ? { version: value.version, notes: value.notes, pubDate: value.pubDate } : null;
}

export function parseHistory(value: unknown): string[] | null {
  if (!isRecord(value) || !exactKeys(value, ['versions'])) return null;
  const versions = value.versions;
  if (!Array.isArray(versions) || versions.length === 0 || versions.length > 500) return null;
  const result: string[] = [];
  for (let index = 0; index < versions.length; index++) {
    const version = versions[index];
    if (!validVersion(version) || (index > 0 && compareVersions(result[index - 1]!, version) >= 0)) return null;
    result.push(version);
  }
  return result.reverse();
}

function stripInline(text: string): string {
  return text
    .replace(/\*\*(.+?)\*\*/gu, '$1')
    .replace(/__(.+?)__/gu, '$1')
    .replace(/`([^`]+)`/gu, '$1')
    .replace(/\[([^\]]+)\]\([^)]*\)/gu, '$1')
    .trim();
}

/** Converts the small Markdown subset used by release notes into plain blocks. */
export function parseNotes(raw: string): NoteBlock[] {
  const text = raw.replace(new RegExp(UNSAFE.source, 'gu'), '').slice(0, NOTES_LIMIT);
  const blocks: NoteBlock[] = [];
  for (const line of text.split(/\r?\n/u)) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    const heading = /^#{1,6}\s+(.+)$/u.exec(trimmed);
    if (heading) {
      blocks.push({ kind: 'heading', text: stripInline(heading[1]!) });
      continue;
    }
    const item = /^[-*]\s+(.+)$/u.exec(trimmed);
    if (item) {
      blocks.push({ kind: 'item', text: stripInline(item[1]!) });
      continue;
    }
    blocks.push({ kind: 'text', text: stripInline(trimmed) });
  }
  return blocks;
}

export function formatDate(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return '';
  return new Intl.DateTimeFormat('vi-VN', {
    day: '2-digit',
    month: '2-digit',
    year: 'numeric',
    timeZone: 'Asia/Ho_Chi_Minh',
  }).format(date);
}

export async function fetchJson(path: string, fetcher: typeof fetch = fetch, timeoutMs = 8000): Promise<unknown> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  try {
    const response = await fetcher(path, {
      cache: 'no-store',
      credentials: 'same-origin',
      redirect: 'error',
      headers: { Accept: 'application/json' },
      signal: controller.signal,
    });
    if (!response.ok) throw new Error('feed unavailable');
    const length = Number(response.headers.get('content-length') ?? '0');
    if (Number.isFinite(length) && length > 32768) throw new Error('feed too large');
    const text = await response.text();
    if (text.length > 65536) throw new Error('feed too large');
    return JSON.parse(text) as unknown;
  } finally {
    clearTimeout(timer);
  }
}
