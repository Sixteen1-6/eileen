// TRIAL, never merged: an app that comes to the front and takes the screen in one of several ways.
#import <AppKit/AppKit.h>
#include <stdio.h>
#include <stdlib.h>

// A view that counts the presses that reach it.
@interface Counting : NSView
@end
static int pressed;
@implementation Counting
- (void)mouseDown:(NSEvent *)event {
    pressed++;
}
- (BOOL)acceptsFirstMouse:(NSEvent *)event {
    return YES;
}
@end

static void wait_for(NSApplication *app, double seconds) {
    NSDate *end = [NSDate dateWithTimeIntervalSinceNow:seconds];
    for (;;) {
        @autoreleasepool {
            NSEvent *event = [app nextEventMatchingMask:NSEventMaskAny untilDate:end inMode:NSDefaultRunLoopMode dequeue:YES];
            if (!event) return;
            [app sendEvent:event];
        }
    }
}

int main(int count, const char **args) {
    @autoreleasepool {
        if (count < 4) return 1;
        NSString *how = @(args[1]);
        double seconds = atof(args[2]);
        FILE *out = fopen(args[3], "w");
        if (!out) return 1;
        setbuf(out, NULL);
        NSApplication *app = [NSApplication sharedApplication];
        [app setActivationPolicy:NSApplicationActivationPolicyRegular];
        [app finishLaunching];
        [app activateIgnoringOtherApps:YES];
        wait_for(app, 0.7);
        NSScreen *screen = NSScreen.screens.firstObject;
        BOOL full = [how isEqual:@"full"];
        BOOL counts = [how isEqual:@"counts"];
        NSRect frame = full ? NSMakeRect(200, 200, 500, 300) : screen.frame;
        if (counts) frame = NSMakeRect(0, screen.frame.size.height - 560, 500, 500);
        NSUInteger style = full ? 15 : counts ? 1 : 0;
        NSWindow *window = [[NSWindow alloc] initWithContentRect:frame styleMask:style backing:NSBackingStoreBuffered defer:NO];
        window.releasedWhenClosed = NO;
        window.backgroundColor = NSColor.systemTealColor;
        window.collectionBehavior = NSWindowCollectionBehaviorFullScreenPrimary;
        if (counts) window.contentView = [[Counting alloc] initWithFrame:frame];
        if ([how isEqual:@"game"]) window.level = CGShieldingWindowLevel();
        [window makeKeyAndOrderFront:nil];
        if (full) {
            wait_for(app, 0.5);
            [window toggleFullScreen:nil];
        } else if ([how isEqual:@"slides"]) {
            window.level = NSStatusWindowLevel;
            app.presentationOptions = NSApplicationPresentationHideDock | NSApplicationPresentationHideMenuBar;
        } else if ([how isEqual:@"video"]) {
            app.presentationOptions = NSApplicationPresentationAutoHideDock | NSApplicationPresentationAutoHideMenuBar;
        }
        for (int part = 1; part <= 2; part++) {
            wait_for(app, seconds / 2);
            fprintf(out, "%s: active %d, key %d, options %lu, pressed %d; ", args[1], app.isActive, window.isKeyWindow, (unsigned long)app.currentSystemPresentationOptions, pressed);
        }
        if (full) {
            [window toggleFullScreen:nil];
            wait_for(app, 2);
            fprintf(out, "after: options %lu; ", (unsigned long)app.currentSystemPresentationOptions);
        }
        fclose(out);
    }
    return 0;
}
