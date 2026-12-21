// Lucide icon set (https://lucide.dev, ISC License).
// The MedCat desktop UI is framework-free TypeScript, so the official Lucide
// paths used by lucide-react are embedded here instead of pulling in React.

type IconNode = readonly [tag: string, attrs: Readonly<Record<string, string>>];

const ICONS = {
  'search': [
    ['path', {"d":"m21 21-4.34-4.34"}],
    ['circle', {"cx":"11","cy":"11","r":"8"}],
  ],
  'clipboard-check': [
    ['rect', {"width":"8","height":"4","x":"8","y":"2","rx":"1","ry":"1"}],
    ['path', {"d":"M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2"}],
    ['path', {"d":"m9 14 2 2 4-4"}],
  ],
  'flask-conical': [
    ['path', {"d":"M14 2v6a2 2 0 0 0 .245.96l5.51 10.08A2 2 0 0 1 18 22H6a2 2 0 0 1-1.755-2.96l5.51-10.08A2 2 0 0 0 10 8V2"}],
    ['path', {"d":"M6.453 15h11.094"}],
    ['path', {"d":"M8.5 2h7"}],
  ],
  'building-2': [
    ['path', {"d":"M10 12h4"}],
    ['path', {"d":"M10 8h4"}],
    ['path', {"d":"M14 21v-3a2 2 0 0 0-4 0v3"}],
    ['path', {"d":"M6 10H4a2 2 0 0 0-2 2v7a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V9a2 2 0 0 0-2-2h-2"}],
    ['path', {"d":"M6 21V5a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v16"}],
  ],
  'file-plus-2': [
    ['path', {"d":"M11.35 22H6a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.706.706l3.588 3.588A2.4 2.4 0 0 1 20 8v5.35"}],
    ['path', {"d":"M14 2v5a1 1 0 0 0 1 1h5"}],
    ['path', {"d":"M14 19h6"}],
    ['path', {"d":"M17 16v6"}],
  ],
  'history': [
    ['path', {"d":"M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"}],
    ['path', {"d":"M3 3v5h5"}],
    ['path', {"d":"M12 7v5l4 2"}],
  ],
  'log-out': [
    ['path', {"d":"m16 17 5-5-5-5"}],
    ['path', {"d":"M21 12H9"}],
    ['path', {"d":"M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4"}],
  ],
  'key-round': [
    ['path', {"d":"M2.586 17.414A2 2 0 0 0 2 18.828V21a1 1 0 0 0 1 1h3a1 1 0 0 0 1-1v-1a1 1 0 0 1 1-1h1a1 1 0 0 0 1-1v-1a1 1 0 0 1 1-1h.172a2 2 0 0 0 1.414-.586l.814-.814a6.5 6.5 0 1 0-4-4z"}],
    ['circle', {"cx":"16.5","cy":"7.5","r":".5","fill":"currentColor"}],
  ],
  'refresh-cw': [
    ['path', {"d":"M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8"}],
    ['path', {"d":"M21 3v5h-5"}],
    ['path', {"d":"M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16"}],
    ['path', {"d":"M8 16H3v5"}],
  ],
  'smartphone': [
    ['rect', {"x":"6","y":"2","width":"12","height":"20","rx":"2","ry":"2"}],
    ['path', {"d":"M12 18h.01"}],
  ],
  'coffee': [
    ['path', {"d":"M10 2v2"}],
    ['path', {"d":"M14 2v2"}],
    ['path', {"d":"M16 8a1 1 0 0 1 1 1v8a4 4 0 0 1-4 4H7a4 4 0 0 1-4-4V9a1 1 0 0 1 1-1h14a4 4 0 1 1 0 8h-1"}],
    ['path', {"d":"M6 2v2"}],
  ],
  'user-round': [
    ['circle', {"cx":"12","cy":"8","r":"5"}],
    ['path', {"d":"M20 21a8 8 0 0 0-16 0"}],
  ],
  'shield-check': [
    ['path', {"d":"M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z"}],
    ['path', {"d":"m9 12 2 2 4-4"}],
  ],
  'log-in': [
    ['path', {"d":"m10 17 5-5-5-5"}],
    ['path', {"d":"M15 12H3"}],
    ['path', {"d":"M15 3h4a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2h-4"}],
  ],
  'database': [
    ['ellipse', {"cx":"12","cy":"5","rx":"9","ry":"3"}],
    ['path', {"d":"M3 5v14a9 3 0 0 0 18 0V5"}],
    ['path', {"d":"M3 12a9 3 0 0 0 18 0"}],
  ],
  'git-compare-arrows': [
    ['circle', {"cx":"5","cy":"6","r":"3"}],
    ['path', {"d":"M12 6h5a2 2 0 0 1 2 2v7"}],
    ['path', {"d":"m15 9-3-3 3-3"}],
    ['circle', {"cx":"19","cy":"18","r":"3"}],
    ['path', {"d":"M12 18H7a2 2 0 0 1-2-2V9"}],
    ['path', {"d":"m9 15 3 3-3 3"}],
  ],
  'check-check': [
    ['path', {"d":"M18 6 7 17l-5-5"}],
    ['path', {"d":"m22 10-7.5 7.5L13 16"}],
  ],
  'calendar-days': [
    ['path', {"d":"M8 2v3"}],
    ['path', {"d":"M16 2v3"}],
    ['rect', {"x":"3","y":"3","width":"18","height":"18","rx":"2"}],
    ['path', {"d":"M3 9h18"}],
    ['path', {"d":"M8 13h.01"}],
    ['path', {"d":"M12 13h.01"}],
    ['path', {"d":"M16 13h.01"}],
    ['path', {"d":"M8 17h.01"}],
    ['path', {"d":"M12 17h.01"}],
    ['path', {"d":"M16 17h.01"}],
  ],
  'folder-open': [
    ['path', {"d":"m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2"}],
  ],
  'files': [
    ['path', {"d":"M15 2h-4a2 2 0 0 0-2 2v11a2 2 0 0 0 2 2h8a2 2 0 0 0 2-2V8"}],
    ['path', {"d":"M16.706 2.706A2.4 2.4 0 0 0 15 2v5a1 1 0 0 0 1 1h5a2.4 2.4 0 0 0-.706-1.706z"}],
    ['path', {"d":"M5 7a2 2 0 0 0-2 2v11a2 2 0 0 0 2 2h8a2 2 0 0 0 1.732-1"}],
  ],
  'x': [
    ['path', {"d":"M18 6 6 18"}],
    ['path', {"d":"m6 6 12 12"}],
  ],
  'download': [
    ['path', {"d":"M12 15V3"}],
    ['path', {"d":"M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"}],
    ['path', {"d":"m7 10 5 5 5-5"}],
  ],
  'arrow-left': [
    ['path', {"d":"m12 19-7-7 7-7"}],
    ['path', {"d":"M19 12H5"}],
  ],
  'arrow-right': [
    ['path', {"d":"M5 12h14"}],
    ['path', {"d":"m12 5 7 7-7 7"}],
  ],
  'scan-search': [
    ['path', {"d":"M3 7V5a2 2 0 0 1 2-2h2"}],
    ['path', {"d":"M17 3h2a2 2 0 0 1 2 2v2"}],
    ['path', {"d":"M21 17v2a2 2 0 0 1-2 2h-2"}],
    ['path', {"d":"M7 21H5a2 2 0 0 1-2-2v-2"}],
    ['circle', {"cx":"12","cy":"12","r":"3"}],
    ['path', {"d":"m16 16-1.9-1.9"}],
  ],
  'rotate-ccw': [
    ['path', {"d":"M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"}],
    ['path', {"d":"M3 3v5h5"}],
  ],
  'trash-2': [
    ['path', {"d":"M10 11v6"}],
    ['path', {"d":"M14 11v6"}],
    ['path', {"d":"M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"}],
    ['path', {"d":"M3 6h18"}],
    ['path', {"d":"M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"}],
  ],
  'upload': [
    ['path', {"d":"M12 3v12"}],
    ['path', {"d":"m17 8-5-5-5 5"}],
    ['path', {"d":"M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"}],
  ],
  'circle-stop': [
    ['circle', {"cx":"12","cy":"12","r":"10"}],
    ['rect', {"x":"9","y":"9","width":"6","height":"6","rx":"1"}],
  ],
  'file-down': [
    ['path', {"d":"M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z"}],
    ['path', {"d":"M14 2v5a1 1 0 0 0 1 1h5"}],
    ['path', {"d":"M12 18v-6"}],
    ['path', {"d":"m9 15 3 3 3-3"}],
  ],
  'chevron-left': [
    ['path', {"d":"m15 18-6-6 6-6"}],
  ],
  'chevron-right': [
    ['path', {"d":"m9 18 6-6-6-6"}],
  ],
  'check': [
    ['path', {"d":"M20 6 9 17l-5-5"}],
  ],
  'skip-forward': [
    ['path', {"d":"M21 4v16"}],
    ['path', {"d":"M6.029 4.285A2 2 0 0 0 3 6v12a2 2 0 0 0 3.029 1.715l9.997-5.998a2 2 0 0 0 .003-3.432z"}],
  ],
  'git-compare': [
    ['circle', {"cx":"18","cy":"18","r":"3"}],
    ['circle', {"cx":"6","cy":"6","r":"3"}],
    ['path', {"d":"M13 6h3a2 2 0 0 1 2 2v7"}],
    ['path', {"d":"M11 18H8a2 2 0 0 1-2-2V9"}],
  ],
  'info': [
    ['circle', {"cx":"12","cy":"12","r":"10"}],
    ['path', {"d":"M12 16v-4"}],
    ['path', {"d":"M12 8h.01"}],
  ],
  'list-checks': [
    ['path', {"d":"M13 5h8"}],
    ['path', {"d":"M13 12h8"}],
    ['path', {"d":"M13 19h8"}],
    ['path', {"d":"m3 17 2 2 4-4"}],
    ['path', {"d":"m3 7 2 2 4-4"}],
  ],
  'archive': [
    ['rect', {"width":"20","height":"5","x":"2","y":"3","rx":"1"}],
    ['path', {"d":"M4 8v11a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8"}],
    ['path', {"d":"M10 12h4"}],
  ],
  'play': [
    ['path', {"d":"M5 5a2 2 0 0 1 3.008-1.728l11.997 6.998a2 2 0 0 1 .003 3.458l-12 7A2 2 0 0 1 5 19z"}],
  ],
  'file-spreadsheet': [
    ['path', {"d":"M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z"}],
    ['path', {"d":"M14 2v5a1 1 0 0 0 1 1h5"}],
    ['path', {"d":"M8 13h2"}],
    ['path', {"d":"M14 13h2"}],
    ['path', {"d":"M8 17h2"}],
    ['path', {"d":"M14 17h2"}],
  ],
  'file-text': [
    ['path', {"d":"M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z"}],
    ['path', {"d":"M14 2v5a1 1 0 0 0 1 1h5"}],
    ['path', {"d":"M10 9H8"}],
    ['path', {"d":"M16 13H8"}],
    ['path', {"d":"M16 17H8"}],
  ],
  'table-2': [
    ['path', {"d":"M3 9h18"}],
    ['path', {"d":"M9 3v18"}],
    ['rect', {"x":"3","y":"3","width":"18","height":"18","rx":"2"}],
  ],
  'circle-alert': [
    ['circle', {"cx":"12","cy":"12","r":"10"}],
    ['line', {"x1":"12","x2":"12","y1":"8","y2":"12"}],
    ['line', {"x1":"12","x2":"12.01","y1":"16","y2":"16"}],
  ],
  'triangle-alert': [
    ['path', {"d":"m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"}],
    ['path', {"d":"M12 9v4"}],
    ['path', {"d":"M12 17h.01"}],
  ],
  'inbox': [
    ['polyline', {"points":"22 12 16 12 14 15 10 15 8 12 2 12"}],
    ['path', {"d":"M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11"}],
  ],
  'loader-circle': [
    ['path', {"d":"M21 12a9 9 0 1 1-6.219-8.56"}],
  ],
  'external-link': [
    ['path', {"d":"M15 3h6v6"}],
    ['path', {"d":"M10 14 21 3"}],
    ['path', {"d":"M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"}],
  ],
  'clock': [
    ['circle', {"cx":"12","cy":"12","r":"10"}],
    ['path', {"d":"M12 6v6l4 2"}],
  ],
  'circle-check': [
    ['circle', {"cx":"12","cy":"12","r":"10"}],
    ['path', {"d":"m16 9-5.5 5.5L8 12"}],
  ],
  'folder-clock': [
    ['path', {"d":"M17 15.5v1.7l1 .625"}],
    ['path', {"d":"M8.512 20H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H20a2 2 0 0 1 2 2v1.516"}],
    ['circle', {"cx":"17","cy":"17","r":"5"}],
  ],
  'file-search': [
    ['path', {"d":"M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z"}],
    ['path', {"d":"M14 2v5a1 1 0 0 0 1 1h5"}],
    ['circle', {"cx":"11.5","cy":"14.5","r":"2.5"}],
    ['path', {"d":"M13.3 16.3 15 18"}],
  ],
} as const satisfies Record<string, readonly IconNode[]>;

export type IconName = keyof typeof ICONS;

const SVG_NS = 'http://www.w3.org/2000/svg';
const XLINK_NS = 'http://www.w3.org/1999/xlink';

/** Adds the shared SVG symbol sheet once; icons reference it through <use>. */
export function installIconSprite() {
  if (document.getElementById('medcat-icon-sprite')) return;
  const sprite = document.createElementNS(SVG_NS, 'svg');
  sprite.id = 'medcat-icon-sprite';
  sprite.setAttribute('aria-hidden', 'true');
  sprite.style.position = 'absolute';
  sprite.style.width = '0';
  sprite.style.height = '0';
  sprite.style.overflow = 'hidden';
  for (const [name, nodes] of Object.entries(ICONS)) {
    const symbol = document.createElementNS(SVG_NS, 'symbol');
    symbol.id = `icon-${name}`;
    symbol.setAttribute('viewBox', '0 0 24 24');
    for (const [tag, attrs] of nodes) {
      const shape = document.createElementNS(SVG_NS, tag);
      for (const [key, value] of Object.entries(attrs)) shape.setAttribute(key, value);
      symbol.append(shape);
    }
    sprite.append(symbol);
  }
  document.body.prepend(sprite);
}

/** Returns a decorative Lucide icon element sized for the surrounding control. */
export function icon(name: IconName, size = 18): SVGSVGElement {
  const svg = document.createElementNS(SVG_NS, 'svg');
  svg.setAttribute('class', 'icon');
  svg.setAttribute('width', String(size));
  svg.setAttribute('height', String(size));
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('fill', 'none');
  svg.setAttribute('stroke', 'currentColor');
  svg.setAttribute('stroke-width', '1.8');
  svg.setAttribute('stroke-linecap', 'round');
  svg.setAttribute('stroke-linejoin', 'round');
  svg.setAttribute('aria-hidden', 'true');
  const use = document.createElementNS(SVG_NS, 'use');
  const href = `#icon-${name}`;
  use.setAttribute('href', href);
  use.setAttributeNS(XLINK_NS, 'xlink:href', href);
  svg.append(use);
  return svg;
}
