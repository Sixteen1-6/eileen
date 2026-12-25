// TRIAL, never merged: prints what the system says of the app in front, of the space that shows and
// of the display, each time that one of them changes. It is an app without an icon, as the HUD is.
#import <AppKit/AppKit.h>
#import <IOKit/pwr_mgt/IOPMLib.h>
#include <dlfcn.h>
#include <libproc.h>
#include <stdio.h>
#include <stdlib.h>

static NSWindow *probe(NSUInteger behavior, BOOL shown) {
    NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 1, 1) styleMask:0 backing:NSBackingStoreBuffered defer:NO];
    window.releasedWhenClosed = NO;
    window.alphaValue = shown ? 0.01 : 0;
    window.level = NSStatusWindowLevel;
    window.ignoresMouseEvents = YES;
    window.collectionBehavior = behavior;
    if (shown) [window orderFrontRegardless];
    return window;
}

// The kind of the space that shows, from functions that no header lists: 0 is the user's own and 4
// one of an app in full-screen mode.
static int kind_of_space(void) {
    static int (*connection)(void);
    static uint64_t (*active)(int);
    static int (*kind)(int, uint64_t);
    if (!connection) {
        connection = dlsym(RTLD_DEFAULT, "CGSMainConnectionID");
        active = dlsym(RTLD_DEFAULT, "CGSGetActiveSpace");
        kind = dlsym(RTLD_DEFAULT, "CGSSpaceGetType");
    }
    if (!connection || !active || !kind) return -1;
    return kind(connection(), active(connection()));
}

// Every ordinary window on the screen that is wide, the front one first, and which of these windows
// of this program are among them.
static NSString *lists(NSArray<NSWindow *> *probes) {
    NSArray *list = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, 0));
    NSMutableArray *wide = [NSMutableArray array];
    NSMutableSet *numbers = [NSMutableSet set];
    for (NSDictionary *window in list) {
        [numbers addObject:window[(__bridge id)kCGWindowNumber]];
        if ([window[(__bridge id)kCGWindowLayer] intValue] != 0) continue;
        CGRect is = CGRectNull;
        CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)window[(__bridge id)kCGWindowBounds], &is);
        if (is.size.width < 600) continue;
        [wide addObject:[NSString stringWithFormat:@"%@ %g,%g,%g,%g", window[(__bridge id)kCGWindowOwnerName], is.origin.x, is.origin.y, is.size.width, is.size.height]];
    }
    NSMutableString *listed = [NSMutableString string];
    for (NSWindow *window in probes) [listed appendFormat:@"%d", [numbers containsObject:@(window.windowNumber)]];
    return [NSString stringWithFormat:@"listed %@, wide [%@]", listed, [wide componentsJoinedByString:@"; "]];
}

// Every process that keeps the display awake, and for whom.
static NSString *awake(void) {
    CFDictionaryRef by_process = NULL;
    IOPMCopyAssertionsByProcess(&by_process);
    NSDictionary *all = CFBridgingRelease(by_process);
    NSMutableArray *who = [NSMutableArray array];
    for (NSNumber *pid in all) {
        char name[256] = "";
        proc_name(pid.intValue, name, sizeof name);
        for (NSDictionary *asks in all[pid]) {
            NSString *kind = asks[@"AssertType"];
            if (![kind containsString:@"Display"] || [kind isEqual:@"InternalPreventDisplaySleep"]) continue;
            if ([asks[@"AssertName"] isEqual:@"Anka sleeplessness"]) continue;
            [who addObject:[NSString stringWithFormat:@"%s %@ '%@' for %@", name, kind, asks[@"AssertName"], asks[@"AssertionOnBehalfOfPID"] ?: @"itself"]];
        }
    }
    return [[who sortedArrayUsingSelector:@selector(compare:)] componentsJoinedByString:@" + "];
}

int main(int count, const char **args) {
    @autoreleasepool {
        if (count < 2) return 1;
        setbuf(stdout, NULL);
        NSApplication *app = NSApplication.sharedApplication;
        [app setActivationPolicy:NSApplicationActivationPolicyAccessory];
        [app finishLaunching];
        const NSUInteger all = NSWindowCollectionBehaviorCanJoinAllSpaces;
        NSArray<NSWindow *> *probes = @[
            probe(all, NO), probe(all, YES),
            probe(all | NSWindowCollectionBehaviorFullScreenNone, NO), probe(all | NSWindowCollectionBehaviorFullScreenNone, YES),
            probe(all | NSWindowCollectionBehaviorFullScreenAuxiliary, NO), probe(all | NSWindowCollectionBehaviorFullScreenAuxiliary, YES),
        ];
        __block NSMutableString *news = [NSMutableString string];
        NSNotificationCenter *centre = NSWorkspace.sharedWorkspace.notificationCenter;
        [centre addObserverForName:nil object:nil queue:nil usingBlock:^(NSNotification *note) {
            NSString *name = [note.name stringByReplacingOccurrencesOfString:@"NSWorkspace" withString:@""];
            NSRunningApplication *of = note.userInfo[NSWorkspaceApplicationKey];
            [news appendFormat:@" %@(%@)", [name stringByReplacingOccurrencesOfString:@"Notification" withString:@""], of.localizedName ?: @""];
        }];
        NSDate *start = NSDate.date;
        NSDate *end = [NSDate dateWithTimeIntervalSinceNow:atof(args[1])];
        NSString *before = @"";
        while (end.timeIntervalSinceNow > 0) {
            @autoreleasepool {
                NSEvent *event = [app nextEventMatchingMask:NSEventMaskAny untilDate:[NSDate dateWithTimeIntervalSinceNow:0.03] inMode:NSDefaultRunLoopMode dequeue:YES];
                if (event) [app sendEvent:event];
                NSRunningApplication *front = NSWorkspace.sharedWorkspace.frontmostApplication;
                NSMutableString *on = [NSMutableString string], *seen = [NSMutableString string];
                for (NSWindow *window in probes) {
                    [on appendFormat:@"%d", window.isOnActiveSpace];
                    [seen appendFormat:@"%d", (window.occlusionState & NSWindowOcclusionStateVisible) != 0];
                }
                NSRect free = NSScreen.screens.firstObject.visibleFrame;
                NSString *now = [NSString stringWithFormat:@"front %@, options %lu, probes %@, seen %@, %@, space %d, awake %@, free %g,%g,%g,%g",
                    front.localizedName, (unsigned long)app.currentSystemPresentationOptions, on, seen, lists(probes), kind_of_space(), awake(),
                    free.origin.x, free.origin.y, free.size.width, free.size.height];
                if (news.length || ![now isEqual:before]) {
                    printf("WATCH %.2f %s;%s\n", -start.timeIntervalSinceNow, now.UTF8String, news.UTF8String);
                    before = now;
                    [news setString:@""];
                }
            }
        }
        NSDate *before_looks = NSDate.date;
        for (int look = 0; look < 20; look++) {
            @autoreleasepool {
                lists(probes);
                awake();
            }
        }
        printf("WATCH a look takes %.3f ms\n", -before_looks.timeIntervalSinceNow * 1000 / 20);
    }
    return 0;
}
