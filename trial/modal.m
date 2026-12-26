// A window whose questions block it, to see what a press behind one does. It never merges.
// Its arguments are the folder where it writes "pid" and "journal".
#import <Cocoa/Cocoa.h>

static NSString *folder;

static void note(NSString *line) {
    NSFileHandle *file = [NSFileHandle fileHandleForWritingAtPath:[folder stringByAppendingPathComponent:@"journal"]];
    [file seekToEndOfFile];
    [file writeData:[[line stringByAppendingString:@"\n"] dataUsingEncoding:NSUTF8StringEncoding]];
    [file closeFile];
}

static NSWindow *window(NSString *title, NSArray<NSString *> *names, id target);

@interface Ears : NSObject
@end

@implementation Ears
- (void)press:(NSButton *)button {
    note([NSString stringWithFormat:@"pressed %@ in '%@'", button.title, button.window.title]);
    NSString *title = button.title;
    if ([title isEqualToString:@"Sheet"] || [title isEqualToString:@"Second Sheet"]) {
        NSWindow *sheet = window(title, @[ @"In The Sheet", @"Second Sheet", @"End" ], self);
        [button.window beginSheet:sheet completionHandler:^(NSModalResponse answer) { note(@"the sheet is over"); }];
    } else if ([title isEqualToString:@"Alert"]) {
        NSAlert *alert = [[NSAlert alloc] init];
        alert.messageText = @"Really?";
        [alert addButtonWithTitle:@"Yes"];
        [alert addButtonWithTitle:@"No"];
        note([NSString stringWithFormat:@"the alert says %ld", (long)[alert runModal]]);
    } else if ([title isEqualToString:@"Save As"]) {
        NSSavePanel *panel = [NSSavePanel savePanel];
        note([NSString stringWithFormat:@"the save panel says %ld", (long)[panel runModal]]);
    } else if ([title isEqualToString:@"Save In Sheet"]) {
        NSSavePanel *panel = [NSSavePanel savePanel];
        [panel beginSheetModalForWindow:button.window completionHandler:^(NSModalResponse answer) { note([NSString stringWithFormat:@"the save sheet says %ld", (long)answer]); }];
    } else if ([title isEqualToString:@"Popover"]) {
        NSPopover *popover = [[NSPopover alloc] init];
        popover.behavior = NSPopoverBehaviorTransient;
        NSViewController *holder = [[NSViewController alloc] init];
        holder.view = [NSButton buttonWithTitle:@"In The Popover" target:self action:@selector(press:)];
        popover.contentViewController = holder;
        [popover showRelativeToRect:button.bounds ofView:button preferredEdge:NSRectEdgeMaxY];
    } else if ([title isEqualToString:@"End"]) {
        [button.window.sheetParent endSheet:button.window];
    } else if ([title isEqualToString:@"Bye"]) {
        [NSApp terminate:nil];
    }
}
@end

static NSWindow *window(NSString *title, NSArray<NSString *> *names, id target) {
    NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(120, 200, 420, 420)
                                                   styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskResizable
                                                     backing:NSBackingStoreBuffered
                                                       defer:NO];
    window.releasedWhenClosed = NO;
    window.title = title;
    NSStackView *all = [[NSStackView alloc] init];
    all.orientation = NSUserInterfaceLayoutOrientationVertical;
    for (NSString *name in names) [all addArrangedSubview:[NSButton buttonWithTitle:name target:target action:@selector(press:)]];
    NSPopUpButton *color = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    [color addItemsWithTitles:@[ @"Red", @"Green" ]];
    [all addArrangedSubview:color];
    window.contentView = all;
    return window;
}

int main(int count, const char **words) {
    @autoreleasepool {
        folder = @(words[1]);
        [NSFileManager.defaultManager createFileAtPath:[folder stringByAppendingPathComponent:@"journal"] contents:nil attributes:nil];
        NSApplication *app = NSApplication.sharedApplication;
        [app setActivationPolicy:NSApplicationActivationPolicyRegular];
        static Ears *ears;
        ears = [[Ears alloc] init];
        NSWindow *first = window(@"Blocked", @[ @"Behind", @"Sheet", @"Alert", @"Save As", @"Save In Sheet", @"Popover", @"Bye" ], ears);
        [first makeKeyAndOrderFront:nil];
        [app activate];
        [[NSString stringWithFormat:@"%d", getpid()] writeToFile:[folder stringByAppendingPathComponent:@"pid"] atomically:YES encoding:NSUTF8StringEncoding error:nil];
        [app run];
    }
    return 0;
}
