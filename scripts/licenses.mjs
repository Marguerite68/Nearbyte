import {readFileSync,readdirSync,existsSync,mkdirSync,writeFileSync} from 'node:fs';
import {resolve,dirname,basename} from 'node:path';
import {createHash} from 'node:crypto';
import {spawnSync} from 'node:child_process';
import {cargoEnvironment} from './toolchain.mjs';
const root=resolve(import.meta.dirname,'..');
const env=cargoEnvironment();
const args = process.argv.slice(2);
const targetIndex = args.indexOf('--target');
const target = targetIndex >= 0 ? args[targetIndex + 1] : undefined;
const outputIndex = args.indexOf('--output');
const outputDir = outputIndex >= 0 ? resolve(root, args[outputIndex + 1]) : resolve(root, 'legal');
// 安装包按目标收集依赖，默认保持原来的全仓库声明生成行为。
const platformArgs = target ? ['--filter-platform', target] : [];
const result = spawnSync(
  'cargo',
  ['metadata', '--offline', '--format-version', '1', ...platformArgs],
  {
    cwd: root,
    env,
    encoding: 'utf8',
    maxBuffer: 20 * 1024 * 1024,
  },
);
if(result.status!==0){console.error(result.stderr||result.error);process.exit(1);}
const metadata=JSON.parse(result.stdout);
const lock=JSON.parse(readFileSync(resolve(root,'package-lock.json'),'utf8'));
const packages=[];const texts=new Map();
function add(name,version,license,dir){
  const files=readdirSync(dir,{withFileTypes:true}).filter(f=>f.isFile()&&/^(licen[cs]e|copying|notice)([._-]|$)/i.test(f.name)).map(f=>resolve(dir,f.name));
  if(/^(objc2($|-)|block2$|dispatch2$)/.test(name))files.push(resolve(root,'legal/upstream/objc2/LICENSE-MIT.txt'));
  if(name==='input-otp'&&existsSync(resolve(root,'legal/upstream/input-otp/LICENSE')))files.push(resolve(root,'legal/upstream/input-otp/LICENSE'));
  const ids=[];
  for(const file of files){const text=readFileSync(file,'utf8');const id=createHash('sha256').update(text).digest('hex');if(!texts.has(id))texts.set(id,{text,packages:[]});texts.get(id).packages.push(`${name}@${version} (${basename(file)})`);ids.push(id);}
  packages.push({name,version,license:license||'See upstream license',notices:ids});
}
for(const [path,item] of Object.entries(lock.packages)){
  if(!path||!path.includes('node_modules/'))continue;
  const dir=resolve(root,path);if(!existsSync(resolve(dir,'package.json')))continue;
  const pkg=JSON.parse(readFileSync(resolve(dir,'package.json'),'utf8'));
  add(pkg.name,pkg.version,typeof pkg.license==='string'?pkg.license:JSON.stringify(pkg.license),dir);
}
for(const pkg of metadata.packages){if(pkg.source)add(pkg.name,pkg.version,pkg.license,dirname(pkg.manifest_path));}
packages.sort((a,b)=>a.name.localeCompare(b.name)||a.version.localeCompare(b.version));
mkdirSync(outputDir, {recursive: true});
function writeLicenseOutput(name, text) {
  const path = resolve(outputDir, name);
  if (existsSync(path)) {
    const previous = readFileSync(path, 'utf8');
    if (previous === text) return;
  }
  writeFileSync(path, text);
}
writeLicenseOutput('LICENSE_INDEX.json', JSON.stringify(packages, null, 2) + '\n');
let notice='FastTransfer — third-party software notices\n\nIncludes runtime and build dependencies from the locked npm and Cargo dependency graphs.\nSome platform-specific or build-only dependencies are not distributed in every binary.\n\n';
notice+=packages.map(p=>`${p.name}@${p.version}: ${p.license}`).join('\n');
for(const [id,entry] of [...texts].sort((a,b)=>a[0].localeCompare(b[0]))){notice+=`\n\n${'='.repeat(72)}\nNotice ${id}\n${entry.packages.join('\n')}\n${'-'.repeat(72)}\n${entry.text}\n`;}
writeLicenseOutput('THIRD_PARTY_NOTICES.txt', notice);
const missing=packages.filter(p=>!p.notices.length);
console.log(`Preserved ${texts.size} unique notice texts for ${packages.length} dependencies (${missing.length} have declared licenses only).`);
