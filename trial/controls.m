// An app with one of each control, which writes down what it hears of. It never merges.
#import <AppKit/AppKit.h>

static NSString *journal;

static void heard(NSString *line) {
    NSFileHandle *file = [NSFileHandle fileHandleForWritingAtPath:journal];
    [file seekToEndOfFile];
    [file writeData:[[line stringByAppendingString:@"\n"] dataUsingEncoding:NSUTF8StringEncoding]];
    [file closeFile];
}

static NSArray<NSString *> *folders, *files;

@interface Tile : NSCollectionViewItem
@end
@implementation Tile
- (void)loadView { self.view = [NSTextField labelWithString:@"tile"]; self.textField = (NSTextField *)self.view; }
@end

@interface Ears : NSObject <NSCollectionViewDataSource, NSTableViewDataSource, NSTableViewDelegate, NSOutlineViewDataSource, NSOutlineViewDelegate, NSTextFieldDelegate, NSTextViewDelegate, NSComboBoxDelegate, NSTabViewDelegate, NSToolbarDelegate, NSWindowDelegate>
@end

@implementation Ears
- (void)act:(id)sender {
    NSString *value = [sender isKindOfClass:[NSControl class]] ? [(NSControl *)sender stringValue] : [sender isKindOfClass:[NSMenuItem class]] ? [(NSMenuItem *)sender title] : @"";
    heard([NSString stringWithFormat:@"action of %@ '%@'", [sender className], value]);
}
- (void)asks:(id)sender {
    heard(@"asks");
    NSAlert *alert = [[NSAlert alloc] init];
    alert.messageText = @"Do you want to go on?";
    alert.informativeText = @"This cannot be undone.";
    [alert addButtonWithTitle:@"Go On"];
    [alert addButtonWithTitle:@"Cancel"];
    [NSApp performSelector:@selector(abortModal) withObject:nil afterDelay:6 inModes:@[ NSModalPanelRunLoopMode ]];
    NSModalResponse answer = [alert runModal];
    heard([NSString stringWithFormat:@"answered %ld", (long)answer]);
}
- (void)sheets:(id)sender {
    heard(@"sheets");
    NSAlert *alert = [[NSAlert alloc] init];
    alert.messageText = @"Keep the changes?";
    [alert addButtonWithTitle:@"Keep"];
    [alert addButtonWithTitle:@"Discard"];
    [alert beginSheetModalForWindow:[(NSView *)sender window] completionHandler:^(NSModalResponse answer) { heard([NSString stringWithFormat:@"sheet answered %ld", (long)answer]); }];
}
- (void)pops:(NSView *)sender {
    heard(@"pops");
    NSPopover *popover = [[NSPopover alloc] init];
    popover.behavior = NSPopoverBehaviorTransient;
    popover.contentViewController = [[NSViewController alloc] init];
    NSStackView *stack = [NSStackView stackViewWithViews:@[ [NSTextField labelWithString:@"In the popover"], [NSButton buttonWithTitle:@"Popover Button" target:self action:@selector(act:)] ]];
    stack.orientation = NSUserInterfaceLayoutOrientationVertical;
    popover.contentViewController.view = stack;
    [popover showRelativeToRect:sender.bounds ofView:sender preferredEdge:NSRectEdgeMaxY];
}
- (NSInteger)collectionView:(NSCollectionView *)view numberOfItemsInSection:(NSInteger)section { return 500; }
- (NSCollectionViewItem *)collectionView:(NSCollectionView *)view itemForRepresentedObjectAtIndexPath:(NSIndexPath *)path {
    NSCollectionViewItem *item = [view makeItemWithIdentifier:@"tile" forIndexPath:path];
    item.textField.stringValue = [NSString stringWithFormat:@"Tile %ld", (long)path.item];
    return item;
}
- (NSInteger)numberOfRowsInTableView:(NSTableView *)table { return table.tag; }
- (NSView *)tableView:(NSTableView *)table viewForTableColumn:(NSTableColumn *)column row:(NSInteger)row {
    if ([column.identifier isEqualToString:@"Done"]) {
        return [NSButton checkboxWithTitle:@"" target:self action:@selector(act:)];
    }
    return [NSTextField labelWithString:[NSString stringWithFormat:@"%@ %ld", column.identifier, (long)row]];
}
- (void)tableViewSelectionDidChange:(NSNotification *)note { heard([NSString stringWithFormat:@"table selects %ld", (long)[(NSTableView *)note.object selectedRow]]); }
- (NSInteger)outlineView:(NSOutlineView *)outline numberOfChildrenOfItem:(id)item { return item == nil ? 3 : [item isEqual:folders[1]] ? 4 : 0; }
- (id)outlineView:(NSOutlineView *)outline child:(NSInteger)index ofItem:(id)item { return item == nil ? folders[(NSUInteger)index] : files[(NSUInteger)index]; }
- (BOOL)outlineView:(NSOutlineView *)outline isItemExpandable:(id)item { return [item isEqual:folders[1]]; }
- (NSView *)outlineView:(NSOutlineView *)outline viewForTableColumn:(NSTableColumn *)column item:(id)item { return [NSTextField labelWithString:item]; }
- (void)outlineViewSelectionDidChange:(NSNotification *)note { heard([NSString stringWithFormat:@"outline selects %ld", (long)[(NSTableView *)note.object selectedRow]]); }
- (void)outlineViewItemDidExpand:(NSNotification *)note { heard(@"outline opens"); }
- (void)controlTextDidChange:(NSNotification *)note { heard([NSString stringWithFormat:@"text of %@ changes to '%@'", [(NSView *)note.object identifier], [(NSControl *)note.object stringValue]]); }
- (void)controlTextDidEndEditing:(NSNotification *)note { heard([NSString stringWithFormat:@"text of %@ ends as '%@'", [(NSView *)note.object identifier], [(NSControl *)note.object stringValue]]); }
- (void)textDidChange:(NSNotification *)note { heard([NSString stringWithFormat:@"the text view changes to '%@'", [(NSTextView *)note.object string]]); }
- (void)comboBoxSelectionDidChange:(NSNotification *)note { heard(@"the combo box selects"); }
- (void)tabView:(NSTabView *)tabs didSelectTabViewItem:(NSTabViewItem *)item { heard([NSString stringWithFormat:@"tab %@", item.label]); }
- (void)windowDidUpdate:(NSNotification *)note {}
- (NSArray<NSToolbarItemIdentifier> *)toolbarAllowedItemIdentifiers:(NSToolbar *)bar { return @[ @"New", @"Share", NSToolbarFlexibleSpaceItemIdentifier, @"Find" ]; }
- (NSArray<NSToolbarItemIdentifier> *)toolbarDefaultItemIdentifiers:(NSToolbar *)bar { return [self toolbarAllowedItemIdentifiers:bar]; }
- (NSToolbarItem *)toolbar:(NSToolbar *)bar itemForItemIdentifier:(NSToolbarItemIdentifier)name willBeInsertedIntoToolbar:(BOOL)flag {
    if ([name isEqualToString:@"Find"]) {
        NSSearchToolbarItem *item = [[NSSearchToolbarItem alloc] initWithItemIdentifier:name];
        item.searchField.identifier = @"find-field";
        item.searchField.delegate = self;
        item.searchField.target = self;
        item.searchField.action = @selector(act:);
        return item;
    }
    NSToolbarItem *item = [[NSToolbarItem alloc] initWithItemIdentifier:name];
    item.label = name;
    item.image = [NSImage imageWithSystemSymbolName:[name isEqualToString:@"New"] ? @"plus" : @"square.and.arrow.up" accessibilityDescription:nil];
    item.target = self;
    item.action = @selector(act:);
    return item;
}
@end

static Ears *ears;

static NSScrollView *scrolled(NSView *view, CGFloat width, CGFloat height) {
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(0, 0, width, height)];
    scroll.documentView = view;
    scroll.hasVerticalScroller = YES;
    [scroll.widthAnchor constraintEqualToConstant:width].active = YES;
    [scroll.heightAnchor constraintEqualToConstant:height].active = YES;
    return scroll;
}

static NSTextField *field(NSTextField *field, NSString *identifier) {
    field.identifier = identifier;
    field.delegate = ears;
    field.target = ears;
    field.action = @selector(act:);
    [field.widthAnchor constraintEqualToConstant:220].active = YES;
    return field;
}

static NSArray<NSView *> *left(void) {
    NSButton *plain = [NSButton buttonWithTitle:@"Plain Button" target:ears action:@selector(act:)];
    NSButton *grey = [NSButton buttonWithTitle:@"Grey Button" target:ears action:@selector(act:)];
    grey.enabled = NO;
    NSButton *picture = [NSButton buttonWithImage:[NSImage imageWithSystemSymbolName:@"trash" accessibilityDescription:nil] target:ears action:@selector(act:)];
    NSButton *named = [NSButton buttonWithImage:[NSImage imageWithSystemSymbolName:@"star" accessibilityDescription:nil] target:ears action:@selector(act:)];
    named.accessibilityLabel = @"Favorite";
    named.toolTip = @"Marks it";
    named.identifier = @"favorite-button";
    NSButton *box = [NSButton checkboxWithTitle:@"Check Me" target:ears action:@selector(act:)];
    NSButton *mixed = [NSButton checkboxWithTitle:@"Half" target:ears action:@selector(act:)];
    mixed.allowsMixedState = YES;
    mixed.state = NSControlStateValueMixed;
    NSButton *toggle = [NSButton buttonWithTitle:@"Push On Off" target:ears action:@selector(act:)];
    toggle.buttonType = NSButtonTypePushOnPushOff;
    NSSwitch *sw = [[NSSwitch alloc] init];
    sw.target = ears; sw.action = @selector(act:); sw.accessibilityLabel = @"The Switch";
    NSButton *one = [NSButton radioButtonWithTitle:@"One" target:ears action:@selector(act:)];
    NSButton *two = [NSButton radioButtonWithTitle:@"Two" target:ears action:@selector(act:)];
    one.state = NSControlStateValueOn;
    NSPopUpButton *popup = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    [popup addItemsWithTitles:@[ @"Red", @"Green", @"Blue" ]];
    popup.target = ears; popup.action = @selector(act:); popup.identifier = @"colour-popup";
    NSPopUpButton *pulls = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:YES];
    [pulls addItemsWithTitles:@[ @"More", @"Copy It", @"Delete It" ]];
    pulls.target = ears; pulls.action = @selector(act:);
    NSSegmentedControl *segments = [NSSegmentedControl segmentedControlWithLabels:@[ @"Day", @"Week", @"Month" ] trackingMode:NSSegmentSwitchTrackingSelectOne target:ears action:@selector(act:)];
    segments.selectedSegment = 1;
    NSSlider *slider = [NSSlider sliderWithValue:30 minValue:0 maxValue:100 target:ears action:@selector(act:)];
    slider.accessibilityLabel = @"Loudness";
    NSStepper *stepper = [[NSStepper alloc] init];
    stepper.maxValue = 10; stepper.doubleValue = 4; stepper.target = ears; stepper.action = @selector(act:);
    NSColorWell *well = [[NSColorWell alloc] init];
    NSDatePicker *date = [[NSDatePicker alloc] init];
    date.dateValue = [NSDate dateWithTimeIntervalSince1970:1790000000]; date.target = ears; date.action = @selector(act:);
    NSButton *disclosure = [[NSButton alloc] init];
    disclosure.bezelStyle = NSBezelStyleDisclosure; disclosure.buttonType = NSButtonTypePushOnPushOff; disclosure.title = @""; disclosure.target = ears; disclosure.action = @selector(act:);
    NSButton *modal = [NSButton buttonWithTitle:@"Ask Me…" target:ears action:@selector(asks:)];
    NSButton *sheet = [NSButton buttonWithTitle:@"Sheet…" target:ears action:@selector(sheets:)];
    NSButton *pops = [NSButton buttonWithTitle:@"Popover" target:ears action:@selector(pops:)];
    return @[ plain, grey, picture, named, box, mixed, toggle, sw, one, two, popup, pulls, segments, slider, stepper, well, date, disclosure, modal, sheet, pops ];
}

static NSArray<NSView *> *middle(void) {
    NSTextField *label = [NSTextField labelWithString:@"Your name:"];
    NSTextField *name = field([[NSTextField alloc] init], @"name-field");
    NSTextField *hint = field([[NSTextField alloc] init], @"hint-field");
    hint.placeholderString = @"Where to?";
    NSTextField *secret = field([[NSSecureTextField alloc] init], @"secret-field");
    secret.stringValue = @"hunter2";
    NSTextField *fixed = field([[NSTextField alloc] init], @"fixed-field");
    fixed.stringValue = @"cannot be changed"; fixed.editable = NO;
    NSComboBox *combo = [[NSComboBox alloc] init];
    [combo addItemsWithObjectValues:@[ @"Apple", @"Pear", @"Plum" ]];
    field(combo, @"combo-field");
    NSTokenField *tokens = (NSTokenField *)field([[NSTokenField alloc] init], @"token-field");
    tokens.objectValue = @[ @"alpha", @"beta" ];
    NSTextView *text = [[NSTextView alloc] initWithFrame:NSMakeRect(0, 0, 300, 100)];
    text.string = @"A first line.\nA second line."; text.delegate = ears; text.identifier = @"long-text"; text.allowsUndo = YES;
    NSMutableAttributedString *rich = [[NSMutableAttributedString alloc] initWithString:@"Read the manual first."];
    [rich addAttribute:NSLinkAttributeName value:[NSURL URLWithString:@"https://example.com/manual"] range:NSMakeRange(9, 6)];
    NSTextView *linked = [[NSTextView alloc] initWithFrame:NSMakeRect(0, 0, 300, 40)];
    linked.editable = NO;
    [linked.textStorage setAttributedString:rich];
    NSProgressIndicator *bar = [[NSProgressIndicator alloc] init];
    bar.indeterminate = NO; bar.doubleValue = 40; [bar.widthAnchor constraintEqualToConstant:200].active = YES;
    NSLevelIndicator *level = [[NSLevelIndicator alloc] init];
    level.maxValue = 5; level.doubleValue = 3;
    NSImageView *image = [NSImageView imageViewWithImage:[NSImage imageWithSystemSymbolName:@"cloud" accessibilityDescription:@"A cloud"]];
    NSPathControl *path = [[NSPathControl alloc] init];
    path.URL = [NSURL fileURLWithPath:@"/System/Library"];
    NSBox *group = [[NSBox alloc] init];
    group.title = @"Boxed"; group.contentView = [NSStackView stackViewWithViews:@[ [NSButton checkboxWithTitle:@"In The Box" target:ears action:@selector(act:)] ]];
    NSTabView *tabs = [[NSTabView alloc] initWithFrame:NSMakeRect(0, 0, 300, 90)];
    for (NSString *title in @[ @"General", @"Advanced" ]) {
        NSTabViewItem *item = [[NSTabViewItem alloc] initWithIdentifier:title];
        item.label = title; item.view = [NSTextField labelWithString:[title stringByAppendingString:@" page"]];
        [tabs addTabViewItem:item];
    }
    tabs.delegate = ears;
    [tabs.heightAnchor constraintEqualToConstant:90].active = YES;
    [tabs.widthAnchor constraintEqualToConstant:300].active = YES;
    return @[ label, name, hint, secret, fixed, combo, tokens, scrolled(text, 300, 60), scrolled(linked, 300, 30), bar, level, image, path, group, tabs ];
}

static NSTableView *table(Class kind, NSArray<NSString *> *columns, NSInteger rows) {
    NSTableView *table = [[kind alloc] initWithFrame:NSMakeRect(0, 0, 380, 200)];
    for (NSString *name in columns) {
        NSTableColumn *column = [[NSTableColumn alloc] initWithIdentifier:name];
        column.title = name; column.width = 90;
        [table addTableColumn:column];
    }
    table.tag = rows;
    if ([table isKindOfClass:[NSOutlineView class]]) {
        ((NSOutlineView *)table).outlineTableColumn = table.tableColumns[0];
        ((NSOutlineView *)table).dataSource = ears; ((NSOutlineView *)table).delegate = ears;
    } else {
        table.dataSource = ears; table.delegate = ears;
    }
    [table reloadData];
    return table;
}

static NSArray<NSView *> *right(NSInteger rows) {
    NSTableView *many = table([NSTableView class], @[ @"Name", @"Size", @"Date", @"Done" ], rows);
    many.accessibilityLabel = @"Many Rows";
    NSTableView *few = table([NSTableView class], @[ @"Only" ], 4);
    few.headerView = nil;
    NSTableView *branches = table([NSOutlineView class], @[ @"Place" ], 0);
    [(NSOutlineView *)branches expandItem:folders[1]];
    NSCollectionView *tiles = [[NSCollectionView alloc] initWithFrame:NSMakeRect(0, 0, 380, 200)];
    NSCollectionViewFlowLayout *flow = [[NSCollectionViewFlowLayout alloc] init];
    flow.itemSize = NSMakeSize(80, 24);
    tiles.collectionViewLayout = flow;
    tiles.selectable = YES;
    tiles.dataSource = ears;
    [tiles registerClass:[Tile class] forItemWithIdentifier:@"tile"];
    tiles.accessibilityLabel = @"Tiles";
    return @[ scrolled(many, 400, 140), scrolled(few, 400, 70), scrolled(branches, 400, 110), scrolled(tiles, 400, 90) ];
}

static NSStackView *stack(NSArray<NSView *> *views) {
    NSStackView *stack = [NSStackView stackViewWithViews:views];
    stack.orientation = NSUserInterfaceLayoutOrientationVertical;
    stack.alignment = NSLayoutAttributeLeading;
    stack.spacing = 4;
    return stack;
}

int main(int count, const char **arguments) {
    @autoreleasepool {
        NSString *folder = @(arguments[1]);
        journal = [folder stringByAppendingPathComponent:@"journal"];
        [@"" writeToFile:journal atomically:NO encoding:NSUTF8StringEncoding error:nil];
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        folders = @[ @"Folder 0", @"Folder 1", @"Folder 2" ]; files = @[ @"File 0", @"File 1", @"File 2", @"File 3" ];
        ears = [[Ears alloc] init];
        NSMenu *bar = [[NSMenu alloc] init];
        for (NSString *title in @[ @"Controls", @"File", @"Edit" ]) {
            NSMenuItem *top = [bar addItemWithTitle:title action:nil keyEquivalent:@""];
            top.submenu = [[NSMenu alloc] initWithTitle:title];
            [top.submenu addItemWithTitle:[@"First of " stringByAppendingString:title] action:@selector(act:) keyEquivalent:@""].target = ears;
            [top.submenu addItemWithTitle:@"Quit" action:@selector(terminate:) keyEquivalent:@"q"];
        }
        NSApp.mainMenu = bar;
        NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(40, 40, 1100, 640) styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable backing:NSBackingStoreBuffered defer:NO];
        window.title = @"Controls"; window.releasedWhenClosed = NO; window.delegate = ears;
        NSToolbar *toolbar = [[NSToolbar alloc] initWithIdentifier:@"bar"];
        toolbar.delegate = ears; window.toolbar = toolbar;
        NSStackView *all = [NSStackView stackViewWithViews:@[ stack(left()), stack(middle()), stack(right(count > 2 ? atoi(arguments[2]) : 200)) ]];
        all.alignment = NSLayoutAttributeTop; all.spacing = 16; all.edgeInsets = NSEdgeInsetsMake(8, 8, 8, 8);
        window.contentView = all;
        [window makeKeyAndOrderFront:nil];
        [[NSString stringWithFormat:@"%d", getpid()] writeToFile:[folder stringByAppendingPathComponent:@"pid"] atomically:YES encoding:NSUTF8StringEncoding error:nil];
        [NSApp performSelector:@selector(terminate:) withObject:nil afterDelay:900];
        [NSApp run];
    }
    return 0;
}
