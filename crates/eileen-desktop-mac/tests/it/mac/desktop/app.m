// The app that the desktop tests open, and whose windows they look at.
//
// Its arguments are its folder and then its windows, each as "<kind>:<x>,<y>,<width>,<height>" in
// points from the upper left corner of the first screen. The kind is the title too: "window",
// "palette", or "high" for one far above those of every app, where macOS puts its own questions. The
// first is in front. While the folder holds a file called "open" it keeps a file "state" there: its
// process, whether it is the app in front, how many orders it has carried out and the numbers of its
// windows that show. An order is a line of the file "orders" there, such as "minimize 0" for its first
// window. The app ends when "open" is gone, and after a minute in any case, so that a test which is
// killed leaves nothing on the screen.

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
    if ([parts[0] isEqualToString:@"high"]) window.level = NSScreenSaverWindowLevel;
    window.title = parts[0];
    [window setFrame:frame display:YES];
    return window;
}

static void carryOut(NSString *order, NSArray<NSWindow *> *windows) {
    NSArray<NSString *> *words = [order componentsSeparatedByString:@" "];
    NSString *verb = words[0];
    int number = words[1].intValue;
    NSWindow *window = number < (int)windows.count ? windows[number] : nil;
    if ([verb isEqualToString:@"minimize"]) {
        [window miniaturize:nil];
    } else if ([verb isEqualToString:@"restore"]) {
        [window deminiaturize:nil];
    } else if ([verb isEqualToString:@"hide"]) {
        [NSApp hide:nil];
    } else if ([verb isEqualToString:@"type"]) {
        // It gets what the user types, and stays behind the others.
        [window makeKeyWindow];
    } else if ([verb isEqualToString:@"ask"]) {
        // A sheet, as an app asks whether to save something.
        NSWindow *sheet = opened(@"sheet:0,0,300,160");
        [window beginSheet:sheet completionHandler:^(NSModalResponse answer) { (void)answer; }];
    } else if ([verb isEqualToString:@"hang"]) {
        [NSThread sleepForTimeInterval:number];
    }
}

int main(int count, const char **arguments) {
    @autoreleasepool {
        NSString *folder = @(arguments[1]);
        NSString *open = [folder stringByAppendingPathComponent:@"open"];
        NSString *state = [folder stringByAppendingPathComponent:@"state"];
        NSString *orders = [folder stringByAppendingPathComponent:@"orders"];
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
        NSUInteger done = 0;
        NSDate *end = [NSDate dateWithTimeIntervalSinceNow:60];
        while ([NSFileManager.defaultManager fileExistsAtPath:open] && end.timeIntervalSinceNow > 0) {
            @autoreleasepool {
                NSEvent *event = [app nextEventMatchingMask:NSEventMaskAny
                                                  untilDate:[NSDate dateWithTimeIntervalSinceNow:0.05]
                                                     inMode:NSDefaultRunLoopMode
                                                    dequeue:YES];
                if (event) [app sendEvent:event];
                NSString *asked = [NSString stringWithContentsOfFile:orders
                                                            encoding:NSUTF8StringEncoding
                                                               error:nil];
                NSArray<NSString *> *lines = [asked componentsSeparatedByString:@"\n"];
                // What follows the last line break is an order that is still being written.
                while (done + 1 < lines.count) carryOut(lines[done++], windows);
                NSMutableString *says = [NSMutableString stringWithFormat:@"%d %@ %lu", process,
                    app.active ? @"front" : @"behind", (unsigned long)done];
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
