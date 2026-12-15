import {useCallback,useEffect,useRef,useState} from 'react';
import {Button as HeroButton,type ButtonProps,Checkbox,Dropdown,DropdownTrigger,DropdownMenu,DropdownItem,Input,Modal,ModalBody,ModalContent,ModalFooter,ModalHeader,Progress,Switch} from '@heroui/react';
import {invoke,isTauri} from '@tauri-apps/api/core';
import {listen} from '@tauri-apps/api/event';
import {getCurrentWebviewWindow} from '@tauri-apps/api/webviewWindow';
import {ArrowDownLeft,ArrowRight,ArrowUpRight,ArrowLeftRight,Bluetooth,Check,CheckCircle2,ChevronDown,ChevronRight,Clock3,File,FileArchive,FileImage,Folder,FolderOpen,History,Inbox,Laptop,Monitor,Plus,RefreshCw,Send,Settings as SettingsIcon,ShieldCheck,Trash2,UploadCloud,Wifi,X,Menu,AlertCircle} from 'lucide-react';
import {active,bytes,fingerprint,initial,phases,type Snapshot,type Transfer,type Device,type QueueItem} from './types';

type Page='send'|'history'|'settings';
// Keep the accessible HeroUI controls while applying the reference's button hierarchy.
function Button({className='',color,variant,isIconOnly,size,...props}:ButtonProps) {
  const tone=color==='danger'?'ft-danger':color==='primary'&&variant!=='light'?'ft-primary':variant==='bordered'?'ft-secondary':'ft-ghost';
  return <HeroButton {...props} color={color} variant={variant} size={size} isIconOnly={isIconOnly} disableRipple className={`ft-button ${tone} ${isIconOnly?'ft-icon':''} ${size==='lg'?'ft-large':''} ${className}`}/>;
}
const pageNames:Record<Page,string>={send:'发送与接收',history:'传输记录',settings:'设置'};

function ItemIcon({item}:{item:QueueItem}) {
  if(item.isDirectory)return <Folder size={21}/>;
  if(/\.(png|jpe?g|gif|webp|heic)$/i.test(item.name))return <FileImage size={21}/>;
  if(/\.(zip|rar|7z|tar|gz)$/i.test(item.name))return <FileArchive size={21}/>;
  return <File size={21}/>;
}

export default function App() {
  const [state,setState]=useState<Snapshot>(initial);
  const [page,setPage]=useState<Page>('send');
  const scrollRef=useRef<HTMLDivElement>(null);
  useEffect(()=>{scrollRef.current?.scrollTo({top:0});},[page]);
  const [selected,setSelected]=useState('');
  const [drag,setDrag]=useState(false);
  const [action,setAction]=useState(false);
  const [toast,setToast]=useState<{text:string;error:boolean}|null>(null);
  const [slowConfirm,setSlowConfirm]=useState(false);
  const [trust,setTrust]=useState(false);
  const [name,setName]=useState('');
  const [dir,setDir]=useState('');
  const [ready,setReady]=useState(false);
  const toastTimer=useRef<ReturnType<typeof setTimeout>|undefined>(undefined);
  const priorPhases=useRef(new Map<string,string>());
  const notify=useCallback((text:string,error=false)=>{
    setToast({text,error});clearTimeout(toastTimer.current);
    toastTimer.current=setTimeout(()=>setToast(null),6500);
  },[]);
  const call=useCallback(async <T,>(command:string,args?:Record<string,unknown>):Promise<T|undefined>=>{
    if(!isTauri()){notify('请打开 FastTransfer 桌面应用以使用此功能。',true);return;}
    try{return await invoke<T>(command,args);}catch(e){notify(String(e),true);return undefined;}
  },[notify]);

  useEffect(()=>{
    if(!isTauri())return;
    let stopped=false;const cleanup:(()=>void)[]=[];
    (async()=>{
      const off=await listen<Snapshot>('state-changed',e=>{if(!stopped)setState(e.payload);});
      if(stopped){off();return;}cleanup.push(off);
      const offDrag=await getCurrentWebviewWindow().onDragDropEvent(e=>{
        if(stopped)return;
        if(e.payload.type==='over'||e.payload.type==='enter')setDrag(true);
        else {setDrag(false);if(e.payload.type==='drop')void call('add_paths',{paths:e.payload.paths});}
      });
      if(stopped){offDrag();return;}cleanup.push(offDrag);
      const snapshot=await invoke<Snapshot>('snapshot');if(!stopped){setState(snapshot);setReady(true);}
    })().catch(e=>notify(String(e),true));
    return()=>{stopped=true;cleanup.forEach(fn=>fn());};
  },[call,notify]);
  useEffect(()=>{
    const handler=(e:KeyboardEvent)=>{
      if((e.metaKey||e.ctrlKey)&&e.key.toLowerCase()==='v'){
        const target=e.target as HTMLElement;
        if(target.closest('input,textarea,[contenteditable="true"]'))return;
        e.preventDefault();void call('paste');
      }
    };window.addEventListener('keydown',handler);return()=>window.removeEventListener('keydown',handler);
  },[call]);
  useEffect(()=>{setName(state.settings.deviceName);setDir(state.settings.downloadDir);},[state.settings.deviceName,state.settings.downloadDir]);
  useEffect(()=>{setTrust(false);},[state.requests[0]?.id]);
  useEffect(()=>{if(selected&&!state.devices.some(d=>d.id===selected))setSelected('');},[state.devices,selected]);
  useEffect(()=>{
    for(const task of state.transfers){
      const before=priorPhases.current.get(task.id);
      if(before&&before!==task.phase){
        if(task.phase==='completed')notify(`${task.name}${task.direction==='send'?'发送完成':'已接收并保存'}`);
        else if(task.phase==='failed')notify(task.error||'传输失败，请重新发送',true);
        else if(task.phase==='cancelled')notify('任务已取消');
      }
      priorPhases.current.set(task.id,task.phase);
    }
  },[state.transfers,notify]);
  useEffect(()=>()=>clearTimeout(toastTimer.current),[]);

  const devices=state.devices.filter(d=>d.transport===(state.bluetooth.enabled?'bluetooth':'lan'));
  const total=state.queue.reduce((n,item)=>n+item.size,0);
  const needsZip=state.queue.length>1||state.queue.some(i=>i.isDirectory);
  const sending=state.transfers.some(t=>t.direction==='send'&&active(t));
  const target=devices.find(d=>d.id===selected);
  const pending=state.requests[0];
  const running=state.transfers.filter(active);
  const completed=state.transfers.filter(t=>t.phase==='completed');
  const recentTasks=[...running,...state.transfers.filter(t=>!active(t)).slice(-2).reverse()];
  const send=async (device:Device,confirmed=false)=>{
    setSlowConfirm(false);setAction(true);
    const id=await call<string>('send',{deviceId:device.id,bluetoothConfirmed:confirmed});
    setAction(false);if(id)notify('发送任务已开始');
  };
  const submit=()=>{if(!target)return;if(target.transport==='bluetooth')setSlowConfirm(true);else void send(target);};
  const save=async()=>{
    setAction(true);
    try {await invoke('save_settings',{name,dir});notify('设置已保存');}catch(e){notify(String(e),true);}finally{setAction(false);}
  };
  const refresh=()=>{void call(state.bluetooth.enabled?'scan_bluetooth':'refresh');};
  const clearHistory=async(range:string)=>{
    const removed=await call<number>('clear_history',{range});
    if(removed!==undefined)notify(removed?`已清除 ${removed} 条传输记录`:'没有符合条件的记录');
  };
  const changeMode=async(enabled:boolean)=>{
    setSelected('');
    await call('bluetooth',{enabled});
    if(!enabled)void call('refresh');
  };

  return <div className="app-shell">
    <aside className="sidebar">
      <div className="brand"><img className="brand-logo" src="/branding/fasttransfer-wordmark.png" alt="FastTransfer"/></div>
      <div className="nav-label">工作空间</div>
      <nav aria-label="主导航">
        <button className={page==='send'?'nav-item selected':'nav-item'} onClick={()=>setPage('send')}><Send size={18}/><span>发送与接收</span><ChevronRight size={15}/></button>
        <button className={page==='history'?'nav-item selected':'nav-item'} onClick={()=>setPage('history')}><History size={18}/><span>传输记录</span>{running.length>0&&<b>{running.length}</b>}</button>
        <button className={page==='settings'?'nav-item selected':'nav-item'} onClick={()=>setPage('settings')}><SettingsIcon size={18}/><span>设置</span></button>
      </nav>
      <div className="sidebar-spacer"/>
      <div className="local-device"><div className="local-icon"><Laptop size={20}/></div><div><strong>{state.settings.deviceName}</strong><span><i className={ready?'online':''}/>{ready?'已就绪，可接收文件':'桌面应用预览'}</span></div></div>
      <button className="background-button" onClick={()=>void call('background')}><Menu size={15}/>菜单栏继续接收<ArrowUpRight size={14}/></button>
      <div className="version">FastTransfer <span>v0.1.0</span></div>
    </aside>

    <main className="main-content">
      <header className="topbar">
        <span className="section-name">{pageNames[page]}</span>
        <Dropdown placement="bottom-end">
          <DropdownTrigger><Button variant="bordered" className="connection-pill" aria-label="切换连接模式" isDisabled={!ready} startContent={state.bluetooth.enabled?<Bluetooth size={14}/>:<Wifi size={14}/>} endContent={<ChevronDown size={13}/>}><i className={state.lanAvailable||state.bluetooth.enabled?'online':''}/>{state.bluetooth.enabled?'蓝牙模式':state.lanAvailable?'局域网已连接':'等待网络连接'}</Button></DropdownTrigger>
          <DropdownMenu className="connection-menu" itemClasses={{base:'connection-option',title:'connection-option-title',description:'connection-option-description',selectedIcon:'connection-option-check'}} aria-label="连接模式" selectionMode="single" disallowEmptySelection selectedKeys={new Set([state.bluetooth.enabled?'bluetooth':'lan'])} onAction={key=>void changeMode(key==='bluetooth')}>
            <DropdownItem key="lan" description="同一网络内自动发现" startContent={<Wifi size={16}/>}>局域网模式</DropdownItem>
            <DropdownItem key="bluetooth" description="无网络时近距离传输" startContent={<Bluetooth size={16}/>}>蓝牙模式</DropdownItem>
          </DropdownMenu>
        </Dropdown>
      </header>
      <div className="main-scroll" ref={scrollRef}><div className="page-content">
        {page==='send'&&<>
          {state.networkError&&<div className="notice error"><AlertCircle size={17}/><span>{state.networkError}</span></div>}
          {state.searchTimedOut&&ready&&!state.bluetooth.enabled&&<div className="notice"><Bluetooth size={18}/><span>仍未搜索到设备？启动蓝牙模式试试。</span><Button size="sm" variant="light" color="primary" onPress={()=>void changeMode(true)}>启用蓝牙模式</Button></div>}
          {state.bluetooth.enabled&&<div className="notice" role="status"><Bluetooth size={18}/><span>请在另一端设备上也启用蓝牙模式。</span></div>}
          {state.bluetooth.error&&<div className="notice error"><Bluetooth size={18}/><span>{state.bluetooth.error}</span><Button size="sm" variant="light" onPress={()=>void call('bluetooth_settings')}>系统设置</Button><Button size="sm" variant="light" onPress={()=>void changeMode(state.bluetooth.enabled)}>重试</Button></div>}
          <div className="transfer-grid">
            <section className="content-panel files-panel" aria-label="待发送内容">
              <div className="panel-heading"><div><span className="step">01</span><h2>添加内容</h2></div><span className="subtle">{state.queue.length?`${state.queue.length} 个项目`:'待发送'}</span></div>
              <div className={`drop-zone ${drag?'dragging':''} ${state.queue.length?'compact':''}`}>
                <div className="drop-illustration"><div className="mini-file back"><Folder size={18}/></div><div className="mini-file front"><FileImage size={18}/></div><div className="upload-badge"><Plus size={14}/></div></div>
                <h3>{drag?'松开，添加到待发送列表':'把文件放在这里'}</h3><p>拖入文件或文件夹，也可以按 <kbd>⌘</kbd> <kbd>V</kbd> 粘贴</p>
                <div className="add-actions"><Button size="sm" variant="bordered" startContent={<Plus size={14}/>} isDisabled={action} onPress={()=>void call('choose_items',{folders:false})}>选择文件</Button><Button size="sm" variant="light" startContent={<Folder size={14}/>} isDisabled={action} onPress={()=>void call('choose_items',{folders:true})}>选择文件夹</Button></div>
              </div>
              {state.queue.length>0&&<div className="file-list">{state.queue.map(item=><div className="file-row" key={item.id}><div className={`file-icon ${item.isDirectory?'folder':''}`}><ItemIcon item={item}/></div><div className="file-info"><strong title={item.path}>{item.name}</strong><span>{bytes(item.size)}{item.isDirectory?' · 文件夹':item.temporary?' · 剪贴板图片':''}</span></div><Button isIconOnly size="sm" variant="light" aria-label={`移除 ${item.name}`} isDisabled={sending} onPress={()=>void call('remove_item',{id:item.id})}><X size={16}/></Button></div>)}</div>}
              {state.queue.length>0&&<div className="queue-footer"><span>{needsZip?<FileArchive size={15}/>:<File size={15}/>}共 {bytes(total)} · {needsZip?'合并为一个 ZIP':'直接发送原文件'}</span><Button size="sm" variant="light" isDisabled={sending} onPress={()=>void call('clear_queue')}>清空</Button></div>}
            </section>

            <section className="content-panel devices-panel" aria-label="附近设备">
              <div className="panel-heading"><div><span className="step">02</span><h2>选择设备</h2></div><Button isIconOnly size="sm" variant="light" aria-label="重新搜索设备" isDisabled={state.bluetooth.enabled?state.bluetooth.scanning:state.searching} onPress={refresh}><RefreshCw size={16}/></Button></div>
              <div className="devices-subtitle"><i className={state.searching||state.bluetooth.scanning?'online':''}/>{state.bluetooth.enabled&&state.bluetooth.scanning?'正在搜索蓝牙设备…':!state.bluetooth.enabled&&state.searching?'正在搜索局域网设备…':`${devices.length} 台附近设备`}</div>
              <div className="device-list">
                {devices.length?devices.map(device=><button key={device.id} onClick={()=>setSelected(device.id)} className={`device-card ${selected===device.id?'chosen':''}`}><div className="device-art">{device.platform.toLowerCase().includes('mac')?<Laptop size={22}/>:<Monitor size={22}/>}</div><div className="device-info"><strong>{device.name}</strong><span>{device.platform} · {device.transport==='lan'?'局域网':'蓝牙'}{state.settings.trustedDevices.some(d=>d.id===device.id)?' · 已信任':''}</span></div><span className="radio">{selected===device.id&&<Check size={12}/>}</span></button>):<div className="no-devices"><div className="radar"><Laptop size={29}/><span/><span/></div><h3>{(state.bluetooth.enabled?state.bluetooth.scanning:state.searching)?'寻找你的另一台电脑':'等另一台电脑出现'}</h3><p>{state.bluetooth.enabled?'在另一端设备上启用蓝牙模式':'在同一局域网内打开 FastTransfer'}<br/>设备会出现在这里</p><Button size="sm" variant="light" color="primary" isDisabled={state.bluetooth.enabled?state.bluetooth.scanning:state.searching} onPress={refresh}>重新搜索<ArrowRight size={14}/></Button></div>}
              </div>
            </section>
          </div>
          <div className="send-bar"><div><span className="send-label">{state.queue.length?'准备好出发了':'等待添加内容'}</span><p>{target?`发送给 ${target.name}${needsZip?' · 合并为 1 个 ZIP':''}`:'选择一台设备，开始传输'}</p></div><Button color="primary" size="lg" className="send-button" isDisabled={!target||!state.queue.length||sending||action} isLoading={action} endContent={!action&&<ArrowUpRight size={19}/>} onPress={submit}>{sending?'正在发送':'发送文件'}</Button></div>
          {recentTasks.length>0&&<section className="running-section"><div className="section-title"><h2>传输动态</h2><span>{running.length?`${running.length} 项正在进行`:'最近的任务'}</span></div>{recentTasks.map(task=><TransferCard key={task.id} task={task} call={call}/>)}</section>}
        </>}

        {page==='history'&&<>
          <div className="history-stats">
            <div className="stat-card"><div className="stat-top"><CheckCircle2 size={14}/>已完成</div><div className="stat-num">{completed.length}<small>次传输</small></div></div>
            <div className="stat-card"><div className="stat-top"><ArrowLeftRight size={14}/>传输总量</div><div className="stat-num">{bytes(completed.reduce((n,t)=>n+t.total,0))}</div></div>
            <div className="stat-card"><div className="stat-top"><Inbox size={14}/>正在进行</div><div className="stat-num">{running.length}<small>项任务</small></div></div>
          </div>
          <div className="section-title"><h2>最近的传输</h2><div className="history-actions">
            <Dropdown placement="bottom-end">
              <DropdownTrigger><Button isIconOnly size="sm" variant="light" aria-label="清理传输记录" isDisabled={!state.transfers.some(task=>!active(task))}><Trash2 size={17}/></Button></DropdownTrigger>
              <DropdownMenu aria-label="清理记录时间范围" onAction={key=>void clearHistory(String(key))}>
                <DropdownItem key="all">全部记录</DropdownItem>
                <DropdownItem key="30d">最近 30 天</DropdownItem>
                <DropdownItem key="7d">最近 7 天</DropdownItem>
                <DropdownItem key="1d">最近 1 天</DropdownItem>
                <DropdownItem key="1h">最近 1 小时</DropdownItem>
              </DropdownMenu>
            </Dropdown>
            <Button size="sm" variant="light" startContent={<FolderOpen size={16}/>} onPress={()=>void call('reveal',{taskId:null})}>打开接收文件夹</Button>
          </div></div>
          {state.transfers.length?<div className="history-list">{[...state.transfers].reverse().map(task=><TransferCard key={task.id} task={task} call={call}/>)}</div>:<div className="content-panel history-empty"><History size={38}/><h3>暂无传输记录</h3><p>完成一次发送或接收后，任务会出现在这里。</p><Button variant="flat" color="primary" onPress={()=>setPage('send')}>去发送文件<ArrowRight size={15}/></Button></div>}
        </>}

        {page==='settings'&&<>
          <section className="content-panel settings-panel"><div className="section-title"><h2>设备与接收</h2><Laptop size={19}/></div><label className="setting-label">设备名称<span>附近的电脑会看到这个名字</span></label><Input aria-label="设备名称" value={name} onValueChange={setName} maxLength={48} variant="bordered" className="settings-input"/><label className="setting-label">文件保存位置<span>ZIP 文件保留原包，不会自动解压</span></label><div className="path-input"><Input aria-label="文件保存位置" value={dir} onValueChange={setDir} variant="bordered"/><Button variant="bordered" onPress={async()=>{const path=await call<string|null>('choose_download_dir');if(path)setDir(path);}}>更改</Button></div><div className="settings-bottom"><span>同名文件会自动添加序号，不覆盖已有文件。</span><Button color="primary" size="sm" isLoading={action} isDisabled={!ready} onPress={()=>void save()}>保存设置</Button></div></section>
          <section className="content-panel settings-panel"><div className="section-title"><h2>窗口行为</h2><SettingsIcon size={19}/></div><div className="setting-row"><div><strong>关闭窗口后最小化</strong><p>开启后在菜单栏继续接收；关闭时，关闭窗口会退出程序。</p></div><Switch size="sm" aria-label="关闭窗口后最小化" isDisabled={!ready} isSelected={state.settings.minimizeOnClose} onValueChange={enabled=>void call('set_minimize_on_close',{enabled})}/></div></section>
          <section className="content-panel settings-panel"><div className="section-title"><h2>信任的设备</h2><ShieldCheck size={19}/></div><p className="setting-description">信任的设备可以在本程序运行时直接发送文件。信任绑定设备公钥身份，与系统蓝牙配对分别管理。</p>{state.settings.trustedDevices.length?state.settings.trustedDevices.map(device=><div className="trusted-row" key={device.id}><div><strong>{device.name}</strong><code>{fingerprint(device.id)}</code></div><Button size="sm" variant="light" color="danger" onPress={()=>void call('revoke_trust',{id:device.id})}>撤销信任</Button></div>):<div className="no-trust">尚未信任任何设备。接收文件时可以选择信任发送方。</div>}<div className="own-identity"><span>本机身份指纹</span><code>{state.identity?fingerprint(state.identity):'打开桌面应用后显示'}</code></div></section>
        </>}
      </div></div>
    </main>

    <Modal classNames={{base:'ft-dialog',header:'ft-dialog-header',body:'ft-dialog-body',footer:'ft-dialog-footer',backdrop:'ft-backdrop'}} isOpen={!!pending} isDismissable={false} hideCloseButton placement="center" backdrop="opaque"><ModalContent>{pending&&<><ModalHeader className="receive-title"><span className="receive-icon"><ArrowDownLeft size={24}/></span>有人给你发送文件</ModalHeader><ModalBody><p className="receive-from"><strong>{pending.deviceName}</strong> 希望向你发送</p><div className="incoming-file"><File size={24}/><div><strong>{pending.name}</strong><span>{bytes(pending.size)} · {pending.transport==='lan'?'局域网':'蓝牙'}</span></div></div><div className="request-identity"><span>发送设备身份指纹 · 可与对方设置中核对</span><code>{fingerprint(pending.deviceId)}</code></div><Checkbox isSelected={trust} onValueChange={setTrust} size="sm">信任此设备，下次自动接收</Checkbox><p className="modal-note">文件会保存到设置中的接收目录。请求将在两分钟后过期。</p></ModalBody><ModalFooter><Button variant="light" onPress={()=>void call('decide',{id:pending.id,accept:false,trust:false})}>拒绝</Button><Button color="primary" startContent={<Check size={17}/>} onPress={()=>void call('decide',{id:pending.id,accept:true,trust})}>接收文件</Button></ModalFooter></>}</ModalContent></Modal>
    <Modal classNames={{base:'ft-dialog',header:'ft-dialog-header',body:'ft-dialog-body',footer:'ft-dialog-footer',backdrop:'ft-backdrop'}} isOpen={slowConfirm} onOpenChange={setSlowConfirm} placement="center"><ModalContent><ModalHeader>通过蓝牙发送</ModalHeader><ModalBody><div className="slow-icon"><Bluetooth size={30}/></div><p>即将发送 {bytes(total)} 给 <strong>{target?.name}</strong>。蓝牙传输速度可能较慢，大文件需要较长时间。</p><p className="modal-note">首次连接需要系统配对。传输中断后需要重新发送。</p></ModalBody><ModalFooter><Button variant="light" onPress={()=>setSlowConfirm(false)}>取消</Button><Button color="primary" onPress={()=>{if(target)void send(target,true);}}>继续发送</Button></ModalFooter></ModalContent></Modal>
    {drag&&<div className="drag-overlay"><UploadCloud size={48}/><strong>松开即可添加内容</strong><span>添加后由你决定何时发送</span></div>}
    {toast&&<div className={`toast ${toast.error?'toast-error':''}`} role="status">{toast.error?<AlertCircle size={18}/>:<CheckCircle2 size={18}/>}<span>{toast.text}</span><button aria-label="关闭提示" onClick={()=>setToast(null)}><X size={15}/></button></div>}
  </div>;
}

function TransferCard({task,call}:{task:Transfer;call:<T,>(command:string,args?:Record<string,unknown>)=>Promise<T|undefined>}) {
  const percent=task.total?Math.min(100,Math.round(task.bytes/task.total*100)):0;
  return <div className={`transfer-card ${task.phase==='failed'?'task-failed':''}`}><div className={`task-icon ${task.phase==='completed'?'task-done':''}`}>{task.phase==='completed'?<Check size={22}/>:task.direction==='send'?<ArrowUpRight size={22}/>:<ArrowDownLeft size={22}/>}</div><div className="task-content"><div className="task-top"><strong title={task.name}>{task.name}</strong><span className={active(task)?'task-live':''}>{phases[task.phase]||task.phase}</span></div><div className="task-meta"><span>{task.direction==='send'?'发送给':'接收自'} {task.deviceName} · {task.transport==='lan'?'局域网':'蓝牙'}</span><span>{active(task)?`${bytes(task.bytes)} / `:''}{bytes(task.total)}</span></div>{active(task)&&<Progress aria-label="传输进度" value={percent} size="sm" color="primary" className="task-progress"/>}{task.error&&<p className="task-error">{task.error}</p>}</div><div className="task-action">{active(task)?<Button size="sm" variant="light" onPress={()=>void call('cancel',{id:task.id})}>取消</Button>:task.savedPath?<Button isIconOnly size="sm" variant="light" aria-label="在 Finder 中显示接收文件" onPress={()=>void call('reveal',{taskId:task.id})}><FolderOpen size={18}/></Button>:<Clock3 size={15}/>}</div></div>;
}
