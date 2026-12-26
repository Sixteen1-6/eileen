// A window for the program to change, all of which is one button. It is at 100,120 on the first
// screen, 500 by 400 points large, and stays behind the others. Once it shows, its number is
// printed. It closes when standard input ends, and after a minute in any case, so that a test which
// is killed leaves nothing on the screen. The app has no icon in the Dock: a full Dock gets smaller
// for one more, and then the window has more room to fill than it had a moment before.

#import <Cocoa/Cocoa.h>

int main(void) {
    @autoreleasepool {
        NSApplication *app = NSApplication.sharedApplication;
        [app setActivationPolicy:NSApplicationActivationPolicyAccessory];
        // AppKit counts from the lower left corner.
        NSRect frame = NSMakeRect(100, NSMaxY(NSScreen.screens[0].frame) - 120 - 400, 500, 400);
        NSWindowStyleMask style = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable
            | NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable;
        NSWindow *window = [[NSWindow alloc] initWithContentRect:frame
                                                       styleMask:style
                                                         backing:NSBackingStoreBuffered
                                                           defer:NO];
        window.title = @"To change";
        window.contentView = [NSButton buttonWithTitle:@"Do it" target:nil action:nil];
        [window setFrame:frame display:YES];
        [window orderFrontRegardless];
        dispatch_async(dispatch_get_main_queue(), ^{
            printf("%ld\n", (long)window.windowNumber);
            fflush(stdout);
        });
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
            while (getchar() != EOF) {}
            exit(0);
        });
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 60 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{
            exit(1);
        });
        [app run];
    }
    return 0;
}
