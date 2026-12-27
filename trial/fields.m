// An app with one of each field, which writes down what it hears of a text that somebody else puts there.
// It never merges.
#import <AppKit/AppKit.h>

static NSString *journal;

static void heard(NSString *line) {
    NSFileHandle *file = [NSFileHandle fileHandleForWritingAtPath:journal];
    [file seekToEndOfFile];
    [file writeData:[[line stringByAppendingString:@"\n"] dataUsingEncoding:NSUTF8StringEncoding]];
    [file closeFile];
}

@interface Model : NSObject
@property(nonatomic, copy) NSString *town;
@property(nonatomic, copy) NSString *live;
@end
@implementation Model
- (void)setTown:(NSString *)town { _town = [town copy]; heard([NSString stringWithFormat:@"model town '%@'", town]); }
- (void)setLive:(NSString *)live { _live = [live copy]; heard([NSString stringWithFormat:@"model live '%@'", live]); }
@end

@interface Ears : NSObject <NSTextFieldDelegate, NSTextViewDelegate, NSComboBoxDelegate, NSTokenFieldDelegate, NSWindowDelegate, NSApplicationDelegate>
@end
@implementation Ears
- (void)act:(NSControl *)sender { heard([NSString stringWithFormat:@"action of %@ '%@'", sender.identifier, sender.stringValue]); }
- (NSString *)name:(NSNotification *)note { return [(NSView *)note.object identifier]; }
- (void)controlTextDidBeginEditing:(NSNotification *)note { heard([NSString stringWithFormat:@"%@ begins", [self name:note]]); }
- (void)controlTextDidChange:(NSNotification *)note { heard([NSString stringWithFormat:@"%@ changes to '%@'", [self name:note], [(NSControl *)note.object stringValue]]); }
- (void)controlTextDidEndEditing:(NSNotification *)note { heard([NSString stringWithFormat:@"%@ ends as '%@'", [self name:note], [(NSControl *)note.object stringValue]]); }
- (void)textDidBeginEditing:(NSNotification *)note { heard(@"long begins"); }
- (void)textDidChange:(NSNotification *)note { heard([NSString stringWithFormat:@"long changes to '%@', undo %d", [(NSTextView *)note.object string], [(NSTextView *)note.object undoManager].canUndo]); }
- (void)textDidEndEditing:(NSNotification *)note { heard(@"long ends"); }
- (BOOL)control:(NSControl *)control didFailToFormatString:(NSString *)text errorDescription:(NSString *)error { heard([NSString stringWithFormat:@"%@ cannot read '%@'", control.identifier, text]); return NO; }
- (void)windowDidBecomeKey:(NSNotification *)note { heard([NSString stringWithFormat:@"key: %@", [(NSWindow *)note.object title]]); }
- (void)windowDidResignKey:(NSNotification *)note { heard([NSString stringWithFormat:@"no longer key: %@", [(NSWindow *)note.object title]]); }
- (void)applicationDidBecomeActive:(NSNotification *)note { heard(@"active"); }
- (void)applicationDidResignActive:(NSNotification *)note { heard(@"no longer active"); }
- (void)observeValueForKeyPath:(NSString *)path ofObject:(id)object change:(NSDictionary *)change context:(void *)context {
    NSResponder *now = [(NSWindow *)object firstResponder];
    NSView *of = [now isKindOfClass:[NSText class]] && [(NSText *)now isFieldEditor] ? (NSView *)[(NSText *)now delegate] : [now isKindOfClass:[NSView class]] ? (NSView *)now : nil;
    heard([NSString stringWithFormat:@"the keys go to %@ %@", now.className, of.identifier ?: @""]);
}
@end

static Ears *ears;
static Model *model;

static NSTextField *made(NSTextField *field, NSString *name, NSString *text) {
    field.identifier = name;
    field.accessibilityLabel = name;
    field.stringValue = text;
    field.delegate = ears;
    field.target = ears;
    field.action = @selector(act:);
    [field.widthAnchor constraintEqualToConstant:260].active = YES;
    return field;
}

static NSWindow *window(NSString *title, NSRect frame, NSArray<NSView *> *views) {
    NSWindow *window = [[NSWindow alloc] initWithContentRect:frame styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable backing:NSBackingStoreBuffered defer:NO];
    window.title = title; window.releasedWhenClosed = NO; window.delegate = ears;
    NSStackView *stack = [NSStackView stackViewWithViews:views];
    stack.orientation = NSUserInterfaceLayoutOrientationVertical; stack.alignment = NSLayoutAttributeLeading; stack.spacing = 6;
    stack.edgeInsets = NSEdgeInsetsMake(10, 10, 10, 10);
    window.contentView = stack;
    return window;
}

int main(int count, const char **arguments) {
    @autoreleasepool {
        NSString *folder = @(arguments[1]);
        journal = [folder stringByAppendingPathComponent:@"journal"];
        [@"" writeToFile:journal atomically:NO encoding:NSUTF8StringEncoding error:nil];
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        ears = [[Ears alloc] init]; model = [[Model alloc] init];
        NSApp.delegate = ears;
        NSTextField *mine = made([[NSTextField alloc] init], @"mine", @"what the user has begun");
        NSTextField *plain = made([[NSTextField alloc] init], @"plain", @"old");
        NSTextField *ends = made([[NSTextField alloc] init], @"ends", @"old");
        ((NSTextFieldCell *)ends.cell).sendsActionOnEndEditing = YES;
        NSTextField *bound = made([[NSTextField alloc] init], @"bound", @"");
        bound.action = NULL; bound.delegate = nil;
        [bound bind:NSValueBinding toObject:model withKeyPath:@"town" options:nil];
        NSTextField *live = made([[NSTextField alloc] init], @"live", @"");
        live.action = NULL; live.delegate = nil;
        [live bind:NSValueBinding toObject:model withKeyPath:@"live" options:@{ NSContinuouslyUpdatesValueBindingOption: @YES }];
        NSTextField *number = made([[NSTextField alloc] init], @"number", @"");
        NSNumberFormatter *format = [[NSNumberFormatter alloc] init];
        format.numberStyle = NSNumberFormatterDecimalStyle; format.minimum = @0; format.maximum = @100;
        number.formatter = format; number.integerValue = 7;
        NSSearchField *search = (NSSearchField *)made([[NSSearchField alloc] init], @"search", @"");
        NSComboBox *combo = [[NSComboBox alloc] init];
        [combo addItemsWithObjectValues:@[ @"Apple", @"Pear", @"Plum" ]];
        made(combo, @"combo", @"Apple");
        NSTokenField *tokens = (NSTokenField *)made([[NSTokenField alloc] init], @"tokens", @"");
        tokens.objectValue = @[ @"alpha", @"beta" ];
        NSTextView *text = [[NSTextView alloc] initWithFrame:NSMakeRect(0, 0, 260, 60)];
        text.string = @"A first line.\nA second line."; text.delegate = ears; text.identifier = @"long"; text.accessibilityLabel = @"long"; text.allowsUndo = YES;
        NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(0, 0, 260, 60)];
        scroll.documentView = text;
        [scroll.widthAnchor constraintEqualToConstant:260].active = YES; [scroll.heightAnchor constraintEqualToConstant:60].active = YES;
        NSSlider *slider = [NSSlider sliderWithValue:30 minValue:0 maxValue:100 target:ears action:@selector(act:)];
        slider.identifier = @"slider"; slider.accessibilityLabel = @"slider"; [slider.widthAnchor constraintEqualToConstant:260].active = YES;
        NSStepper *stepper = [[NSStepper alloc] init];
        stepper.maxValue = 10; stepper.doubleValue = 4; stepper.target = ears; stepper.action = @selector(act:); stepper.identifier = @"stepper"; stepper.accessibilityLabel = @"stepper";
        NSDatePicker *date = [[NSDatePicker alloc] init];
        date.dateValue = [NSDate dateWithTimeIntervalSince1970:1790000000]; date.target = ears; date.action = @selector(act:); date.identifier = @"date"; date.accessibilityLabel = @"date";
        NSWindow *first = window(@"Fields", NSMakeRect(60, 60, 300, 560), @[ mine, plain, ends, bound, live, number, search, combo, tokens, scroll, slider, stepper, date ]);
        NSTextField *beside = made([[NSTextField alloc] init], @"beside", @"what the user has begun");
        NSWindow *second = window(@"Another", NSMakeRect(420, 60, 300, 120), @[ made([[NSTextField alloc] init], @"there", @"old"), made([[NSTextField alloc] init], @"next", @"old"), beside ]);
        [second makeKeyAndOrderFront:nil];
        [second makeFirstResponder:beside];
        beside.currentEditor.selectedRange = NSMakeRange(5, 4);
        [first makeKeyAndOrderFront:nil];
        [first makeFirstResponder:mine];
        mine.currentEditor.selectedRange = NSMakeRange(5, 4);
        for (NSWindow *each in @[ first, second ]) [each addObserver:ears forKeyPath:@"firstResponder" options:0 context:NULL];
        [[NSString stringWithFormat:@"%d", getpid()] writeToFile:[folder stringByAppendingPathComponent:@"pid"] atomically:YES encoding:NSUTF8StringEncoding error:nil];
        [NSApp performSelector:@selector(terminate:) withObject:nil afterDelay:900];
        [NSApp run];
    }
    return 0;
}
