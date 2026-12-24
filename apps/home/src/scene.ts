import {
  AdditiveBlending,
  ACESFilmicToneMapping,
  BufferGeometry,
  CanvasTexture,
  Color,
  DirectionalLight,
  ExtrudeGeometry,
  FogExp2,
  Float32BufferAttribute,
  Group,
  HemisphereLight,
  LineBasicMaterial,
  LineSegments,
  MathUtils,
  Mesh,
  MeshBasicMaterial,
  MeshPhysicalMaterial,
  MeshStandardMaterial,
  PerspectiveCamera,
  PlaneGeometry,
  PMREMGenerator,
  PointLight,
  Points,
  PointsMaterial,
  Raycaster,
  RingGeometry,
  Scene,
  Shape,
  SphereGeometry,
  Sprite,
  SpriteMaterial,
  SRGBColorSpace,
  TorusGeometry,
  Vector2,
  Vector3,
  WebGLRenderer,
} from 'three';
import { RoundedBoxGeometry } from 'three/examples/jsm/geometries/RoundedBoxGeometry.js';
import { RoomEnvironment } from 'three/examples/jsm/environments/RoomEnvironment.js';
import { EffectComposer } from 'three/examples/jsm/postprocessing/EffectComposer.js';
import { RenderPass } from 'three/examples/jsm/postprocessing/RenderPass.js';
import { UnrealBloomPass } from 'three/examples/jsm/postprocessing/UnrealBloomPass.js';
import { OutputPass } from 'three/examples/jsm/postprocessing/OutputPass.js';

export type StageInfo = {
  version: string;
};

const COLORS = {
  indigo: 0x724eff,
  indigoBright: 0xa78bfa,
  indigoSoft: 0x8b5cf6,
  indigoDeep: 0x2a1b4d,
  cyan: 0xff4bc1,
  cyanBright: 0xff8ad9,
  cyanSoft: 0xf472b6,
  amber: 0xfabd01,
  green: 0xa3e81c,
  paper: 0xf4f1fb,
  dark: 0x221a36,
  ink: 0x181225,
  violet: 0xff7d00,
  white: 0xffffff,
};

function prefersReducedMotion(): boolean {
  return typeof window.matchMedia === 'function' && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}

function isSmallScreen(): boolean {
  const cores = (navigator as Navigator & { hardwareConcurrency?: number }).hardwareConcurrency ?? 8;
  return window.innerWidth < 720 || cores <= 4;
}

/* --------------------------- Texture helpers --------------------------- */

function textTexture(text: string, color = '#ffffff', weight: 500 | 600 = 600, fontPx = 54): CanvasTexture {
  const canvas = document.createElement('canvas');
  canvas.width = 256;
  canvas.height = 128;
  const ctx = canvas.getContext('2d')!;
  ctx.clearRect(0, 0, canvas.width, canvas.height);
  ctx.font = `${weight} ${fontPx}px 'IBM Plex Mono', ui-monospace, Consolas, monospace`;
  ctx.fillStyle = color;
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.fillText(text, canvas.width / 2, canvas.height / 2 + 2);
  const texture = new CanvasTexture(canvas);
  texture.colorSpace = SRGBColorSpace;
  texture.anisotropy = 4;
  return texture;
}

function glowTexture(inner = 'rgba(255,138,217,0.9)', outer = 'rgba(24,18,37,0)'): CanvasTexture {
  const canvas = document.createElement('canvas');
  canvas.width = 128;
  canvas.height = 128;
  const ctx = canvas.getContext('2d')!;
  const gradient = ctx.createRadialGradient(64, 64, 0, 64, 64, 64);
  gradient.addColorStop(0, inner);
  gradient.addColorStop(1, outer);
  ctx.fillStyle = gradient;
  ctx.fillRect(0, 0, 128, 128);
  return new CanvasTexture(canvas);
}

function label(text: string, width: number, color = '#ffffff', weight: 500 | 600 = 600, fontPx = 54): Mesh {
  const height = width / 2;
  const mesh = new Mesh(
    new PlaneGeometry(width, height),
    new MeshBasicMaterial({ map: textTexture(text, color, weight, fontPx), transparent: true, depthWrite: false }),
  );
  return mesh;
}

function standard(color: number, roughness = 0.4, metalness = 0.15, emissive = 0x000000, emissiveIntensity = 0): MeshStandardMaterial {
  return new MeshStandardMaterial({ color, roughness, metalness, emissive, emissiveIntensity });
}

/* -------------------------------- Monitor ------------------------------ */

type ToolRow = {
  group: Group;
  baseY: number;
  phase: number;
};

function buildMonitor(): { root: Group; screen: Group; rows: ToolRow[]; headerBar: Mesh } {
  const root = new Group();

  const shellMat = standard(0x2b2144, 0.35, 0.5);
  const shell = new Mesh(new RoundedBoxGeometry(4.7, 2.95, 0.16, 5, 0.09), shellMat);
  shell.position.y = 0.05;
  root.add(shell);

  const bezel = new Mesh(new RoundedBoxGeometry(4.45, 2.7, 0.06, 4, 0.05), standard(0x120d1f, 0.3, 0.4));
  bezel.position.set(0, 0.05, 0.09);
  root.add(bezel);

  const screen = new Mesh(new PlaneGeometry(4.2, 2.45), new MeshBasicMaterial({ color: 0x1b1430 }));
  screen.position.set(0, 0.05, 0.125);
  root.add(screen);

  const content = new Group();
  content.position.set(0, 0.05, 0.135);
  root.add(content);

  // Screen background gradient with a faint blueprint grid.
  const bg = document.createElement('canvas');
  bg.width = 512;
  bg.height = 300;
  const ctx = bg.getContext('2d')!;
  const grad = ctx.createLinearGradient(0, 0, 512, 300);
  grad.addColorStop(0, '#1b1430');
  grad.addColorStop(0.55, '#241a44');
  grad.addColorStop(1, '#3a1a4a');
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, 512, 300);
  ctx.strokeStyle = 'rgba(255,255,255,0.08)';
  ctx.lineWidth = 1;
  for (let x = 0; x <= 512; x += 32) {
    ctx.beginPath();
    ctx.moveTo(x, 0);
    ctx.lineTo(x, 300);
    ctx.stroke();
  }
  for (let y = 0; y <= 300; y += 32) {
    ctx.beginPath();
    ctx.moveTo(0, y);
    ctx.lineTo(512, y);
    ctx.stroke();
  }
  const bgTexture = new CanvasTexture(bg);
  bgTexture.colorSpace = SRGBColorSpace;
  const bgMesh = new Mesh(new PlaneGeometry(4.14, 2.39), new MeshBasicMaterial({ map: bgTexture }));
  bgMesh.position.z = 0.001;
  content.add(bgMesh);

  // Header strip.
  const header = new Mesh(new PlaneGeometry(4.14, 0.34), new MeshBasicMaterial({ color: 0x2a1d52 }));
  header.position.set(0, 1.03, 0.002);
  content.add(header);

  const logoDot = new Mesh(new SphereGeometry(0.075, 20, 20), new MeshBasicMaterial({ color: COLORS.indigoBright }));
  logoDot.position.set(-1.88, 1.03, 0.014);
  content.add(logoDot);

  const title = label('MedCat', 0.56, '#ffffff', 600, 52);
  title.position.set(-1.48, 1.03, 0.014);
  content.add(title);

  const statusChip = new Mesh(new PlaneGeometry(0.66, 0.2), new MeshBasicMaterial({ color: 0x3a2a6e }));
  statusChip.position.set(1.72, 1.03, 0.012);
  content.add(statusChip);
  const statusText = label('win-x64', 0.5, '#a78bfa', 500, 40);
  statusText.position.set(1.72, 1.03, 0.014);
  content.add(statusText);

  const headerBar = new Mesh(new PlaneGeometry(0.42, 0.035), new MeshBasicMaterial({ color: COLORS.indigoBright }));
  headerBar.position.set(1.3, 1.18, 0.02);
  content.add(headerBar);

  // Five tool rows (01–05).
  const tools: { code: string; accent: number; done: boolean }[] = [
    { code: '01', accent: COLORS.indigoSoft, done: true },
    { code: '02', accent: COLORS.cyanSoft, done: true },
    { code: '03', accent: COLORS.amber, done: false },
    { code: '04', accent: COLORS.green, done: true },
    { code: '05', accent: COLORS.violet, done: true },
  ];
  const rows: ToolRow[] = [];
  const rowW = 2.55;
  const rowH = 0.3;
  const gap = 0.085;
  const startY = 0.57;
  tools.forEach((tool, index) => {
    const group = new Group();
    const baseY = startY - index * (rowH + gap);
    group.position.set(-0.74, baseY, 0.02);
    const plate = new Mesh(new PlaneGeometry(rowW, rowH), new MeshBasicMaterial({ color: 0x261b45 }));
    group.add(plate);
    const accent = new Mesh(new PlaneGeometry(0.055, rowH), new MeshBasicMaterial({ color: tool.accent }));
    accent.position.set(-rowW / 2 + 0.0275, 0, 0.004);
    group.add(accent);
    const code = label(tool.code, 0.3, '#cbb9ff', 500, 50);
    code.position.set(-rowW / 2 + 0.28, 0, 0.008);
    group.add(code);
    const bar1 = new Mesh(new PlaneGeometry(0.86 - index * 0.07, 0.07), new MeshBasicMaterial({ color: 0x4b3b78 }));
    bar1.position.set(-0.32, 0.055, 0.006);
    group.add(bar1);
    const bar2 = new Mesh(new PlaneGeometry(0.55 + index * 0.04, 0.06), new MeshBasicMaterial({ color: 0x362a5c }));
    bar2.position.set(-0.48 + index * 0.02, -0.06, 0.006);
    group.add(bar2);
    const chipColor = tool.done ? 0x1e3a12 : 0x3a2c0a;
    const chip = new Mesh(new PlaneGeometry(0.22, 0.17), new MeshBasicMaterial({ color: chipColor }));
    chip.position.set(rowW / 2 - 0.16, 0, 0.006);
    group.add(chip);
    const chipText = label(tool.done ? 'OK' : '...', 0.18, tool.done ? '#a3e81c' : '#fabd01', 600, 44);
    chipText.position.set(rowW / 2 - 0.16, 0, 0.01);
    group.add(chipText);
    content.add(group);
    rows.push({ group, baseY, phase: index * 0.7 });
  });

  // Right column: progress ring and mini queue chips.
  const ringBack = new Mesh(new RingGeometry(0.33, 0.4, 48), new MeshBasicMaterial({ color: 0x2e2350 }));
  ringBack.position.set(1.25, 0.44, 0.006);
  content.add(ringBack);
  const ringArc = new Mesh(
    new RingGeometry(0.33, 0.4, 48, 1, Math.PI / 2, Math.PI * 2 * 0.92),
    new MeshBasicMaterial({ color: COLORS.cyan }),
  );
  ringArc.position.set(1.25, 0.44, 0.008);
  content.add(ringArc);
  const ringText = label('92%', 0.3, '#ffffff', 600, 46);
  ringText.position.set(1.25, 0.44, 0.012);
  content.add(ringText);

  for (let i = 0; i < 3; i++) {
    const y = 0.0 - i * 0.2;
    const chip = new Mesh(new PlaneGeometry(0.95, 0.15), new MeshBasicMaterial({ color: i === 0 ? 0x3a2a6e : 0x261b45 }));
    chip.position.set(1.25, y, 0.006);
    content.add(chip);
    const chipBar = new Mesh(new PlaneGeometry(0.52 - i * 0.1, 0.055), new MeshBasicMaterial({ color: i === 0 ? COLORS.indigoBright : 0x4b3b78 }));
    chipBar.position.set(1.05 - i * 0.05, y, 0.01);
    content.add(chipBar);
    const dot = new Mesh(new SphereGeometry(0.035, 12, 12), new MeshBasicMaterial({ color: i === 2 ? COLORS.amber : COLORS.cyan }));
    dot.position.set(1.64, y, 0.012);
    content.add(dot);
  }

  // Stand and base.
  const neck = new Mesh(new RoundedBoxGeometry(0.5, 0.5, 0.18, 3, 0.05), shellMat);
  neck.position.set(0, -1.55, -0.12);
  root.add(neck);
  const base = new Mesh(new RoundedBoxGeometry(2.1, 0.12, 1.0, 4, 0.06), shellMat);
  base.position.set(0, -1.86, -0.05);
  root.add(base);
  const baseGlow = new Mesh(new PlaneGeometry(1.3, 0.03), new MeshBasicMaterial({ color: COLORS.indigoBright }));
  baseGlow.position.set(0, -1.8, 0.46);
  root.add(baseGlow);

  return { root, screen: content, rows, headerBar };
}

/* ------------------------------ Queue cards ---------------------------- */

type QueueCard = {
  group: Group;
  baseX: number;
  baseY: number;
  phase: number;
  rowDots: Mesh[];
};

function buildQueueCard(index: number, accent: number): QueueCard {
  const group = new Group();
  const body = new Mesh(
    new RoundedBoxGeometry(0.92, 1.16, 0.06, 4, 0.06),
    standard(0x261b45, 0.5, 0.1, 0x2a1b4d, 0.45),
  );
  group.add(body);
  const tab = new Mesh(
    new RoundedBoxGeometry(0.36, 0.08, 0.07, 3, 0.03),
    new MeshStandardMaterial({ color: accent, emissive: accent, emissiveIntensity: 0.5, roughness: 0.4 }),
  );
  tab.position.set(-0.27, 0.58, 0.005);
  group.add(tab);
  const rowDots: Mesh[] = [];
  for (let i = 0; i < 4; i++) {
    const y = 0.32 - i * 0.2;
    const bar = new Mesh(new PlaneGeometry(0.56 - (i % 2) * 0.14, 0.04), new MeshBasicMaterial({ color: 0x5a4888 }));
    bar.position.set(-0.06, y, 0.036);
    group.add(bar);
    const dot = new Mesh(new SphereGeometry(0.042, 14, 14), new MeshBasicMaterial({ color: 0x4b3b78 }));
    dot.position.set(0.34, y, 0.045);
    group.add(dot);
    rowDots.push(dot);
  }
  return { group, baseX: -0.22 + index * 0.22, baseY: 0.2 - index * 0.18, phase: index * 1.1, rowDots };
}

/* ------------------------------- Phone / QR ---------------------------- */

function qrTexture(): CanvasTexture {
  const canvas = document.createElement('canvas');
  canvas.width = 256;
  canvas.height = 256;
  const ctx = canvas.getContext('2d')!;
  ctx.fillStyle = '#1b1430';
  ctx.fillRect(0, 0, 256, 256);
  const cells = 25;
  const size = 256 / cells;
  const finder = (x: number, y: number) => {
    ctx.fillStyle = '#ff4bc1';
    ctx.fillRect(x * size, y * size, 7 * size, 7 * size);
    ctx.fillStyle = '#1b1430';
    ctx.fillRect((x + 1) * size, (y + 1) * size, 5 * size, 5 * size);
    ctx.fillStyle = '#ff8ad9';
    ctx.fillRect((x + 2) * size, (y + 2) * size, 3 * size, 3 * size);
  };
  finder(1, 1);
  finder(cells - 8, 1);
  finder(1, cells - 8);
  ctx.fillStyle = '#a78bfa';
  let seed = 7;
  const next = () => {
    seed = (seed * 1103515245 + 12345) & 0x7fffffff;
    return seed;
  };
  for (let y = 0; y < cells; y++) {
    for (let x = 0; x < cells; x++) {
      const inFinder = (x < 9 && y < 9) || (x > cells - 10 && y < 9) || (x < 9 && y > cells - 10);
      const center = x >= 10 && x <= 14 && y >= 10 && y <= 14;
      if (inFinder || center) continue;
      if (next() % 100 < 46) ctx.fillRect(x * size + 0.5, y * size + 0.5, size - 1, size - 1);
    }
  }
  const texture = new CanvasTexture(canvas);
  texture.colorSpace = SRGBColorSpace;
  texture.anisotropy = 4;
  return texture;
}

function buildPhone(): { root: Group; screen: Group; beam: Group } {
  const root = new Group();
  const body = new Mesh(new RoundedBoxGeometry(0.86, 1.66, 0.09, 5, 0.09), standard(0x2b2144, 0.3, 0.5));
  root.add(body);
  const glass = new Mesh(new PlaneGeometry(0.74, 1.5), new MeshBasicMaterial({ color: 0x1b1430 }));
  glass.position.z = 0.051;
  root.add(glass);

  const screen = new Group();
  screen.position.z = 0.056;
  root.add(screen);

  const topBar = new Mesh(new PlaneGeometry(0.74, 0.16), new MeshBasicMaterial({ color: 0x2a1d52 }));
  topBar.position.y = 0.67;
  screen.add(topBar);
  const title = label('MedCat Remote', 0.58, '#cbb9ff', 500, 30);
  title.position.y = 0.67;
  screen.add(title);

  const qrPlate = new Mesh(new PlaneGeometry(0.6, 0.6), new MeshBasicMaterial({ color: 0x1b1430 }));
  qrPlate.position.y = 0.24;
  screen.add(qrPlate);
  const qr = new Mesh(new PlaneGeometry(0.52, 0.52), new MeshBasicMaterial({ map: qrTexture() }));
  qr.position.set(0, 0.24, 0.002);
  screen.add(qr);

  // Four pulsing scan corners.
  const corners = new Group();
  for (const x of [-1, 1]) {
    for (const y of [-1, 1]) {
      const dot = new Mesh(new SphereGeometry(0.028, 10, 10), new MeshBasicMaterial({ color: COLORS.cyanBright }));
      dot.position.set(x * 0.31, 0.24 + y * 0.31, 0.006);
      corners.add(dot);
    }
  }
  screen.add(corners);

  const card1 = new Mesh(new PlaneGeometry(0.58, 0.2), new MeshBasicMaterial({ color: 0x261b45 }));
  card1.position.y = -0.2;
  screen.add(card1);
  const barA = new Mesh(new PlaneGeometry(0.32, 0.05), new MeshBasicMaterial({ color: COLORS.indigoBright }));
  barA.position.set(-0.1, -0.17, 0.003);
  screen.add(barA);
  const barB = new Mesh(new PlaneGeometry(0.24, 0.04), new MeshBasicMaterial({ color: 0x4b3b78 }));
  barB.position.set(-0.14, -0.25, 0.003);
  screen.add(barB);

  const card2 = new Mesh(new PlaneGeometry(0.58, 0.34), new MeshBasicMaterial({ color: 0x221a36 }));
  card2.position.y = -0.51;
  screen.add(card2);
  for (let i = 0; i < 4; i++) {
    const bar = new Mesh(
      new PlaneGeometry(0.38 - (i % 2) * 0.1, 0.035),
      new MeshBasicMaterial({ color: i === 0 ? COLORS.cyan : 0x4b3b78 }),
    );
    bar.position.set(-0.07, -0.4 - i * 0.075, 0.003);
    screen.add(bar);
  }

  // Wifi arcs opening toward the monitor (local -x).
  const beam = new Group();
  for (let i = 0; i < 3; i++) {
    const radius = 0.1 + i * 0.09;
    const arc = new Mesh(
      new RingGeometry(radius, radius + 0.028, 32, 1, Math.PI - 0.55, 1.1),
      new MeshBasicMaterial({ color: i === 1 ? COLORS.cyanBright : COLORS.cyan, transparent: true, opacity: 0.85 - i * 0.2 }),
    );
    beam.add(arc);
  }
  beam.position.set(-0.46, 0.36, 0.02);
  root.add(beam);

  return { root, screen, beam };
}

/* ------------------------------ Shield -------------------------------- */

function buildShield(): { root: Group; ringA: Mesh; ringB: Mesh; core: Mesh } {
  const root = new Group();
  const shape = new Shape();
  shape.moveTo(0, 0.42);
  shape.lineTo(0.36, 0.28);
  shape.lineTo(0.36, 0.0);
  shape.quadraticCurveTo(0.36, -0.3, 0, -0.48);
  shape.quadraticCurveTo(-0.36, -0.3, -0.36, 0.0);
  shape.lineTo(-0.36, 0.28);
  shape.closePath();
  const geometry = new ExtrudeGeometry(shape, {
    depth: 0.09,
    bevelEnabled: true,
    bevelThickness: 0.03,
    bevelSize: 0.03,
    bevelSegments: 3,
  });
  geometry.center();
  const shield = new Mesh(
    geometry,
    new MeshPhysicalMaterial({
      color: 0x724eff,
      emissive: 0x3b1f8a,
      emissiveIntensity: 0.55,
      roughness: 0.22,
      metalness: 0.3,
      clearcoat: 0.9,
      clearcoatRoughness: 0.2,
    }),
  );
  root.add(shield);

  // Check mark embossed on the shield.
  const check = new Group();
  const stem = new Mesh(new RoundedBoxGeometry(0.1, 0.2, 0.04, 3, 0.03), new MeshBasicMaterial({ color: COLORS.cyanBright }));
  stem.position.set(-0.09, -0.02, 0.115);
  stem.rotation.z = 0.6;
  check.add(stem);
  const arm = new Mesh(new RoundedBoxGeometry(0.1, 0.36, 0.04, 3, 0.03), new MeshBasicMaterial({ color: COLORS.cyanBright }));
  arm.position.set(0.08, 0.05, 0.115);
  arm.rotation.z = -0.55;
  check.add(arm);
  root.add(check);

  const ringA = new Mesh(new TorusGeometry(0.64, 0.018, 16, 96), new MeshBasicMaterial({ color: COLORS.cyanBright }));
  ringA.rotation.x = Math.PI / 2.4;
  root.add(ringA);
  const ringB = new Mesh(
    new TorusGeometry(0.78, 0.01, 12, 96),
    new MeshBasicMaterial({ color: COLORS.indigoBright, transparent: true, opacity: 0.7 }),
  );
  ringB.rotation.x = Math.PI / 1.8;
  ringB.rotation.y = 0.5;
  root.add(ringB);

  const core = new Mesh(new SphereGeometry(0.07, 20, 20), new MeshBasicMaterial({ color: COLORS.cyanBright }));
  core.position.set(0, -0.1, 0.19);
  root.add(core);
  return { root, ringA, ringB, core };
}

/* ------------------------------ Particles ------------------------------ */

function buildParticles(count: number): Points {
  const positions = new Float32Array(count * 3);
  for (let i = 0; i < count; i++) {
    const r = 4.5 + Math.random() * 6;
    const theta = Math.random() * Math.PI * 2;
    const phi = Math.acos(2 * Math.random() - 1);
    positions[i * 3] = r * Math.sin(phi) * Math.cos(theta);
    positions[i * 3 + 1] = r * Math.cos(phi) * 0.65;
    positions[i * 3 + 2] = r * Math.sin(phi) * Math.sin(theta) - 2.5;
  }
  const geometry = new BufferGeometry();
  geometry.setAttribute('position', new Float32BufferAttribute(positions, 3));
  const material = new PointsMaterial({
    color: 0xff8ad9,
    size: 0.05,
    sizeAttenuation: true,
    transparent: true,
    opacity: 0.65,
    depthWrite: false,
    blending: AdditiveBlending,
  });
  return new Points(geometry, material);
}

/* -------------------------------- Scene -------------------------------- */

export function initScene(canvas: HTMLCanvasElement, stage: HTMLElement, info: StageInfo): () => void {
  const reduced = prefersReducedMotion();
  const small = isSmallScreen();

  let renderer: WebGLRenderer;
  try {
    renderer = new WebGLRenderer({ canvas, antialias: !small, alpha: true, powerPreference: 'high-performance' });
  } catch {
    stage.classList.add('is-fallback');
    return () => {};
  }

  const dpr = Math.min(window.devicePixelRatio || 1, small ? 1.25 : 1.75);
  renderer.setPixelRatio(dpr);
  renderer.outputColorSpace = SRGBColorSpace;
  renderer.toneMapping = ACESFilmicToneMapping;
  renderer.toneMappingExposure = 1.08;

  const scene = new Scene();
  scene.fog = new FogExp2(0x181225, 0.042);

  const camera = new PerspectiveCamera(38, 1, 0.1, 70);
  camera.position.set(0, 0.55, 9.9);

  const pmrem = new PMREMGenerator(renderer);
  const room = new RoomEnvironment();
  const env = pmrem.fromScene(room, 0.04).texture;
  scene.environment = env;
  scene.environmentIntensity = 0.5;
  room.dispose();
  pmrem.dispose();

  // Lighting.
  scene.add(new HemisphereLight(0xb9a6ff, 0x120d1f, 0.65));
  const key = new DirectionalLight(0xffffff, 2.0);
  key.position.set(4.5, 6, 7);
  scene.add(key);
  const rim = new DirectionalLight(0xff4bc1, 1.5);
  rim.position.set(-6, 2.5, -4);
  scene.add(rim);
  const warm = new PointLight(0xfabd01, 16, 12, 2);
  warm.position.set(5.2, -1.8, 3.2);
  scene.add(warm);
  const violet = new PointLight(0x724eff, 26, 14, 2);
  violet.position.set(-4.5, 1.5, 3.5);
  scene.add(violet);

  const world = new Group();
  scene.add(world);

  // Floor and glow disc.
  const floor = new Mesh(
    new PlaneGeometry(40, 40),
    new MeshStandardMaterial({ color: 0x120d1f, roughness: 0.82, metalness: 0.25 }),
  );
  floor.rotation.x = -Math.PI / 2;
  floor.position.set(0, -2.05, -1.5);
  world.add(floor);

  const floorDisc = new Mesh(
    new PlaneGeometry(14, 14),
    new MeshBasicMaterial({
      map: glowTexture('rgba(114,78,255,0.42)', 'rgba(24,18,37,0)'),
      transparent: true,
      depthWrite: false,
      blending: AdditiveBlending,
    }),
  );
  floorDisc.rotation.x = -Math.PI / 2;
  floorDisc.position.set(0, -2.03, -1.2);
  world.add(floorDisc);

  // Radial floor lines.
  const lineGeo = new BufferGeometry();
  const lineVerts: number[] = [];
  for (let i = 0; i < 36; i++) {
    const a = (i / 36) * Math.PI * 2;
    lineVerts.push(Math.cos(a) * 3.2, 0, Math.sin(a) * 3.2, Math.cos(a) * 14, 0, Math.sin(a) * 14);
  }
  lineGeo.setAttribute('position', new Float32BufferAttribute(lineVerts, 3));
  const floorLines = new LineSegments(lineGeo, new LineBasicMaterial({ color: 0x724eff, transparent: true, opacity: 0.55 }));
  floorLines.position.set(0, -2.02, -1);
  world.add(floorLines);

  // Monitor.
  const monitor = buildMonitor();
  monitor.root.position.set(0.1, 0.35, 0);
  monitor.root.rotation.y = 0.14;
  world.add(monitor.root);

  // Header shows the live release version.
  const versionLabel = label(`v${info.version}`, 0.6, '#ff8ad9', 600, 46);
  versionLabel.position.set(-0.92, 1.03, 0.014);
  monitor.screen.add(versionLabel);

  // Queue fan (three files) feeding into the monitor.
  const cardAccents = [COLORS.indigoBright, COLORS.cyan, COLORS.amber];
  const queueGroup = new Group();
  queueGroup.position.set(-2.75, -0.62, 1.9);
  queueGroup.rotation.set(0.05, 0.55, 0.02);
  queueGroup.scale.setScalar(0.8);
  world.add(queueGroup);
  const queue: QueueCard[] = [];
  for (let i = 0; i < 3; i++) {
    const card = buildQueueCard(i, cardAccents[i]!);
    card.group.position.set(card.baseX, card.baseY, i * 0.32);
    card.group.rotation.z = -0.08 + i * 0.04;
    queueGroup.add(card.group);
    queue.push(card);
  }

  // Phone with a one-time QR.
  const phone = buildPhone();
  const phonePivot = new Group();
  phonePivot.add(phone.root);
  phonePivot.position.set(2.62, 0.32, 0.95);
  phonePivot.rotation.set(0.06, -0.42, -0.1);
  world.add(phonePivot);

  // Floating shield.
  const shield = buildShield();
  shield.root.position.set(-2.65, 1.85, 1.0);
  shield.root.scale.setScalar(0.95);
  world.add(shield.root);

  // Light arcs connecting components.
  function addArc(from: Vector3, to: Vector3, lift: number, color: number, opacity: number): LineSegments {
    const mid = from.clone().add(to).multiplyScalar(0.5);
    const points: Vector3[] = [];
    for (let i = 0; i <= 48; i++) {
      const t = i / 48;
      const a = from.clone().lerp(mid, t);
      const b = mid.clone().lerp(to, t);
      const p = a.lerp(b, t);
      p.y += Math.sin(Math.PI * t) * lift;
      points.push(p);
    }
    const verts: number[] = [];
    for (let i = 0; i < points.length - 1; i++) {
      verts.push(points[i]!.x, points[i]!.y, points[i]!.z, points[i + 1]!.x, points[i + 1]!.y, points[i + 1]!.z);
    }
    const geo = new BufferGeometry();
    geo.setAttribute('position', new Float32BufferAttribute(verts, 3));
    const line = new LineSegments(geo, new LineBasicMaterial({ color, transparent: true, opacity, blending: AdditiveBlending }));
    world.add(line);
    return line;
  }
  const arcs = [
    addArc(new Vector3(-1.8, -0.35, 1.65), new Vector3(-1.25, 0.3, 0.25), 0.5, COLORS.cyan, 0.55),
    addArc(new Vector3(2.45, 0.35, 0.85), new Vector3(1.25, 0.42, 0.25), 0.45, COLORS.indigoBright, 0.5),
  ];

  // Particles.
  const particles = buildParticles(small ? 320 : 720);
  world.add(particles);

  // Focal glow sprites.
  const glow = glowTexture();
  function addSprite(x: number, y: number, z: number, scale: number, color: number, opacity: number): Sprite {
    const sprite = new Sprite(
      new SpriteMaterial({ map: glow, color, transparent: true, opacity, depthWrite: false, blending: AdditiveBlending }),
    );
    sprite.position.set(x, y, z);
    sprite.scale.setScalar(scale);
    world.add(sprite);
    return sprite;
  }
  addSprite(0.1, 0.45, 0.15, 7.2, COLORS.indigo, 0.32);
  addSprite(2.62, 0.4, 0.95, 3.0, COLORS.cyan, 0.28);
  addSprite(-2.65, 1.85, 1.0, 3.0, COLORS.cyanBright, 0.24);

  // Data orbs streaming from the queue into the monitor.
  const orbGeo = new SphereGeometry(0.045, 12, 12);
  const orbMat = new MeshBasicMaterial({ color: COLORS.cyanBright });
  const orbs: { mesh: Mesh; start: Vector3; end: Vector3; offset: number }[] = [];
  const orbCount = small ? 5 : 9;
  for (let i = 0; i < orbCount; i++) {
    const mesh = new Mesh(orbGeo, orbMat);
    const start = new Vector3(-2.7 + Math.random() * 0.5, -0.65 + Math.random() * 0.9, 1.75 + Math.random() * 0.35);
    const end = new Vector3(-0.9 + Math.random() * 0.25, 0.15 + Math.random() * 0.9, 0.15);
    world.add(mesh);
    orbs.push({ mesh, start, end, offset: i / orbCount });
  }

  // Post-processing on capable screens.
  let composer: EffectComposer | null = null;
  if (!small) {
    composer = new EffectComposer(renderer);
    composer.addPass(new RenderPass(scene, camera));
    composer.addPass(new UnrealBloomPass(new Vector2(1, 1), 0.48, 0.7, 0.62));
    composer.addPass(new OutputPass());
  }

  // Pointer parallax.
  const target = new Vector2(0, 0);
  const pointer = new Vector2(0, 0);
  const onPointerMove = (event: PointerEvent) => {
    const rect = stage.getBoundingClientRect();
    if (rect.width === 0 || rect.height === 0) return;
    const x = ((event.clientX - rect.left) / rect.width) * 2 - 1;
    const y = ((event.clientY - rect.top) / rect.height) * 2 - 1;
    target.set(MathUtils.clamp(x, -1, 1), MathUtils.clamp(y, -1, 1));
  };
  window.addEventListener('pointermove', onPointerMove, { passive: true });

  function resize(): void {
    const width = stage.clientWidth;
    const height = stage.clientHeight;
    if (width === 0 || height === 0) return;
    renderer.setSize(width, height, false);
    composer?.setPixelRatio(dpr);
    composer?.setSize(width, height);
    camera.aspect = width / height;
    const aspect = width / height;
    camera.position.z = aspect < 1.25 ? 9.9 + (1.25 - aspect) * 6 : 9.9;
    camera.updateProjectionMatrix();
  }
  resize();

  const resizeObserver = new ResizeObserver(resize);
  resizeObserver.observe(stage);

  let visible = true;
  const intersection = new IntersectionObserver(entries => {
    visible = entries[0]?.isIntersecting ?? true;
  }, { threshold: 0.02 });
  intersection.observe(stage);

  let raf = 0;
  let paused = false;
  let last = performance.now();
  let t = 0;
  let disposed = false;

  const onContextLost = (event: Event) => {
    event.preventDefault();
    stage.classList.add('is-fallback');
    dispose();
  };
  canvas.addEventListener('webglcontextlost', onContextLost);

  const onVisibility = () => {
    last = performance.now();
  };
  document.addEventListener('visibilitychange', onVisibility);

  function frame(now: number): void {
    raf = requestAnimationFrame(frame);
    if (!visible || paused || document.hidden) {
      last = now;
      return;
    }
    const dt = Math.min((now - last) / 1000, 0.05);
    last = now;
    t += dt;
    const move = reduced ? 0 : 1;

    pointer.x += (target.x - pointer.x) * Math.min(1, dt * 4);
    pointer.y += (target.y - pointer.y) * Math.min(1, dt * 4);

    // Gentle orbit + pointer parallax.
    world.rotation.y = Math.sin(t * 0.22) * 0.07 * move + pointer.x * 0.13;
    world.rotation.x = Math.cos(t * 0.19) * 0.025 * move - pointer.y * 0.055;
    world.position.y = Math.sin(t * 0.5) * 0.035 * move;

    camera.position.x = pointer.x * 0.4 + Math.sin(t * 0.13) * 0.16 * move;
    camera.position.y = 0.55 - pointer.y * 0.28 + Math.cos(t * 0.17) * 0.08 * move;
    camera.lookAt(0, 0.1, 0);

    // Monitor.
    monitor.root.rotation.y = 0.14 + Math.sin(t * 0.35) * 0.04 * move;
    monitor.root.position.y = 0.35 + Math.sin(t * 0.8) * 0.03 * move;
    monitor.rows.forEach((row, i) => {
      const active = i === 2;
      const pulse = 0.5 + 0.5 * Math.sin(t * (active ? 2.4 : 1.1) + row.phase);
      row.group.position.z = 0.02 + pulse * (active ? 0.05 : 0.02);
      row.group.position.y = row.baseY + Math.sin(t * 0.9 + row.phase) * 0.008 * move;
    });
    monitor.headerBar.position.x = 1.3 + Math.sin(t * 1.2) * 0.04;

    // Queue cards.
    queue.forEach((card, i) => {
      card.group.position.y = card.baseY + Math.sin(t * 0.9 + card.phase) * 0.08 * move;
      card.group.position.x = card.baseX + Math.sin(t * 0.6 + card.phase) * 0.03 * move;
      card.group.rotation.y = Math.sin(t * 0.55 + card.phase) * 0.1 * move;
      card.rowDots.forEach((dot, k) => {
        const progress = (t * 0.55 + i * 0.22) % 4;
        const done = k <= progress;
        const mat = dot.material as MeshBasicMaterial;
        mat.color.setHex(done ? COLORS.green : 0x3a4793);
        dot.scale.setScalar(done ? 1 + 0.16 * Math.abs(Math.sin(t * 3 + k)) : 1);
      });
    });

    // Phone.
    phonePivot.position.y = 0.32 + Math.sin(t * 0.75 + 1.2) * 0.07 * move;
    phonePivot.rotation.y = -0.42 + Math.sin(t * 0.3) * 0.08 * move;
    phone.screen.rotation.z = Math.sin(t * 0.5) * 0.015 * move;
    phone.beam.scale.setScalar((1 + 0.14 * Math.sin(t * 2.2)) * (small ? 0.9 : 1));

    // Shield.
    shield.root.position.y = 1.85 + Math.sin(t * 1.05 + 0.4) * 0.12 * move;
    shield.root.rotation.y = Math.sin(t * 0.5) * 0.3 * move;
    shield.root.rotation.z = Math.sin(t * 0.4 + 1) * 0.08 * move;
    shield.ringA.rotation.z = t * 0.8 * move;
    shield.ringB.rotation.z = -t * 0.5 * move;
    shield.core.scale.setScalar(1 + 0.25 * Math.abs(Math.sin(t * 2.6)));

    // Particles and floor.
    particles.rotation.y = t * 0.02 * move;
    particles.position.y = Math.sin(t * 0.3) * 0.15 * move;
    floorLines.rotation.y = t * 0.015 * move;

    // Orbs.
    for (const orb of orbs) {
      const phase = (t * 0.22 + orb.offset) % 1;
      const inv = 1 - phase;
      const px = orb.start.x * inv + orb.end.x * phase;
      const py = orb.start.y * inv + orb.end.y * phase + Math.sin(Math.PI * phase) * 0.65;
      const pz = orb.start.z * inv + orb.end.z * phase;
      orb.mesh.position.set(px, py, pz);
      orb.mesh.scale.setScalar(Math.max(0.001, Math.sin(Math.PI * phase) * (small ? 0.85 : 1.1)));
    }

    // Arcs shimmer.
    arcs.forEach((arc, i) => {
      const mat = arc.material as LineBasicMaterial;
      mat.opacity = 0.35 + 0.25 * Math.abs(Math.sin(t * 1.1 + i * 1.7));
    });

    if (composer) composer.render(dt);
    else renderer.render(scene, camera);
  }
  raf = requestAnimationFrame(frame);

  window.addEventListener('pagehide', () => { paused = true; });
  window.addEventListener('pageshow', () => { paused = false; last = performance.now(); });

  const dispose = () => {
    if (disposed) return;
    disposed = true;
    cancelAnimationFrame(raf);
    resizeObserver.disconnect();
    intersection.disconnect();
    window.removeEventListener('pointermove', onPointerMove);
    document.removeEventListener('visibilitychange', onVisibility);
    canvas.removeEventListener('webglcontextlost', onContextLost);
    renderer.dispose();
  };

  (window as unknown as { __medcatStage?: { version: string; stop: () => void } }).__medcatStage = {
    version: info.version,
    stop: dispose,
  };

  return dispose;
}
