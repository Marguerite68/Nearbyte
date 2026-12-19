import {spawnSync} from 'node:child_process';
import {resolve} from 'node:path';
import {cargoEnvironment} from './toolchain.mjs';
const root = resolve(import.meta.dirname, '..');
const env = cargoEnvironment();
const result = spawnSync('cargo', process.argv.slice(2), {cwd:root, env, stdio:'inherit'});
if (result.error) console.error(result.error.message);
process.exit(result.status ?? 1);
