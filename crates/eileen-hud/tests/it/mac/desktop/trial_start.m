// TRIAL, never merged: what the system tells a program about the app in front as it starts, step by
// step as the HUD starts, with the milliseconds since `main` began.
#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>
#include <stdio.h>
#include <time.h>

static uint64_t began;

static double since(void) {
    return (clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - began) / 1e6;
}

static void say(const char *when, NSApplication *app) {
    SystemUIMode mode = 0;
    SystemUIOptions options = 0;
    GetSystemUIMode(&mode, &options);
    NSString *front = NSWorkspace.sharedWorkspace.frontmostApplication.localizedName;
    printf("%.1f %s: %lu, mode %u, front %s; ", since(), when, (unsigned long)app.currentSystemPresentationOptions, mode, front.UTF8String);
}

@interface Hears : NSObject
@end
@implementation Hears
- (void)observeValueForKeyPath:(NSString *)path ofObject:(id)app change:(NSDictionary *)change context:(void *)context {
    say("told", app);
}
@end

int main(void) {
    began = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
    @autoreleasepool {
        NSApplication *app = NSApplication.sharedApplication;
        say("app", app);
        [app setActivationPolicy:NSApplicationActivationPolicyProhibited];
        [app finishLaunching];
        say("launched", app);
        NSWindow *point = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 1, 1) styleMask:0 backing:NSBackingStoreBuffered defer:NO];
        point.releasedWhenClosed = NO;
        point.alphaValue = 0.01;
        point.level = NSStatusWindowLevel;
        point.ignoresMouseEvents = YES;
        point.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces | NSWindowCollectionBehaviorFullScreenNone;
        [point orderFrontRegardless];
        Hears *hears = [Hears new];
        [app addObserver:hears forKeyPath:@"currentSystemPresentationOptions" options:0 context:NULL];
        say("listens", app);
        unsigned long before = app.currentSystemPresentationOptions;
        BOOL saw = NO;
        NSDate *end = [NSDate dateWithTimeIntervalSinceNow:0.8];
        while (end.timeIntervalSinceNow > 0) {
            @autoreleasepool {
                NSEvent *event = [app nextEventMatchingMask:NSEventMaskAny untilDate:[NSDate dateWithTimeIntervalSinceNow:0.001] inMode:NSDefaultRunLoopMode dequeue:YES];
                if (event) [app sendEvent:event];
                if (app.currentSystemPresentationOptions != before) say("reads", app);
                before = app.currentSystemPresentationOptions;
                BOOL sees = (point.occlusionState & NSWindowOcclusionStateVisible) != 0;
                if (sees != saw) printf("%.1f sees %d; ", since(), sees);
                saw = sees;
            }
        }
        say("at the end", app);
        printf("\n");
        [app removeObserver:hears forKeyPath:@"currentSystemPresentationOptions"];
    }
    return 0;
}
