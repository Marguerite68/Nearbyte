import {spawnSync} from 'node:child_process';
import {copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync} from 'node:fs';
import {createHash} from 'node:crypto';
import {resolve} from 'node:path';
import {cargoEnvironment} from './toolchain.mjs';

if (process.platform !== 'win32') {
  console.error('请在 Windows 上构建 Windows 安装包。');
  process.exit(1);
}

const root = resolve(import.meta.dirname, '..');
const env = cargoEnvironment();
const args = process.argv.slice(2);
const config = JSON.parse(readFileSync(resolve(root, 'windows/src-tauri/tauri.conf.json'), 'utf8'));
const targetIndex = args.indexOf('--target');
const targetArgument = args.find(arg => arg.startsWith('--target='));
const target = targetIndex >= 0 ? args[targetIndex + 1] : targetArgument?.slice('--target='.length);
const compiler = spawnSync('rustc', ['-vV'], {cwd: root, env, encoding: 'utf8'});
if (compiler.status !== 0) {
  console.error(compiler.stderr || compiler.error?.message || '无法读取 Rust 工具链目标。');
  process.exit(1);
}
const host = compiler.stdout.match(/^host: (.+)$/m)?.[1]?.trim();
if (!host) throw new Error('Rust 工具链没有返回主机目标。');

function runScript(name, args = []) {
  const result = spawnSync(
    process.execPath,
    [resolve(root, 'scripts', name), ...args],
    {
      cwd: root,
      env,
      stdio: 'inherit',
    },
  );
  if (result.error) {
    console.error(result.error.message);
  }
  if (result.status !== 0) {
    process.exit(result.status ?? 1);
  }
}

// 声明先于构建更新，确保安装包携带本次锁定依赖的许可证。
runScript('licenses.mjs', ['--target', target ?? host, '--output', 'windows/generated-legal']);
runScript('windows.mjs', ['build', '--config', 'src-tauri/tauri.bundle.conf.json', ...args]);

const profile = args.includes('--debug') ? 'debug' : 'release';
const build = target ? resolve(root, 'target', target, profile) : resolve(root, 'target', profile);
const bundle = resolve(build, 'bundle/nsis');
const prefix = `${config.productName}_${config.version}_`;
const installers = readdirSync(bundle).filter(name => name.startsWith(prefix) && name.endsWith('-setup.exe'));
if (installers.length === 0) {
  throw new Error('构建完成但没有找到本版本 NSIS 安装包。');
}

const artifacts = resolve(root, 'windows/artifacts');
mkdirSync(artifacts, {recursive: true});
const outputs = [];
for (const name of installers) {
  copyFileSync(resolve(bundle, name), resolve(artifacts, name));
  outputs.push(name);
}
copyFileSync(resolve(build, 'fasttransfer-windows.exe'), resolve(artifacts, 'FastTransfer.exe'));
outputs.push('FastTransfer.exe');
const loader = resolve(build, 'WebView2Loader.dll');
if (existsSync(loader)) {
  copyFileSync(loader, resolve(artifacts, 'WebView2Loader.dll'));
  outputs.push('WebView2Loader.dll');
}
for (const name of ['THIRD_PARTY_NOTICES.txt', 'LICENSE_INDEX.json']) {
  copyFileSync(resolve(root, 'windows/generated-legal', name), resolve(artifacts, name));
  outputs.push(name);
}

const readme = `FastTransfer ${config.version} — Windows\n\n` +
  '安装版：双击同版本的 -setup.exe，按当前用户安装。\n' +
  '便携版：解压整个 -portable.zip，再运行 FastTransfer.exe，保留同目录附带文件。\n' +
  '需要系统 WebView2 运行时；安装版在缺少运行时时会联网安装。\n' +
  '添加文件、文件夹或粘贴图片后，选择设备并点击发送。\n' +
  '默认关闭即退出；系统托盘后台接收可在设置中开启。\n' +
  '蓝牙配对由用户在系统界面确认，真实双机互通仍待硬件验收。\n' +
  '本构建尚未配置代码签名。第三方许可证见随附声明。\n';
writeFileSync(resolve(artifacts, 'README.txt'), readme);
outputs.push('README.txt');
const portableName = installers[0].replace('-setup.exe', '-portable.zip');
const portableFiles = outputs.filter(name => !installers.includes(name));
const archive = spawnSync(
  'tar.exe',
  ['-a', '-cf', resolve(artifacts, portableName), '-C', artifacts, ...portableFiles],
  {cwd: root, stdio: 'inherit'},
);
if (archive.status !== 0) {
  throw new Error(archive.error?.message || '无法生成便携 ZIP，请检查 Windows tar.exe。');
}
outputs.push(portableName);

const checksums = outputs.map(name => {
  const bytes = readFileSync(resolve(artifacts, name));
  const hash = createHash('sha256').update(bytes).digest('hex');
  return `${hash}  ${name}`;
});
writeFileSync(resolve(artifacts, 'SHA256SUMS.txt'), `${checksums.join('\n')}\n`);
console.log(`Windows 安装包、完整便携 ZIP、许可证声明和校验值已保存到 ${artifacts}`);
