// The app that the desktop tests open, and whose windows they look at.
//
// Its arguments are its folder and then its windows, each as "<kind>:<x>,<y>,<width>,<height>" in
// points from the upper left corner of the first screen, where the kind is "window" or "palette". The
// first is in front. While the folder holds a file called "open" it keeps a file "state" there: its
// process, whether it is the app in front, and the numbers of its windows. It ends when "open" is
// gone, and after a minute in any case, so that a test which is killed leaves nothing on the screen.

#import <Cocoa/Cocoa.h>

static NSWindow *opened(NSString *description) {
    NSArray<NSString *> *parts = [description componentsSeparatedByString:@":"];
    NSArray<NSString *> *place = [parts[1] componentsSeparatedByString:@","];
    CGFloat x = place[0].doubleValue, y = place[1].doubleValue;
    CGFloat w = place[2].doubleValue, h = place[3].doubleValue;
    // AppKit counts from the lower left corner.
    NSRect frame = NSMakeRect(x, NSMaxY(NSScreen.screens[0].frame) - y - h, w, h);
    NSWindowStyleMask style = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable
        | NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable;
    BOOL isPalette = [parts[0] isEqualToString:@"palette"];
    Class kind = isPalette ? NSPanel.class : NSWindow.class;
    if (isPalette) style |= NSWindowStyleMaskUtilityWindow;
    NSWindow *window = [[kind alloc] initWithContentRect:frame
                                               styleMask:style
                                                 backing:NSBackingStoreBuffered
                                                   defer:NO];
    window.releasedWhenClosed = NO;
    if (isPalette) ((NSPanel *)window).floatingPanel = YES;
    window.title = parts[0];
    [window setFrame:frame display:YES];
    return window;
}

int main(int count, const char **arguments) {
    @autoreleasepool {
        NSString *folder = @(arguments[1]);
        NSString *open = [folder stringByAppendingPathComponent:@"open"];
        NSString *state = [folder stringByAppendingPathComponent:@"state"];
        int process = NSProcessInfo.processInfo.processIdentifier;
        NSApplication *app = NSApplication.sharedApplication;
        [app setActivationPolicy:NSApplicationActivationPolicyRegular];
        [app finishLaunching];
        [app activate];
        NSMutableArray<NSWindow *> *windows = [NSMutableArray array];
        for (int nth = count - 1; nth > 1; nth--) {
            [windows insertObject:opened(@(arguments[nth])) atIndex:0];
            [windows[0] makeKeyAndOrderFront:nil];
        }
        NSDate *end = [NSDate dateWithTimeIntervalSinceNow:60];
        while ([NSFileManager.defaultManager fileExistsAtPath:open] && end.timeIntervalSinceNow > 0) {
            @autoreleasepool {
                NSEvent *event = [app nextEventMatchingMask:NSEventMaskAny
                                                  untilDate:[NSDate dateWithTimeIntervalSinceNow:0.05]
                                                     inMode:NSDefaultRunLoopMode
                                                    dequeue:YES];
                if (event) [app sendEvent:event];
                NSMutableString *says = [NSMutableString stringWithFormat:@"%d %@", process,
                    app.active ? @"front" : @"behind"];
                for (NSWindow *window in windows) {
                    if (window.occlusionState & NSWindowOcclusionStateVisible)
                        [says appendFormat:@" %ld", window.windowNumber];
                }
                [says writeToFile:state atomically:YES encoding:NSUTF8StringEncoding error:nil];
            }
        }
    }
    return 0;
}
