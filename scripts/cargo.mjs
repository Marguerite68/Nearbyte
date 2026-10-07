import {spawnSync} from 'node:child_process';
import {existsSync} from 'node:fs';
import {resolve} from 'node:path';
const root = resolve(import.meta.dirname, '..');
const local = existsSync(resolve(root, '.toolchain/cargo/bin/cargo'));
const env = {...process.env};
if (local) {
  env.CARGO_HOME = resolve(root, '.toolchain/cargo');
  env.RUSTUP_HOME = resolve(root, '.toolchain/rustup');
  env.PATH = `${env.CARGO_HOME}/bin:${env.PATH}`;
}
const result = spawnSync('cargo', process.argv.slice(2), {cwd:root, env, stdio:'inherit'});
if (result.error) console.error(result.error.message);
process.exit(result.status ?? 1);
