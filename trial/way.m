// Prints what the window server says of a window on its way to the Dock and back, each time that it says
// something else. It never merges.
#import <Cocoa/Cocoa.h>

static double now(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1e6; }

static NSDictionary *one(CGWindowListOption option, uint32_t number) {
    NSArray *all = CFBridgingRelease(CGWindowListCopyWindowInfo(option | kCGWindowListExcludeDesktopElements, kCGNullWindowID));
    for (NSDictionary *window in all)
        if ([window[(id)kCGWindowNumber] unsignedIntValue] == number) return window;
    return nil;
}

static NSString *shown(NSDictionary *window) {
    if (!window) return @"not there";
    CGRect at = CGRectNull;
    CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)window[(id)kCGWindowBounds], &at);
    return [NSString stringWithFormat:@"%.0f,%.0f %.0fx%.0f level %@ alpha %@ on screen %@", at.origin.x, at.origin.y, at.size.width, at.size.height,
        window[(id)kCGWindowLayer], window[(id)kCGWindowAlpha], window[(id)kCGWindowIsOnscreen] ?: @"-"];
}

int main(int count, const char **arguments) {
    @autoreleasepool {
        int rounds = count > 1 ? atoi(arguments[1]) : 3;
        NSApplication *app = NSApplication.sharedApplication;
        [app setActivationPolicy:NSApplicationActivationPolicyRegular];
        [app finishLaunching];
        [app activate];
        NSWindowStyleMask style = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable;
        NSMutableArray<NSWindow *> *windows = [NSMutableArray array];
        for (int nth = 0; nth < 2; nth++) {
            NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(100 + nth * 60, 300 - nth * 60, 500, 400) styleMask:style backing:NSBackingStoreBuffered defer:NO];
            window.releasedWhenClosed = NO;
            window.title = @"window";
            [window makeKeyAndOrderFront:nil];
            [windows addObject:window];
        }
        uint32_t number = (uint32_t)windows[0].windowNumber;
        __block int left = rounds * 2;
        NSThread *look = [[NSThread alloc] initWithBlock:^{
            NSString *before = @"";
            double from = now();
            unsigned long looks = 0;
            while (left > 0) @autoreleasepool {
                NSString *says = [NSString stringWithFormat:@"all: %@ | on screen: %@", shown(one(kCGWindowListOptionAll, number)), shown(one(kCGWindowListOptionOnScreenOnly, number))];
                looks += 1;
                if (![says isEqualToString:before]) printf("  %8.1f  %s\n", now() - from, says.UTF8String);
                before = says;
                fflush(stdout);
                usleep(500);
            }
            printf("  %lu looks in %.0f ms\n", looks, now() - from);
            exit(0);
        }];
        [look start];
        [NSTimer scheduledTimerWithTimeInterval:2.5 repeats:YES block:^(NSTimer *timer) {
            (void)timer;
            BOOL isAway = windows[0].miniaturized;
            double start = now();
            printf("  %s\n", isAway ? "it comes back" : "it goes to the Dock");
            if (isAway) [windows[0] deminiaturize:nil]; else [windows[0] miniaturize:nil];
            printf("  the call took %.0f ms\n", now() - start);
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{ left -= 1; });
        }];
        [app run];
    }
    return 0;
}
