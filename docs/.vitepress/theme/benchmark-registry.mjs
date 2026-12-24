import { createBenchmarkRegistry } from './tuning-benchmark.mjs';

// Automatically discovers every JSON profile dropped into `docs/data/benchmarks/`.
// Adding a new board file updates every overview leaderboard without editing JS or Markdown.
const rawModules = import.meta.glob('../../data/benchmarks/*.json', {
  eager: true,
  import: 'default',
});

export const BENCHMARK_REGISTRY = createBenchmarkRegistry(Object.values(rawModules));
