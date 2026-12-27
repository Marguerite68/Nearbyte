import {spawnSync} from 'node:child_process';
import {copyFileSync,mkdirSync,mkdtempSync,symlinkSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {cargoEnvironment} from './toolchain.mjs';
import {resolve} from 'node:path';
const root = resolve(import.meta.dirname, '..');
const env = {...cargoEnvironment(), MACOSX_DEPLOYMENT_TARGET:'13.0'};
const args=process.argv.slice(2);
// Tauri's Finder-layout DMG script requires Apple Events. Package a plain drag-to-
// Applications DMG with hdiutil so builds also work without Finder automation.
const build=args[0]==='build';
const result = spawnSync(resolve(root,'node_modules/.bin/tauri'), build?[...args,'--bundles','app']:args, {cwd:resolve(root,'macos'), env, stdio:'inherit'});
if (result.error) console.error(result.error.message);
if(build&&result.status===0){
  const targetIndex=args.indexOf('--target');const target=targetIndex>=0?args[targetIndex+1]:'';
  const app=resolve(root,'target',target,'release/bundle/macos/Nearbyte.app');
  const output=resolve(root,'macos/artifacts');mkdirSync(output,{recursive:true});
  const stage=mkdtempSync(resolve(tmpdir(),'fasttransfer-dmg-'));
  const run=(cmd,args)=>{const p=spawnSync(cmd,args,{stdio:'inherit'});if(p.status!==0)throw new Error(`${cmd} failed (${p.status})`);};
  try{
    const appOutput=resolve(output,'Nearbyte.app');
    // ditto merges into existing bundles, leaving the outer .app directory's
    // old modification time in place. Finder and Dock use that date when
    // refreshing cached bundle icons, so replace the bundle as a whole.
    rmSync(appOutput,{recursive:true,force:true});
    run('/usr/bin/ditto',[app,appOutput]);
    run('/usr/bin/ditto',[app,resolve(stage,'Nearbyte.app')]);
    symlinkSync('/Applications',resolve(stage,'Applications'));
    copyFileSync(resolve(root,'docs/MACOS-INSTALL.txt'),resolve(stage,'安装与更新.txt'));
    copyFileSync(resolve(root,'docs/MACOS-INSTALL.txt'),resolve(output,'安装与更新.txt'));
    run('/usr/bin/hdiutil',['create','-volname','Nearbyte','-srcfolder',stage,'-ov','-format','UDZO',resolve(output,'Nearbyte.dmg')]);
    run('/usr/bin/codesign',['--verify','--deep','--strict',resolve(output,'Nearbyte.app')]);
    console.log(`\nReady: ${output}/Nearbyte.dmg`);
  }catch(e){console.error(e.message);process.exitCode=1;}finally{rmSync(stage,{recursive:true,force:true});}
  process.exit(process.exitCode??0);
}
process.exit(result.status ?? 1);
