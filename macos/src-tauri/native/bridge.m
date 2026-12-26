#import <AppKit/AppKit.h>
#import <IOBluetooth/IOBluetooth.h>
#import <sys/socket.h>
#import <fcntl.h>
#import <unistd.h>

typedef void (*FTEventCallback)(const char *);
static FTEventCallback callback;
static const unsigned char serviceBytes[16] = {0x7d,0x2e,0x4f,0x10,0x6b,0x91,0x4e,0xc8,0xa7,0x39,0xc4,0x92,0x18,0x54,0x23,0x01};
static IOBluetoothSDPUUID *serviceUUID(void) { return [IOBluetoothSDPUUID uuidWithBytes:serviceBytes length:16]; }
static void emit(NSDictionary *event) {
    if (!callback) return;
    NSData *data = [NSJSONSerialization dataWithJSONObject:event options:0 error:nil];
    NSString *json = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
    callback(json.UTF8String);
}
static NSString *errorText(IOReturn status) { return [NSString stringWithFormat:@"蓝牙系统错误 0x%08x；请检查蓝牙权限、配对和对方程序。", status]; }
@class FTManager;
@interface FTTunnel : NSObject <IOBluetoothRFCOMMChannelDelegate>
@property IOBluetoothRFCOMMChannel *channel;
@property int fd;
@property dispatch_source_t reader;
@property dispatch_source_t writer;
@property BOOL readPaused;
@property BOOL writePaused;
@property BOOL closed;
@property NSData *outgoing;
@property NSMutableData *incoming;
@property (weak) FTManager *manager;
- (int)start;
- (void)close;
@end

@interface FTDiscovery : NSObject
@property (weak) FTManager *owner;
@property NSMutableSet *pending;
@property NSMutableSet *queried;
- (BOOL)query:(IOBluetoothDevice *)device;
@end

@interface FTManager : NSObject <IOBluetoothDeviceInquiryDelegate,IOBluetoothDevicePairDelegate>
@property BOOL enabled;
@property BOOL scanning;
@property FTDiscovery *discovery;
@property NSString *lastError;
@property IOBluetoothSDPServiceRecord *service;
@property IOBluetoothUserNotification *notification;
@property IOBluetoothDeviceInquiry *inquiry;
@property NSMutableSet<FTTunnel *> *tunnels;
@property NSMutableDictionary<NSString *,NSDictionary *> *devices;
@property NSMutableDictionary<NSString *,NSString *> *connections;
@property NSMutableDictionary<NSString *,IOBluetoothDevicePair *> *pairs;
- (void)report;
@end
static FTManager *manager;

@implementation FTTunnel
- (int)start {
    int fds[2];
    if (socketpair(AF_UNIX,SOCK_STREAM,0,fds)!=0) return -1;
    self.fd=fds[0];
    int noSig=1; setsockopt(self.fd,SOL_SOCKET,SO_NOSIGPIPE,&noSig,sizeof(noSig));
    fcntl(self.fd,F_SETFL,O_NONBLOCK);
    self.incoming=[NSMutableData data];
    [self.channel setDelegate:self];
    __weak FTTunnel *weakSelf=self;
    self.reader=dispatch_source_create(DISPATCH_SOURCE_TYPE_READ,self.fd,0,dispatch_get_main_queue());
    dispatch_source_set_event_handler(self.reader,^{
        FTTunnel *strong=weakSelf;
        if (!strong || strong.closed) return;
        NSUInteger mtu=MIN(MAX([strong.channel getMTU],1),65535);
        NSMutableData *data=[NSMutableData dataWithLength:mtu];
        ssize_t n=read(strong.fd,data.mutableBytes,mtu);
        if (n==0) { [strong close]; return; }
        if (n<0) { if (errno!=EAGAIN && errno!=EINTR) [strong close]; return; }
        data.length=n; strong.outgoing=data;
        dispatch_suspend(strong.reader);strong.readPaused=YES;
        IOReturn status=[strong.channel writeAsync:data.mutableBytes length:(UInt16)n refcon:NULL];
        if (status!=kIOReturnSuccess) [strong close];
    });
    self.writer=dispatch_source_create(DISPATCH_SOURCE_TYPE_WRITE,self.fd,0,dispatch_get_main_queue());
    dispatch_source_set_event_handler(self.writer,^{
        FTTunnel *strong=weakSelf;
        if (!strong || strong.closed) return;
        if (strong.incoming.length) {
            ssize_t n=send(strong.fd,strong.incoming.bytes,strong.incoming.length,0);
            if (n>0) [strong.incoming replaceBytesInRange:NSMakeRange(0,n) withBytes:NULL length:0];
            else if (n<0 && errno!=EAGAIN && errno!=EINTR) { [strong close];return; }
        }
        if (!strong.incoming.length) {dispatch_suspend(strong.writer);strong.writePaused=YES;}
    });
    dispatch_resume(self.reader);
    self.writePaused=YES; // Writer remains initially suspended until inbound data.
    return fds[1];
}
- (void)rfcommChannelData:(IOBluetoothRFCOMMChannel *)channel data:(void *)data length:(size_t)length {
    if (self.closed) return;
    if (self.incoming.length+length>512*1024) { [self close]; return; }
    [self.incoming appendBytes:data length:length];
    if (self.writePaused) {self.writePaused=NO;dispatch_resume(self.writer);}
}
- (void)rfcommChannelWriteComplete:(IOBluetoothRFCOMMChannel *)channel refcon:(void *)refcon status:(IOReturn)status {
    self.outgoing=nil;
    if (self.closed) return;
    if (status!=kIOReturnSuccess) { [self close];return; }
    if (self.readPaused) {self.readPaused=NO;dispatch_resume(self.reader);}
}
- (void)rfcommChannelClosed:(IOBluetoothRFCOMMChannel *)channel { [self close]; }
- (void)close {
    if (self.closed) return;
    self.closed=YES;
    [self.channel setDelegate:nil];[self.channel closeChannel];
    if (self.reader) {if (self.readPaused) dispatch_resume(self.reader);dispatch_source_cancel(self.reader);}
    if (self.writer) {if (self.writePaused) dispatch_resume(self.writer);dispatch_source_cancel(self.writer);}
    shutdown(self.fd,SHUT_RDWR);close(self.fd);
    [self.manager.tunnels removeObject:self];
}
@end

@implementation FTDiscovery
- (instancetype)init {
    if ((self=[super init])) {
        _pending=[NSMutableSet set];
        _queried=[NSMutableSet set];
    }
    return self;
}
- (BOOL)query:(IOBluetoothDevice *)device {
    if ([self.queried containsObject:device]) return YES;
    [self.pending addObject:device];
    if ([device performSDPQuery:self]!=kIOReturnSuccess) {
        [self.pending removeObject:device];
        return NO;
    }
    [self.queried addObject:device];
    return YES;
}
- (void)sdpQueryComplete:(IOBluetoothDevice *)device status:(IOReturn)status {
    FTManager *owner=self.owner;
    if (owner.discovery!=self || !owner.enabled || ![self.pending containsObject:device]) return;
    [self.pending removeObject:device];
    // Retry failures caused by radio contention once the inquiry is over.
    if (status!=kIOReturnSuccess && owner.inquiry) [self.queried removeObject:device];
    if (status==kIOReturnSuccess) {
        IOBluetoothSDPServiceRecord *record=[device getServiceRecordForUUID:serviceUUID()];
        BluetoothRFCOMMChannelID channel=0;
        if (record && [record getRFCOMMChannelID:&channel]==kIOReturnSuccess && channel>0 && channel<=30) {
            NSString *address=device.addressString;
            owner.devices[address]=@{@"id":[@"bt:" stringByAppendingString:address],@"name":device.name?:address,@"platform":@"电脑",@"transport":@"bluetooth",@"addresses":@[address],@"port":@(channel)};
        }
    }
    if (!owner.inquiry && !self.pending.count) owner.scanning=NO;
    [owner report];
}
@end

@implementation FTManager
- (instancetype)init {
    if ((self=[super init])) {
        self.tunnels=[NSMutableSet set];self.devices=[NSMutableDictionary dictionary];
        self.connections=[NSMutableDictionary dictionary];self.pairs=[NSMutableDictionary dictionary];
    } return self;
}
- (BOOL)powered { return [IOBluetoothHostController defaultController].powerState==kBluetoothHCIPowerStateON; }
- (void)report {
    emit(@{@"event":@"status",@"localName":[IOBluetoothHostController defaultController].nameAsString?:[NSNull null],@"enabled":@(self.enabled),@"powered":@([self powered]),@"scanning":@(self.scanning),@"error":self.lastError?:[NSNull null],@"devices":self.devices.allValues});
}
- (void)channelOpened:(IOBluetoothUserNotification *)notification channel:(IOBluetoothRFCOMMChannel *)channel {
    if (!self.enabled || self.tunnels.count>=4) { [channel closeChannel];return; }
    FTTunnel *tunnel=[FTTunnel new];tunnel.channel=channel;tunnel.manager=self;
    int fd=[tunnel start];
    if (fd<0) {[channel closeChannel];return;}
    [self.tunnels addObject:tunnel];
    emit(@{@"event":@"incoming",@"fd":@(fd)});
}
- (void)deviceInquiryDeviceFound:(IOBluetoothDeviceInquiry *)sender device:(IOBluetoothDevice *)device {
    if (self.enabled && sender==self.inquiry) [self.discovery query:device];
}
- (NSArray *)pairedDevices { return [IOBluetoothDevice pairedDevices] ?: @[]; }
- (void)deviceInquiryComplete:(IOBluetoothDeviceInquiry *)sender error:(IOReturn)error aborted:(BOOL)aborted {
    // stop can still deliver a queued completion after switching modes. An
    // earlier inquiry can also complete after a new Bluetooth scan starts.
    if (!self.enabled || !self.scanning || sender!=self.inquiry) return;
    self.inquiry=nil;
    sender.delegate=nil;
    if (!aborted) {
        // A stopped inquiry can return 1 even after delivering usable results.
        NSMutableSet *found=[NSMutableSet setWithArray:sender.foundDevices?:@[]];
        [found addObjectsFromArray:[self pairedDevices]];
        BOOL querying=NO;
        // UUID-filtered inquiries can start without ever calling back on macOS.
        // Browse services and match the FastTransfer UUID in sdpQueryComplete.
        for (IOBluetoothDevice *device in found) {
            if ([self.discovery query:device]) querying=YES;
        }
        if (error!=kIOReturnSuccess && !(error==1 && querying)) {
            self.lastError=[NSString stringWithFormat:@"蓝牙扫描中断（0x%08x），请在系统蓝牙设置中配对后重试。",error];
        }
    }
    self.scanning=self.discovery.pending.count>0;
    if (self.scanning) {
        FTDiscovery *scan=self.discovery;
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 8*NSEC_PER_SEC),dispatch_get_main_queue(),^{
            if (self.discovery!=scan || !self.scanning) return;
            self.scanning=NO;
            [self report];
        });
    }
    [self report];
}
- (void)sdpQueryComplete:(IOBluetoothDevice *)device status:(IOReturn)status {
    if (!self.enabled) return;
    NSString *address=device.addressString;
    NSString *request=self.connections[address];
    if (!request) return;
    IOBluetoothSDPServiceRecord *record=[device getServiceRecordForUUID:serviceUUID()];
    BluetoothRFCOMMChannelID channelID=0;
    if (status!=kIOReturnSuccess || !record || [record getRFCOMMChannelID:&channelID]!=kIOReturnSuccess) {
        if (request) {emit(@{@"event":@"connectError",@"request":request,@"error":@"设备未提供 FastTransfer 蓝牙服务，请开启对方的蓝牙模式并完成配对。"});[self.connections removeObjectForKey:address];}
        return;
    }
    if (request) {
        if (!device.isPaired) {
            IOBluetoothDevicePair *pair=[IOBluetoothDevicePair pairWithDevice:device];pair.delegate=self;self.pairs[address]=pair;
            IOReturn result=[pair start];
            if (result!=kIOReturnSuccess) [self connectFailed:address error:errorText(result)];
        } else [self openDevice:device channelID:channelID];
    }
}
- (void)connectFailed:(NSString *)address error:(NSString *)error {
    NSString *request=self.connections[address];
    if (request) emit(@{@"event":@"connectError",@"request":request,@"error":error});
    [self.connections removeObjectForKey:address];[self.pairs removeObjectForKey:address];
}
- (void)openDevice:(IOBluetoothDevice *)device channelID:(BluetoothRFCOMMChannelID)channelID {
    IOBluetoothRFCOMMChannel *channel=nil;
    IOReturn status=[device openRFCOMMChannelAsync:&channel withChannelID:channelID delegate:self];
    if (status!=kIOReturnSuccess) [self connectFailed:device.addressString error:errorText(status)];
}
- (void)rfcommChannelOpenComplete:(IOBluetoothRFCOMMChannel *)channel status:(IOReturn)status {
    NSString *address=[channel getDevice].addressString;
    NSString *request=self.connections[address];
    if (!self.enabled || !request) { [channel closeChannel];return; }
    if (status!=kIOReturnSuccess) {[self connectFailed:address error:errorText(status)];return;}
    FTTunnel *tunnel=[FTTunnel new];tunnel.channel=channel;tunnel.manager=self;
    int fd=[tunnel start];
    if (fd<0) { [channel closeChannel];[self connectFailed:address error:@"无法创建蓝牙数据通道"];return; }
    [self.tunnels addObject:tunnel];
    emit(@{@"event":@"connected",@"request":request,@"fd":@(fd)});
    [self.connections removeObjectForKey:address];
}
- (void)devicePairingFinished:(id)sender error:(IOReturn)error {
    IOBluetoothDevice *device=[sender device];
    if (!self.enabled || self.pairs[device.addressString]!=sender) return;
    [self.pairs removeObjectForKey:device.addressString];
    if (error!=kIOReturnSuccess) {[self connectFailed:device.addressString error:errorText(error)];return;}
    IOReturn status=[device performSDPQuery:self];
    if (status!=kIOReturnSuccess) [self connectFailed:device.addressString error:errorText(status)];
}
- (void)devicePairingUserConfirmationRequest:(id)sender numericValue:(BluetoothNumericValue)value {
    NSAlert *alert=[NSAlert new];alert.messageText=@"确认蓝牙配对";
    alert.informativeText=[NSString stringWithFormat:@"请核对两台设备上显示的配对码是否一致：%06u",value];
    [alert addButtonWithTitle:@"配对码一致"];[alert addButtonWithTitle:@"取消"];
    [sender replyUserConfirmation:([alert runModal]==NSAlertFirstButtonReturn)];
}
- (void)devicePairingPINCodeRequest:(id)sender {
    NSAlert *alert=[NSAlert new];alert.messageText=@"输入蓝牙配对 PIN";alert.informativeText=@"输入对方设备显示的 PIN 码。";
    NSTextField *field=[[NSTextField alloc] initWithFrame:NSMakeRect(0,0,240,24)];alert.accessoryView=field;
    [alert addButtonWithTitle:@"配对"];[alert addButtonWithTitle:@"取消"];
    if ([alert runModal]!=NSAlertFirstButtonReturn) {[(IOBluetoothDevicePair *)sender stop];return;}
    NSData *data=[field.stringValue dataUsingEncoding:NSUTF8StringEncoding];
    if (data.length<1 || data.length>16) {[(IOBluetoothDevicePair *)sender stop];return;}
    BluetoothPINCode pin={0};memcpy(&pin,data.bytes,data.length);[sender replyPINCode:(int)data.length PINCode:&pin];
}
@end

void ft_init(FTEventCallback cb) { callback=cb;manager=[FTManager new]; }
// IOBluetooth's first controller lookup waits for CoreBluetooth callbacks.
// Warm it off the UI thread while the application's main run loop is available.
void ft_bt_prepare(void) {
    @autoreleasepool { [IOBluetoothHostController defaultController]; }
}
void ft_bt_enable(bool enabled) {
    manager.lastError=nil;
    if (!enabled) {
        manager.enabled=NO;manager.scanning=NO;manager.discovery=nil;
        IOBluetoothDeviceInquiry *inquiry=manager.inquiry;
        manager.inquiry=nil;inquiry.delegate=nil;[inquiry stop];
        [manager.notification unregister];manager.notification=nil;
        [manager.service removeServiceRecord];manager.service=nil;
        for (FTTunnel *tunnel in manager.tunnels.allObjects) [tunnel close];
        NSDictionary *pending=manager.connections.copy;
        [manager.connections removeAllObjects];
        for (NSString *request in pending.allValues) emit(@{@"event":@"connectError",@"request":request,@"error":@"已切换至局域网模式，蓝牙连接已取消。"});
        for (IOBluetoothDevicePair *pair in manager.pairs.allValues) {pair.delegate=nil;[pair stop];}
        [manager.pairs removeAllObjects];
        manager.lastError=nil;
        [manager.devices removeAllObjects];[manager report];return;
    }
    if (![manager powered]) {manager.enabled=NO;manager.lastError=@"系统蓝牙已关闭。请在系统设置中开启蓝牙后重试。";[manager report];return;}
    if (!manager.service) {
        NSDictionary *dict=@{
            @"0001 - ServiceClassIDList":@[serviceUUID()],
            @"0004 - ProtocolDescriptorList":@[@[[IOBluetoothSDPUUID uuid16:0x0100]],@[[IOBluetoothSDPUUID uuid16:0x0003],@{ @"DataElementType":@1,@"DataElementSize":@1,@"DataElementValue":@1 }]],
            @"0005 - BrowseGroupList":@[[IOBluetoothSDPUUID uuid16:0x1002]],
            @"0100 - ServiceName":@"FastTransfer",@"LocalAttributes":@{@"Persistent":@NO}
        };
        manager.service=[IOBluetoothSDPServiceRecord publishedServiceRecordWithDictionary:dict];
        BluetoothRFCOMMChannelID channelID=0;
        if (!manager.service || [manager.service getRFCOMMChannelID:&channelID]!=kIOReturnSuccess) {
            manager.lastError=@"无法发布蓝牙服务，请检查系统蓝牙权限。";[manager report];return;
        }
        manager.notification=[IOBluetoothRFCOMMChannel registerForChannelOpenNotifications:manager selector:@selector(channelOpened:channel:) withChannelID:channelID direction:kIOBluetoothUserNotificationChannelDirectionIncoming];
        if (!manager.notification) {[manager.service removeServiceRecord];manager.service=nil;manager.lastError=@"无法监听蓝牙连接。";[manager report];return;}
    }
    manager.enabled=YES;[manager report];
}
void ft_bt_scan(void) {
    if (!manager.enabled || manager.scanning) return;
    manager.lastError=nil;[manager.devices removeAllObjects];
    manager.discovery=[FTDiscovery new];
    manager.discovery.owner=manager;
    manager.inquiry=[IOBluetoothDeviceInquiry inquiryWithDelegate:manager];
    manager.inquiry.inquiryLength=8;manager.inquiry.updateNewDeviceNames=NO;
    IOBluetoothDeviceInquiry *inquiry=manager.inquiry;
    manager.scanning=YES;
    for (IOBluetoothDevice *device in [manager pairedDevices]) {
        if (device.deviceClassMajor==1) [manager.discovery query:device];
    }
    IOReturn result=inquiry ? [inquiry start] : kIOReturnNoResources;
    if (result!=kIOReturnSuccess) {
        [manager deviceInquiryComplete:inquiry error:result aborted:NO];
        return;
    }
    // Some controllers keep scanning past inquiryLength. Bound the inquiry phase.
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 12*NSEC_PER_SEC),dispatch_get_main_queue(),^{
        if (manager.inquiry!=inquiry || !manager.scanning) return;
        inquiry.delegate=nil;
        IOReturn stopped=[inquiry stop];
        [manager deviceInquiryComplete:inquiry error:stopped aborted:NO];
    });
    [manager report];
}
void ft_bt_connect(const char *address,const char *request) {
    NSString *addr=[NSString stringWithUTF8String:address];
    if (!manager.enabled) {emit(@{@"event":@"connectError",@"request":[NSString stringWithUTF8String:request],@"error":@"请先开启蓝牙模式"});return;}
    manager.connections[addr]=[NSString stringWithUTF8String:request];
    IOBluetoothDevice *device=[IOBluetoothDevice deviceWithAddressString:addr];
    IOReturn status=[device performSDPQuery:manager];
    if (status!=kIOReturnSuccess) [manager connectFailed:addr error:errorText(status)];
}
void ft_bt_cancel_connect(const char *request) {
    NSString *req=[NSString stringWithUTF8String:request];
    for (NSString *address in manager.connections.allKeys) {
        if ([manager.connections[address] isEqual:req]) {[manager.pairs[address] stop];[manager.pairs removeObjectForKey:address];[manager.connections removeObjectForKey:address];}
    }
}
char *ft_clipboard(const char *tempdir) {
    @autoreleasepool {
        NSPasteboard *pasteboard=NSPasteboard.generalPasteboard;
        NSArray<NSURL *> *urls=[pasteboard readObjectsForClasses:@[NSURL.class] options:@{NSPasteboardURLReadingFileURLsOnlyKey:@YES}];
        NSMutableArray *paths=[NSMutableArray array];BOOL temporary=NO;
        for (NSURL *url in urls) if (url.isFileURL) [paths addObject:url.path];
        if (!paths.count) {
            NSImage *image=[[NSImage alloc] initWithPasteboard:pasteboard];
            if (image) {
                NSBitmapImageRep *bitmap=[NSBitmapImageRep imageRepWithData:image.TIFFRepresentation];
                NSData *png=[bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
                NSString *dir=[NSString stringWithUTF8String:tempdir];
                NSString *path=[dir stringByAppendingPathComponent:[NSString stringWithFormat:@"剪贴板图片-%@.png",NSUUID.UUID.UUIDString]];
                if (png && [png writeToFile:path atomically:YES]) {[paths addObject:path];temporary=YES;}
            }
        }
        NSDictionary *result=@{@"paths":paths,@"temporary":@(temporary)};
        NSData *data=[NSJSONSerialization dataWithJSONObject:result options:0 error:nil];
        return strdup([[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding].UTF8String);
    }
}
void ft_free(char *value) {free(value);}
void ft_reveal(const char *path) {
    NSURL *url=[NSURL fileURLWithPath:[NSString stringWithUTF8String:path]];
    BOOL directory=NO;
    if ([[NSFileManager defaultManager] fileExistsAtPath:url.path isDirectory:&directory] && !directory) [NSWorkspace.sharedWorkspace activateFileViewerSelectingURLs:@[url]];
    else [NSWorkspace.sharedWorkspace openURL:url];
}
void ft_bluetooth_settings(void) { [NSWorkspace.sharedWorkspace openURL:[NSURL URLWithString:@"x-apple.systempreferences:com.apple.Bluetooth"]]; }

char *ft_bt_local_name(void) {
    @autoreleasepool {
        NSString *name=[IOBluetoothHostController defaultController].nameAsString;
        return name.length ? strdup(name.UTF8String) : NULL;
    }
}
