// Copies each downloaded `artifacts/binary-<target>/ram[.exe]` into the npm
// package for that target. It fails if any package is left without its
// binary: npm installs such a package without complaint, and the CLI then
// has nothing to run on that platform.

import { chmodSync, copyFileSync, existsSync, mkdirSync, readdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = dirname(fileURLToPath(import.meta.url));

/** The package in `npm/` for each target that the release workflow builds. */
const packages: Record<string, string> = {
  'aarch64-apple-darwin': 'cli-darwin-arm64',
  'x86_64-apple-darwin': 'cli-darwin-x64',
  'aarch64-pc-windows-msvc': 'cli-win32-arm64',
  'x86_64-pc-windows-msvc': 'cli-win32-x64',
  'aarch64-unknown-linux-gnu': 'cli-linux-arm64-gnu',
  'x86_64-unknown-linux-gnu': 'cli-linux-x64-gnu',
  'aarch64-unknown-linux-musl': 'cli-linux-arm64-musl',
  'x86_64-unknown-linux-musl': 'cli-linux-x64-musl',
};

const binary = (dir: string) => (dir.includes('win32') ? 'ram.exe' : 'ram');

for (const [target, dir] of Object.entries(packages)) {
  const from = join(root, 'artifacts', `binary-${target}`, binary(dir));
  if (!existsSync(from)) {
    continue;
  }
  const to = join(root, 'npm', dir, 'bin', binary(dir));
  mkdirSync(dirname(to), { recursive: true });
  copyFileSync(from, to);
  // Artifacts lose the executable bit on upload.
  chmodSync(to, 0o755);
  console.log(`${target} -> npm/${dir}`);
}

const missing = readdirSync(join(root, 'npm'), { withFileTypes: true })
  .filter(entry => entry.isDirectory())
  .map(entry => entry.name)
  .filter(dir => !existsSync(join(root, 'npm', dir, 'bin', binary(dir))));

if (missing.length > 0) {
  console.error(`These packages have no binary: ${missing.join(', ')}`);
  process.exit(1);
}
