import {spawnSync} from 'node:child_process';
import {mkdtempSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve, join} from 'node:path';

const root=resolve(import.meta.dirname,'..');
const temp=mkdtempSync(join(tmpdir(),'fasttransfer-bt-test-'));
const binary=join(temp,'connection-mode');
try {
  const build=spawnSync('/usr/bin/clang',[
    '-fobjc-arc','-mmacosx-version-min=13.0',
    resolve(root,'macos/src-tauri/native/tests/connection_mode.m'),
    '-framework','AppKit','-framework','IOBluetooth','-framework','Foundation',
    '-o',binary,
  ],{stdio:'inherit'});
  if(build.status!==0)process.exitCode=build.status??1;
  else process.exitCode=spawnSync(binary,[],{stdio:'inherit'}).status??1;
} finally {
  rmSync(temp,{recursive:true,force:true});
}
