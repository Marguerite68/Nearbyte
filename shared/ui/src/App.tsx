import {useCallback,useEffect,useLayoutEffect,useRef,useState,type ReactNode} from 'react';
import {Button as HeroButton,type ButtonProps,Checkbox,Dropdown,DropdownTrigger,DropdownMenu,DropdownItem,Input,Modal,ModalBody,ModalContent,ModalFooter,ModalHeader,Switch,Tooltip} from '@heroui/react';
import {invoke,isTauri} from '@tauri-apps/api/core';
import {listen} from '@tauri-apps/api/event';
import {getCurrentWebviewWindow} from '@tauri-apps/api/webviewWindow';
import {ArrowDownLeft,ArrowRight,ArrowUpRight,ArrowLeftRight,Bluetooth,Check,CheckCircle2,ChevronDown,Clock3,File,Folder,FolderOpen,History,Laptop,Monitor,Plus,RefreshCw,Send,Settings as SettingsIcon,ShieldCheck,Trash2,UploadCloud,Wifi,X,Menu,AlertCircle,Clipboard,ChevronRight,Search,Undo2,MoreHorizontal,Info} from 'lucide-react';
import {FileMark,NotchedRail} from './Onyx';
import {active,bytes,fingerprint,initial,phases,type DesktopCapability,type Snapshot,type Transfer,type Device,type QueueItem} from './types';

type Page='send'|'history'|'settings';
// HeroUI keeps keyboard, focus, loading and disabled behaviour across the custom controls.
function Button({className='',color,variant,isIconOnly,size,...props}:ButtonProps) {
  const tone=color==='danger'?'ft-danger':color==='primary'&&variant!=='light'?'ft-primary':variant==='bordered'||variant==='flat'?'ft-secondary':'ft-ghost';
  return <HeroButton {...props} color={color} variant={variant} size={size} isIconOnly={isIconOnly} disableRipple className={`ft-button ${tone} ${isIconOnly?'ft-icon':''} ${size==='lg'?'ft-large':''} ${className}`}/>;
}
function InfoHint({label,children}:{label:string;children:ReactNode}) {
  return <span className="info-hint">{label}<Tooltip content={<div className="info-hint-content">{children}</div>} placement="top" showArrow><button type="button" className="info-hint-trigger" aria-label={label}><Info size={15}/></button></Tooltip></span>;
}
const pageNames:Record<Page,string>={send:'发送与接收',history:'传输记录',settings:'设置'};

export default function App() {
  const [state,setState]=useState<Snapshot>(initial);
  const [page,setPage]=useState<Page>('send');
  const scrollRef=useRef<HTMLDivElement>(null);
  const scrollPositions=useRef<Record<Page,number>>({send:0,history:0,settings:0});
  const navigate=useCallback((next:Page)=>{if(scrollRef.current)scrollPositions.current[page]=scrollRef.current.scrollTop;setPage(next);},[page]);
  useLayoutEffect(()=>{scrollRef.current?.scrollTo({top:scrollPositions.current[page]});},[page]);
  const [selected,setSelected]=useState('');
  const [drag,setDrag]=useState(false);
  const [action,setAction]=useState(false);
  const [toast,setToast]=useState<{text:string;error:boolean;undo?:boolean}|null>(null);
  const [commandsOpen,setCommandsOpen]=useState(false);
  const [commandQuery,setCommandQuery]=useState('');
  const [commandIndex,setCommandIndex]=useState(0);
  const [devicesOpen,setDevicesOpen]=useState(false);
  const [pendingQueue,setPendingQueue]=useState<QueueItem[]|null>(null);
  const [queueBusy,setQueueBusy]=useState(false);
  const [switchBusy,setSwitchBusy]=useState(false);
  const [slowConfirm,setSlowConfirm]=useState(false);
  const [trust,setTrust]=useState(false);
  const [name,setName]=useState('');
  const [bluetoothName,setBluetoothName]=useState<string|null>(null);
  const [dir,setDir]=useState('');
  const [ready,setReady]=useState(false);
  const [capabilities,setCapabilities]=useState<DesktopCapability[]>([]);
  const canTransfer = capabilities.includes('transfer');
  const canPaste = capabilities.includes('clipboard');
  const pasteLabel = capabilities.includes('clipboardImage') ? '粘贴文件或图片' : '粘贴文件或文件夹';
  const canBackground = capabilities.includes('background');
  const canConfigure = capabilities.includes('settings');
  const canBluetooth = capabilities.includes('bluetooth');
  const canReveal = capabilities.includes('reveal');
  const pasteModifier = state.platform === 'macOS' ? '⌘' : 'Ctrl';
  const shortcut = (keys:string) => {
    if (state.platform === 'macOS') return keys;
    return keys.replaceAll('⇧', 'Shift+').replaceAll('⌘', 'Ctrl+');
  };
  const backgroundLocation = state.platform === 'macOS' ? '菜单栏' : '系统托盘';
  const toastTimer=useRef<ReturnType<typeof setTimeout>|undefined>(undefined);
  const priorPhases=useRef(new Map<string,string>());
  const notify=useCallback((text:string,error=false)=>{
    setToast({text,error});clearTimeout(toastTimer.current);
    toastTimer.current=setTimeout(()=>setToast(null),6500);
  },[]);
  const commandAvailable = (command:string) => {
    const required:Record<string,DesktopCapability> = {
      choose_items:'transfer',
      add_paths:'fileDrop',
      paste:'clipboard',
      send:'transfer',
      refresh:'transfer',
      remove_item:'transfer',
      clear_queue:'transfer',
      undo_queue:'transfer',
      clear_history:'transfer',
      save_settings:'settings',
      choose_download_dir:'settings',
      revoke_trust:'settings',
      set_minimize_on_close:'background',
      background:'background',
      bluetooth:'bluetooth',
      scan_bluetooth:'bluetooth',
      bluetooth_settings:'bluetooth',
      reveal:'reveal',
    };
    const capability = required[command];
    return !capability || capabilities.includes(capability);
  };
  const call=useCallback(async <T,>(command:string,args?:Record<string,unknown>):Promise<T|undefined>=>{
    if(!isTauri()){notify('请打开 FastTransfer 桌面应用以使用此功能。',true);return;}
    if (!commandAvailable(command)) return;
    try{return await invoke<T>(command,args);}catch(e){notify(String(e),true);return undefined;}
  },[notify,capabilities]);

  useEffect(()=>{
    if(!isTauri())return;
    let stopped=false;const cleanup:(()=>void)[]=[];
    (async()=>{
      const off=await listen<Snapshot>('state-changed',e=>{if(!stopped)setState(e.payload);});
      if(stopped){off();return;}cleanup.push(off);
      const desktopCapabilities = await invoke<DesktopCapability[]>('desktop_capabilities');
      if(stopped)return;

      if (desktopCapabilities.includes('fileDrop')) {
        const offDrag=await getCurrentWebviewWindow().onDragDropEvent(e=>{
          if(stopped)return;
          if(e.payload.type==='over'||e.payload.type==='enter')setDrag(true);
          else {setDrag(false);if(e.payload.type==='drop')void invoke('add_paths',{paths:e.payload.paths}).catch(e=>notify(String(e),true));}
        });
        if(stopped){offDrag();return;}cleanup.push(offDrag);
      }

      const snapshot = await invoke<Snapshot>('snapshot');
      if (stopped) return;
      setState(snapshot);
      setCapabilities(desktopCapabilities);
      setReady(true);
      if (!desktopCapabilities.includes('transfer')) {
        setPage('settings');
      }
    })().catch(e=>notify(String(e),true));
    return()=>{stopped=true;cleanup.forEach(fn=>fn());};
  },[notify]);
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

  const searching=state.bluetooth.enabled?state.bluetooth.scanning:state.searching;
  const devices=state.devices.filter(d=>d.transport===(state.bluetooth.enabled?'bluetooth':'lan'));
  const queue=pendingQueue??state.queue;
  const total=queue.reduce((n,item)=>n+item.size,0);
  const needsZip=queue.length>1||queue.some(i=>i.isDirectory);
  const sending=state.transfers.some(t=>t.direction==='send'&&active(t));
  const target=devices.find(d=>d.id===selected);
  const pending=state.requests[0];
  const running=state.transfers.filter(active);
  const completed=state.transfers.filter(t=>t.phase==='completed');
  const recentTasks=[...running,...state.transfers.filter(t=>!active(t)).slice(-2).reverse()];
  useEffect(()=>{
    if(!ready||!canBluetooth)return;
    let stopped=false;
    invoke<string|null>('bluetooth_local_name').then(name=>{if(!stopped)setBluetoothName(name);}).catch(()=>{});
    return()=>{stopped=true;};
  },[ready,canBluetooth,page,state.bluetooth.enabled]);
  const localBluetoothName = state.bluetooth.localName || bluetoothName;
  const localDeviceName = state.bluetooth.enabled ? (localBluetoothName || '本机蓝牙设备') : state.settings.deviceName;
  let localStatus = '桌面应用预览';
  if (ready) {
    localStatus = canTransfer ? '已就绪，可接收文件' : `${state.platform} · 本机`;
  }

  const send=async (device:Device,confirmed=false)=>{
    setSlowConfirm(false);setAction(true);
    const id=await call<string>('send',{deviceId:device.id,bluetoothConfirmed:confirmed});
    setAction(false);if(id)setDevicesOpen(false);
  };
  const submit=()=>{if(!canTransfer||!target||!queue.length||sending||action||queueBusy)return;if(target.transport==='bluetooth')setSlowConfirm(true);else void send(target);};
  const save=async()=>{
    if (!canConfigure) return;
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

  const currentTask=running[0];
  const queueLocked=!canTransfer||running.length>0||queueBusy;
  const sent=completed.filter(task=>task.direction==='send');
  const received=completed.filter(task=>task.direction==='receive');
  const dirty=name!==state.settings.deviceName||dir!==state.settings.downloadDir;
  const editQueue=async(id?:string)=>{
    if(!canTransfer||queueLocked)return;
    if(!isTauri()){void call('clear_queue');return;}
    const previous=queue;
    setPendingQueue(id?queue.filter(item=>item.id!==id):[]);setQueueBusy(true);
    try {
      await invoke(id?'remove_item':'clear_queue',id?{id}:{});
      setState(current=>({...current,queue:id?current.queue.filter(item=>item.id!==id):[],canUndoQueue:true}));
      setToast({text:id?`已移除 ${previous.find(item=>item.id===id)?.name||'项目'}`:'已清空队列',error:false,undo:true});
      clearTimeout(toastTimer.current);toastTimer.current=setTimeout(()=>setToast(null),6500);
    } catch(error){notify(String(error),true);} finally{setPendingQueue(null);setQueueBusy(false);}
  };
  const undoQueue=async()=>{
    if(!canTransfer||!state.canUndoQueue||queueLocked)return;
    setQueueBusy(true);
    try {await invoke('undo_queue');setToast(null);} catch(error){notify(String(error),true);} finally{setQueueBusy(false);}
  };
  const toggleBackground=async(enabled:boolean)=>{
    if(!canBackground||switchBusy)return;
    const previous=state.settings.minimizeOnClose;
    setSwitchBusy(true);setState(current=>({...current,settings:{...current.settings,minimizeOnClose:enabled}}));
    try {await invoke('set_minimize_on_close',{enabled});} catch(error){setState(current=>({...current,settings:{...current.settings,minimizeOnClose:previous}}));notify(String(error),true);} finally{setSwitchBusy(false);}
  };
  const openCommands=()=>{setCommandQuery('');setCommandIndex(0);setCommandsOpen(true);};
  const commands=[
    {id:'files',label:'添加文件',keys:shortcut('⌘O'),icon:Plus,disabled:!canTransfer||action,run:()=>void call('choose_items',{folders:false})},
    {id:'folders',label:'添加文件夹',keys:shortcut('⇧⌘O'),icon:Folder,disabled:!canTransfer||action,run:()=>void call('choose_items',{folders:true})},
    {id:'paste',label:pasteLabel,keys:shortcut('⌘V'),icon:Clipboard,disabled:!canPaste,run:()=>void call('paste')},
    {id:'send',label:target?`发送到 ${target.name}`:'发送文件',keys:shortcut('⌘↵'),icon:ArrowUpRight,disabled:!canTransfer||!target||!queue.length||sending||action||queueBusy,run:submit},
    {id:'devices',label:'选择接收设备',keys:'',icon:Laptop,disabled:!ready||!canTransfer,run:()=>setDevicesOpen(true)},
    {id:'undo',label:'撤销上次队列移除',keys:shortcut('⌘Z'),icon:Undo2,disabled:!state.canUndoQueue||queueLocked,run:()=>void undoQueue()},
    {id:'send-page',label:'发送与接收',keys:shortcut('⌘1'),icon:Send,disabled:false,run:()=>navigate('send')},
    {id:'history',label:'传输记录',keys:shortcut('⌘2'),icon:History,disabled:false,run:()=>navigate('history')},
    {id:'settings',label:'设置',keys:shortcut('⌘3'),icon:SettingsIcon,disabled:false,run:()=>navigate('settings')},
    {id:'save',label:'保存设置',keys:shortcut('⌘S'),icon:Check,disabled:!ready||!canConfigure||!dirty||action,run:()=>void save()},
    {id:'downloads',label:'打开接收文件夹',keys:'',icon:FolderOpen,disabled:!ready||!canReveal,run:()=>void call('reveal',{taskId:null})},
    {id:'refresh',label:'重新搜索设备',keys:'',icon:RefreshCw,disabled:!ready||!canTransfer,run:refresh},
    {id:'background',label:`${backgroundLocation}继续接收`,keys:'',icon:Menu,disabled:!ready||!canBackground,run:()=>void call('background')},
  ];
  const filteredCommands=commands.filter(command=>!command.disabled&&command.label.toLowerCase().includes(commandQuery.trim().toLowerCase()));
  useEffect(()=>{setCommandIndex(0);},[commandQuery]);
  useEffect(()=>{
    if(!commandsOpen||!filteredCommands[commandIndex])return;
    const option=document.getElementById(`cmd-${filteredCommands[commandIndex].id}`),list=option?.parentElement;
    if(!option||!list)return;
    if(option.offsetTop<list.scrollTop)list.scrollTop=option.offsetTop;
    else if(option.offsetTop+option.offsetHeight>list.scrollTop+list.clientHeight)list.scrollTop=option.offsetTop+option.offsetHeight-list.clientHeight;
  },[commandsOpen,commandIndex,commandQuery]);
  useEffect(()=>{if(pending){setCommandsOpen(false);setDevicesOpen(false);setSlowConfirm(false);}},[pending?.id]);
  useEffect(()=>{
    const handler=(event:KeyboardEvent)=>{
      if(!(event.metaKey||event.ctrlKey)||pending||slowConfirm)return;
      const key=event.key.toLowerCase();
      if(key==='k'){event.preventDefault();if(commandsOpen)setCommandsOpen(false);else openCommands();return;}
      if(commandsOpen)return;
      const editing=(event.target as HTMLElement).closest('input,textarea,[contenteditable="true"]');
      if(key==='s'&&page==='settings'){event.preventDefault();if(ready&&dirty&&!action)void save();return;}
      if(editing)return;
      if(key==='o'){event.preventDefault();if(!action)void call('choose_items',{folders:event.shiftKey});}
      else if(key==='v'){event.preventDefault();void call('paste');}
      else if(key==='z'){event.preventDefault();void undoQueue();}
      else if(key==='enter'){event.preventDefault();submit();}
      else if(['1','2','3'].includes(key)){event.preventDefault();navigate((['send','history','settings'] as Page[])[Number(key)-1]);}
    };
    window.addEventListener('keydown',handler);return()=>window.removeEventListener('keydown',handler);
  });

  return <div className="app-shell">
    <header className="app-header">
      <div className="brand"><span className="brand-mark"><ArrowLeftRight size={20}/></span><span>FastTransfer</span></div>
      <div className="header-tools"><Button variant="light" className="command-trigger" aria-label="打开命令面板" title={`命令面板 ${pasteModifier}K`} startContent={<Search size={16}/>} onPress={openCommands}><kbd>{shortcut('⌘K')}</kbd></Button>
      <Dropdown placement="bottom-end" classNames={{content:'ft-menu-surface'}}>
        <DropdownTrigger><Button variant="bordered" className="connection-pill" aria-label="切换连接模式" isDisabled={!ready||!canTransfer} startContent={state.bluetooth.enabled?<Bluetooth size={15}/>:<Wifi size={15}/>} endContent={<ChevronDown size={13}/>}><i className={state.lanAvailable||state.bluetooth.enabled?'online':''}/>{state.bluetooth.enabled?'蓝牙':state.lanAvailable?'局域网':'未连接'}</Button></DropdownTrigger>
        <DropdownMenu className="connection-menu" itemClasses={{base:'connection-option',title:'connection-option-title',description:'connection-option-description',selectedIcon:'connection-option-check'}} aria-label="连接模式" selectionMode="single" disabledKeys={canBluetooth?[]:['bluetooth']} disallowEmptySelection selectedKeys={new Set([state.bluetooth.enabled?'bluetooth':'lan'])} onAction={key=>void changeMode(key==='bluetooth')}>
          <DropdownItem key="lan" startContent={<Wifi size={17}/>}>局域网模式</DropdownItem><DropdownItem key="bluetooth" startContent={<Bluetooth size={17}/>}>蓝牙模式</DropdownItem>
        </DropdownMenu>
      </Dropdown></div>
    </header>

    <main className="main-scroll" ref={scrollRef} id="main-content">
      <div className={`page-content page-${page}`}>
        <header className="page-heading"><h1>{pageNames[page]}</h1>{page==='send'&&<div className="page-actions"><Dropdown placement="bottom-end" classNames={{content:'ft-menu-surface'}}><DropdownTrigger><Button variant="bordered" aria-label="添加内容" startContent={<Plus size={17}/>} endContent={<ChevronDown size={13}/>} isDisabled={!canTransfer||action}>添加</Button></DropdownTrigger><DropdownMenu aria-label="添加内容方式" onAction={key=>{if(key==='paste')void call('paste');else void call('choose_items',{folders:key==='folders'});}}><DropdownItem key="files" startContent={<File size={17}/>} endContent={<kbd>{shortcut('⌘O')}</kbd>}>文件</DropdownItem><DropdownItem key="folders" startContent={<Folder size={17}/>} endContent={<kbd>{shortcut('⇧⌘O')}</kbd>}>文件夹</DropdownItem><DropdownItem key="paste" startContent={<Clipboard size={17}/>} endContent={<kbd>{shortcut('⌘V')}</kbd>}>粘贴</DropdownItem></DropdownMenu></Dropdown></div>}</header>
        {currentTask&&page!=='history'&&<section className="now-bar" aria-label="当前传输"><FileMark name={currentTask.name}/><div className="now-copy"><strong>{currentTask.name}</strong><span>{phases[currentTask.phase]||currentTask.phase} · {currentTask.deviceName}</span></div><Button isIconOnly variant="bordered" aria-label="查看正在进行的传输" onPress={()=>navigate('history')}><ArrowUpRight size={18}/></Button><NotchedRail className="mini-rail" value={currentTask.total?currentTask.bytes/currentTask.total*100:0} label="当前任务进度"/></section>}

        {page==='send'&&<>
          {state.networkError&&<div className="notice error" role="alert"><AlertCircle size={18}/><span>{state.networkError}</span><Button variant="light" onPress={refresh}>重试</Button></div>}
          {state.searchTimedOut&&ready&&canBluetooth&&!state.bluetooth.enabled&&<div className="notice"><Bluetooth size={18}/><span>未发现局域网设备</span><Button variant="light" onPress={()=>void changeMode(true)}>试试蓝牙</Button></div>}
          {state.bluetooth.error&&<div className="notice error" role="alert"><AlertCircle size={18}/><span>{state.bluetooth.error}</span><Button variant="light" onPress={()=>void call('bluetooth_settings')}>系统设置</Button><Button variant="light" onPress={()=>void changeMode(state.bluetooth.enabled)}>重试</Button></div>}
          <section className={`queue-canvas ${drag?'dragging':''} ${queue.length?'has-files':''}`} aria-label="待发送内容">
            {queue.length?<><div className="queue-heading"><span>待发送 <b>{queue.length}</b></span><Dropdown placement="bottom-end" classNames={{content:'ft-menu-surface'}}><DropdownTrigger><Button isIconOnly variant="light" aria-label="队列操作" isDisabled={queueLocked}><MoreHorizontal size={20}/></Button></DropdownTrigger><DropdownMenu aria-label="队列操作菜单" onAction={()=>void editQueue()}><DropdownItem key="clear" startContent={<Trash2 size={17}/>}>清空队列</DropdownItem></DropdownMenu></Dropdown></div><div className="file-list">{queue.map(item=><article className="file-row" key={item.id}><FileMark name={item.name} isDirectory={item.isDirectory}/><div className="file-info"><strong title={item.path}>{item.name}</strong><span>{item.isDirectory?'文件夹 · ':item.temporary?'剪贴板 · ':''}{bytes(item.size)}</span></div><Button isIconOnly variant="light" className="row-remove" aria-label={`移除 ${item.name}`} title="移除，可撤销" isDisabled={queueLocked} onPress={()=>void editQueue(item.id)}><X size={16}/></Button></article>)}</div></>:<div className="queue-empty"><Button isIconOnly variant="bordered" className="add-disc" aria-label="选择文件" title={`添加文件 ${pasteModifier}O`} isDisabled={!canTransfer||action} onPress={()=>void call('choose_items',{folders:false})}><Plus size={32}/></Button><h2>{drag?'松开即可添加':'拖放文件到这里'}</h2><div className="empty-shortcuts"><span><kbd>{shortcut('⌘O')}</kbd>选择文件</span><span><kbd>{shortcut('⌘V')}</kbd>粘贴</span></div></div>}
          </section>
          {recentTasks.length>0&&<section className="recent-section"><div className="section-title"><h2>最近传输</h2><Button variant="light" onPress={()=>navigate('history')}>全部<ArrowRight size={14}/></Button></div>{recentTasks.map(task=><TransferCard key={task.id} task={task} call={call}/>)}</section>}
        </>}

        {page==='history'&&<>
          <section className="history-overview" aria-label="传输统计"><div className="volume-summary"><span className="eyebrow">已完成传输</span><div className="hero-figure">{bytes(completed.reduce((n,t)=>n+t.total,0)).split(' ')[0]}<span>{bytes(completed.reduce((n,t)=>n+t.total,0)).split(' ')[1]}</span></div><span className="subtle">{completed.length} 次完成{running.length?` · ${running.length} 项进行中`:''}</span></div><div className="history-tiles"><div className="stat-tile"><span className="eyebrow"><ArrowUpRight size={13}/>发送</span><strong>{sent.length}<small>次</small></strong><span className="stat-detail">{bytes(sent.reduce((n,t)=>n+t.total,0))}</span></div><div className="stat-tile"><span className="eyebrow"><ArrowDownLeft size={13}/>接收</span><strong>{received.length}<small>次</small></strong><span className="stat-detail">{bytes(received.reduce((n,t)=>n+t.total,0))}</span></div></div></section>
          <div className="section-title history-title"><h2>全部记录</h2><span className="subtle">{state.transfers.length}</span><div className="history-actions"><Button variant="bordered" startContent={<FolderOpen size={16}/>} isDisabled={!canReveal} onPress={()=>void call('reveal',{taskId:null})}>接收文件夹</Button><Dropdown placement="bottom-end" classNames={{content:'ft-menu-surface'}}><DropdownTrigger><Button isIconOnly variant="bordered" aria-label="清理传输记录" isDisabled={!state.transfers.some(task=>!active(task))}><Trash2 size={17}/></Button></DropdownTrigger><DropdownMenu aria-label="清理记录时间范围" onAction={key=>void clearHistory(String(key))}><DropdownItem key="all">全部记录</DropdownItem><DropdownItem key="30d">最近 30 天</DropdownItem><DropdownItem key="7d">最近 7 天</DropdownItem><DropdownItem key="1d">最近 1 天</DropdownItem><DropdownItem key="1h">最近 1 小时</DropdownItem></DropdownMenu></Dropdown></div></div>
          {state.transfers.length?<div className="history-list">{[...state.transfers].reverse().map(task=><TransferCard key={task.id} task={task} call={call}/>)}</div>:<div className="history-empty"><History size={32}/><h3>暂无记录</h3><Button variant="bordered" onPress={()=>navigate('send')}>发送文件<ArrowRight size={15}/></Button></div>}
        </>}

        {page==='settings'&&<div className="settings-workspace"><aside className="identity-panel"><span className="device-emblem"><Laptop size={38}/></span><h2>{state.settings.deviceName}</h2><p><i className={ready?'online':''}/>{localStatus}</p><div className="identity-details"><InfoHint label="本机身份指纹"><code>{state.identity?fingerprint(state.identity):'打开桌面应用后显示'}</code></InfoHint></div><span className="version">FastTransfer · v0.1.0</span></aside><div className="settings-sections">
          <section className="settings-section"><div className="section-title"><h2>设备与接收</h2></div><label className="setting-label">设备名称</label><Input classNames={{inputWrapper:'ft-input-shell',input:'ft-input'}} aria-label="设备名称" value={name} onValueChange={setName} maxLength={48} variant="flat" isReadOnly={!canConfigure}/><p className="bluetooth-name-note">蓝牙模式下可被发现为：{localBluetoothName || '暂时无法获取'}</p><label className="setting-label">接收位置</label><div className="path-input"><Input classNames={{inputWrapper:'ft-input-shell',input:'ft-input'}} aria-label="文件保存位置" value={dir} onValueChange={setDir} variant="flat" isReadOnly={!canConfigure}/><Button variant="bordered" isDisabled={!canConfigure} onPress={async()=>{const path=await call<string|null>('choose_download_dir');if(path)setDir(path);}}>更改</Button></div><div className="settings-bottom"><span className="subtle">{dirty?'有未保存的更改':''}</span><Button color="primary" isLoading={action} isDisabled={!ready||!canConfigure||!dirty} onPress={()=>void save()}>保存<kbd>{shortcut('⌘S')}</kbd></Button></div></section>
          <section className="settings-section"><div className="setting-row"><strong>关闭后在{backgroundLocation}接收</strong><Switch classNames={{wrapper:'ft-switch-track',thumb:'ft-switch-thumb'}} size="sm" aria-label="关闭窗口后最小化" isDisabled={!ready||!canBackground||switchBusy} isSelected={state.settings.minimizeOnClose} onValueChange={enabled=>void toggleBackground(enabled)}/></div></section>
          <section className="settings-section"><div className="section-title"><h2>信任的设备</h2><span className="subtle">{state.settings.trustedDevices.length}</span></div>{state.settings.trustedDevices.length?state.settings.trustedDevices.map(device=><div className="trusted-row" key={device.id}><span className="device-art"><Laptop size={21}/></span><div><strong>{device.name}</strong><div className="trust-details"><InfoHint label="身份指纹"><code>{fingerprint(device.id)}</code></InfoHint></div></div><Button variant="light" color="danger" onPress={()=>void call('revoke_trust',{id:device.id})}>撤销信任</Button></div>):<div className="no-trust">尚无信任设备</div>}<div className="help-details"><InfoHint label="关于信任">信任后，对方可在程序运行时自动发送文件。设备身份可通过两端指纹核对，与系统蓝牙配对分别管理。</InfoHint></div></section>
        </div></div>}
      </div>
    </main>

    {page==='send'&&<section className="send-dock" aria-label="发送操作"><div className="dock-summary"><strong>{queue.length?`${queue.length} 个项目`:'待发送'}</strong>{queue.length>0&&<span>{bytes(total)}{needsZip?' · ZIP':''}</span>}</div><Button variant="bordered" className="destination-button" aria-label="选择接收设备" isDisabled={!ready||!canTransfer} startContent={<Laptop size={17}/>} endContent={<ChevronDown size={14}/>} onPress={()=>setDevicesOpen(true)}>{target?.name||'选择设备'}</Button><Button color="primary" className="send-button" aria-label={sending?'正在发送':'发送文件'} isDisabled={!canTransfer||!target||!queue.length||sending||action||queueBusy} isLoading={action} onPress={submit}>{sending?'发送中':'发送'}<ArrowUpRight size={19}/><kbd>{shortcut('⌘↵')}</kbd></Button></section>}
    <footer className="app-footer"><div className="local-device"><Laptop size={17}/><span><strong>{localDeviceName}</strong><small><i className={ready?'online':''}/>{localStatus}</small></span></div><button className="background-button" disabled={!canBackground} title={`${backgroundLocation}继续接收`} aria-label={`${backgroundLocation}继续接收`} onClick={()=>void call('background')}><Menu size={17}/></button></footer>
    <div className={`navigation-fade ${page==='send'?'send-fade':''}`}/>
    <nav className="tab-capsule" aria-label="主导航">{([{id:'send',label:'发送与接收',icon:Send},{id:'history',label:'传输记录',icon:History},{id:'settings',label:'设置',icon:SettingsIcon}] as const).map(item=><button key={item.id} aria-current={page===item.id?'page':undefined} title={`${item.label} ${shortcut(`⌘${item.id==='send'?'1':item.id==='history'?'2':'3'}`)}`} className={page===item.id?'selected':''} onClick={()=>navigate(item.id)}><item.icon size={18}/><span>{item.label}</span>{item.id==='history'&&running.length>0&&<b>{running.length}</b>}</button>)}</nav>

    <Modal classNames={{base:'ft-dialog device-dialog',header:'ft-dialog-header',body:'ft-dialog-body',footer:'ft-dialog-footer',backdrop:'ft-backdrop'}} isOpen={devicesOpen} onOpenChange={setDevicesOpen} placement="center"><ModalContent><ModalHeader><span>发送到</span><Button isIconOnly variant="light" aria-label="重新搜索设备" title="重新搜索" isDisabled={searching} onPress={refresh}><RefreshCw size={18} className={searching?'scanning':''}/></Button></ModalHeader><ModalBody><div className="picker-meta"><span>{state.bluetooth.enabled?'蓝牙':'局域网'} · {devices.length} 台设备</span>{searching&&<span role="status">搜索中…</span>}</div>{devices.length?<div className="device-list">{devices.map(device=><button key={device.id} onClick={()=>{setSelected(device.id);setDevicesOpen(false);}} aria-pressed={selected===device.id} className={`device-row ${selected===device.id?'chosen':''}`}><span className="device-art">{device.platform.toLowerCase().includes('mac')?<Laptop size={23}/>:<Monitor size={23}/>}</span><span className="device-info"><strong>{device.name}</strong><span>{device.platform}{state.settings.trustedDevices.some(d=>d.id===device.id)?' · 已信任':''}</span></span><span className="device-check">{selected===device.id?<Check size={13}/>:<ChevronRight size={15}/>}</span></button>)}</div>:<div className="no-devices"><Laptop size={32}/><h3>{searching?'正在搜索设备':'未发现设备'}</h3><p>{state.bluetooth.enabled?'两端均需开启蓝牙模式':'在同一局域网打开 FastTransfer'}</p>{!state.bluetooth.enabled&&<Button variant="bordered" startContent={<Bluetooth size={15}/>} onPress={()=>void changeMode(true)}>切换蓝牙</Button>}</div>}{state.bluetooth.error&&<div className="picker-error"><span>{state.bluetooth.error}</span><Button variant="light" onPress={()=>void call('bluetooth_settings')}>系统设置</Button><Button variant="light" onPress={()=>void changeMode(state.bluetooth.enabled)}>重试</Button></div>}</ModalBody></ModalContent></Modal>

    <Modal classNames={{base:'ft-dialog command-dialog',header:'command-header',body:'command-body',backdrop:'ft-backdrop'}} isOpen={commandsOpen} onOpenChange={setCommandsOpen} hideCloseButton placement="center"><ModalContent><ModalHeader><Search size={19}/><input autoFocus aria-label="搜索命令" placeholder="输入指令…" value={commandQuery} onChange={event=>setCommandQuery(event.target.value)} role="combobox" aria-expanded="true" aria-controls="command-options" aria-activedescendant={filteredCommands[commandIndex]?`cmd-${filteredCommands[commandIndex].id}`:undefined} onKeyDown={event=>{if(event.key==='ArrowDown'){event.preventDefault();setCommandIndex(index=>filteredCommands.length?(index+1)%filteredCommands.length:0);}else if(event.key==='ArrowUp'){event.preventDefault();setCommandIndex(index=>filteredCommands.length?(index-1+filteredCommands.length)%filteredCommands.length:0);}else if(event.key==='Enter'){event.preventDefault();const command=filteredCommands[commandIndex];if(command&&!command.disabled){setCommandsOpen(false);command.run();}}}}/><kbd>esc</kbd></ModalHeader><ModalBody><div id="command-options" role="listbox" aria-label="命令" className="command-options">{filteredCommands.length?filteredCommands.map((command,index)=><button key={command.id} id={`cmd-${command.id}`} role="option" aria-selected={index===commandIndex} disabled={command.disabled} className={index===commandIndex?'current-command':''} onMouseMove={()=>setCommandIndex(index)} onClick={()=>{setCommandsOpen(false);command.run();}}><command.icon size={17}/><span>{command.label}</span>{command.keys&&<kbd>{command.keys}</kbd>}</button>):<div className="command-empty">没有匹配的命令</div>}</div></ModalBody></ModalContent></Modal>

    <Modal classNames={{base:'ft-dialog',header:'ft-dialog-header',body:'ft-dialog-body',footer:'ft-dialog-footer',backdrop:'ft-backdrop'}} isOpen={!!pending} isDismissable={false} hideCloseButton placement="center" backdrop="opaque"><ModalContent>{pending&&<><ModalHeader className="receive-title"><span className="receive-icon"><ArrowDownLeft size={23}/></span><span>{pending.deviceName}<small>发来文件</small></span></ModalHeader><ModalBody><div className="incoming-file"><FileMark name={pending.name} large/><div><strong>{pending.name}</strong><span>{bytes(pending.size)} · {pending.transport==='lan'?'局域网':'蓝牙'}</span></div></div><div className="request-identity"><InfoHint label="核对发送方身份"><code>{fingerprint(pending.deviceId)}</code></InfoHint></div><Checkbox classNames={{wrapper:'ft-checkbox-box',icon:'ft-checkbox-icon',label:'ft-checkbox-label'}} isDisabled={!canConfigure} isSelected={trust} onValueChange={setTrust} size="sm">信任此设备，下次自动接收</Checkbox></ModalBody><ModalFooter><Button variant="bordered" onPress={()=>void call('decide',{id:pending.id,accept:false,trust:false})}>拒绝</Button><Button color="primary" startContent={<Check size={17}/>} onPress={()=>void call('decide',{id:pending.id,accept:true,trust})}>接收文件</Button></ModalFooter></>}</ModalContent></Modal>
    <Modal classNames={{base:'ft-dialog',header:'ft-dialog-header',body:'ft-dialog-body',footer:'ft-dialog-footer',backdrop:'ft-backdrop'}} isOpen={slowConfirm} onOpenChange={setSlowConfirm} placement="center"><ModalContent><ModalHeader><Bluetooth size={22}/>蓝牙发送</ModalHeader><ModalBody><p className="bluetooth-target">{bytes(total)}<ArrowRight size={16}/><strong>{target?.name}</strong></p><p className="modal-note">蓝牙速度较慢，大文件建议使用局域网。</p></ModalBody><ModalFooter><Button variant="bordered" onPress={()=>setSlowConfirm(false)}>取消</Button><Button color="primary" onPress={()=>{if(target)void send(target,true);}}>继续发送</Button></ModalFooter></ModalContent></Modal>
    {drag&&<div className="drag-overlay"><UploadCloud size={44}/><strong>松开即可添加</strong></div>}
    {toast&&<div className={`toast ${toast.error?'toast-error':''}`} role="status">{toast.error?<AlertCircle size={18}/>:<CheckCircle2 size={18}/>}<span>{toast.text}</span>{toast.undo&&state.canUndoQueue&&<button className="toast-undo" onClick={()=>void undoQueue()}>撤销<kbd>{shortcut('⌘Z')}</kbd></button>}<button aria-label="关闭提示" onClick={()=>setToast(null)}><X size={15}/></button></div>}
  </div>;
}

function TransferCard({task,call}:{task:Transfer;call:<T,>(command:string,args?:Record<string,unknown>)=>Promise<T|undefined>}) {
  const percent=task.total?Math.min(100,Math.round(task.bytes/task.total*100)):0;
  const isActive=active(task);
  return <article className={`transfer-row ${isActive?'current-row':''} ${task.phase==='failed'?'task-failed':''}`}><FileMark name={task.name}/><div className="task-content"><div className="task-top"><strong title={task.name}>{task.name}</strong><span className={isActive?'task-live':''}>{phases[task.phase]||task.phase}{isActive&&` · ${percent}%`}</span></div><div className="task-meta"><span>{task.direction==='send'?'发送给':'接收自'} {task.deviceName} <span className="transport-icon" role="img" aria-label={task.transport==='lan'?'局域网':'蓝牙'}>{task.transport==='lan'?<Wifi size={13}/>:<Bluetooth size={13}/>}</span></span><span>{isActive?`${bytes(task.bytes)} / `:''}{bytes(task.total)}</span></div>{isActive&&<NotchedRail value={percent} label={`${task.name}的传输进度`}/>}<time className="task-time" dateTime={new Date(task.startedAt*1000).toISOString()}>{new Date(task.startedAt*1000).toLocaleString('zh-CN',{month:'2-digit',day:'2-digit',hour:'2-digit',minute:'2-digit'})}</time>{task.error&&<div className="task-error"><InfoHint label="错误详情">{task.error}</InfoHint></div>}</div><div className="task-action">{isActive?<Button variant="bordered" onPress={()=>void call('cancel',{id:task.id})}>取消</Button>:task.savedPath?<Button isIconOnly variant="bordered" aria-label="在文件管理器中显示接收文件" onPress={()=>void call('reveal',{taskId:task.id})}><FolderOpen size={18}/></Button>:task.phase==='completed'?<span className="done-disc"><Check size={15}/></span>:<Clock3 size={17}/>}</div></article>;
}
