import { forceSimulation, forceCollide, forceX, forceY } from "d3-force";
export interface FileData {
  path: string;
  lang: string;
  symbols: [string, string, number, number][];
}
export interface Snapshot {
  files: FileData[];
  edges: [number, number][];
  repo: string;
  indexed: number;
}
export interface Point {
  x: number;
  y: number;
}
export interface Group extends Point {
  name: string;
  ids: number[];
  r: number;
  color: string;
}
export interface Layout extends Snapshot {
  groups: Group[];
  points: Point[];
  membership: number[];
  incoming: number[][];
  outgoing: number[][];
}
const palette = [
  "#52e6bc",
  "#9992ff",
  "#55b2ff",
  "#ff9773",
  "#f3c663",
  "#f882b7",
  "#54d9ec",
  "#b594ff",
  "#9ed978",
  "#ff757e",
  "#78a4ff",
  "#d7a4ff",
  "#7acbb9",
  "#97a9c1",
];
function group(path: string) {
  const parts = path.split("/");
  if (parts[0] === "packages" && parts.length > 2) return parts[1];
  if (parts.length === 1 || parts[0].startsWith(".") || parts[0] === "packages")
    return "Root";
  return parts[0];
}
self.onmessage = async ({ data: url }) => {
  try {
    const response = await fetch(url);
    if (!response.ok) throw new Error((await response.json()).error);
    const snapshot: Snapshot = await response.json();
    const { files, edges } = snapshot;
    const buckets = new Map<string, number[]>();
    const incoming: number[][] = files.map(() => []),
      outgoing: number[][] = files.map(() => []);
    edges.forEach(([a, b]) => {
      outgoing[a].push(b);
      incoming[b].push(a);
    });
    files.forEach((file, i) => {
      const name = group(file.path);
      if (!buckets.has(name)) buckets.set(name, []);
      buckets.get(name)!.push(i);
    });
    const sorted = [...buckets].sort((a, b) => b[1].length - a[1].length);
    const groups: Group[] = sorted.map(([name, ids], i) => {
      const angle = i * 2.4;
      return {
        name,
        ids,
        color: palette[i % palette.length],
        x: Math.cos(angle) * 180 * Math.sqrt(i),
        y: Math.sin(angle) * 130 * Math.sqrt(i),
        r: Math.sqrt(ids.length) * 13 + 32,
      };
    });
    // Pack once, independently of the number of import links and frame rate.
    forceSimulation(groups)
      .stop()
      .force("x", forceX(0).strength(0.06))
      .force("y", forceY(0).strength(0.15))
      .force("collision", forceCollide<Group>((g) => g.r + 10).iterations(3))
      .tick(100);
    const points: Point[] = [],
      membership: number[] = [];
    groups.forEach((g, i) => {
      g.ids.sort(
        (a, b) =>
          incoming[b].length - incoming[a].length ||
          outgoing[b].length - outgoing[a].length,
      );
      g.ids.forEach((id, j) => {
        const r = 13 * Math.sqrt(j),
          a = j * 2.39996 + i;
        points[id] = { x: g.x + Math.cos(a) * r, y: g.y + Math.sin(a) * r };
        membership[id] = i;
      });
    });
    postMessage({
      ...snapshot,
      groups,
      points,
      membership,
      incoming,
      outgoing,
    });
  } catch (e) {
    postMessage({ error: String(e) });
  }
};
