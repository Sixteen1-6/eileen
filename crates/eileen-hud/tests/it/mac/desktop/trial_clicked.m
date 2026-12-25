// TRIAL, never merged: an app with a green window as large as the display, which writes down every
// event that reaches it, until its folder holds no file called `open`.
#import <AppKit/AppKit.h>

int main(int count, const char **args) {
    @autoreleasepool {
        if (count < 2) return 1;
        NSString *folder = @(args[1]);
        NSFileManager *files = NSFileManager.defaultManager;
        NSApplication *app = NSApplication.sharedApplication;
        [app setActivationPolicy:NSApplicationActivationPolicyRegular];
        [app finishLaunching];
        NSWindow *window = [[NSWindow alloc] initWithContentRect:NSScreen.screens.firstObject.frame styleMask:15 backing:NSBackingStoreBuffered defer:NO];
        window.releasedWhenClosed = NO;
        window.backgroundColor = NSColor.greenColor;
        [window makeKeyAndOrderFront:nil];
        [app activateIgnoringOtherApps:YES];
        NSMutableString *events = [NSMutableString string];
        while ([files fileExistsAtPath:[folder stringByAppendingPathComponent:@"open"]]) {
            @autoreleasepool {
                NSEvent *event = [app nextEventMatchingMask:NSEventMaskAny untilDate:[NSDate dateWithTimeIntervalSinceNow:0.05] inMode:NSDefaultRunLoopMode dequeue:YES];
                if (!event) continue;
                [events appendFormat:@"%lu ", (unsigned long)event.type];
                if (event.type == NSEventTypeLeftMouseDown) [events appendFormat:@"(at %g,%g) ", event.locationInWindow.x, event.locationInWindow.y];
                [events writeToFile:[folder stringByAppendingPathComponent:@"events"] atomically:YES encoding:NSUTF8StringEncoding error:NULL];
                [app sendEvent:event];
            }
        }
    }
    return 0;
}
