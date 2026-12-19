import {existsSync} from 'node:fs';
import {delimiter, resolve} from 'node:path';

const root = resolve(import.meta.dirname, '..');

export function cargoEnvironment() {
  const env = {...process.env};
  const executable = process.platform === 'win32' ? 'cargo.exe' : 'cargo';
  const cargoBin = resolve(root, '.toolchain/cargo/bin');

  if (existsSync(resolve(cargoBin, executable))) {
    env.CARGO_HOME = resolve(root, '.toolchain/cargo');
    env.RUSTUP_HOME = resolve(root, '.toolchain/rustup');

    // Windows 可能使用 Path，保留原键以免子进程丢失系统工具路径。
    const pathKey = process.platform === 'win32'
      ? Object.keys(env).find(key => key.toLowerCase() === 'path') ?? 'PATH'
      : 'PATH';
    env[pathKey] = `${cargoBin}${delimiter}${env[pathKey] ?? ''}`;
  }

  return env;
}
