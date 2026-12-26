// An app that does what a file tells it to. It never merges.
#import <AppKit/AppKit.h>

static NSMutableDictionary<NSString *, NSWindow *> *windows;

static NSWindow *made(NSRect frame, NSString *title) {
    NSWindowStyleMask style = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable
        | NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable;
    NSWindow *window = [[NSWindow alloc] initWithContentRect:frame
                                                   styleMask:style
                                                     backing:NSBackingStoreBuffered
                                                       defer:NO];
    window.releasedWhenClosed = NO;
    window.title = title;
    window.collectionBehavior = NSWindowCollectionBehaviorFullScreenPrimary;
    return window;
}

static void act(NSArray<NSString *> *words) {
    NSString *verb = words[0];
    NSWindow *window = words.count > 1 ? windows[words[1]] : nil;
    if ([verb isEqualToString:@"open"]) {
        NSRect frame = NSMakeRect(words[2].doubleValue, words[3].doubleValue, words[4].doubleValue, words[5].doubleValue);
        window = made(frame, words[1]);
        windows[words[1]] = window;
        [window makeKeyAndOrderFront:nil];
    } else if ([verb isEqualToString:@"least"]) {
        window.contentMinSize = NSMakeSize(words[2].doubleValue, words[3].doubleValue);
    } else if ([verb isEqualToString:@"minimize"]) {
        [window miniaturize:nil];
    } else if ([verb isEqualToString:@"restore"]) {
        [window deminiaturize:nil];
    } else if ([verb isEqualToString:@"full"]) {
        [window toggleFullScreen:nil];
    } else if ([verb isEqualToString:@"hide"]) {
        [NSApp hide:nil];
    } else if ([verb isEqualToString:@"unhide"]) {
        [NSApp unhide:nil];
    } else if ([verb isEqualToString:@"front"]) {
        [NSApp activateIgnoringOtherApps:YES];
    } else if ([verb isEqualToString:@"title"]) {
        window.title = words[2];
    } else if ([verb isEqualToString:@"edited"]) {
        window.documentEdited = YES;
    } else if ([verb isEqualToString:@"sheet"]) {
        NSWindow *sheet = made(NSMakeRect(0, 0, 300, 160), @"Sheet");
        windows[@"Sheet"] = sheet;
        [window beginSheet:sheet completionHandler:^(NSModalResponse answer) { (void)answer; }];
    } else if ([verb isEqualToString:@"unsheet"]) {
        [window endSheet:windows[@"Sheet"]];
    } else if ([verb isEqualToString:@"tab"]) {
        [window addTabbedWindow:windows[words[2]] ordered:NSWindowAbove];
    } else if ([verb isEqualToString:@"kiosk"]) {
        NSApp.presentationOptions = NSApplicationPresentationHideDock | NSApplicationPresentationHideMenuBar;
    } else if ([verb isEqualToString:@"unkiosk"]) {
        NSApp.presentationOptions = NSApplicationPresentationDefault;
    } else if ([verb isEqualToString:@"block"]) {
        [NSThread sleepForTimeInterval:words[1].doubleValue];
    } else if ([verb isEqualToString:@"quit"]) {
        [NSApp terminate:nil];
    }
    printf("fixture: %s\n", [[words componentsJoinedByString:@" "] UTF8String]);
    fflush(stdout);
}

int main(int count, char **given) {
    @autoreleasepool {
        windows = [NSMutableDictionary dictionary];
        NSApplication *app = [NSApplication sharedApplication];
        [app setActivationPolicy:NSApplicationActivationPolicyRegular];
        if (count < 2) {
            return 2;
        }
        NSString *orders = [NSString stringWithUTF8String:given[1]];
        NSString *pid = [NSString stringWithFormat:@"%d", [[NSProcessInfo processInfo] processIdentifier]];
        [pid writeToFile:[orders stringByAppendingString:@".pid"] atomically:YES encoding:NSUTF8StringEncoding error:nil];
        // Every tenth of a second the lines that were added to the file are carried out.
        __block NSUInteger done = 0;
        [NSTimer scheduledTimerWithTimeInterval:0.02 repeats:YES block:^(NSTimer *timer) {
            (void)timer;
            NSString *text = [NSString stringWithContentsOfFile:orders encoding:NSUTF8StringEncoding error:nil];
            NSArray<NSString *> *lines = [text componentsSeparatedByString:@"\n"];
            while (done + 1 < lines.count) {
                NSString *line = lines[done];
                done += 1;
                if (line.length > 0) {
                    act([line componentsSeparatedByString:@" "]);
                }
            }
        }];
        [app run];
    }
    return 0;
}
