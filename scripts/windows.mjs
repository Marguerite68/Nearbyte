import {spawnSync} from 'node:child_process';
import {readFileSync} from 'node:fs';
import {createRequire} from 'node:module';
import {dirname, resolve} from 'node:path';
import {cargoEnvironment} from './toolchain.mjs';

if (process.platform !== 'win32') {
  console.error('请在 Windows 上运行 Windows 桌面应用。');
  process.exit(1);
}

const root = resolve(import.meta.dirname, '..');
const require = createRequire(import.meta.url);
const packagePath = require.resolve('@tauri-apps/cli/package.json');
const cliPackage = JSON.parse(readFileSync(packagePath, 'utf8'));
const cliPath = resolve(dirname(packagePath), cliPackage.bin.tauri);
const args = process.argv.slice(2);
const result = spawnSync(
  process.execPath,
  [cliPath, ...args],
  {
    cwd: resolve(root, 'windows'),
    env: cargoEnvironment(),
    stdio: 'inherit',
  },
);

if (result.error) {
  console.error(result.error.message);
}

process.exit(result.status ?? 1);
