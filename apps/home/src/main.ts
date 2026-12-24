import './styles.css';
import { initScene, type StageInfo } from './scene';
import { compareVersions, fetchJson, formatDate, parseHistory, parseManifest, parseRelease, releaseUrl, type Release } from './release';

function prefersReducedMotion(): boolean {
  return typeof window.matchMedia === 'function' && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}

function first(selector: string): HTMLElement | null {
  return document.querySelector<HTMLElement>(selector);
}

function all<T extends HTMLElement>(selector: string): NodeListOf<T> {
  return document.querySelectorAll<T>(selector);
}

function setText(selector: string, value: string): void {
  all<HTMLElement>(selector).forEach(el => { el.textContent = value; });
}

function renderStatus(el: HTMLElement, kind: 'ok' | 'warn' | 'idle', text: string): void {
  el.dataset.kind = kind;
  el.textContent = text;
}

function setDownloadTargets(version: string): void {
  const href = releaseUrl(version);
  all<HTMLAnchorElement>('[data-release-download]').forEach(link => {
    link.href = href;
    link.setAttribute('download', 'MedCat-Windows-x64.exe');
  });
  setText('[data-release-version]', version);
  setText('[data-header-version]', `v${version}`);
}

/** Renders release notes from the small Markdown subset used in release-notes/. */
function renderNotes(target: HTMLElement, raw: string): void {
  const text = raw.slice(0, 4000);
  const frag = document.createDocumentFragment();
  let list: HTMLUListElement | null = null;
  for (const rawLine of text.split(/\r?\n/)) {
    const trimmed = rawLine.trim();
    if (!trimmed) continue;
    const headingMatch = /^#{1,6}\s+(.+)$/.exec(trimmed);
    if (headingMatch) {
      list = null;
      const h = document.createElement('h4');
      h.textContent = headingMatch[1]!.replace(/\*\*(.+?)\*\*/g, '$1');
      frag.append(h);
      continue;
    }
    const itemMatch = /^[-*]\s+(.+)$/.exec(trimmed);
    const line = (itemMatch ? itemMatch[1]! : trimmed)
      .replace(/\*\*(.+?)\*\*/g, '$1')
      .replace(/`([^`]+)`/g, '$1');
    if (itemMatch) {
      if (!list) {
        list = document.createElement('ul');
        frag.append(list);
      }
      const li = document.createElement('li');
      li.textContent = line;
      list.append(li);
    } else {
      list = null;
      const p = document.createElement('p');
      p.textContent = line;
      frag.append(p);
    }
  }
  target.replaceChildren(frag);
}

function renderManifest(release: Release, live: boolean): void {
  setDownloadTargets(release.version);
  setText('[data-release-date]', live ? formatDate(release.pubDate) : '');
  const notes = first('[data-release-notes]');
  if (notes) renderNotes(notes, release.notes);
}

function renderHistory(versions: string[]): void {
  const list = first('[data-release-history]');
  if (!list) return;
  const frag = document.createDocumentFragment();
  versions.slice(0, 24).forEach((version, index) => {
    const li = document.createElement('li');
    const a = document.createElement('a');
    a.href = releaseUrl(version);
    a.setAttribute('download', 'MedCat-Windows-x64.exe');
    const code = document.createElement('code');
    code.textContent = `v${version}`;
    a.append(code);
    const pill = document.createElement('span');
    pill.className = 'latest-pill';
    pill.textContent = index === 0 ? 'Mới nhất' : 'Tải';
    a.append(pill);
    li.append(a);
    frag.append(li);
  });
  list.replaceChildren(frag);
}

/** Manifest embedded at build time by stage-home.mjs, validated the same way as the live feed. */
function builtInRelease(): Release | null {
  const script = document.querySelector<HTMLScriptElement>('#release-data');
  if (!script?.textContent) return null;
  try {
    const data: unknown = JSON.parse(script.textContent);
    return parseRelease(data);
  } catch {
    return null;
  }
}

function loadScene(canvas: HTMLCanvasElement, stage: HTMLElement, info: StageInfo): () => void {
  try {
    return initScene(canvas, stage, info);
  } catch {
    stage.classList.add('is-fallback');
    return () => {};
  }
}

async function initPage(): Promise<void> {
  document.documentElement.classList.add('js');

  // Header contrast switches once the hero scrolls away.
  const header = first('.site-header');
  const onScroll = () => header?.classList.toggle('is-scrolled', window.scrollY > 24);
  onScroll();
  window.addEventListener('scroll', onScroll, { passive: true });

  // Scroll reveal.
  const revealEls = all<HTMLElement>('[data-reveal]');
  if ('IntersectionObserver' in window && !prefersReducedMotion()) {
    const io = new IntersectionObserver(entries => {
      for (const entry of entries) {
        if (entry.isIntersecting) {
          entry.target.classList.add('is-visible');
          io.unobserve(entry.target);
        }
      }
    }, { threshold: 0.12, rootMargin: '0px 0px -8% 0px' });
    revealEls.forEach(el => io.observe(el));
  } else {
    revealEls.forEach(el => el.classList.add('is-visible'));
  }

  setText('[data-year]', String(new Date().getFullYear()));

  // Apply the validated build-time manifest first so no stale version can be
  // clicked before the live feed responds.
  const initial = builtInRelease();
  if (initial) renderManifest(initial, false);
  const stageInfo: StageInfo = { version: initial?.version ?? '3.0.23' };

  const stage = first('.hero-stage');
  const canvas = stage?.querySelector<HTMLCanvasElement>('#hero-canvas');
  let stopScene: () => void = () => {};
  if (stage && canvas) stopScene = loadScene(canvas, stage, stageInfo);
  window.addEventListener('pagehide', () => stopScene(), { once: true });

  const statusEls = all<HTMLElement>('[data-release-status]');

  // Live release feed.
  try {
    const release = parseManifest(await fetchJson('/updates/latest.json'));
    if (!release) throw new Error('invalid manifest');
    renderManifest(release, true);
    stageInfo.version = release.version;
    const note = `Kênh cập nhật trực tiếp · xác minh ${formatDate(release.pubDate)}`;
    statusEls.forEach(el => renderStatus(el, 'ok', note));
  } catch {
    statusEls.forEach(el => {
      renderStatus(el, 'warn', 'Đang hiển thị bản phát hành gần nhất đã biết; chưa kiểm tra được kênh cập nhật.');
    });
  }

  // Published history, newest first.
  try {
    const versions = parseHistory(await fetchJson('/updates/history.json'));
    if (versions) {
      renderHistory(versions);
      const active = first('[data-release-version]')?.textContent ?? '';
      // The manifest remains the source of truth for the download target; if
      // history disagrees with it, keep the manifest but mark the status.
      if (active && versions[0] && compareVersions(active, versions[0]) !== 0) {
        statusEls.forEach(el => renderStatus(el, 'warn', `Bản mới nhất đã công bố: v${versions[0]}. Hãy bấm tải lại để lấy bộ cài.`));
      }
    }
  } catch {
    // The static history list built into the HTML remains usable.
  }
}

if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', () => { void initPage(); }, { once: true });
} else {
  void initPage();
}
