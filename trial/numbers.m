// A window with fields that take only numbers, each made in another way, and one that the user is in. It never merges.
// numbers <folder>: runs until the folder has no file "open", and writes what it hears into "journal" there.
#import <Cocoa/Cocoa.h>
static NSString *folder;
static void heard(NSString *line) {
    NSFileHandle *journal = [NSFileHandle fileHandleForWritingAtPath:[folder stringByAppendingPathComponent:@"journal"]];
    [journal seekToEndOfFile];
    [journal writeData:[[line stringByAppendingString:@"\n"] dataUsingEncoding:NSUTF8StringEncoding]];
}
@interface Says : NSObject <NSTextFieldDelegate>
@end
@implementation Says
- (void)controlTextDidBeginEditing:(NSNotification *)note { heard([NSString stringWithFormat:@"%@ begins", [note.object identifier]]); }
- (void)controlTextDidEndEditing:(NSNotification *)note { heard([NSString stringWithFormat:@"%@ ends as '%@'", [note.object identifier], [note.object stringValue]]); }
@end
@interface SaysNo : Says
@end
@implementation SaysNo
- (BOOL)control:(NSControl *)control didFailToFormatString:(NSString *)text errorDescription:(NSString *)error { heard([NSString stringWithFormat:@"%@ cannot read '%@': no", control.identifier, text]); return NO; }
@end
@interface SaysYes : Says
@end
@implementation SaysYes
- (BOOL)control:(NSControl *)control didFailToFormatString:(NSString *)text errorDescription:(NSString *)error { heard([NSString stringWithFormat:@"%@ cannot read '%@': yes", control.identifier, text]); return YES; }
@end
@interface Looks : SaysNo
@end
@implementation Looks
- (void)controlTextDidChange:(NSNotification *)note { heard([NSString stringWithFormat:@"%@ changes to '%@'", [note.object identifier], [note.object stringValue]]); }
@end
@interface Judges : Says
@end
@implementation Judges
- (BOOL)control:(NSControl *)control textShouldEndEditing:(NSText *)text { BOOL is = [text.string isEqualToString:@"7"]; heard([NSString stringWithFormat:@"%@ may end with '%@': %d", control.identifier, text.string, is]); return is; }
@end

int main(int count, const char **arguments) {
    @autoreleasepool {
        folder = @(arguments[1]);
        [[NSData data] writeToFile:[folder stringByAppendingPathComponent:@"journal"] atomically:NO];
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        static NSMutableArray *kept;
        kept = [NSMutableArray array];
        NSMutableArray *views = [NSMutableArray array];
        NSArray *kinds = @[ @"mine", @"no", @"nobody", @"plain", @"yes", @"looks", @"judges", @"limits" ];
        for (NSString *kind in kinds) {
            NSTextField *field = [NSTextField textFieldWithString:[kind isEqual:@"mine"] ? @"what the user has begun" : @"7"];
            field.identifier = kind; field.accessibilityLabel = kind;
            NSDictionary *classes = @{ @"mine": Says.class, @"no": SaysNo.class, @"plain": Says.class, @"yes": SaysYes.class, @"looks": Looks.class, @"judges": Judges.class, @"limits": SaysNo.class };
            if (classes[kind]) { id delegate = [[classes[kind] alloc] init]; [kept addObject:delegate]; field.delegate = delegate; }
            if (![@[ @"mine", @"judges" ] containsObject:kind]) {
                NSNumberFormatter *format = [[NSNumberFormatter alloc] init];
                format.numberStyle = NSNumberFormatterDecimalStyle;
                if ([kind isEqual:@"limits"]) { format.minimum = @0; format.maximum = @100; }
                field.formatter = format;
            }
            [field.widthAnchor constraintEqualToConstant:260].active = YES;
            [views addObject:field];
        }
        NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(80, 300, 320, 360) styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable backing:NSBackingStoreBuffered defer:NO];
        NSStackView *stack = [NSStackView stackViewWithViews:views];
        stack.orientation = NSUserInterfaceLayoutOrientationVertical;
        window.contentView = stack; window.title = @"Numbers"; window.releasedWhenClosed = NO;
        [window makeKeyAndOrderFront:nil];
        [window makeFirstResponder:views[0]];
        [views[0] currentEditor].selectedRange = NSMakeRange(5, 4);
        [NSApp activateIgnoringOtherApps:YES];
        [NSTimer scheduledTimerWithTimeInterval:0.5 repeats:YES block:^(NSTimer *timer) {
            if (![NSFileManager.defaultManager fileExistsAtPath:[folder stringByAppendingPathComponent:@"open"]]) exit(0);
        }];
        [NSApp run];
    }
    return 0;
}
