export interface QueueItem {id:string;path:string;name:string;size:number;isDirectory:boolean;skippedLinks:number;temporary:boolean}
export interface Device {id:string;name:string;platform:string;transport:'lan'|'bluetooth';addresses:string[];port:number}
export interface Transfer {id:string;name:string;deviceName:string;direction:'send'|'receive';transport:string;phase:string;bytes:number;total:number;error:string|null;savedPath:string|null;startedAt:number}
export interface ReceiveRequest {id:string;deviceId:string;deviceName:string;name:string;size:number;transport:string}
export interface Settings {deviceName:string;downloadDir:string;minimizeOnClose:boolean;trustedDevices:{id:string;name:string}[]}
export type DesktopCapability = 'transfer' | 'fileDrop' | 'clipboard' | 'clipboardImage' | 'background' | 'settings' | 'bluetooth' | 'reveal';
export interface Snapshot {identity:string;platform:string;settings:Settings;queue:QueueItem[];canUndoQueue:boolean;devices:Device[];transfers:Transfer[];requests:ReceiveRequest[];lanAvailable:boolean;searching:boolean;searchTimedOut:boolean;networkError:string|null;bluetooth:{localName?:string|null;enabled:boolean;powered:boolean;scanning:boolean;error:string|null}}
export const initial:Snapshot={identity:'',platform:'',settings:{deviceName:'本机设备',downloadDir:'',minimizeOnClose:false,trustedDevices:[]},queue:[],canUndoQueue:false,devices:[],transfers:[],requests:[],lanAvailable:false,searching:false,searchTimedOut:false,networkError:null,bluetooth:{enabled:false,powered:false,scanning:false,error:null}};
export function bytes(value:number):string {if(value===0)return '0 B';const i=Math.min(Math.floor(Math.log(value)/Math.log(1024)),4);return `${(value/1024**i).toFixed(i>0?1:0)} ${['B','KB','MB','GB','TB'][i]}`}
export function active(task:Transfer) {return !['completed','failed','cancelled'].includes(task.phase)}
export const phases:Record<string,string>={connecting:'正在连接',packing:'正在准备文件',approval:'等待你的确认',waiting:'等待对方接收',sending:'正在发送',receiving:'正在接收',verifying:'正在校验与保存',completed:'已完成',failed:'传输失败',cancelled:'已取消'};
export function fingerprint(id:string) {return id.match(/.{1,8}/g)?.join(' · ')||id}
