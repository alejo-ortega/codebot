import {
  BufferAttribute, BufferGeometry, Color, ColorManagement, CustomBlending, Group, LineSegments, OneFactor,
  OneMinusSrcAlphaFactor, PerspectiveCamera, Points, Scene, ShaderMaterial, Vector3, WebGLRenderer,
} from 'three';
import graph from './graph.json';

// Shader colours are written straight to an sRGB canvas.
ColorManagement.enabled = false;

const files = graph.files as number[][];
const { edges, queries } = graph;

const palettes = {
  // ink 0 adds light to a dark page, ink 1 lays pigment on a light one.
  dark: { node: '#9adbc0', dust: '#3f8f74', edge: '#2f7a61', wave: '#d6fff0', hit: '#ffc45c', ink: 0, gain: 1 },
  light: { node: '#0b6b4c', dust: '#5aa88d', edge: '#6fae98', wave: '#003d2a', hit: '#d4570a', ink: 1, gain: 0.95 },
};

const pointVertex = /* glsl */ `
  attribute float aSize; attribute float aKind; attribute float aFocus; attribute float aSeed;
  uniform float uTime, uScale, uWave, uDim; uniform vec3 uOrigin;
  varying float vAlpha, vKind, vFlare;
  void main() {
    vec4 view = modelViewMatrix * vec4(position, 1.);
    gl_Position = projectionMatrix * view;
    float depth = clamp((-view.z - 190.) / 210., 0., 1.);
    float behind = uWave - distance(position, uOrigin);
    vFlare = smoothstep(-5., 0., behind) * (1. - smoothstep(0., 34., behind));
    float quiet = mix(1., mix(.2, .85, aFocus), uDim);
    float twinkle = .86 + .14 * sin(uTime * .9 + aSeed * 40.);
    vKind = aKind;
    vAlpha = mix(1., .22, depth) * quiet * twinkle * mix(.5, .95, aKind) + vFlare * .38;
    gl_PointSize = max(1.5, aSize * (1. + vFlare * .4) * uScale / -view.z);
  }`;
const pointFragment = /* glsl */ `
  uniform vec3 uNode, uDust, uWaveColor; uniform float uInk, uGain;
  varying float vAlpha, vKind, vFlare;
  void main() {
    float r = length(gl_PointCoord - .5) * 2.;
    float core = 1. - smoothstep(.3, .46, r);
    float halo = pow(max(0., 1. - r), 2.4) * .42;
    float a = mix(1. - smoothstep(.45, 1., r), max(core, halo), vKind) * min(vAlpha, 1.) * uGain;
    if (a < .004) discard;
    vec3 color = mix(mix(uDust, uNode, vKind), uWaveColor, min(vFlare, 1.) * .8);
    gl_FragColor = vec4(color * a, a * uInk);
  }`;
const edgeVertex = /* glsl */ `
  attribute float aT;
  uniform float uWave, uDim; uniform vec3 uOrigin;
  varying float vAlpha, vFlare;
  void main() {
    vec4 view = modelViewMatrix * vec4(position, 1.);
    gl_Position = projectionMatrix * view;
    float depth = clamp((-view.z - 190.) / 210., 0., 1.);
    float behind = uWave - distance(position, uOrigin);
    vFlare = smoothstep(-3., 0., behind) * (1. - smoothstep(0., 22., behind));
    vAlpha = mix(.2, .04, depth) * mix(1., .3, uDim) * (.35 + .65 * abs(aT * 2. - 1.)) + vFlare * .3;
  }`;
const edgeFragment = /* glsl */ `
  uniform vec3 uEdge, uWaveColor; uniform float uInk, uGain;
  varying float vAlpha, vFlare;
  void main() {
    float a = vAlpha * uGain;
    gl_FragColor = vec4(mix(uEdge, uWaveColor, vFlare * .55) * a, a * uInk);
  }`;
const hitVertex = /* glsl */ `
  attribute float aOn; attribute float aRank;
  uniform float uTime, uScale;
  varying float vOn, vPulse;
  void main() {
    vec4 view = modelViewMatrix * vec4(position, 1.);
    gl_Position = projectionMatrix * view;
    vOn = aOn;
    vPulse = fract(uTime * .42 - aRank * .13);
    gl_PointSize = (aRank < .5 ? 15. : 11.) * uScale / -view.z;
  }`;
const hitFragment = /* glsl */ `
  uniform vec3 uHit; uniform float uInk;
  varying float vOn, vPulse;
  void main() {
    float r = length(gl_PointCoord - .5) * 2.;
    float core = 1. - smoothstep(.13, .18, r);
    float halo = pow(max(0., 1. - r), 3.) * .7;
    float at = mix(.2, .92, vPulse);
    float ring = (1. - smoothstep(.0, .045, abs(r - at))) * (1. - vPulse) * .8;
    float flash = (1. - smoothstep(0., .9, r)) * vOn * (1. - vOn) * 3.;
    float a = min(1., max(core, halo) + ring + flash) * vOn;
    if (a < .004) discard;
    vec3 color = mix(uHit, vec3(1.), core * .55 * (1. - uInk));
    gl_FragColor = vec4(color * a, a * uInk);
  }`;

const random = (n: number) => {
  const x = Math.sin(n * 127.1 + 311.7) * 43758.5453;
  return x - Math.floor(x);
};
/** A stable spot for one of a file's definitions, on a loose shell around the file. */
function definition(file: number, index: number) {
  const [x, y, z, count] = files[file];
  const seed = file * 977 + index;
  const up = 1 - 2 * random(seed);
  const angle = random(seed + 0.5) * Math.PI * 2;
  const radius = (1.1 + Math.sqrt(count) * 0.42) * (0.55 + 0.45 * random(seed + 0.25));
  const ring = Math.sqrt(1 - up * up) * radius;
  return new Vector3(x + Math.cos(angle) * ring, y + up * radius, z + Math.sin(angle) * ring);
}
// Spread hits around their file so several matches in one file stay legible.
const hitPositions = queries.map(({ hits }) => hits.map(({ file }, rank) => {
  const [x, y, z, count] = files[file];
  const radius = 3.4 + Math.sqrt(count) * 0.42;
  const angle = rank * 2.399963 + 0.6;
  return new Vector3(x + Math.cos(angle) * radius, y + Math.sin(angle) * radius, z + Math.sin(angle * 1.7) * radius * 0.5);
}));

const ease = (t: number) => { const c = Math.min(1, Math.max(0, t)); return c * c * (3 - 2 * c); };

export interface SceneState {
  query: number;
  /** Characters of the question typed so far. */
  typed: number;
  /** 0 to 1 per ranked result. */
  on: number[];
  /** Result positions in CSS pixels relative to the canvas. */
  points: { x: number; y: number }[];
}
interface Options {
  still: boolean;
  /** Where the graph's middle sits, as fractions of the canvas, and how large it is. */
  frame: () => { x: number; y: number; zoom: number };
  onFrame: (state: SceneState) => void;
}

export function createScene(canvas: HTMLCanvasElement, { still, frame, onFrame }: Options) {
  const renderer = new WebGLRenderer({ canvas, alpha: true, antialias: true, powerPreference: 'low-power' });
  renderer.setClearColor(0, 0);
  const scene = new Scene();
  const group = new Group();
  scene.add(group);
  const camera = new PerspectiveCamera(32, 1, 10, 800);
  const uniforms = {
    uTime: { value: 0 }, uScale: { value: 1 }, uWave: { value: -999 }, uDim: { value: 0 }, uOrigin: { value: new Vector3() },
    uNode: { value: new Color() }, uDust: { value: new Color() }, uEdge: { value: new Color() },
    uWaveColor: { value: new Color() }, uHit: { value: new Color() }, uInk: { value: 0 }, uGain: { value: 1 },
  };
  const material = (vertexShader: string, fragmentShader: string) => new ShaderMaterial({
    vertexShader, fragmentShader, uniforms, transparent: true, depthTest: false, depthWrite: false,
    // Premultiplied output: alpha 0 adds light, alpha 1 covers. One switch themes the scene.
    blending: CustomBlending, blendSrc: OneFactor, blendDst: OneMinusSrcAlphaFactor,
  });

  // Import links bow gently toward the middle of the graph.
  const steps = 10;
  const line = new Float32Array((edges.length / 2) * steps * 6);
  const along = new Float32Array((edges.length / 2) * steps * 2);
  let v = 0;
  for (let e = 0; e < edges.length; e += 2) {
    const a = files[edges[e]], b = files[edges[e + 1]];
    const at = (t: number, axis: number) =>
      (1 - t) ** 2 * a[axis] + 2 * t * (1 - t) * (a[axis] + b[axis]) * 0.36 + t * t * b[axis];
    for (let s = 0; s < steps; s++) for (const t of [s / steps, (s + 1) / steps]) {
      line.set([at(t, 0), at(t, 1), at(t, 2)], v * 3);
      along[v++] = t;
    }
  }
  const edgeGeometry = new BufferGeometry();
  edgeGeometry.setAttribute('position', new BufferAttribute(line, 3));
  edgeGeometry.setAttribute('aT', new BufferAttribute(along, 1));

  const position: number[] = [], size: number[] = [], kind: number[] = [], owner: number[] = [];
  files.forEach(([x, y, z, count, degree], file) => {
    position.push(x, y, z);
    size.push(2.3 + Math.min(4.6, Math.sqrt(degree) * 0.5 + Math.sqrt(count) * 0.1));
    kind.push(1);
    owner.push(file);
    for (let i = 0; i < count; i++) {
      position.push(...definition(file, i).toArray());
      size.push(0.55 + random(file + i * 3.1) * 0.4);
      kind.push(0);
      owner.push(file);
    }
  });
  const focus = new BufferAttribute(new Float32Array(owner.length), 1);
  const pointGeometry = new BufferGeometry();
  pointGeometry.setAttribute('position', new BufferAttribute(new Float32Array(position), 3));
  pointGeometry.setAttribute('aSize', new BufferAttribute(new Float32Array(size), 1));
  pointGeometry.setAttribute('aKind', new BufferAttribute(new Float32Array(kind), 1));
  pointGeometry.setAttribute('aSeed', new BufferAttribute(new Float32Array(owner.map((_, i) => random(i))), 1));
  pointGeometry.setAttribute('aFocus', focus);

  const hitPosition = new BufferAttribute(new Float32Array(15), 3);
  const hitOn = new BufferAttribute(new Float32Array(5), 1);
  const hitGeometry = new BufferGeometry();
  hitGeometry.setAttribute('position', hitPosition);
  hitGeometry.setAttribute('aOn', hitOn);
  hitGeometry.setAttribute('aRank', new BufferAttribute(new Float32Array([0, 1, 2, 3, 4]), 1));

  const objects = [
    new LineSegments(edgeGeometry, material(edgeVertex, edgeFragment)),
    new Points(pointGeometry, material(pointVertex, pointFragment)),
    new Points(hitGeometry, material(hitVertex, hitFragment)),
  ];
  for (const object of objects) { object.frustumCulled = false; group.add(object); }

  let width = 0, height = 0, ratio = Math.min(devicePixelRatio, 2);
  let query = 0, clock = 0, yaw = 0, targetYaw = 0;
  let paused = false, visible = true, raf = 0, last = 0;
  const pointer = { x: 0, y: 0, easedX: 0, easedY: 0 };

  function select(index: number, jump = false) {
    query = (index + queries.length) % queries.length;
    clock = 0;
    const hits = hitPositions[query];
    const middle = hits.reduce((sum, p) => sum.add(p), new Vector3()).divideScalar(hits.length);
    // Turn the answer toward the viewer, slightly off axis. Of a few angles, take the
    // first that keeps every result clear of the headline, or else the closest to it.
    const front = Math.atan2(-middle.x, middle.z) - 0.3;
    const leftmost = (angle: number) => Math.min(...hits.map((p) => p.x * Math.cos(angle) + p.z * Math.sin(angle)));
    const angles = [0, 0.4, -0.4, 0.8, -0.8, 1.2, -1.2, 1.6, -1.6].map((offset) => front + offset);
    const facing = angles.find((angle) => leftmost(angle) > -44)
      ?? angles.reduce((best, angle) => (leftmost(angle) > leftmost(best) ? angle : best));
    targetYaw = facing + Math.round((yaw - facing) / (Math.PI * 2)) * Math.PI * 2;
    if (jump) yaw = targetYaw;
    hits.forEach((p, i) => hitPosition.setXYZ(i, p.x, p.y, p.z));
    hitPosition.needsUpdate = true;
    const found = new Set(queries[query].hits.map(({ file }) => file));
    owner.forEach((file, i) => focus.setX(i, found.has(file) ? 1 : 0));
    focus.needsUpdate = true;
    uniforms.uOrigin.value.set(40, -70, 90).applyAxisAngle(new Vector3(0, 1, 0), -targetYaw);
  }

  const projected = new Vector3();
  function render() {
    const { question, hits } = queries[query];
    const typing = question.length * 0.036;
    const answer = typing + 1.15;
    const end = answer + 6.4;
    const leave = 1 - ease((clock - end) / 0.7);
    const now = still ? end - 0.1 : clock;

    uniforms.uWave.value = still ? -999 : (now - typing - 0.1) * 118;
    uniforms.uDim.value = ease((now - typing - 0.5) / 1.1) * (still ? 1 : leave);
    const on = hits.map((_, i) => ease((now - answer - i * 0.17) / 0.55) * (still ? 1 : leave));
    on.forEach((value, i) => hitOn.setX(i, value));
    hitOn.needsUpdate = true;

    group.rotation.y = yaw + (still ? 0 : Math.sin(uniforms.uTime.value * 0.16) * 0.1) + pointer.easedX * 0.12;
    group.rotation.x = 0.16 + pointer.easedY * 0.07;
    renderer.render(scene, camera);

    onFrame({
      query, on,
      typed: Math.min(question.length, Math.floor(now / 0.036)),
      points: hitPositions[query].map((p) => {
        projected.copy(p).applyMatrix4(group.matrixWorld).project(camera);
        return { x: (projected.x + 1) / 2 * width, y: (1 - projected.y) / 2 * height };
      }),
    });
    if (!still && clock > end + 0.75) select(query + 1);
  }

  let slow = 0;
  function tick(time: number) {
    raf = requestAnimationFrame(tick);
    const elapsed = last ? (time - last) / 1000 : 0;
    last = time;
    const delta = Math.min(elapsed, 0.05);
    // Trade resolution for smoothness on machines that cannot keep up.
    slow = elapsed > 0.028 && elapsed < 0.5 ? slow + 1 : Math.max(0, slow - 0.5);
    if (slow > 24 && ratio > 1) { ratio = Math.max(1, ratio - 0.5); slow = 0; resize(); }
    clock += delta;
    uniforms.uTime.value += delta;
    yaw += (targetYaw - yaw) * (1 - Math.exp(-delta * 1.5));
    pointer.easedX += (pointer.x - pointer.easedX) * (1 - Math.exp(-delta * 3));
    pointer.easedY += (pointer.y - pointer.easedY) * (1 - Math.exp(-delta * 3));
    render();
  }
  function schedule() {
    cancelAnimationFrame(raf);
    last = 0;
    if (!still && !paused && visible && !document.hidden) raf = requestAnimationFrame(tick);
  }

  function resize() {
    width = canvas.clientWidth;
    height = canvas.clientHeight;
    if (!width || !height) return;
    const { x, y, zoom } = frame();
    renderer.setPixelRatio(ratio);
    renderer.setSize(width, height, false);
    camera.aspect = width / height;
    camera.position.z = 300 / zoom;
    camera.setViewOffset(width, height, (0.5 - x) * width, (0.5 - y) * height, width, height);
    // World units to device pixels at unit distance.
    uniforms.uScale.value = (height * ratio) / (2 * Math.tan((camera.fov * Math.PI) / 360));
    render();
  }

  function theme() {
    const palette = palettes[document.documentElement.dataset.theme === 'light' ? 'light' : 'dark'];
    uniforms.uNode.value.set(palette.node);
    uniforms.uDust.value.set(palette.dust);
    uniforms.uEdge.value.set(palette.edge);
    uniforms.uWaveColor.value.set(palette.wave);
    uniforms.uHit.value.set(palette.hit);
    uniforms.uInk.value = palette.ink;
    uniforms.uGain.value = palette.gain;
    if (width) render();
  }

  select(0, true);
  theme();
  resize();
  new ResizeObserver(resize).observe(canvas);
  new MutationObserver(theme).observe(document.documentElement, { attributeFilter: ['data-theme'] });
  new IntersectionObserver(([entry]) => { visible = entry.isIntersecting; schedule(); }).observe(canvas);
  document.addEventListener('visibilitychange', schedule);
  if (matchMedia('(pointer: fine)').matches) {
    addEventListener('pointermove', (event) => {
      pointer.x = (event.clientX / innerWidth) * 2 - 1;
      pointer.y = (event.clientY / innerHeight) * 2 - 1;
    }, { passive: true });
  }
  schedule();

  return {
    select(index: number) { select(index, still); if (still || paused) render(); },
    pause(value: boolean) { paused = value; schedule(); },
  };
}
