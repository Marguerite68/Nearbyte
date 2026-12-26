#import "../bridge.m"

// Replace only the hardware query; exercise the application's real mode switch
// and inquiry-completion callback with a delayed system completion.
@interface FTTestManager : FTManager
@property NSArray *pairedDevices;
@end
@implementation FTTestManager
- (BOOL)powered { return YES; }
@end

@interface FTTestDevice : NSObject
@property NSUInteger queries;
@property (weak) id target;
@end
@implementation FTTestDevice
- (IOReturn)performSDPQuery:(id)delegate uuids:(NSArray *)uuids {
    // Filtered query accepted but never completed on the paired Windows peer.
    return kIOReturnSuccess;
}
- (IOReturn)performSDPQuery:(id)delegate {
    self.target=delegate;
    self.queries++;
    return kIOReturnSuccess;
}
@end

@interface FTLivePeer : FTTestDevice
@end
@implementation FTLivePeer
- (NSString *)addressString { return @"00:11:22:33:44:55"; }
- (NSString *)name { return @"Test PC"; }
- (id)getServiceRecordForUUID:(id)uuid { return self; }
- (IOReturn)getRFCOMMChannelID:(BluetoothRFCOMMChannelID *)channel { *channel=4; return 0; }
@end

@interface FTTestInquiry : NSObject
@property (assign) id delegate;
@property NSArray *results;
- (IOReturn)stop;
- (NSArray *)foundDevices;
@end
@implementation FTTestInquiry
- (IOReturn)stop { return kIOReturnSuccess; }
- (NSArray *)foundDevices { return self.results ?: @[]; }
@end

static NSDictionary *snapshot;
static NSUInteger reports;
static void capture(const char *json) {
    NSData *data=[[NSString stringWithUTF8String:json] dataUsingEncoding:NSUTF8StringEncoding];
    snapshot=[NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
    reports++;
}

int main(void) {
    @autoreleasepool {
        callback=capture;
        manager=[FTTestManager new];
        FTTestInquiry *old=[FTTestInquiry new];
        manager.enabled=YES;
        manager.scanning=YES;
        manager.inquiry=(IOBluetoothDeviceInquiry *)old;
        ft_bt_enable(false);
        // A queued completion may arrive after stop, even without aborted=YES.
        [manager deviceInquiryComplete:(IOBluetoothDeviceInquiry *)old error:1 aborted:NO];
        if ([snapshot[@"enabled"] boolValue] || snapshot[@"error"]!=[NSNull null]) {
            fprintf(stderr,"FAIL: LAN switch followed by late Bluetooth completion: %s\n",snapshot.description.UTF8String);
            return 1;
        }
        puts("PASS: LAN mode ignores late Bluetooth error 0x00000001");

        FTTestInquiry *current=[FTTestInquiry new];
        manager.enabled=YES;
        manager.scanning=YES;
        manager.inquiry=(IOBluetoothDeviceInquiry *)current;
        manager.lastError=nil;
        [manager report];
        NSUInteger before=reports;
        [manager deviceInquiryComplete:(IOBluetoothDeviceInquiry *)old error:1 aborted:NO];
        if (!manager.scanning || manager.lastError || reports!=before) {
            fputs("FAIL: old scan completion overwrote the newly enabled Bluetooth scan\n",stderr);
            return 1;
        }
        puts("PASS: a previous scan cannot overwrite a new scan");

        [manager deviceInquiryComplete:(IOBluetoothDeviceInquiry *)current error:1 aborted:NO];
        if (manager.scanning || ![snapshot[@"enabled"] boolValue] ||
            ![snapshot[@"error"] containsString:@"0x00000001"]) {
            fputs("FAIL: genuine active Bluetooth failure was hidden\n",stderr);
            return 1;
        }
        puts("PASS: a genuine active scan failure is still reported");

        manager.discovery=[FTDiscovery new];
        manager.discovery.owner=manager;
        FTLivePeer *live=[FTLivePeer new];
        FTTestDevice *peer=[FTTestDevice new];
        FTTestInquiry *partial=[FTTestInquiry new];
        partial.results=@[peer];
        manager.inquiry=(id)partial;
        manager.scanning=YES;
        manager.lastError=nil;
        [manager deviceInquiryDeviceFound:(id)partial device:(id)live];
        [live.target sdpQueryComplete:(id)live status:0];
        if (![snapshot[@"scanning"] boolValue] || [snapshot[@"devices"] count]!=1) return 1;
        puts("PASS: verified peer visible before inquiry completes");
        [manager deviceInquiryComplete:(id)partial error:1 aborted:NO];
        [peer.target sdpQueryComplete:(id)peer status:1];
        if (peer.queries!=1 || manager.lastError || manager.scanning) {
            fputs("FAIL: no full service discovery for partial scan results\n",stderr);
            return 1;
        }
        before=reports;
        [manager deviceInquiryComplete:(id)partial error:1 aborted:NO];
        if (reports!=before || peer.queries!=1) return 1;
        puts("PASS: partial results queried once despite duplicate completion");

        manager.discovery=[FTDiscovery new];
        manager.discovery.owner=manager;
        FTTestInquiry *empty=[FTTestInquiry new];
        ((FTTestManager *)manager).pairedDevices=@[peer];
        manager.inquiry=(id)empty;
        manager.scanning=YES;
        [manager deviceInquiryComplete:(id)empty error:1 aborted:NO];
        [peer.target sdpQueryComplete:(id)peer status:1];
        if (peer.queries!=2 || manager.lastError || manager.scanning) return 1;
        puts("PASS: paired devices remain searchable after interrupted inquiry");

        ft_bt_enable(false);
        if (manager.inquiry || manager.lastError || manager.scanning ||
            [snapshot[@"enabled"] boolValue] || snapshot[@"error"]!=[NSNull null]) {
            fputs("FAIL: LAN switch retained Bluetooth state\n",stderr);
            return 1;
        }
        puts("PASS: LAN switch clears the scanner and Bluetooth error state");
    }
    return 0;
}
