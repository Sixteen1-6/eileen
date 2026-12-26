// TRIAL, never merged: an app that takes the first display for itself for twelve seconds, as games on
// SDL 2 did: a window at the shield's level, the menu bar hidden, and, with `captures`, the display
// captured. It writes what the system answered into the file named last.
#import <AppKit/AppKit.h>
#include <string.h>

int main(int count, const char **args) {
    @autoreleasepool {
        if (count < 3) return 1;
        BOOL captures = !strcmp(args[1], "captures");
        NSString *file = @(args[2]);
        NSApplication *app = NSApplication.sharedApplication;
        [app setActivationPolicy:NSApplicationActivationPolicyRegular];
        [app finishLaunching];
        [app activateIgnoringOtherApps:YES];
        CGError error = captures ? CGDisplayCapture(CGMainDisplayID()) : 0;
        NSRect frame = NSScreen.screens[0].frame;
        NSWindow *window = [[NSWindow alloc] initWithContentRect:frame styleMask:0 backing:NSBackingStoreBuffered defer:NO];
        window.releasedWhenClosed = NO;
        window.backgroundColor = NSColor.blueColor;
        window.level = CGShieldingWindowLevel();
        [window makeKeyAndOrderFront:nil];
        [NSMenu setMenuBarVisible:NO];
        BOOL told = NO;
        NSDate *start = [NSDate date];
        while (-start.timeIntervalSinceNow < 12) {
            @autoreleasepool {
                NSEvent *event = [app nextEventMatchingMask:NSEventMaskAny untilDate:[NSDate dateWithTimeIntervalSinceNow:0.02] inMode:NSDefaultRunLoopMode dequeue:YES];
                if (event) [app sendEvent:event];
            }
            if (!told && -start.timeIntervalSinceNow > 1) {
                told = YES;
                NSString *says = [NSString stringWithFormat:@"capture answered %d, level %d, options %lu, active %d", error, CGShieldingWindowLevel(), (unsigned long)app.currentSystemPresentationOptions, app.active];
                [says writeToFile:file atomically:YES encoding:NSUTF8StringEncoding error:nil];
            }
        }
        if (captures) CGDisplayRelease(CGMainDisplayID());
    }
    return 0;
}
