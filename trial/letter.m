// An app with a field "Subject" above a page that is a letter, as in a mail app. It writes down what changes: who gets
// the typing in its window, whether the page thinks that it does, what is marked there, and what the letter says.
#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>

static NSString *journal;
static void note(NSString *line) {
    NSFileHandle *file = [NSFileHandle fileHandleForWritingAtPath:journal];
    [file seekToEndOfFile];
    [file writeData:[[NSString stringWithFormat:@"%.0f %@\n", clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1e6, line] dataUsingEncoding:NSUTF8StringEncoding]];
}

int main(int count, const char **arguments) {
    @autoreleasepool {
        journal = [@(arguments[1]) stringByAppendingPathComponent:@"journal"];
        [NSData.data writeToFile:journal atomically:YES];
        NSApplication *app = NSApplication.sharedApplication;
        [app setActivationPolicy:NSApplicationActivationPolicyRegular];
        NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(120, 300, 560, 400) styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable backing:NSBackingStoreBuffered defer:NO];
        window.title = @"Letter";
        NSTextField *subject = [NSTextField textFieldWithString:@""];
        subject.accessibilityLabel = @"Subject";
        WKWebView *page = [[WKWebView alloc] initWithFrame:NSMakeRect(0, 0, 500, 200)];
        BOOL isPart = count > 2 && !strcmp(arguments[2], "part"), isRead = count > 2 && !strcmp(arguments[2], "read");
        [page loadHTMLString:isRead
            ? @"<body><p id=words>Dear Kim</p><p>Yours, Lee</p><script>const words = document.getElementById('words').firstChild; getSelection().setBaseAndExtent(words, 5, words, 8);</script>"
            : isPart
            ? @"<body><p>Your letter:</p><div id=letter contenteditable aria-label=Letter><p id=words>Dear Kim</p><p>Yours, Lee</p></div><script>document.getElementById('letter').focus(); const words = document.getElementById('words').firstChild; getSelection().setBaseAndExtent(words, 5, words, 8);</script>"
            : @"<body contenteditable><p id=words>Dear Kim</p><p>Yours, Lee</p><script>document.body.focus(); const words = document.getElementById('words').firstChild; getSelection().setBaseAndExtent(words, 5, words, 8);</script>"
                     baseURL:nil];
        for (NSView *each in @[ subject, page ]) [each.widthAnchor constraintEqualToConstant:500].active = YES;
        [page.heightAnchor constraintEqualToConstant:200].active = YES;
        NSStackView *both = [NSStackView stackViewWithViews:@[ subject, page ]];
        both.orientation = NSUserInterfaceLayoutOrientationVertical;
        window.contentView = both;
        [window makeKeyAndOrderFront:nil];
        [window makeFirstResponder:page];
        [app activateIgnoringOtherApps:YES];
        __block NSString *last = @"", *lastPage = @"";
        [NSTimer scheduledTimerWithTimeInterval:0.02 repeats:YES block:^(NSTimer *timer) {
            NSString *now = [NSString stringWithFormat:@"the typing goes to %@, the app is %@, Subject is '%@'", NSStringFromClass(window.firstResponder.class), app.isActive ? @"in front" : @"behind", subject.stringValue];
            if (![now isEqual:last]) note(now);
            last = now;
            [page evaluateJavaScript:@"[document.hasFocus() ? 'has the typing' : 'has it not', document.activeElement.tagName, 'marked: ' + getSelection() + ' ' + getSelection().anchorOffset + '-' + getSelection().focusOffset + ' in ' + (getSelection().anchorNode ? getSelection().anchorNode.textContent : 'nothing'), document.body.innerText.replace(/\\n+/g, '|')].join('; ')" completionHandler:^(id says, NSError *error) {
                NSString *now = [@"  the page: " stringByAppendingString:says ?: error.localizedDescription];
                if (![now isEqual:lastPage]) note(now);
                lastPage = now;
            }];
        }];
        [app run];
    }
    return 0;
}
