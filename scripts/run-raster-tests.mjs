import { createRequire } from 'node:module';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const require = createRequire(import.meta.url);
const viteRequire = createRequire(require.resolve('vite'));
const { build } = viteRequire('esbuild');
const output = path.join(root, 'src-tauri/target/rectify-canvas-tests/raster.test.mjs');
// Optional verification dependency lives only in ignored target/, never ships.
// npm install --prefix src-tauri/target/rectify-canvas-tests --no-package-lock --ignore-scripts --no-audit --no-fund @napi-rs/canvas
await build({ entryPoints: [path.join(root, 'scripts/raster.test.mjs')], outfile: output,
  bundle: true, platform: 'node', format: 'esm', packages: 'external' });
const result = spawnSync(process.execPath, ['--test', output], { stdio: 'inherit' });
process.exitCode = result.status ?? 1;
