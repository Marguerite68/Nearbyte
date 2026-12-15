import {spawnSync} from 'node:child_process';
import {existsSync,mkdirSync,mkdtempSync,symlinkSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
const root = resolve(import.meta.dirname, '..');
const env = {...process.env, MACOSX_DEPLOYMENT_TARGET:'13.0'};
if (existsSync(resolve(root, '.toolchain/cargo/bin/cargo'))) {
  env.CARGO_HOME = resolve(root, '.toolchain/cargo');
  env.RUSTUP_HOME = resolve(root, '.toolchain/rustup');
  env.PATH = `${env.CARGO_HOME}/bin:${env.PATH}`;
}
const args=process.argv.slice(2);
// Tauri's Finder-layout DMG script requires Apple Events. Package a plain drag-to-
// Applications DMG with hdiutil so builds also work without Finder automation.
const build=args[0]==='build';
const result = spawnSync(resolve(root,'node_modules/.bin/tauri'), build?[...args,'--bundles','app']:args, {cwd:resolve(root,'macos'), env, stdio:'inherit'});
if (result.error) console.error(result.error.message);
if(build&&result.status===0){
  const targetIndex=args.indexOf('--target');const target=targetIndex>=0?args[targetIndex+1]:'';
  const app=resolve(root,'target',target,'release/bundle/macos/FastTransfer.app');
  const output=resolve(root,'macos/artifacts');mkdirSync(output,{recursive:true});
  const stage=mkdtempSync(resolve(tmpdir(),'fasttransfer-dmg-'));
  const run=(cmd,args)=>{const p=spawnSync(cmd,args,{stdio:'inherit'});if(p.status!==0)throw new Error(`${cmd} failed (${p.status})`);};
  try{
    const appOutput=resolve(output,'FastTransfer.app');
    // ditto merges into existing bundles, leaving the outer .app directory's
    // old modification time in place. Finder and Dock use that date when
    // refreshing cached bundle icons, so replace the bundle as a whole.
    rmSync(appOutput,{recursive:true,force:true});
    run('/usr/bin/ditto',[app,appOutput]);
    run('/usr/bin/ditto',[app,resolve(stage,'FastTransfer.app')]);
    symlinkSync('/Applications',resolve(stage,'Applications'));
    run('/usr/bin/hdiutil',['create','-volname','FastTransfer','-srcfolder',stage,'-ov','-format','UDZO',resolve(output,'FastTransfer.dmg')]);
    run('/usr/bin/codesign',['--verify','--deep','--strict',resolve(output,'FastTransfer.app')]);
    console.log(`\nReady: ${output}/FastTransfer.dmg`);
  }catch(e){console.error(e.message);process.exitCode=1;}finally{rmSync(stage,{recursive:true,force:true});}
  process.exit(process.exitCode??0);
}
process.exit(result.status ?? 1);
