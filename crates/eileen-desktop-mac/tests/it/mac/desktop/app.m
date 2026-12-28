// The app that the desktop tests open, and whose windows they look at and change.
//
// Its arguments are its folder and then its windows, each as "<kind>:<x>,<y>,<width>,<height>" in
// points from the upper left corner of the first screen. An app that is opened as from the Dock has no
// arguments, and finds them in its bundle, each on a line of the file "arguments". The kind is its title
// too:
//
//   window    an ordinary one
//   palette   one that floats above the windows of its app
//   high      one far above those of every app, where macOS puts its own questions
//   whole     one that covers the whole screen, the menu bar too, whatever its place says
//   notch     one that leaves some of the screen free in full-screen mode, as beside a notch
//   steps     one whose size changes by 90 by 70 points at a time
//   fixed     one that keeps its size
//   inside    one that its app keeps on the first screen as a whole
//   late      one that is a point too wide for a tenth of a second after each change of its size
//   bare      one that has no buttons
//   picture   one without a frame, as many an app shows while it starts
//   grey      one whose button to close it is greyed out
//   text      one that says it is a text field, as those of Emacs 28 do
//   sheet     one that asks before it closes, in a sheet
//   question  one that asks before it closes, and does nothing else until it has an answer
//   last      one that closes, and whose app then does nothing until it has an answer
//   hides     one that its app hides instead of closing it
//   stuck     one that comes back from being minimized, and whose app then does nothing for 3 seconds
//   controls  one with a control of each kind that a test reads, and a list of 1,000 rows
//   presses   the same with buttons after which its app has something to ask or to do
//   tiles     one with 1,000 tiles, of which a few are in sight
//   fields    one to fill in, with the cursor in "Mine", where four letters are marked
//   page      one that shows a web page, which has loaded before the window shows
//   writes    one with a page to fill in, which says what is in its fields and where the cursor is
//   form      the same, where nobody has begun yet
//   address   the same under a field of the app that has the cursor, as in a browser
//   clings    the same as "writes", with a page that has the cursor back in "Mine" whenever it leaves that
//   signs     the same as "form", with a field for a password, where the cursor is
//   letter    one with a field "Subject" above a page that is a letter, where the user has marked a word
//
// The first is in front. While the folder holds a file called "open" it keeps a file "state" there:
// its process, whether it is the app in front, how many orders it has carried out and the numbers of
// its windows that show. An order is a line of the file "orders" there, such as "minimize 0" for its
// first window. What somebody presses or fills in is a line of the file "heard". The app ends when
// "open" is gone, and after a minute in any case, so that a test which is killed leaves nothing on the
// screen.
//
// With "hold" for its only window it opens nothing. It holds the Shift key down until "open" is gone, as
// a hand on the keyboard does. With "send" it presses that key for as long, as a program does that types
// for the user, with "type" it presses F20 as the user does who writes something, and with "listen" it has
// the microphone open, as a call does.

#import <AudioToolbox/AudioToolbox.h>
#import <Cocoa/Cocoa.h>
#import <WebKit/WebKit.h>

static NSString *folder;
static NSDate *end;

static NSString *file(NSString *name) {
    return [folder stringByAppendingPathComponent:name];
}

static BOOL isWanted(void) {
    return [NSFileManager.defaultManager fileExistsAtPath:file(@"open")] && end.timeIntervalSinceNow > 0;
}

// F20 is on hardly any keyboard, and does nothing.
static const CGKeyCode shift = 56, f20 = 90;

static void takeAnEvent(void) {
    NSEvent *event = [NSApp nextEventMatchingMask:NSEventMaskAny
                                        untilDate:[NSDate dateWithTimeIntervalSinceNow:0.05]
                                           inMode:NSDefaultRunLoopMode
                                          dequeue:YES];
    BOOL isKey = event.type == NSEventTypeKeyDown || event.type == NSEventTypeKeyUp;
    // An app beeps at a key that it has no use for.
    if (event && !(isKey && event.keyCode == f20)) [NSApp sendEvent:event];
}

static NSWindow *opened(NSString *description);

@interface Text : NSWindow
@end

@implementation Text

- (NSAccessibilityRole)accessibilityRole {
    return NSAccessibilityTextFieldRole;
}

@end

// Goes where it is told to, over the menu bar too.
@interface Whole : NSWindow
@end

@implementation Whole
- (NSRect)constrainFrameRect:(NSRect)frame toScreen:(NSScreen *)screen {
    (void)screen;
    return frame;
}
@end

// Has less of the screen than there is.
@interface Notch : NSObject <NSWindowDelegate>
@end

@implementation Notch
- (NSSize)window:(NSWindow *)window willUseFullScreenContentSize:(NSSize)size {
    (void)window;
    return NSMakeSize(size.width, size.height - 80);
}
@end

// Brings a window that is partly off the first screen back onto it.
@interface Inside : NSObject <NSWindowDelegate>
@end

@implementation Inside
- (void)windowDidMove:(NSNotification *)note {
    NSWindow *window = note.object;
    NSRect screen = NSScreen.screens[0].frame, frame = window.frame;
    frame.origin.x = MAX(MIN(NSMinX(frame), NSMaxX(screen) - NSWidth(frame)), NSMinX(screen));
    frame.origin.y = MAX(MIN(NSMinY(frame), NSMaxY(screen) - NSHeight(frame)), NSMinY(screen));
    if (!NSEqualPoints(frame.origin, window.frame.origin)) [window setFrameOrigin:frame.origin];
}
@end

// Asks when a window is to close, and never has an answer. Stands still when one is back.
@interface Asker : NSObject <NSWindowDelegate>
@end

@implementation Asker
- (BOOL)windowShouldClose:(NSWindow *)window {
    if ([window.title isEqualToString:@"hides"]) {
        [window orderOut:nil];
        return NO;
    }
    if ([window.title isEqualToString:@"last"]) [window close];
    NSWindow *asks = opened(@"asks:300,300,300,160");
    // From this moment on there is a file "asks".
    [NSFileManager.defaultManager createFileAtPath:file(@"asks") contents:nil attributes:nil];
    if ([window.title isEqualToString:@"sheet"]) {
        [window beginSheet:asks completionHandler:^(NSModalResponse answer) { (void)answer; }];
    } else {
        [asks makeKeyAndOrderFront:nil];
        while (isWanted()) takeAnEvent();
    }
    return NO;
}

- (void)windowDidDeminiaturize:(NSNotification *)note {
    if ([((NSWindow *)note.object).title isEqualToString:@"stuck"]) [NSThread sleepForTimeInterval:3];
}
@end

// Gives a window its new size by and by.
@interface Late : NSObject <NSWindowDelegate>
@end

@implementation Late {
    BOOL isOnItsWay;
}
- (void)windowDidResize:(NSNotification *)note {
    if (isOnItsWay) return;
    isOnItsWay = YES;
    NSWindow *window = note.object;
    NSRect there = window.frame, first = there;
    first.size.width += 1;
    [window setFrame:first display:YES];
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 100 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
        [window setFrame:there display:YES];
        self->isOnItsWay = NO;
    });
}
@end

static void hear(NSString *what) {
    NSString *before = [NSString stringWithContentsOfFile:file(@"heard") encoding:NSUTF8StringEncoding error:nil];
    NSString *all = [NSString stringWithFormat:@"%@%@\n", before ?: @"", what];
    [all writeToFile:file(@"heard") atomically:YES encoding:NSUTF8StringEncoding error:nil];
}

// Hears what is pressed. "Ask" opens a sheet, whose "Done" closes it, and "Alert" a window without which
// nothing else of the app can be used until its "Fine" closes it. "Again" there opens another one. After
// "Wait" the app answers what it is asked and is done only when it ends. After "Sleep" it does nothing
// for 3 seconds.
@interface Ears : NSObject
@end

@implementation Ears
- (void)press:(NSButton *)button {
    BOOL isPopUp = [button isKindOfClass:NSPopUpButton.class];
    NSString *title = isPopUp ? ((NSPopUpButton *)button).titleOfSelectedItem : button.title;
    hear(title);
    if ([title isEqualToString:@"Ask"]) {
        NSWindow *sheet = opened(@"asks:0,0,300,160");
        [sheet.contentView addSubview:[NSButton buttonWithTitle:@"Done" target:self action:_cmd]];
        [button.window beginSheet:sheet completionHandler:^(NSModalResponse answer) { (void)answer; }];
    } else if ([title isEqualToString:@"Done"]) {
        [button.window.sheetParent endSheet:button.window];
    } else if ([title isEqualToString:@"Alert"] || [title isEqualToString:@"Again"]) {
        BOOL isFirst = [title isEqualToString:@"Alert"];
        NSWindow *alert = opened(isFirst ? @"alert:520,80,300,160" : @"again:560,300,300,160");
        NSMutableArray<NSView *> *buttons = [NSMutableArray array];
        for (NSString *name in @[ @"Again", @"Fine" ]) {
            [buttons addObject:[NSButton buttonWithTitle:name target:self action:_cmd]];
        }
        alert.contentView = [NSStackView stackViewWithViews:buttons];
        [NSApp runModalForWindow:alert];
        [alert orderOut:nil];
    } else if ([title isEqualToString:@"Fine"]) {
        [NSApp stopModal];
    } else if ([title isEqualToString:@"Wait"]) {
        while (isWanted()) takeAnEvent();
    } else if ([title isEqualToString:@"Sleep"]) {
        [NSThread sleepForTimeInterval:3];
    }
}
@end

// The rows of the list.
@interface Rows : NSObject <NSTableViewDataSource, NSTableViewDelegate>
@end

@implementation Rows
- (NSInteger)numberOfRowsInTableView:(NSTableView *)table {
    (void)table;
    return 1000;
}
- (NSView *)tableView:(NSTableView *)table
    viewForTableColumn:(NSTableColumn *)column
                   row:(NSInteger)row {
    (void)table, (void)column;
    return [NSTextField labelWithString:[NSString stringWithFormat:@"Row %ld", (long)row]];
}
- (void)tableViewSelectionDidChange:(NSNotification *)note {
    NSMutableArray<NSString *> *rows = [NSMutableArray array];
    [((NSTableView *)note.object).selectedRowIndexes enumerateIndexesUsingBlock:^(NSUInteger row, BOOL *stop) {
        (void)stop;
        [rows addObject:[NSString stringWithFormat:@"%lu", (unsigned long)row]];
    }];
    hear([@"Row " stringByAppendingString:[rows componentsJoinedByString:@" and "]]);
}
@end

@interface Tile : NSCollectionViewItem
@end

@implementation Tile
- (void)loadView {
    self.view = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 80, 40)];
    // The item itself does not keep it.
    NSTextField *label = [NSTextField labelWithString:@""];
    label.frame = NSMakeRect(4, 10, 72, 20);
    [self.view addSubview:label];
    self.textField = label;
}
@end

@interface Tiles : NSObject <NSCollectionViewDataSource>
@end

@implementation Tiles
- (NSInteger)collectionView:(NSCollectionView *)tiles numberOfItemsInSection:(NSInteger)section {
    (void)tiles, (void)section;
    return 1000;
}
- (NSCollectionViewItem *)collectionView:(NSCollectionView *)tiles
     itemForRepresentedObjectAtIndexPath:(NSIndexPath *)path {
    NSCollectionViewItem *tile = [tiles makeItemWithIdentifier:@"tile" forIndexPath:path];
    tile.textField.stringValue = [NSString stringWithFormat:@"Tile %ld", (long)path.item];
    return tile;
}
@end

static NSView *tiles(void) {
    NSCollectionView *all = [[NSCollectionView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
    NSCollectionViewFlowLayout *layout = [[NSCollectionViewFlowLayout alloc] init];
    layout.itemSize = NSMakeSize(80, 40);
    all.collectionViewLayout = layout;
    [all registerClass:Tile.class forItemWithIdentifier:@"tile"];
    static Tiles *holds;
    if (!holds) holds = [[Tiles alloc] init];
    all.dataSource = holds;
    NSScrollView *scroll = [[NSScrollView alloc] init];
    scroll.documentView = all;
    scroll.hasVerticalScroller = YES;
    return scroll;
}

static NSTableView *list;
static NSButton *save;

static NSView *controls(BOOL areMore) {
    static Ears *ears;
    if (!ears) ears = [[Ears alloc] init];
    SEL press = @selector(press:);
    save = [NSButton buttonWithTitle:@"Save" target:ears action:press];
    save.identifier = @"save-button";
    NSButton *grey = [NSButton buttonWithTitle:@"Delete" target:ears action:press];
    grey.enabled = NO;
    NSButton *box = [NSButton checkboxWithTitle:@"Remember me" target:ears action:press];
    NSTextField *town = [NSTextField textFieldWithString:@"Boston"];
    town.placeholderString = @"Town";
    town.toolTip = @"Where it goes";
    NSTextField *secret = [NSSecureTextField textFieldWithString:@"hunter2"];
    secret.placeholderString = @"Password";
    NSTextField *beside = [NSTextField labelWithString:@"Street"];
    NSTextField *street = [NSTextField textFieldWithString:@"Elm Street"];
    street.accessibilityTitleUIElement = beside;
    // It names a field too, and what is in that is no name.
    secret.accessibilityTitleUIElement = street;
    // The Finder has its files' names in such fields.
    NSTextField *file = [NSTextField textFieldWithString:@"notes.txt"];
    file.accessibilityFilename = @"notes.txt";
    NSTextView *terms = [[NSTextView alloc] init];
    terms.string = @"All rights reserved";
    terms.editable = NO;
    terms.accessibilityLabel = @"Terms";
    [terms.widthAnchor constraintEqualToConstant:300].active = YES;
    [terms.heightAnchor constraintEqualToConstant:20].active = YES;
    NSPopUpButton *color = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    [color addItemsWithTitles:@[ @"Red", @"Green" ]];
    color.target = ears;
    color.action = press;
    NSSlider *slider = [NSSlider sliderWithValue:30 minValue:0 maxValue:100 target:nil action:nil];
    slider.accessibilityLabel = @"Loudness";
    static Rows *rows;
    if (!rows) rows = [[Rows alloc] init];
    list = [[NSTableView alloc] init];
    NSTableColumn *column = [[NSTableColumn alloc] initWithIdentifier:@"name"];
    column.title = @"Name";
    [list addTableColumn:column];
    list.dataSource = rows;
    list.delegate = rows;
    list.allowsMultipleSelection = YES;
    NSScrollView *scroll = [[NSScrollView alloc] init];
    scroll.documentView = list;
    scroll.hasVerticalScroller = YES;
    [scroll.widthAnchor constraintEqualToConstant:300].active = YES;
    [scroll.heightAnchor constraintEqualToConstant:110].active = YES;
    NSStackView *all = [NSStackView stackViewWithViews:@[
        save, grey, box, [NSTextField labelWithString:@"Total: 5"], town,
        [NSStackView stackViewWithViews:@[ beside, street ]], secret, file, terms, color, slider,
        scroll
    ]];
    all.orientation = NSUserInterfaceLayoutOrientationVertical;
    for (NSString *title in areMore ? @[ @"Ask", @"Alert", @"Wait", @"Sleep" ] : @[]) {
        [all addArrangedSubview:[NSButton buttonWithTitle:title target:ears action:press]];
    }
    return all;
}

static NSString *begun = @"what the user has begun";
static NSTextField *mine, *password;
static NSTextView *note;

// Hears what is in a field once nobody writes there any more, and where the slider stands.
@interface Reads : NSObject <NSTextFieldDelegate>
@end

@implementation Reads
- (void)controlTextDidEndEditing:(NSNotification *)end {
    NSTextField *field = end.object;
    hear([NSString stringWithFormat:@"%@ holds %@", field.accessibilityLabel, field.stringValue]);
}
- (BOOL)control:(NSControl *)control
    didFailToFormatString:(NSString *)text
         errorDescription:(NSString *)error {
    (void)control, (void)text, (void)error;
    return NO;
}
- (void)slide:(NSSlider *)slider {
    hear([NSString stringWithFormat:@"%@ is at %g", slider.accessibilityLabel, slider.doubleValue]);
}
@end

static NSTextView *paper(NSString *text) {
    NSTextView *paper = [[NSTextView alloc] init];
    paper.string = text;
    [paper.heightAnchor constraintEqualToConstant:60].active = YES;
    return paper;
}

static NSView *fields(void) {
    static Reads *reads;
    if (!reads) reads = [[Reads alloc] init];
    mine = [NSTextField textFieldWithString:begun];
    NSTextField *number = [NSTextField textFieldWithString:@"7"];
    NSNumberFormatter *format = [[NSNumberFormatter alloc] init];
    format.locale = [NSLocale localeWithLocaleIdentifier:@"en_US"];
    format.numberStyle = NSNumberFormatterDecimalStyle;
    number.formatter = format;
    note = paper(@"");
    password = [NSSecureTextField textFieldWithString:@"hunter2"];
    NSSlider *slider = [NSSlider sliderWithValue:30
                                        minValue:0
                                        maxValue:100
                                          target:reads
                                          action:@selector(slide:)];
    NSArray<NSView *> *all = @[
        mine, [NSTextField textFieldWithString:@"Boston"], number, password, paper(@"Dear Kim"), note,
        slider, [[NSTokenField alloc] init]
    ];
    NSArray<NSString *> *names =
        @[ @"Mine", @"Town", @"Number", @"Secret", @"Letter", @"Note", @"Loudness", @"To" ];
    for (NSUInteger nth = 0; nth < all.count; nth++) {
        all[nth].accessibilityLabel = names[nth];
        [all[nth].widthAnchor constraintEqualToConstant:300].active = YES;
        if ([all[nth] isKindOfClass:NSTextField.class]) ((NSTextField *)all[nth]).delegate = reads;
    }
    NSStackView *stack = [NSStackView stackViewWithViews:all];
    stack.orientation = NSUserInterfaceLayoutOrientationVertical;
    return stack;
}

// The user is in the middle of a word there.
static void beginIn(NSWindow *window) {
    if (mine.window != window) return;
    [window makeFirstResponder:mine];
    mine.currentEditor.selectedRange = NSMakeRange(5, 4);
}

static WKWebView *loaded(NSString *html) {
    WKWebView *page = [[WKWebView alloc] init];
    [page loadHTMLString:html baseURL:nil];
    while (page.loading && isWanted()) takeAnEvent();
    return page;
}

static NSView *page(void) {
    return loaded(@"<title>Order</title><h1>Order something</h1>"
                   "<button onclick=\"this.textContent = 'Ordered'\">Order</button>"
                   "<ul><li>Paper</li></ul>"
                   "<table><caption>Stock</caption><tr><td>Pens</td><td>5</td></tr>"
                   "<tr onclick='this.remove()'><td>Ink</td><td>2</td></tr></table>"
                   "<label>How many <input type=number value=3></label>");
}

// The page fetches the cursor back to "Count" a moment later as long as there is no number. "more" is what
// else it does.
static NSView *writes(NSString *mine, NSString *more) {
    NSString *first = [NSString stringWithFormat:
        @"<body id=nobody><input id=mine aria-label=Mine value='%@'>", mine];
    NSString *html = [first stringByAppendingString:
        @"<input id=town aria-label=Town value=Boston><input id=count aria-label=Count value=3>"
         "<textarea aria-label=Story></textarea><p id=says>-</p><script>"
         "const [mine, town, count, says] ="
         " ['mine', 'town', 'count', 'says'].map((id) => document.getElementById(id));"
         "let heard = 'nothing';"
         "document.addEventListener('change', (change) => { heard = change.target.value; });"
         "count.addEventListener('blur', () => {"
         " if (isNaN(count.value)) setTimeout(() => count.focus(), 100); });"
         "if (mine.value) { mine.focus(); mine.setSelectionRange(5, 9); }"
         "MORE"
         "setInterval(() => {"
         " const now = [mine.value, town.value, count.value, 'heard ' + heard,"
         " 'cursor in ' + document.activeElement.id, mine.selectionStart, mine.selectionEnd].join(', ');"
         " if (says.textContent !== now) says.textContent = now; }, 50);</script>"];
    return loaded([html stringByReplacingOccurrencesOfString:@"MORE" withString:more]);
}

static NSString *const clings = @"mine.addEventListener('blur', () => setTimeout(() => mine.focus()));";

static NSString *const signs =
    @"const secret = document.createElement('input');"
     "[secret.type, secret.id, secret.value] = ['password', 'secret', 'hunter2'];"
     "secret.setAttribute('aria-label', 'Secret'); document.body.append(secret); secret.focus();";

// One above the other.
static NSStackView *stacked(NSView *field, NSView *page) {
    NSArray<NSView *> *both = @[ field, page ];
    for (NSView *each in both) [each.widthAnchor constraintEqualToConstant:500].active = YES;
    [page.heightAnchor constraintEqualToConstant:200].active = YES;
    NSStackView *stack = [NSStackView stackViewWithViews:both];
    stack.orientation = NSUserInterfaceLayoutOrientationVertical;
    return stack;
}

static NSView *address(void) {
    mine = [NSTextField textFieldWithString:begun];
    mine.accessibilityLabel = @"Mine";
    return stacked(mine, writes(@"", @""));
}

// As in a mail app: all of the page can be written in, and it has no field for that.
static NSStackView *letter(void) {
    NSTextField *subject = [NSTextField textFieldWithString:@""];
    subject.accessibilityLabel = @"Subject";
    return stacked(subject, loaded(@"<body contenteditable><p id=words>Dear Kim</p><script>"
                                    "document.body.focus();"
                                    "const words = document.getElementById('words').firstChild;"
                                    "getSelection().setBaseAndExtent(words, 5, words, 8);</script>"));
}

static NSWindow *opened(NSString *description) {
    NSArray<NSString *> *parts = [description componentsSeparatedByString:@":"];
    NSArray<NSString *> *place = [parts[1] componentsSeparatedByString:@","];
    CGFloat x = place[0].doubleValue, y = place[1].doubleValue;
    CGFloat w = place[2].doubleValue, h = place[3].doubleValue;
    // AppKit counts from the lower left corner.
    NSRect frame = NSMakeRect(x, NSMaxY(NSScreen.screens[0].frame) - y - h, w, h);
    NSWindowStyleMask style = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable
        | NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable;
    NSString *kind = parts[0];
    BOOL isPalette = [kind isEqualToString:@"palette"];
    BOOL isWhole = [kind isEqualToString:@"whole"];
    if (isWhole) frame = NSScreen.screens[0].frame;
    if (isPalette) style |= NSWindowStyleMaskUtilityWindow;
    if ([kind isEqualToString:@"fixed"]) style &= ~NSWindowStyleMaskResizable;
    if ([kind isEqualToString:@"bare"]) style = NSWindowStyleMaskTitled;
    if ([kind isEqualToString:@"picture"]) style = NSWindowStyleMaskBorderless;
    if ([kind isEqualToString:@"grey"]) style &= ~NSWindowStyleMaskClosable;
    Class class = isPalette ? NSPanel.class : isWhole ? Whole.class : NSWindow.class;
    if ([kind isEqualToString:@"text"]) class = Text.class;
    NSWindow *window = [[class alloc] initWithContentRect:frame
                                                styleMask:style
                                                  backing:NSBackingStoreBuffered
                                                    defer:NO];
    window.releasedWhenClosed = NO;
    if (isPalette) ((NSPanel *)window).floatingPanel = YES;
    if ([kind isEqualToString:@"high"]) window.level = NSScreenSaverWindowLevel;
    if ([kind isEqualToString:@"steps"]) window.resizeIncrements = NSMakeSize(90, 70);
    static Asker *asker;
    static Inside *inside;
    static Late *late;
    static Notch *notch;
    if (!asker) asker = [[Asker alloc] init];
    if (!inside) inside = [[Inside alloc] init];
    if (!late) late = [[Late alloc] init];
    if (!notch) notch = [[Notch alloc] init];
    if ([@[ @"sheet", @"question", @"last", @"hides", @"stuck" ] containsObject:kind]) window.delegate = asker;
    if ([kind isEqualToString:@"controls"]) window.contentView = controls(NO);
    if ([kind isEqualToString:@"presses"]) window.contentView = controls(YES);
    if ([kind isEqualToString:@"tiles"]) window.contentView = tiles();
    if ([kind isEqualToString:@"fields"]) window.contentView = fields();
    if ([kind isEqualToString:@"page"]) window.contentView = page();
    if ([kind isEqualToString:@"address"]) window.contentView = address();
    if ([kind isEqualToString:@"letter"]) {
        NSStackView *both = letter();
        window.contentView = both;
        [window makeFirstResponder:both.arrangedSubviews[1]];
    }
    BOOL isSignIn = [kind isEqualToString:@"signs"], isForm = isSignIn || [kind isEqualToString:@"form"];
    BOOL isClinging = [kind isEqualToString:@"clings"];
    if (isForm || isClinging || [kind isEqualToString:@"writes"]) {
        NSString *more = isSignIn ? signs : isClinging ? clings : @"";
        window.contentView = writes(isForm ? @"" : begun, more);
        [window makeFirstResponder:window.contentView];
    }
    if ([kind isEqualToString:@"inside"]) window.delegate = inside;
    if ([kind isEqualToString:@"notch"]) window.delegate = notch;
    window.title = kind;
    [window setFrame:frame display:YES];
    if ([kind isEqualToString:@"late"]) window.delegate = late;
    return window;
}

static void carryOut(NSString *order, NSMutableArray<NSWindow *> *windows) {
    NSArray<NSString *> *words = [order componentsSeparatedByString:@" "];
    NSString *verb = words[0];
    int number = words[1].intValue;
    NSWindow *window = number < (int)windows.count ? windows[number] : nil;
    if ([verb isEqualToString:@"open"]) {
        // One more window, which the word after it describes.
        [windows addObject:opened(words[1])];
        [windows.lastObject makeKeyAndOrderFront:nil];
    } else if ([verb isEqualToString:@"minimize"]) {
        [window miniaturize:nil];
    } else if ([verb isEqualToString:@"restore"]) {
        [window deminiaturize:nil];
    } else if ([verb isEqualToString:@"hide"]) {
        [NSApp hide:nil];
    } else if ([verb isEqualToString:@"close"]) {
        // The app keeps the window, as for the next time that somebody opens it.
        [window close];
    } else if ([verb isEqualToString:@"put"]) {
        // Away, until the app shows it again.
        [window orderOut:nil];
    } else if ([verb isEqualToString:@"undock"]) {
        // The app has no place in the Dock any more.
        [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
    } else if ([verb isEqualToString:@"type"]) {
        // It gets what the user types, and stays behind the others.
        [window makeKeyWindow];
    } else if ([verb isEqualToString:@"front"]) {
        // The user turns to it.
        [window makeKeyAndOrderFront:nil];
    } else if ([verb isEqualToString:@"ask"]) {
        // A sheet, as an app asks whether to save something. It gets what the user types.
        NSWindow *sheet = opened(@"asks:0,0,300,160");
        [window beginSheet:sheet completionHandler:^(NSModalResponse answer) { (void)answer; }];
        while (!sheet.isKeyWindow && isWanted()) takeAnEvent();
    } else if ([verb isEqualToString:@"answer"]) {
        // What a sheet of its asks before it closes, and then it does.
        [window endSheet:window.attachedSheet];
        [window close];
    } else if ([verb isEqualToString:@"fill"]) {
        // Full-screen mode. While the window is on its way there it goes nowhere else.
        __block BOOL isThere = NO;
        id heard = [NSNotificationCenter.defaultCenter
            addObserverForName:NSWindowDidEnterFullScreenNotification
                        object:window
                         queue:nil
                    usingBlock:^(NSNotification *note) { (void)note; isThere = YES; }];
        [window toggleFullScreen:nil];
        while (!isThere && isWanted()) takeAnEvent();
        [NSNotificationCenter.defaultCenter removeObserver:heard];
    } else if ([verb isEqualToString:@"scroll"]) {
        // The list, until this row shows.
        [list scrollRowToVisible:number];
    } else if ([verb isEqualToString:@"rename"]) {
        // The button "Save" sends something from now on.
        save.title = @"Send";
    } else if ([verb isEqualToString:@"take"]) {
        // The button "Save" out of its window. The app keeps it, as for the next time.
        [save removeFromSuperview];
    } else if ([verb isEqualToString:@"leave"]) {
        // The cursor is nowhere in it from now on.
        [window makeFirstResponder:nil];
    } else if ([verb isEqualToString:@"secret"]) {
        // The user goes on to their password.
        [window makeFirstResponder:password];
    } else if ([verb isEqualToString:@"letter"]) {
        // Says whether the user would write on in the page of it, and what is marked there.
        __block NSString *says = nil;
        if ([window.firstResponder isKindOfClass:WKWebView.class]) {
            [(WKWebView *)window.firstResponder
                evaluateJavaScript:@"document.hasFocus() + ', ' + getSelection()"
                 completionHandler:^(id now, NSError *error) {
                     says = now ? now : error.localizedDescription;
                 }];
            while (!says && isWanted()) takeAnEvent();
        }
        hear([@"cursor in the letter: " stringByAppendingString:says ?: @"no"]);
    } else if ([verb isEqualToString:@"cursor"]) {
        // Says where the user would write on in it, and how much is marked there.
        NSTextView *writes = (NSTextView *)window.firstResponder;
        BOOL isField = [writes isKindOfClass:NSTextView.class] && writes.isFieldEditor;
        NSView *there = isField ? (NSView *)writes.delegate : (NSView *)writes;
        NSRange marked = isField ? writes.selectedRange : NSMakeRange(0, 0);
        hear([NSString stringWithFormat:@"cursor in %@ at %lu, %lu", there.accessibilityLabel,
                                        (unsigned long)marked.location, (unsigned long)marked.length]);
    } else if ([verb isEqualToString:@"write"]) {
        // The user writes on in "Note".
        [note insertText:@" and stamps" replacementRange:NSMakeRange(note.string.length, 0)];
    } else if ([verb isEqualToString:@"picture"]) {
        // The app names a picture in the window before its windows, as Safari does while the user is in
        // its address field.
        NSImage *image = [NSImage imageNamed:NSImageNameFolder];
        NSImageView *picture = [NSImageView imageViewWithImage:image];
        picture.frame = NSMakeRect(20, 20, 32, 32);
        [window.contentView addSubview:picture];
        NSApp.accessibilityWindows = [@[ picture ] arrayByAddingObjectsFromArray:windows];
    } else if ([verb isEqualToString:@"animate"]) {
        // What a screen reader or a tool like it turns on: a new size then shows by and by.
        [NSApp accessibilitySetValue:@YES forAttribute:@"AXEnhancedUserInterface"];
    } else if ([verb isEqualToString:@"hang"]) {
        // For this many seconds, from the moment that there is a file "hangs".
        [NSFileManager.defaultManager createFileAtPath:file(@"hangs") contents:nil attributes:nil];
        [NSThread sleepForTimeInterval:number];
    }
}

// Presses a key or lets go of it: as if the keyboard had said so, or in the session alone.
static void press(CGEventTapLocation at, CGKeyCode key, BOOL isDown) {
    CGEventRef event = CGEventCreateKeyboardEvent(NULL, key, isDown);
    CGEventPost(at, event);
    CFRelease(event);
}

static void heard(void *nothing, AudioQueueRef queue, AudioQueueBufferRef sound,
                  const AudioTimeStamp *since, UInt32 count, const AudioStreamPacketDescription *packets) {
    (void)nothing, (void)since, (void)count, (void)packets;
    AudioQueueEnqueueBuffer(queue, sound, 0, NULL);
}

static BOOL listens(void) {
    AudioStreamBasicDescription format = {
        .mSampleRate = 16000,
        .mFormatID = kAudioFormatLinearPCM,
        .mFormatFlags = kLinearPCMFormatFlagIsSignedInteger | kLinearPCMFormatFlagIsPacked,
        .mBytesPerPacket = 2,
        .mFramesPerPacket = 1,
        .mBytesPerFrame = 2,
        .mChannelsPerFrame = 1,
        .mBitsPerChannel = 16,
    };
    AudioQueueRef queue = NULL;
    if (AudioQueueNewInput(&format, heard, NULL, NULL, NULL, 0, &queue)) return NO;
    for (int nth = 0; nth < 3; nth++) {
        AudioQueueBufferRef sound;
        if (AudioQueueAllocateBuffer(queue, 3200, &sound)) return NO;
        AudioQueueEnqueueBuffer(queue, sound, 0, NULL);
    }
    return AudioQueueStart(queue, NULL) == 0;
}

// Its folder and its windows.
static NSArray<NSString *> *given(int count, const char **arguments) {
    if (count < 2) {
        NSString *path = [NSBundle.mainBundle pathForResource:@"arguments" ofType:nil];
        NSString *lines = [NSString stringWithContentsOfFile:path encoding:NSUTF8StringEncoding error:nil];
        return [lines componentsSeparatedByString:@"\n"];
    }
    NSMutableArray<NSString *> *given = [NSMutableArray array];
    for (int nth = 1; nth < count; nth++) [given addObject:@(arguments[nth])];
    return given;
}

int main(int count, const char **arguments) {
    @autoreleasepool {
        NSArray<NSString *> *words = given(count, arguments);
        if (!words.count) return 2;
        folder = words[0];
        end = [NSDate dateWithTimeIntervalSinceNow:60];
        NSString *deed = words.count == 2 ? words[1] : nil;
        if ([deed isEqualToString:@"listen"]) {
            if (!listens()) return 1;
            while (isWanted()) [NSThread sleepForTimeInterval:0.02];
            return 0;
        }
        if ([deed isEqualToString:@"hold"]) {
            press(kCGHIDEventTap, shift, YES);
            while (isWanted()) [NSThread sleepForTimeInterval:0.02];
            press(kCGHIDEventTap, shift, NO);
            return 0;
        }
        BOOL isHand = [deed isEqualToString:@"type"];
        if (isHand || [deed isEqualToString:@"send"]) {
            CGEventTapLocation at = isHand ? kCGHIDEventTap : kCGSessionEventTap;
            for (; isWanted(); [NSThread sleepForTimeInterval:0.02]) {
                press(at, isHand ? f20 : shift, YES);
                press(at, isHand ? f20 : shift, NO);
            }
            return 0;
        }
        int process = NSProcessInfo.processInfo.processIdentifier;
        NSApplication *app = NSApplication.sharedApplication;
        [app setActivationPolicy:NSApplicationActivationPolicyRegular];
        // While it has an alert open, that has a loop of its own, and a test can fail then too.
        NSTimer *watch = [NSTimer timerWithTimeInterval:0.1 repeats:YES block:^(NSTimer *timer) {
            (void)timer;
            if (!isWanted()) exit(0);
        }];
        [NSRunLoop.mainRunLoop addTimer:watch forMode:NSRunLoopCommonModes];
        [app finishLaunching];
        [app activate];
        NSMutableArray<NSWindow *> *windows = [NSMutableArray array];
        for (NSUInteger nth = words.count - 1; nth > 0; nth--) {
            [windows insertObject:opened(words[nth]) atIndex:0];
            [windows[0] makeKeyAndOrderFront:nil];
            beginIn(windows[0]);
        }
        // A window has the cursor in its first field already, so the app heard that it left there.
        [NSFileManager.defaultManager removeItemAtPath:file(@"heard") error:nil];
        NSUInteger done = 0;
        while (isWanted()) {
            @autoreleasepool {
                takeAnEvent();
                NSString *asked = [NSString stringWithContentsOfFile:file(@"orders")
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
                [says writeToFile:file(@"state") atomically:YES encoding:NSUTF8StringEncoding error:nil];
            }
        }
    }
    return 0;
}
