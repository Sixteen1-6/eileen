// An app of our own with lists and pages of the kinds that a program finds hard to read. It never merges.
// Its arguments are its folder and then its windows, each as <kind>:<x>,<y>,<w>,<h> from the upper left corner:
//   table    200,000 rows, of which several can be chosen     tiles    a collection of 5,000 items
//   page     a page that has loaded before the window shows   late     one that gets its words 3 s after that
//   never    a view for a page that nobody ever loads         blank    about:blank
//   empty    a large view of its own without anything in it   cover    an ordinary window to lie over the others
//   hidden   one with a button for an alert that the app does not list among its windows
// "scroll <n>", "say <title>" and "front <kind>" are lines of the file "orders".
#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>

static NSString *folder;

static void heard(NSString *line) {
    NSString *path = [folder stringByAppendingPathComponent:@"journal"];
    if (![NSFileManager.defaultManager fileExistsAtPath:path]) [@"" writeToFile:path atomically:NO encoding:NSUTF8StringEncoding error:nil];
    NSFileHandle *file = [NSFileHandle fileHandleForWritingAtPath:path];
    [file seekToEndOfFile];
    [file writeData:[[line stringByAppendingString:@"\n"] dataUsingEncoding:NSUTF8StringEncoding]];
    [file closeFile];
}

@interface Tile : NSCollectionViewItem
@end
@implementation Tile
- (void)loadView {
    self.view = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 80, 40)];
    NSTextField *label = [NSTextField labelWithString:@""]; // The item itself does not keep it.
    label.frame = NSMakeRect(4, 10, 72, 20);
    [self.view addSubview:label];
    self.textField = label;
}
@end

@interface Unlisted : NSPanel
@end
@implementation Unlisted
- (BOOL)isAccessibilityElement { return NO; }
- (BOOL)canBecomeKeyWindow { return YES; }
@end

@interface Shelf : NSObject <NSTableViewDataSource, NSTableViewDelegate, NSCollectionViewDataSource, NSCollectionViewDelegate>
@end
@implementation Shelf
- (NSInteger)numberOfRowsInTableView:(NSTableView *)table { return 200000; }
- (NSView *)tableView:(NSTableView *)table viewForTableColumn:(NSTableColumn *)column row:(NSInteger)row {
    NSTextField *cell = [table makeViewWithIdentifier:@"cell" owner:self];
    if (!cell) { cell = [NSTextField labelWithString:@""]; cell.identifier = @"cell"; }
    cell.stringValue = [NSString stringWithFormat:@"Row %ld", (long)row];
    return cell;
}
- (void)tableViewSelectionDidChange:(NSNotification *)note {
    NSMutableArray *rows = [NSMutableArray array];
    [[(NSTableView *)note.object selectedRowIndexes] enumerateIndexesUsingBlock:^(NSUInteger row, BOOL *stop) { [rows addObject:@(row)]; }];
    heard([NSString stringWithFormat:@"chosen %@", [rows componentsJoinedByString:@" "]]);
}
- (NSInteger)collectionView:(NSCollectionView *)view numberOfItemsInSection:(NSInteger)section { return 5000; }
- (NSCollectionViewItem *)collectionView:(NSCollectionView *)view itemForRepresentedObjectAtIndexPath:(NSIndexPath *)path {
    NSCollectionViewItem *item = [view makeItemWithIdentifier:@"tile" forIndexPath:path];
    item.textField.stringValue = [NSString stringWithFormat:@"Tile %ld", (long)path.item];
    return item;
}
- (void)collectionView:(NSCollectionView *)view didSelectItemsAtIndexPaths:(NSSet<NSIndexPath *> *)paths { heard([NSString stringWithFormat:@"tiles chosen %lu", (unsigned long)view.selectionIndexPaths.count]); }
- (void)alert:(NSButton *)button {
    heard(@"alert");
    NSPanel *alert = [[Unlisted alloc] initWithContentRect:NSMakeRect(300, 300, 300, 120) styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
    alert.title = @"Really?"; alert.releasedWhenClosed = NO;
    alert.contentView = [NSStackView stackViewWithViews:@[ [NSButton buttonWithTitle:@"Fine" target:self action:@selector(fine:)] ]];
    [NSApp runModalForWindow:alert];
    [alert orderOut:nil];
}
- (void)fine:(id)sender { heard(@"fine"); [NSApp stopModal]; }
- (void)save:(id)sender { heard(@"save"); }
@end

static Shelf *shelf;
static NSTableView *table;

static NSView *scrolled(NSView *inside) {
    NSScrollView *scroll = [[NSScrollView alloc] init];
    scroll.documentView = inside; scroll.hasVerticalScroller = YES;
    return scroll;
}

static NSView *content(NSString *kind) {
    if ([kind isEqualToString:@"table"]) {
        table = [[NSTableView alloc] init];
        NSTableColumn *column = [[NSTableColumn alloc] initWithIdentifier:@"name"]; column.title = @"Name"; column.width = 200;
        [table addTableColumn:column];
        table.dataSource = shelf; table.delegate = shelf; table.allowsMultipleSelection = YES;
        return scrolled(table);
    }
    if ([kind isEqualToString:@"tiles"]) {
        NSCollectionView *tiles = [[NSCollectionView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
        NSCollectionViewFlowLayout *layout = [[NSCollectionViewFlowLayout alloc] init]; layout.itemSize = NSMakeSize(80, 40);
        tiles.collectionViewLayout = layout; tiles.selectable = YES; tiles.allowsMultipleSelection = YES;
        [tiles registerClass:[Tile class] forItemWithIdentifier:@"tile"];
        tiles.dataSource = shelf; tiles.delegate = shelf;
        return scrolled(tiles);
    }
    if ([@[ @"page", @"late", @"never", @"blank" ] containsObject:kind]) {
        WKWebView *page = [[WKWebView alloc] init];
        NSString *html = [NSString stringWithFormat:@"<title>The %@ page</title><h1>Some words</h1><button>Order</button>", kind];
        if ([kind isEqualToString:@"page"]) [page loadHTMLString:html baseURL:nil];
        if ([kind isEqualToString:@"blank"]) [page loadRequest:[NSURLRequest requestWithURL:[NSURL URLWithString:@"about:blank"]]];
        if ([kind isEqualToString:@"late"]) dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 3 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{ [page loadHTMLString:html baseURL:nil]; });
        return page;
    }
    if ([kind isEqualToString:@"empty"]) { NSView *view = [[NSView alloc] init]; view.accessibilityElement = YES; view.accessibilityRole = NSAccessibilityGroupRole; view.accessibilityLabel = @"A picture that says nothing"; return view; }
    if ([kind isEqualToString:@"hidden"]) return [NSStackView stackViewWithViews:@[ [NSButton buttonWithTitle:@"Ask" target:shelf action:@selector(alert:)], [NSButton buttonWithTitle:@"Save" target:shelf action:@selector(save:)] ]];
    return [NSTextField labelWithString:@"Nothing to see here"];
}

static NSUInteger done;

static void obey(NSArray<NSWindow *> *windows) {
    NSString *all = [NSString stringWithContentsOfFile:[folder stringByAppendingPathComponent:@"orders"] encoding:NSUTF8StringEncoding error:nil];
    NSArray<NSString *> *lines = [all componentsSeparatedByString:@"\n"];
    for (; done + 1 < lines.count; done++) {
        NSArray<NSString *> *words = [lines[done] componentsSeparatedByString:@" "];
        if ([words[0] isEqualToString:@"scroll"]) [table scrollRowToVisible:words[1].integerValue];
        if ([words[0] isEqualToString:@"front"]) for (NSWindow *window in windows) if ([window.title isEqualToString:words[1]]) [window makeKeyAndOrderFront:nil];
        heard([@"done " stringByAppendingString:lines[done]]);
    }
}

int main(int count, const char **arguments) {
    @autoreleasepool {
        folder = @(arguments[1]);
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        shelf = [[Shelf alloc] init];
        NSMutableArray<NSWindow *> *windows = [NSMutableArray array];
        for (int nth = 2; nth < count; nth++) {
            NSArray<NSString *> *parts = [@(arguments[nth]) componentsSeparatedByString:@":"], *place = [parts[1] componentsSeparatedByString:@","];
            CGFloat h = place[3].doubleValue;
            NSRect frame = NSMakeRect(place[0].doubleValue, NSMaxY(NSScreen.screens[0].frame) - place[1].doubleValue - h, place[2].doubleValue, h);
            NSWindow *window = [[NSWindow alloc] initWithContentRect:frame styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskResizable backing:NSBackingStoreBuffered defer:NO];
            window.title = parts[0]; window.releasedWhenClosed = NO; window.contentView = content(parts[0]);
            [window setFrame:frame display:YES];
            [window makeKeyAndOrderFront:nil];
            [windows addObject:window];
        }
        [NSTimer scheduledTimerWithTimeInterval:0.05 repeats:YES block:^(NSTimer *timer) { obey(windows); }];
        [[NSString stringWithFormat:@"%d", NSProcessInfo.processInfo.processIdentifier] writeToFile:[folder stringByAppendingPathComponent:@"pid"] atomically:YES encoding:NSUTF8StringEncoding error:nil];
        [NSApp activate];
        [NSApp run];
    }
    return 0;
}
