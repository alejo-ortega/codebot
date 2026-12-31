import run from '../../../benchmarks/suite-results.json' with { type: 'json' };

export const eventCount = run.events.length;

export const tools: Record<string, string> = {
  codebot: 'codebot', ctags: 'Ctags', rg: 'ripgrep',
  trail: 'Trail', codegraph: 'CodeGraph', graphify: 'Graphify',
};

export const repositories: Record<string, string> = {
  requests: 'Requests · Python · 131 files',
  gin: 'Gin · Go · 120 files',
  ripgrep: 'ripgrep · Rust · 213 files',
  vue: 'Vue · TypeScript · 700 files',
  django: 'Django · Python · 6,815 files',
  'commons-lang': 'Commons Lang · Java · 728 files',
  newtonsoft: 'Newtonsoft.Json · C# · 1,169 files',
  fmt: 'fmt · C++ · 142 files',
  composer: 'Composer · PHP · 1,161 files',
  jekyll: 'Jekyll · Ruby · 812 files',
};

// The published comparison assumes a complete, successful run. Never silently
// drop failures from denominators or treat a failed command as a quick answer.
for (const event of run.events) {
  if (event.timed_out || !(event.ok ?? (event.exit === 0)) || event.marker_found === false) {
    throw new Error(`Review failed benchmark: ${event.tool} ${event.repo} ${event.phase}`);
  }
}

function median(values: number[]) {
  values.sort((a, b) => a - b);
  const mid = Math.floor(values.length / 2);
  return values.length % 2 ? values[mid] : (values[mid - 1] + values[mid]) / 2;
}

function summarize(tool: string, repo: string) {
  const events = run.events.filter(e => e.tool === tool && (repo === 'all' || repo === e.repo));
  const trials = run.trials * (repo === 'all' ? run.repos.length : 1);
  function phase(name: string, perTrial = 1) {
    const rows = events.filter(e => e.phase === name);
    if (rows.length !== trials * perTrial) throw new Error(`Incomplete ${tool} ${repo} ${name}`);
    return rows;
  }
  const bare = phase('lookup_bare', 8);
  const qualified = phase('lookup_qualified', 2);
  const missing = phase('lookup_missing', 2);
  const builds = phase('cold_build');
  const times = bare.map(e => e.ms).sort((a, b) => a - b);
  const hits = bare.filter(e => e.exact_rank && e.exact_rank <= 5).length;
  const indexed = (name: string) => tool === 'rg' ? null : median(phase(name).map(e => e.ms));
  const task = events.filter(e => e.phase === 'lookup_task');
  const taskSupported = task.length > 0;
  const questionsPerRepo = run.task_count ? run.task_count / run.repos.length : 2;
  if (taskSupported && task.length !== trials * questionsPerRepo) {
    throw new Error(`Incomplete ${tool} ${repo} lookup_task`);
  }
  const taskSource = events.filter(e => e.phase === 'lookup_task_src');
  const taskSourceSupported = taskSource.length > 0;
  if (taskSourceSupported && taskSource.length !== trials * questionsPerRepo) {
    throw new Error(`Incomplete ${tool} ${repo} lookup_task_src`);
  }
  const taskFirstEvents = task.filter(e => e.task_index === 1);
  const taskWarmEvents = task.filter(e => (e.task_index ?? 2) > 1);
  const taskSourceFirstEvents = taskSource.filter(e => e.task_index === 1);
  const taskSourceWarmEvents = taskSource.filter(e => (e.task_index ?? 2) > 1);
  const taskTtfaEvents = events.filter(e => e.phase === 'ttfa_task');
  if (taskSupported && taskTtfaEvents.length !== trials) {
    throw new Error(`Incomplete ${tool} ${repo} ttfa_task`);
  }
  const responseTokens = (event: any) => event.response_tokens ?? Math.ceil(event.bytes / 4);
  const evidenceTokens = (event: any) => event.evidence_tokens ?? responseTokens(event);
  const correctCost = (rows: any[]) => {
    const correct = rows.filter(e => e.exact_rank !== null && e.exact_rank !== undefined && e.exact_rank <= 5);
    return correct.length ? rows.reduce((sum, e) => sum + evidenceTokens(e), 0) / correct.length : null;
  };
  const memoryPeak = (build: any) => {
    const queried = events.find(e => e.phase === 'memory_after_tasks' && e.repo === build.repo && e.trial === build.trial);
    return Math.max(build.rss_kb, queried?.rss_kb ?? 0);
  };

  return {
    tool, trials,
    lookup: median(times),
    p95: times[Math.ceil(times.length * 0.95) - 1],
    first: bare.filter(e => e.exact_rank === 1).length / bare.length,
    top5: hits / bare.length,
    file: bare.filter(e => e.file_rank && e.file_rank <= 5).length / bare.length,
    qualified: qualified.filter(e => e.exact_rank === 1).length / qualified.length,
    qualified5: qualified.filter(e => e.exact_rank && e.exact_rank <= 5).length / qualified.length,
    missing: missing.filter(e => e.zero_matches).length / missing.length,
    cold: indexed('cold_build'),
    response: median(phase('ttfa').map(e => e.ms)),
    ram: tool === 'rg' ? null : median(builds.map(memoryPeak)) / 1024,
    disk: median(builds.map(e => e.disk_bytes!)),
    edit: indexed('reindex_edit'),
    unchanged: indexed('reindex_unchanged'),
    worktree: indexed('worktree_index'),
    output: median(bare.map(e => e.bytes)),
    hits, attempts: bare.length,
    taskHit1: taskSupported ? task.filter(e => e.exact_rank === 1).length / task.length : null,
    taskHit5: taskSupported ? task.filter(e => e.exact_rank && e.exact_rank <= 5).length / task.length : null,
    taskFile5: taskSupported ? task.filter(e => e.file_rank && e.file_rank <= 5).length / task.length : null,
    taskCold: taskSupported ? median(taskFirstEvents.map(e => e.ms)) : null,
    taskWarm: taskSupported ? median((taskWarmEvents.length ? taskWarmEvents : task).map(e => e.ms)) : null,
    taskOutput: taskSupported ? median(task.map(e => e.bytes)) : null,
    taskEvidence: taskSupported ? median(task.map(evidenceTokens)) : null,
    taskComplete: taskSupported ? task.filter(e => e.source_complete).length / task.length : null,
    taskCostPerCorrect: taskSupported ? correctCost(task) : null,
    taskTtfa: taskSupported ? median(taskTtfaEvents.map(e => e.ms)) : null,
    taskAttempts: task.length,
    taskSrcHit1: taskSourceSupported ? taskSource.filter(e => e.exact_rank === 1).length / taskSource.length : null,
    taskSrcHit5: taskSourceSupported ? taskSource.filter(e => e.exact_rank && e.exact_rank <= 5).length / taskSource.length : null,
    taskSrcFile5: taskSourceSupported ? taskSource.filter(e => e.file_rank && e.file_rank <= 5).length / taskSource.length : null,
    taskSrcCold: taskSourceSupported ? median(taskSourceFirstEvents.map(e => e.ms)) : null,
    taskSrcWarm: taskSourceSupported ? median((taskSourceWarmEvents.length ? taskSourceWarmEvents : taskSource).map(e => e.ms)) : null,
    taskSrcOutput: taskSourceSupported ? median(taskSource.map(e => e.bytes)) : null,
    taskSrcEvidence: taskSourceSupported ? median(taskSource.map(evidenceTokens)) : null,
    taskSrcComplete: taskSourceSupported ? taskSource.filter(e => e.source_complete).length / taskSource.length : null,
    taskSrcCostPerCorrect: taskSourceSupported ? correctCost(taskSource) : null,
    taskSrcAttempts: taskSource.length,
    // Include the work done on misses. No hits means the ratio is undefined.
    timePerHit: hits ? bare.reduce((sum, e) => sum + e.ms, 0) / hits : null,
    bytesPerHit: hits ? bare.reduce((sum, e) => sum + e.bytes, 0) / hits : null,
  };
}

export const results = ['all', ...run.repos].map(repo => ({
  repo, rows: run.tools.map(tool => summarize(tool, repo)),
}));
export type Row = ReturnType<typeof summarize>;

export const rankingCases = run.events.filter(e =>
  e.tool === 'codebot' && e.phase === 'lookup_bare' && e.trial === 1 && e.exact_rank !== 1
).map(e => ({
  repo: e.repo, name: e.query,
  ranks: run.events.filter(other => other.tool === e.tool && other.phase === e.phase &&
    other.repo === e.repo && other.query === e.query).map(other => other.exact_rank ?? 'miss'),
}));
