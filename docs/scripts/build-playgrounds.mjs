import { execFileSync } from 'node:child_process';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const docsDir = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const extraArgs = process.argv.slice(2);

const targets = [
  {
    name: 'mirui-first-app',
    cwd: resolve(docsDir, 'examples/first-app'),
    dist: '../../public/play',
  },
  {
    name: 'mirui-mirvm-playground',
    cwd: resolve(docsDir, 'examples/mirvm-playground'),
    dist: '../../public/play-vm',
  },
];

const env = { ...process.env };
delete env.NO_COLOR;

for (const target of targets) {
  console.log(`[playgrounds] Building ${target.name} -> ${target.dist}`);
  execFileSync(
    'trunk',
    ['--no-color', 'build', '--release', '--dist', target.dist, '--public-url', './', ...extraArgs],
    { cwd: target.cwd, env, stdio: 'inherit' },
  );
}
