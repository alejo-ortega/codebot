// Regenerates src/landing/graph.json, the data behind the homepage scene.
//
//   codebot visualize --no-open --port 4477      (in a vuejs/core v3.5.13 checkout)
//   curl -s http://127.0.0.1:4477/graph.json > graph.json
//   node scripts/build-graph.mjs graph.json /path/to/vue-core [codebot executable]
//
// Files, import links and ranked results are real codebot output. Only the
// 3D positions are invented, by a deterministic force layout.
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { forceLink, forceManyBody, forceSimulation, forceX, forceY, forceZ, forceCollide } from 'd3-force-3d';

const [snapshot, checkout, bin = 'codebot'] = process.argv.slice(2);
if (!snapshot || !checkout) {
  console.error('Usage: node scripts/build-graph.mjs GRAPH_JSON CHECKOUT [CODEBOT]');
  process.exit(1);
}

// Reviewed natural-language tasks from the published Vue benchmark set.
const questions = [
  'where are virtual DOM nodes created from type props and children',
  'how does hydration detect DOM or prop mismatches',
  'how does the compiler transform template elements before code generation',
  'how are reactive dependencies tracked and effects invalidated',
];

const { files, edges } = JSON.parse(readFileSync(snapshot, 'utf8'));
const byPath = new Map(files.map((file, index) => [file.path, index]));

const groupOf = (path) => {
  const parts = path.split('/');
  return parts[0].startsWith('packages') && parts.length > 2 ? `${parts[0]}/${parts[1]}` : 'root';
};
const sizes = new Map();
for (const { path } of files) sizes.set(groupOf(path), (sizes.get(groupOf(path)) ?? 0) + 1);
const groups = [...sizes].sort((a, b) => b[1] - a[1]).map(([name]) => name);

// Spread package centres over a flattened Fibonacci sphere, largest nearest the middle.
const centres = groups.map((_, i) => {
  const y = 1 - (2 * (i + 0.5)) / groups.length;
  const angle = i * Math.PI * (3 - Math.sqrt(5));
  const ring = Math.sqrt(1 - y * y);
  const radius = 34 + 46 * (i / groups.length);
  return [Math.cos(angle) * ring * radius * 1.25, y * radius * 0.72, Math.sin(angle) * ring * radius * 1.25];
});

const nodes = files.map(({ path, symbols }, index) => {
  const group = groups.indexOf(groupOf(path));
  const [x, y, z] = centres[group];
  const a = index * 2.399963;
  return { group, count: symbols.length, x: x + Math.cos(a) * 6, y: y + Math.sin(a * 1.7) * 6, z: z + Math.sin(a) * 6 };
});
const links = edges.map(([source, target]) => ({ source, target }));
const same = (link) => nodes[link.source.index ?? link.source].group === nodes[link.target.index ?? link.target].group;

const simulation = forceSimulation(nodes, 3)
  .force('link', forceLink(links).distance((l) => (same(l) ? 7 : 40)).strength((l) => (same(l) ? 0.12 : 0.004)))
  .force('charge', forceManyBody().strength(-5).distanceMax(40))
  .force('collide', forceCollide((n) => 1.3 + Math.sqrt(n.count) * 0.18))
  .force('x', forceX((n) => centres[n.group][0]).strength(0.13))
  .force('y', forceY((n) => centres[n.group][1]).strength(0.16))
  .force('z', forceZ((n) => centres[n.group][2]).strength(0.13))
  .stop();
simulation.tick(400);

const degree = files.map(() => 0);
for (const [a, b] of edges) { degree[a]++; degree[b]++; }

const queries = questions.map((question) => {
  const args = ['ask', question, '--limit', '5', '--json'];
  const { data } = JSON.parse(execFileSync(bin, args, { cwd: checkout, encoding: 'utf8' }));
  return {
    question,
    terms: data.terms,
    hits: data.results.map(({ name, path, start_line }) => ({ file: byPath.get(path), name, path, line: start_line })),
  };
});

const round = (n) => Math.round(n * 10) / 10;
writeFileSync(new URL('../src/landing/graph.json', import.meta.url), `${JSON.stringify({
  // Per file: x, y, z, definitions, degree, package.
  files: nodes.map((n, i) => [round(n.x), round(n.y), round(n.z), n.count, degree[i], n.group]),
  edges: edges.flat(),
  queries,
})}\n`);
console.log(`${files.length} files, ${edges.length} links, ${queries.length} questions`);
