import "./style.css";
import Sigma from "sigma";
import Graph from "graphology";
import {
  createIcons,
  createElement,
  Search,
  CircleQuestionMark,
  PanelLeftClose,
  PanelLeftOpen,
  Network,
  Eye,
  EyeOff,
  Boxes,
  Workflow,
  Braces,
  Plus,
  Minus,
  Scan,
  X,
  MousePointer2,
  GitBranch,
  ChevronDown,
  File,
  CheckSquare,
  Square,
  Focus,
  ChevronRight,
  Folder,
} from "lucide";
import LayoutWorker from "./layout?worker&inline";
import type { Layout, Point } from "./layout";
const $ = (id: string) => document.getElementById(id)!;
const mobile = () => innerWidth <= 800;
const duration = matchMedia("(prefers-reduced-motion: reduce)").matches
  ? 0
  : 270;
const icon = (i: Parameters<typeof createElement>[0]) =>
  createElement(i, { "stroke-width": 1.7 });
function element<K extends keyof HTMLElementTagNameMap>(
  name: K,
  value = "",
  cls = "",
) {
  const node = document.createElement(name);
  node.textContent = value;
  node.className = cls;
  return node;
}
function button(text: string, action: () => void, cls = "") {
  const b = element("button", "", cls);
  b.append(element("span", text));
  b.onclick = action;
  b.title = text;
  return b;
}
function dot(color: string) {
  const d = element("b", "", "dot");
  d.style.background = color;
  return d;
}
createIcons({
  icons: {
    Search,
    GitBranch,
    ChevronDown,
    CircleHelp: CircleQuestionMark,
    PanelLeftClose,
    PanelLeftOpen,
    Network,
    Eye,
    Boxes,
    Workflow,
    Braces,
    Minus,
    Plus,
    Scan,
    X,
    MousePointer2,
  },
});
$("left").hidden = mobile();
const picker = document.querySelector<HTMLDialogElement>("#repositories")!;
$("repo").onclick = () => picker.showModal();
picker.querySelector("button")!.onclick = () => picker.close();
picker.onclick = (e) => {
  if (e.target === picker) picker.close();
};
async function repositories() {
  const trees: { repository: string; root: string; current: boolean }[] =
    await (await fetch("/repositories.json")).json();
  const active = new URLSearchParams(location.search).get("tree");
  const selected =
    active === null
      ? Math.max(
          0,
          trees.findIndex((t) => t.current),
        )
      : Number(active);
  const list = picker.querySelector(".scroll")!;
  trees.forEach(({ repository, root }, i) => {
    if (trees[i - 1]?.repository !== repository)
      list.append(element("h3", repository));
    const name = root.split("/").pop() || root;
    const link = element("a");
    link.href = `/?tree=${i}`;
    link.append(
      icon(GitBranch),
      element("span", name),
      element("small", root === repository ? "Main worktree" : root),
    );
    if (i === selected) {
      link.setAttribute("aria-current", "page");
      $("repo").querySelector("span")!.textContent = name;
      $("repo").title = `${root} · Switch repository or worktree`;
    }
    list.append(link);
  });
}
repositories().catch(() => {
  picker.querySelector(".scroll")!.textContent =
    "Could not load repositories. Reload the page.";
});
const worker = new LayoutWorker();
worker.onerror = () => {
  $("loading").textContent = "Could not load graph data.";
};
worker.onmessage = ({ data }) => {
  worker.terminate();
  if (data.error || !data.files.length) {
    $("loading").textContent =
      data.error || "No indexed files. Run codebot index and reopen.";
    return;
  }
  try {
    start(data);
  } catch (error) {
    $("loading").textContent = "Could not render graph. Check WebGL support.";
    console.error(error);
  }
};
worker.postMessage(
  new URL("/graph.json" + location.search, location.href).href,
);
function start({
  repo,
  files,
  edges,
  indexed,
  points,
  groups,
  membership,
  incoming,
  outgoing,
}: Layout) {
  document.title = repo + " · Codebot";
  $("status").title = new Date(indexed * 1000).toLocaleString();
  const count = files.reduce((n, f) => n + f.symbols.length, 0);
  $("stats").append(
    icon(File),
    files.length.toLocaleString() + " files",
    icon(Braces),
    count.toLocaleString() + " symbols",
    icon(Workflow),
    edges.length.toLocaleString() + " dependencies",
  );
  $("all").querySelector("small")!.textContent = String(files.length);
  const color = (id: number) => groups[membership[id]].color;
  const base = (id: number) => files[id].path.split("/").pop()!;
  const graph = new Graph({ type: "directed" });
  const container = $("graph");
  let mode = 0,
    selected = -1,
    focused = -1,
    group = -1,
    highlight = "",
    drag = "",
    fitRatio = 1;
  const hidden = new Set<number>(),
    excluded = new Set<string>();
  const tabs = [...document.querySelectorAll<HTMLButtonElement>("nav button")];
  const map = $("map") as HTMLCanvasElement,
    ctx = map.getContext("2d")!;
  const bitmap = element("canvas");
  bitmap.width = 300;
  bitmap.height = 180;
  const mini = bitmap.getContext("2d")!;
  const stretch = mobile()
    ? 1.4
    : Math.min(
        2,
        Math.max(
          0.85,
          container.clientWidth / (container.clientHeight - 90) / 1.32,
        ),
      );
  const portrait = container.clientHeight > container.clientWidth;
  function transform(p: Point) {
    const x = p.x * stretch,
      y = p.y;
    return portrait ? { x: y, y: x } : { x, y };
  }
  points = points.map(transform);
  groups.forEach((g) => Object.assign(g, transform(g)));
  const tags = groups.map((g, i) => {
    const tag = button(g.name, () => enter(i), "tag");
    tag.prepend(dot(g.color));
    $("labels").append(tag);
    return tag;
  });
  let bounds = { x: 0, y: 0, w: 1, h: 1 },
    scale = 1;
  const curves = element("canvas");
  curves.style.cssText =
    "position:absolute;inset:0;width:100%;height:100%;pointer-events:none";
  $("surface").prepend(curves);
  const ink = curves.getContext("2d")!;
  let useCurves = false;
  function architecture() {
    const w = container.clientWidth,
      h = container.clientHeight,
      dpr = devicePixelRatio;
    if (
      curves.width !== Math.round(w * dpr) ||
      curves.height !== Math.round(h * dpr)
    ) {
      curves.width = Math.round(w * dpr);
      curves.height = Math.round(h * dpr);
    }
    ink.setTransform(dpr, 0, 0, dpr, 0, 0);
    ink.clearRect(0, 0, w, h);
    if (!useCurves || highlight) return;
    const positions = new Map<string, Point>();
    graph.forEachNode((key, p) =>
      positions.set(key, renderer.graphToViewport({ x: p.x, y: p.y })),
    );
    graph.forEachEdge((_, d, a, b) => {
      const p = positions.get(a)!,
        q = positions.get(b)!;
      if (
        Math.max(p.x, q.x) < 0 ||
        Math.max(p.y, q.y) < 0 ||
        Math.min(p.x, q.x) > w ||
        Math.min(p.y, q.y) > h
      )
        return;
      const cross = membership[+a] !== membership[+b];
      const bend = cross ? 0.085 : 0;
      ink.strokeStyle = color(+a) + (cross ? "3a" : "66");
      ink.lineWidth = cross ? 0.75 : 1;
      ink.beginPath();
      ink.moveTo(p.x, p.y);
      ink.quadraticCurveTo(
        (p.x + q.x) / 2 + (p.y - q.y) * bend,
        (p.y + q.y) / 2 + (q.x - p.x) * bend,
        q.x,
        q.y,
      );
      ink.stroke();
    });
  }
  const renderer = new Sigma(graph, container, {
    stagePadding: 0,
    minCameraRatio: 0.008,
    maxCameraRatio: 5,
    enableCameraRotation: false,
    labelFont: "Inter, sans-serif",
    labelWeight: "500",
    labelColor: { color: "#ecf2fb" },
    labelSize: 12,
    labelRenderedSizeThreshold: 11,
    labelDensity: 1.2,
    labelGridCellSize: 90,
    minEdgeThickness: 1,
    zoomDuration: duration,
    hideEdgesOnMove: edges.length > 25000,
    defaultDrawNodeHover(c, d) {
      const text = d.label || "";
      c.font = "500 12px Inter";
      const w = c.measureText(text).width + 18;
      const x = Math.max(0, Math.min(container.clientWidth - w, d.x - w / 2)),
        y = d.y - d.size - 34;
      c.fillStyle = "#242c38";
      c.beginPath();
      c.roundRect(x, y, w, 26, 5);
      c.fill();
      c.fillStyle = "#fff";
      c.fillText(text, x + 9, y + 17);
    },
    nodeReducer(id, d) {
      if (
        !highlight ||
        !graph.hasNode(highlight) ||
        id === highlight ||
        graph.areNeighbors(id, highlight)
      )
        return d;
      return { ...d, color: "#303846", label: "" };
    },
    edgeReducer(id, d) {
      if (useCurves && !highlight) return { ...d, hidden: true };
      if (!highlight || !graph.hasNode(highlight)) return d;
      return graph.hasExtremity(id, highlight)
        ? { ...d, color: graph.getNodeAttribute(highlight, "color"), size: 1.3 }
        : { ...d, hidden: true };
    },
  });
  const camera = renderer.getCamera();
  function frame(animate = false) {
    const w = container.clientWidth,
      h = container.clientHeight;
    const unit = { cameraState: { x: 0.5, y: 0.5, angle: 0, ratio: 1 } };
    const a = renderer.graphToViewport(bounds, unit),
      b = renderer.graphToViewport(
        { x: bounds.x + bounds.w, y: bounds.y + bounds.h },
        unit,
      );
    fitRatio = Math.max(
      (b.x - a.x) / Math.max(100, w - (mobile() ? 34 : 90)),
      (a.y - b.y) / Math.max(100, h - 155),
    );
    const state = { x: 0.5, y: 0.5, ratio: fitRatio };
    if (animate && duration) camera.animate(state, { duration });
    else camera.setState(state);
  }
  function locate(id: string) {
    if (!graph.hasNode(id)) return;
    const d = renderer.getNodeDisplayData(id)!;
    camera.animate(
      { x: d.x, y: d.y, ratio: Math.min(camera.ratio, fitRatio * 0.34) },
      { duration },
    );
  }
  const visible = (id: number) =>
    !hidden.has(membership[id]) && !excluded.has(files[id].lang);
  function draw() {
    highlight = "";
    graph.clear();
    const ids =
      focused >= 0
        ? [...new Set([focused, ...incoming[focused], ...outgoing[focused]])]
        : group >= 0
          ? groups[group].ids
          : files.map((_, i) => i);
    const active = new Set(ids.filter(visible));
    const overview = group < 0 && focused < 0;
    const symbols = mode === 2 && (!overview || files.length < 100);
    const centers = new Map<number, number>();
    const aggregate = overview && files.length > 5000 && groups.length > 1;
    useCurves = mode === 0 && overview && !aggregate && edges.length < 6000;
    const multiplier = symbols ? 5 : 1;
    const groupKey = (i: number) => "g" + i;
    if (aggregate) {
      for (const id of active) {
        const i = membership[id];
        if (centers.has(i)) continue;
        centers.set(i, id);
        const { x, y, name, color, ids } = groups[i];
        graph.addNode(groupKey(i), {
          x,
          y,
          label: name,
          color,
          size: Math.min(18, 4 + Math.sqrt(ids.length) * 0.28),
        });
      }
      for (const [a, b] of edges) {
        const u = membership[a],
          v = membership[b];
        if (
          u === v ||
          !active.has(a) ||
          !active.has(b) ||
          graph.hasEdge(groupKey(u), groupKey(v))
        )
          continue;
        graph.addEdge(groupKey(u), groupKey(v), {
          type: "arrow",
          size: 1.6,
          color: color(a) + "75",
        });
      }
    } else {
      for (const id of active) {
        const j = graph.order;
        const p =
          focused < 0
            ? points[id]
            : j === 0
              ? { x: 0, y: 0 }
              : {
                  x: Math.cos(j * 2.4) * (65 + 14 * Math.sqrt(j)),
                  y: Math.sin(j * 2.4) * (65 + 14 * Math.sqrt(j)),
                };
        const x = p.x * multiplier,
          y = p.y * multiplier;
        const size = Math.min(
          10,
          2.35 +
            Math.sqrt(incoming[id].length) * 0.64 +
            Math.log2(files[id].symbols.length + 1) * 0.32,
        );
        graph.addNode(String(id), {
          x,
          y,
          color: color(id),
          size: overview
            ? size *
              Math.min(
                1,
                container.clientHeight / 725,
                container.clientWidth / 710,
              )
            : size * 1.6,
          label: base(id),
        });
        const g = membership[id];
        if (!centers.has(g)) centers.set(g, id);
        if (symbols) {
          files[id].symbols.forEach(([name], j) => {
            const a = j * 2.4,
              r = 8 + 22 * Math.sqrt(j / files[id].symbols.length);
            const key = id + ":" + j;
            graph.addNode(key, {
              x: x + r * Math.cos(a),
              y: y + r * Math.sin(a),
              color: color(id),
              size: 2.5,
              label: name,
            });
            graph.addEdge(String(id), key, {
              color: color(id) + "55",
              size: 0.6,
            });
          });
        }
      }
      if (!symbols)
        for (const [a, b] of edges) {
          if (!active.has(a) || !active.has(b) || a === b) continue;
          const cross = membership[a] !== membership[b];
          graph.addEdge(String(a), String(b), {
            type: mode === 1 || !overview ? "arrow" : "line",
            size: mode === 1 ? 1.6 : 1,
            color: color(a) + (cross && overview && mode === 0 ? "16" : "50"),
          });
        }
    }
    $("loading").hidden = !!graph.order;
    $("loading").textContent = "No matching files";
    let left = Infinity,
      right = -Infinity,
      top = -Infinity,
      bottom = Infinity;
    graph.forEachNode((_, { x, y }) => {
      left = Math.min(left, x);
      right = Math.max(right, x);
      bottom = Math.min(bottom, y);
      top = Math.max(top, y);
    });
    if (!graph.order) left = right = top = bottom = 0;
    const pad = overview ? 36 : 18;
    bounds = {
      x: left - pad,
      y: bottom - pad,
      w: right - left + 2 * pad,
      h: top - bottom + 2 * pad,
    };
    renderer.setCustomBBox({
      x: [bounds.x, bounds.x + bounds.w],
      y: [bounds.y, bounds.y + bounds.h],
    });
    renderer.refresh();
    scale = Math.min(280 / bounds.w, 160 / bounds.h);
    mini.clearRect(0, 0, 300, 180);
    graph.forEachNode((_, p) => {
      mini.fillStyle = p.color;
      mini.fillRect(mx(p.x), my(p.y), 3, 3);
    });
    tags.forEach((tag, i) => (tag.hidden = !overview || !centers.has(i)));
    $("crumb").replaceChildren();
    if (!overview || (mode === 2 && !symbols)) {
      $("crumb").append(
        button("Overview", reset),
        icon(ChevronRight),
        focused >= 0
          ? base(focused)
          : group >= 0
            ? groups[group].name
            : "Select a package to see symbols",
      );
    }
    tabs.forEach((tab, i) => tab.classList.toggle("active", mode === i));
    $("all").classList.toggle(
      "active",
      overview && !hidden.size && !excluded.size,
    );
    frame();
    renderer.scheduleRender();
  }
  function mx(x: number) {
    return 150 + scale * (x - bounds.x - bounds.w / 2);
  }
  function my(y: number) {
    return 90 - scale * (y - bounds.y - bounds.h / 2);
  }
  renderer.on("afterRender", () => {
    architecture();
    $("zoom").textContent = Math.round((100 * fitRatio) / camera.ratio) + "%";
    const w = container.clientWidth,
      h = container.clientHeight;
    const occupied: (Point & { half: number })[] = [];
    tags.forEach((tag, i) => {
      if (tag.hidden) return;
      const p = renderer.graphToViewport(groups[i]);
      p.y -= Math.min(
        95,
        (groups[i].r - 24) * renderer.getGraphToViewportRatio() * 0.82,
      );
      const outside = p.x < 0 || p.x > w;
      const half = Math.min(
        100,
        (mobile() ? 14 : 19) + groups[i].name.length * (mobile() ? 2.9 : 3.45),
      );
      p.x = Math.min(w - half - 5, Math.max(half + 5, p.x));
      const skip =
        outside ||
        (p.y < 78 && Math.abs(p.x - w / 2) < 220) ||
        p.x < 0 ||
        p.y < 0 ||
        p.x > w ||
        p.y > h ||
        fitRatio / camera.ratio > 2.6 ||
        occupied.some(
          (q) =>
            Math.abs(p.x - q.x) < half + q.half + 5 && Math.abs(p.y - q.y) < 34,
        );
      tag.style.display = skip ? "none" : "";
      if (!skip) {
        tag.style.left = p.x + "px";
        tag.style.top = p.y + "px";
        occupied.push({ ...p, half });
      }
    });
    ctx.clearRect(0, 0, 300, 180);
    ctx.drawImage(bitmap, 0, 0);
    const p = renderer.viewportToGraph({ x: 0, y: 0 }),
      q = renderer.viewportToGraph({ x: w, y: h });
    ctx.strokeStyle = "#9daec299";
    ctx.lineWidth = 2;
    ctx.strokeRect(mx(p.x), my(p.y), (q.x - p.x) * scale, (p.y - q.y) * scale);
  });
  map.onclick = (e) => {
    const x = bounds.x + bounds.w / 2 + (e.offsetX * 2 - 150) / scale,
      y = bounds.y + bounds.h / 2 - (e.offsetY * 2 - 90) / scale;
    camera.animate(
      renderer.viewportToFramedGraph(renderer.graphToViewport({ x, y })),
      { duration },
    );
  };
  function resize() {
    renderer.resize();
    renderer.refresh();
    frame();
  }
  new ResizeObserver(resize).observe(container);
  function clear() {
    selected = -1;
    highlight = "";
    $("right").hidden = true;
    renderer.scheduleRefresh();
  }
  function reset() {
    clear();
    focused = group = -1;
    hidden.clear();
    excluded.clear();
    sidebar();
    draw();
  }
  function enter(i: number) {
    clear();
    group = i;
    focused = -1;
    hidden.delete(i);
    if (mobile()) $("left").hidden = true;
    sidebar();
    draw();
  }
  function select(id: number, symbol = -1, pan = false) {
    if (!graph.hasNode(String(id))) {
      reset();
      if (!graph.hasNode(String(id))) enter(membership[id]);
    }
    if (!files[id]) return;
    selected = id;
    highlight =
      symbol >= 0 && graph.hasNode(id + ":" + symbol)
        ? id + ":" + symbol
        : String(id);
    if (mobile()) $("left").hidden = true;
    $("right").hidden = false;
    const details = $("details"),
      f = files[id];
    details.replaceChildren(
      element("h2", base(id)),
      element("p", f.path + " · " + f.lang),
    );
    const action = button(
      focused === id ? "Exit focus" : "Focus neighborhood",
      () => {
        focused = focused === id ? -1 : id;
        group = -1;
        mode = focused < 0 ? 0 : 1;
        sidebar();
        draw();
        select(id);
      },
      "focus",
    );
    action.prepend(icon(Focus));
    details.append(action);
    for (const [title, list] of [
      ["Imports", outgoing[id]],
      ["Imported by", incoming[id]],
    ] as const) {
      details.append(element("div", title + "  ·  " + list.length, "section"));
      for (const other of list) {
        const row = button(base(other), () => select(other, -1, true));
        row.title = files[other].path;
        row.prepend(dot(color(other)));
        details.append(row);
      }
    }
    details.append(
      element("div", "Definitions  ·  " + f.symbols.length, "section"),
    );
    f.symbols.forEach(([name, kind, start, end], j) => {
      const row = button(
        name,
        () => {
          if (mode !== 2 || !graph.hasNode(id + ":" + j)) {
            mode = 2;
            focused = -1;
            group = membership[id];
            sidebar();
            draw();
          }
          select(id, j, true);
        },
        j === symbol ? "active" : "",
      );
      row.title = kind + " " + name + " · lines " + start + "–" + end;
      row.append(element("small", "L" + start));
      details.append(row);
    });
    details.scrollTop = 0;
    if (symbol >= 0)
      details.querySelector(".active")?.scrollIntoView({ block: "nearest" });
    renderer.refresh();
    if (pan)
      requestAnimationFrame(() =>
        requestAnimationFrame(() =>
          locate(
            symbol >= 0 && graph.hasNode(id + ":" + symbol)
              ? id + ":" + symbol
              : String(id),
          ),
        ),
      );
  }
  function sidebar() {
    $("packages").replaceChildren();
    groups.forEach((g, i) => {
      const row = element("div", "", "row" + (hidden.has(i) ? " off" : ""));
      const b = button(g.name, () => enter(i), i === group ? "active" : "");
      b.prepend(dot(g.color));
      b.append(element("small", String(g.ids.length)));
      const eye = button("", () => {
        hidden.has(i) ? hidden.delete(i) : hidden.add(i);
        group = focused = -1;
        clear();
        sidebar();
        draw();
      });
      eye.title = "Toggle " + g.name;
      eye.replaceChildren(icon(hidden.has(i) ? EyeOff : Eye));
      row.append(b, eye);
      $("packages").append(row);
      if (i === group) {
        const tree = element("div", "", "tree");
        const paths = new Map([["", tree]]);
        for (const id of [...g.ids].sort((a, b) => a - b)) {
          const parts = files[id].path.split("/");
          parts.pop();
          if (parts[0] === "packages" && parts[1] === g.name)
            parts.splice(0, 2);
          else if (parts[0] === g.name) parts.shift();
          let path = "",
            parent = tree;
          for (const part of parts) {
            path += "/" + part;
            if (!paths.has(path)) {
              const folder = element("details"),
                head = element("summary"),
                body = element("div");
              head.append(icon(Folder), part);
              folder.append(head, body);
              parent.append(folder);
              paths.set(path, body);
            }
            parent = paths.get(path)!;
          }
          if (visible(id))
            parent.append(button(base(id), () => select(id, -1, true)));
        }
        $("packages").append(tree);
      }
    });
    $("langs").replaceChildren();
    const langs = new Map<string, number>();
    files.forEach((f) => langs.set(f.lang, (langs.get(f.lang) || 0) + 1));
    for (const [lang, n] of [...langs].sort((a, b) => b[1] - a[1])) {
      const b = button(
        lang,
        () => {
          excluded.has(lang) ? excluded.delete(lang) : excluded.add(lang);
          clear();
          sidebar();
          draw();
        },
        excluded.has(lang) ? "off" : "",
      );
      b.prepend(icon(excluded.has(lang) ? Square : CheckSquare));
      b.append(element("small", String(n)));
      $("langs").append(b);
    }
  }
  $("toggle").onclick = () => {
    if (hidden.size) hidden.clear();
    else groups.forEach((_, i) => hidden.add(i));
    group = focused = -1;
    clear();
    sidebar();
    draw();
  };
  $("all").onclick = () => {
    mode = 0;
    reset();
    if (mobile()) $("left").hidden = true;
  };
  tabs.forEach(
    (tab, i) =>
      (tab.onclick = () => {
        mode = i;
        focused = -1;
        clear();
        draw();
      }),
  );
  $("close").onclick = clear;
  $("expand").onclick = () => {
    $("left").hidden = false;
    clear();
  };
  $("collapse").onclick = () => {
    $("left").hidden = true;
  };
  $("fit").onclick = $("zoom").onclick = () => frame(true);
  $("plus").onclick = () => camera.animatedZoom({ duration });
  $("minus").onclick = () => camera.animatedUnzoom({ duration });
  renderer.on("clickNode", ({ node }) => {
    if (node.startsWith("g")) return enter(+node.slice(1));
    const [i, j] = node.split(":").map(Number);
    select(i, j);
  });
  renderer.on("doubleClickNode", ({ node, event }) => {
    event.preventSigmaDefault();
    if (node.startsWith("g")) return enter(+node.slice(1));
    group = -1;
    sidebar();
    focused = parseInt(node);
    mode = 1;
    draw();
    select(focused);
  });
  renderer.on("clickStage", () => {
    clear();
    if (mobile()) $("left").hidden = true;
  });
  renderer.on("enterNode", ({ node }) => {
    container.style.cursor = "pointer";
    if (!wheel && graph.order < 5000) {
      highlight = node;
      renderer.scheduleRefresh();
    }
  });
  renderer.on("leaveNode", () => {
    container.style.cursor = "";
    highlight = selected >= 0 ? String(selected) : "";
    renderer.scheduleRefresh();
  });
  renderer.on("downNode", ({ node }) => {
    if (!node.startsWith("g")) drag = node;
  });
  // Composite the current frame during a pan. Commit the camera on release so
  // picking and WebGL buffers are only updated once per gesture.
  const surface = $("surface");
  // A single composited layer avoids re-blending all seven Sigma canvases
  // on every frame, especially on software WebGL implementations.
  const preview = element("canvas");
  preview.style.cssText = curves.style.cssText;
  preview.hidden = true;
  surface.insertBefore(preview, container);
  function freeze() {
    if (!preview.hidden) return;
    renderer.refresh();
    preview.width = curves.width;
    preview.height = curves.height;
    const ctx = preview.getContext("2d")!;
    ctx.drawImage(curves, 0, 0);
    for (const layer of container.querySelectorAll("canvas")) {
      if (layer.width && layer.height)
        ctx.drawImage(layer, 0, 0, preview.width, preview.height);
    }
    preview.hidden = false;
    container.style.opacity = "0";
    curves.style.opacity = "0";
  }
  function thaw() {
    preview.hidden = true;
    container.style.opacity = "";
    curves.style.opacity = "";
    surface.style.transform = "";
  }
  let pan: Point | undefined;
  let moved = false;
  let wheel: { origin: Point; ratio: number; timer: number } | undefined;
  function settleZoom() {
    if (!wheel) return;
    window.clearTimeout(wheel.timer);
    const target = renderer.getViewportZoomedState(wheel.origin, wheel.ratio);
    wheel = undefined;
    thaw();
    camera.setState(target);
    renderer.refresh();
  }
  // Keep wheel gestures anchored under the cursor, then redraw at native resolution.
  surface.addEventListener(
    "wheel",
    (e) => {
      if (pan || drag || e.deltaY === 0) return;
      e.preventDefault();
      e.stopPropagation();
      if (!wheel) {
        freeze();
        const rect = surface.getBoundingClientRect();
        wheel = {
          origin: { x: e.clientX - rect.left, y: e.clientY - rect.top },
          ratio: camera.ratio,
          timer: 0,
        };
        surface.style.transformOrigin =
          wheel.origin.x + "px " + wheel.origin.y + "px";
      }
      const delta = e.deltaY * (e.deltaMode === 0 ? 1 : 24);
      wheel.ratio = camera.getBoundedRatio(
        wheel.ratio * Math.exp(Math.max(-0.3, Math.min(0.3, delta * 0.0025))),
      );
      surface.style.transform = "scale(" + camera.ratio / wheel.ratio + ")";
      $("zoom").textContent = Math.round((100 * fitRatio) / wheel.ratio) + "%";
      window.clearTimeout(wheel.timer);
      wheel.timer = window.setTimeout(settleZoom, 150);
    },
    { capture: true, passive: false },
  );
  window.addEventListener("mousedown", settleZoom, true);
  renderer.on("downStage", ({ event }) => {
    if (event.original instanceof MouseEvent && event.original.button === 0) {
      pan = { x: event.original.clientX, y: event.original.clientY };
      moved = false;
    }
  });
  window.addEventListener(
    "mousemove",
    (e) => {
      if (!pan) return;
      const dx = e.clientX - pan.x,
        dy = e.clientY - pan.y;
      if (!moved && Math.abs(dx) + Math.abs(dy) < 3) return;
      if (!moved) freeze();
      moved = true;
      e.stopPropagation();
      surface.style.transform = "translate3d(" + dx + "px," + dy + "px,0)";
    },
    true,
  );
  function finish(e: MouseEvent) {
    if (!pan) return;
    if (moved) {
      const x = container.clientWidth / 2 - (e.clientX - pan.x),
        y = container.clientHeight / 2 - (e.clientY - pan.y);
      thaw();
      camera.setState(renderer.viewportToFramedGraph({ x, y }));
      renderer.getMouseCaptor().draggedEvents = 5;
      renderer.scheduleRender();
    }
    pan = undefined;
  }
  window.addEventListener("mouseup", finish, true);
  window.addEventListener("blur", () => {
    pan = undefined;
    drag = "";
    thaw();
  });

  renderer.getMouseCaptor().on("mousemovebody", (e) => {
    if (!drag) return;
    e.preventSigmaDefault();
    e.original.preventDefault();
    const p = renderer.viewportToGraph(e);
    graph.mergeNodeAttributes(drag, p);
    if (!drag.includes(":") && mode !== 2 && focused < 0) points[+drag] = p;
  });
  window.addEventListener("mouseup", () => (drag = ""));
  const dialog = document.querySelector("dialog")!,
    input = document.querySelector("input")!,
    results = $("results");
  const index = files.flatMap((f, i) => [
    { name: base(i), i, j: -1, key: f.path.toLowerCase() },
    ...f.symbols.map(([name], j) => ({ name, i, j, key: name.toLowerCase() })),
  ]);
  let cursor = 0;
  function result(name: string, i: number, j: number, path: string) {
    const b = button(
      name,
      () => {
        dialog.close();
        if (j >= 0) {
          mode = 2;
          excluded.clear();
          enter(membership[i]);
        }
        select(i, j, true);
      },
      results.querySelector("button") ? "" : "active",
    );
    b.append(element("small", path));
    b.title = `${name} · ${path}`;
    results.append(b);
  }
  function search() {
    const query = input.value.toLowerCase().trim();
    const matches = [];
    for (const item of index) {
      const { key, name } = item;
      let score = key.indexOf(query);
      if (score < 0) {
        let pos = -1;
        for (const letter of query) {
          pos = key.indexOf(letter, pos + 1);
          if (pos < 0) break;
        }
        if (pos < 0) continue;
        score = 1000 + pos;
      }
      if (name.toLowerCase() === query) score = -2;
      else if (name.toLowerCase().startsWith(query)) score = -1;
      matches.push({ ...item, score });
      if (!query && matches.length === 30) break;
    }
    cursor = 0;
    results.replaceChildren();
    for (const { name, i, j } of matches
      .sort((a, b) => a.score - b.score)
      .slice(0, 30)) {
      result(name, i, j, files[i].path);
    }
    if (!matches.length) results.append(element("p", "No matches"));
  }
  let revision = 0;
  const run = $("run");
  async function ask() {
    if (!input.value.trim()) return input.focus();
    const request = ++revision;
    results.replaceChildren(element("p", "Ranking definitions…"));
    try {
      const response = await fetch("/ask" + location.search, {
        method: "POST",
        body: input.value,
      });
      const data = await response.json();
      if (request !== revision) return;
      if (!response.ok) throw new Error(data.error);
      cursor = 0;
      results.replaceChildren(
        element(
          "p",
          data.results.length
            ? `Terms: ${data.terms.join(", ")}`
            : "No ranked definitions. Try other terms.",
        ),
      );
      for (const hit of data.results) {
        const i = files.findIndex((f) => f.path === hit.path);
        const j = files[i]?.symbols.findIndex(
          ([name, kind, start, end]) =>
            start === hit.start_line &&
            end === hit.end_line &&
            kind === hit.kind &&
            (name === hit.name || name.endsWith("." + hit.name)),
        );
        const path = `${hit.path}:${hit.start_line}–${hit.end_line}`;
        if (i < 0)
          results.append(element("p", `${path} · Reload to update graph`));
        else result(hit.name, i, j, path);
      }
      input.focus();
    } catch (error) {
      if (request === revision)
        results.replaceChildren(element("p", String(error)));
    }
  }
  run.onclick = ask;
  function openQuery(asking: boolean) {
    $("query").hidden = false;
    run.hidden = !asking;
    input.placeholder = asking
      ? "Ask about this worktree…"
      : "Search files and symbols…";
    input.setAttribute("aria-label", input.placeholder);
    input.value = "";
    input.oninput = asking
      ? () => {
          revision++;
          results.replaceChildren();
        }
      : search;
    if (asking)
      results.replaceChildren(
        element(
          "p",
          "Ask ranks definitions in the selected worktree. Select a result to locate it on the graph.",
        ),
      );
    else search();
    dialog.showModal();
    input.focus();
  }
  dialog.onclose = () => revision++;
  $("search").onclick = () => openQuery(false);
  $("ask").removeAttribute("disabled");
  $("ask").onclick = () => openQuery(true);
  $("help").onclick = () => {
    $("query").hidden = true;
    results.replaceChildren(
      ...[
        "Keyboard shortcuts",
        "Ctrl / ⌘ K     Search",
        "F     Fit graph",
        "+ / −     Zoom",
        "Esc     Clear selection or return to overview",
      ].map((s) => element("p", s)),
    );
    dialog.showModal();
  };
  dialog.onclick = (e) => {
    if (e.target === dialog) dialog.close();
  };
  window.onkeydown = (e) => {
    if (picker.open) return;
    if (dialog.open) {
      if (e.target !== input || e.isComposing) return;
      const rows = results.querySelectorAll("button");
      if (e.key === "Enter") {
        e.preventDefault();
        if (rows.length) rows[cursor].click();
        else if (!run.hidden) void ask();
        return;
      }
      if (!rows.length) return;
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        rows[cursor].classList.remove("active");
        cursor =
          (cursor + (e.key === "ArrowDown" ? 1 : -1) + rows.length) %
          rows.length;
        rows[cursor].classList.add("active");
        rows[cursor].scrollIntoView({ block: "nearest" });
      }
      return;
    }
    if ((e.ctrlKey || e.metaKey) && e.key === "k") {
      e.preventDefault();
      $("search").click();
    }
    if (e.key === "Escape") {
      if (selected >= 0) clear();
      else reset();
    }
    if (e.key === "f") frame(true);
    if (e.key === "+") $("plus").click();
    if (e.key === "-") $("minus").click();
  };
  sidebar();
  draw();
}
