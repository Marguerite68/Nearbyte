import {spawn, spawnSync} from 'node:child_process';
import {once} from 'node:events';
import {resolve} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';

const root = resolve(import.meta.dirname, '..');
const platform = process.argv[2];
if (!['darwin', 'win32'].includes(platform) || platform !== process.platform) {
  console.error('请在对应系统运行 mac:start 或 win:start。');
  process.exit(1);
}
const mac = platform === 'darwin';

function running() {
  const result = mac
    ? spawnSync('/usr/bin/pgrep', ['-f', '/fasttransfer-macos$'])
    : spawnSync('tasklist.exe', ['/FO', 'CSV', '/NH'], {encoding: 'utf8'});
  if (result.error) throw result.error;
  if (mac && result.status === 1) return false;
  if (result.status !== 0) throw new Error('无法检查 FastTransfer 运行状态');
  return mac || /^"(?:fasttransfer-windows|FastTransfer)\.exe"/im.test(result.stdout);
}

// A second instance only activates the old window. Windows also locks the EXE.
async function waitForExit() {
  if (!running()) return;
  console.log('请在传输完成后从应用菜单或托盘退出 FastTransfer，退出后会自动继续。按 Ctrl+C 取消。');
  do { await delay(1000); } while (running());
}

function run(command, args) {
  const result = spawnSync(command, args, {cwd: root, stdio: 'inherit'});
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
}

await waitForExit();
run(process.execPath, [process.env.npm_execpath, 'run', mac ? 'mac:build' : 'win:build']);
await waitForExit();
if (mac) {
  run('/usr/bin/open', [resolve(root, 'macos/artifacts/FastTransfer.app')]);
} else {
  const exe = resolve(root, 'target/release/fasttransfer-windows.exe');
  const app = spawn(exe, [], {cwd: root, detached: true, stdio: 'ignore'});
  await once(app, 'spawn');
  app.unref();
}
