#import <UIKit/UIKit.h>
#include "atomdb.h"

// Exercise the same public C API that external developers receive. No source
// implementation is linked directly: the driver is linked to the packaged SDK.
extern int atomdb_sdk_smoke_main(int argc, char **argv);
extern int atomdb_adaptive_smoke_main(int argc, char **argv);
@interface AtomSmokeDelegate : UIResponder <UIApplicationDelegate>
@property(nonatomic, strong) UIWindow *window;
@end
@implementation AtomSmokeDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)options {
    (void)app; (void)options;
    self.window = [[UIWindow alloc] initWithFrame:UIScreen.mainScreen.bounds];
    self.window.rootViewController = [UIViewController new];
    [self.window makeKeyAndVisible];
    // Avoid blocking the app startup watchdog during the fixture KDF work.
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        @autoreleasepool {
            NSString *dir = [NSTemporaryDirectory() stringByAppendingPathComponent:NSUUID.UUID.UUIDString];
            NSError *error = nil;
            if (![[NSFileManager defaultManager] createDirectoryAtPath:dir withIntermediateDirectories:YES attributes:nil error:&error]) {
                NSLog(@"Fixture directory error: %@", error); abort();
            }
            NSString *raw = [dir stringByAppendingPathComponent:@"raw.atomdb"];
            NSString *rel = [dir stringByAppendingPathComponent:@"rel.atomdb"];
            char *args[] = {(char *)"atomdb-smoke", (char *)raw.fileSystemRepresentation, (char *)rel.fileSystemRepresentation, NULL};
            if (atomdb_pq_owner_capability()!=3 || atomdb_pq_compression_capability()!=1 || atomdb_sdk_smoke_main(3, args) != 0) abort();
            NSString *compressed = [dir stringByAppendingPathComponent:@"compressed.atomdb"];
            char *adaptiveArgs[] = {(char *)"atomdb-adaptive-smoke", (char *)compressed.fileSystemRepresentation, NULL};
            if (atomdb_adaptive_smoke_main(2, adaptiveArgs) != 0) abort();
            NSString *marker = [NSHomeDirectory() stringByAppendingPathComponent:@"Library/Caches/atomdb-smoke.txt"];
            if (![@"C ABI smoke passed\nPQ-only owner C ABI smoke passed\nAdaptive PQ C ABI exact row and anchored reopen passed\n" writeToFile:marker atomically:YES encoding:NSUTF8StringEncoding error:&error]) {
                NSLog(@"Smoke marker error: %@", error); abort();
            }
            [[NSFileManager defaultManager] removeItemAtPath:dir error:nil];
        }
    });
    return YES;
}
@end
int main(int argc, char *argv[]) {
    @autoreleasepool { return UIApplicationMain(argc, argv, nil, NSStringFromClass(AtomSmokeDelegate.class)); }
}
