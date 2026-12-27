import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

// Trunk fingerprints the JS and Wasm independently. Resolve both from
// the same build, even when a versioned manual outlives that build.
export function terminalAssets(directory) {
  const entry = join(directory, 'index.html');
  if (!existsSync(entry)) return null;
  const html = readFileSync(entry, 'utf8');
  const module = html.match(/<link\b[^>]*\bhref="(\/gallery-web-[a-f0-9]+\.js)"/)?.[1];
  const wasm = html.match(/<link\b[^>]*\bhref="(\/gallery-web-[a-f0-9]+_bg\.wasm)"/)?.[1];
  if (!module || !wasm) return null;
  const files = [module, wasm, '/tui-terminal/tui-terminal.js', '/tui-terminal/tui-terminal.css'];
  return files.every((file) => existsSync(join(directory, file))) ? { module, wasm } : null;
}
