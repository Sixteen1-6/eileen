// What the window server has of each window: which desktops it is on, its parent and its marks. It never merges.
// spaces all [file]               the windows of the usual levels: those that show, then each that does not.
//                                 The file names some of them: lines of a number and a name
// spaces own <seconds> <file>     opens windows of its own of every kind, and writes their numbers into the file
// spaces alert|save <seconds> <file>  an ordinary window and a question that its app waits for: an alert, or the
//                                 panel in which the user says where to save. It writes their numbers into the file
// spaces set <pid> <name> <0|1>   AXFullScreen or AXMinimized of the main window, or AXHidden of the app
// spaces close <pid>              presses the button that closes the main window
// spaces slow <seconds> <app> …   how long what a list of windows asks takes, while these apps are opened
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <dlfcn.h>
#import <libproc.h>

extern AXError _AXUIElementGetWindow(AXUIElementRef element, CGWindowID *number);
typedef int (*Connection)(void);
typedef CFArrayRef (*Spaces)(int, int, CFArrayRef);
typedef CFArrayRef (*Displays)(int);
typedef CFTypeRef (*Query)(int, CFArrayRef, int);
typedef CFTypeRef (*Result)(CFTypeRef);
typedef bool (*Advance)(CFTypeRef);
typedef uint32_t (*Number)(CFTypeRef);
typedef uint64_t (*Marks)(CFTypeRef);

static double now(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1e6; }
static void say(NSString *line) { @synchronized (@"say") { puts(line.UTF8String); fflush(stdout); } }
static void *find(const char *name) {
    void *it = dlsym(RTLD_DEFAULT, name);
    if (!it) say([NSString stringWithFormat:@"  there is no %s", name]);
    return it;
}
static int connection(void) {
    static Connection it;
    if (!it) it = (Connection)find("CGSMainConnectionID");
    return it();
}
static id ask(id element, NSString *name) {
    CFTypeRef value = NULL;
    if (element == nil) return nil;
    return AXUIElementCopyAttributeValue((__bridge AXUIElementRef)element, (__bridge CFStringRef)name, &value) == 0 ? CFBridgingRelease(value) : nil;
}
static id appOf(pid_t pid) {
    id app = CFBridgingRelease(AXUIElementCreateApplication(pid));
    AXUIElementSetMessagingTimeout((__bridge AXUIElementRef)app, 1);
    return app;
}
static NSString *nameOf(pid_t pid) {
    char path[4096] = { 0 };
    proc_pidpath(pid, path, sizeof path);
    NSArray *parts = [@(path) componentsSeparatedByString:@"/"];
    for (NSString *part in parts.reverseObjectEnumerator) if ([part hasSuffix:@".app"]) return part;
    return parts.lastObject;
}
static NSString *desktops(NSNumber *number, int mask) {
    static Spaces spaces;
    if (!spaces) spaces = (Spaces)find("CGSCopySpacesForWindows");
    NSArray *all = CFBridgingRelease(spaces(connection(), mask, (__bridge CFArrayRef)@[ number ]));
    return all.count ? [all componentsJoinedByString:@"+"] : @"none";
}
// The parent and the marks of each window, by its number.
static NSDictionary *marks(NSArray *numbers) {
    static Query query; static Result result; static Advance advance; static Number number, parent, level; static Marks tags, attributes;
    if (!query) {
        query = (Query)find("SLSWindowQueryWindows"); result = (Result)find("SLSWindowQueryResultCopyWindows"); advance = (Advance)find("SLSWindowIteratorAdvance");
        number = (Number)find("SLSWindowIteratorGetWindowID"); parent = (Number)find("SLSWindowIteratorGetParentID"); level = (Number)find("SLSWindowIteratorGetLevel");
        tags = (Marks)find("SLSWindowIteratorGetTags"); attributes = (Marks)find("SLSWindowIteratorGetAttributes");
    }
    NSMutableDictionary *all = [NSMutableDictionary dictionary];
    CFTypeRef asked = query(connection(), (__bridge CFArrayRef)numbers, (int)numbers.count);
    if (!asked) { say(@"  the query has no answer"); return all; }
    CFTypeRef each = result(asked);
    while (each && advance(each)) {
        unsigned long long tag = tags(each), attribute = attributes(each);
        bool isOne = parent(each) == 0 && ((attribute & 2) || (tag & 0x400000000000000)) && ((tag & 1) || ((tag & 2) && (tag & 0x80000000)));
        all[@(number(each))] = [NSString stringWithFormat:@"%@ parent %u attributes %llx tags %llx", isOne ? @"ONE" : @"no ", parent(each), attribute, tag];
    }
    if (each) CFRelease(each);
    CFRelease(asked);
    return all;
}
static NSString *inSight(void) {
    static Displays displays;
    if (!displays) displays = (Displays)find("CGSCopyManagedDisplaySpaces");
    NSMutableArray *all = [NSMutableArray array];
    for (NSDictionary *display in CFBridgingRelease(displays(connection()))) {
        NSDictionary *now = display[@"Current Space"];
        [all addObject:[NSString stringWithFormat:@"%@ (id64 %@, type %@) of %lu", now[@"ManagedSpaceID"], now[@"id64"], now[@"type"], (unsigned long)[display[@"Spaces"] count]]];
    }
    return [all componentsJoinedByString:@", "];
}
static BOOL isOne(NSDictionary *window) {
    int level = [window[(id)kCGWindowLayer] intValue];
    CGRect at = CGRectZero;
    CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)window[(id)kCGWindowBounds], &at);
    return (level == 0 || level == 3 || level == 8) && [window[(id)kCGWindowAlpha] doubleValue] > 0 && at.size.width >= 40 && at.size.height >= 40;
}
static NSArray *everywhere(void) { return CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionAll | kCGWindowListExcludeDesktopElements, 0)); }
static id mainOf(pid_t pid) { id app = appOf(pid), window = ask(app, @"AXMainWindow"); return window ?: [ask(app, @"AXWindows") firstObject]; }

static void all(NSString *file) {
    NSMutableDictionary *names = [NSMutableDictionary dictionary];
    for (NSString *line in [[NSString stringWithContentsOfFile:file ?: @"/dev/null" encoding:NSUTF8StringEncoding error:nil] componentsSeparatedByString:@"\n"]) {
        NSRange space = [line rangeOfString:@" "];
        if (space.length) names[@([line intValue])] = [line substringFromIndex:space.location];
    }
    say([NSString stringWithFormat:@"  in sight: %@; in front: %@", inSight(), NSWorkspace.sharedWorkspace.frontmostApplication.localizedName]);
    NSMutableDictionary<NSNumber *, NSMutableDictionary *> *says = [NSMutableDictionary dictionary];
    NSMutableArray *numbers = [NSMutableArray array];
    NSArray *windows = everywhere();
    for (NSDictionary *window in windows) if (isOne(window)) [numbers addObject:window[(id)kCGWindowNumber]];
    double from = now();
    NSDictionary *marked = marks(numbers);
    double took = now() - from;
    for (NSDictionary *window in windows) {
        if (!isOne(window)) continue;
        NSNumber *pid = window[(id)kCGWindowOwnerPID], *number = window[(id)kCGWindowNumber];
        if (!says[pid]) {
            says[pid] = [NSMutableDictionary dictionary];
            for (id named in ask(appOf(pid.intValue), @"AXWindows")) {
                CGWindowID it = 0;
                _AXUIElementGetWindow((__bridge AXUIElementRef)named, &it);
                says[pid][@(it)] = [NSString stringWithFormat:@"'%@'%@", ask(named, @"AXTitle"), [ask(named, @"AXMinimized") boolValue] ? @" minimized" : @""];
            }
        }
        NSDictionary *at = window[(id)kCGWindowBounds];
        BOOL shows = [window[(id)kCGWindowIsOnscreen] boolValue];
        NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:pid.intValue];
        NSString *said = says[pid][number] ?: (says[pid].count ? @"nothing of it" : @"of none");
        say([NSString stringWithFormat:@"  %@ %@ %@%@%@ level %@ %@x%@: its app says %@; desktops %@ (5: %@, 6: %@); %@", shows ? @"SHOWS" : @"away ", number, nameOf(pid.intValue), names[number] ?: @"", app.activationPolicy == NSApplicationActivationPolicyRegular ? @"" : @" (a helper)", window[(id)kCGWindowLayer], at[@"Width"], at[@"Height"], said, desktops(number, 7), desktops(number, 5), desktops(number, 6), marked[number]]);
    }
    say([NSString stringWithFormat:@"  the marks of %lu windows took %.2f ms", (unsigned long)numbers.count, took]);
}

static NSMutableArray *kept;
static NSWindow *window(Class kind, NSString *title, NSUInteger style, CGFloat x, CGFloat y) {
    NSWindow *one = [[kind alloc] initWithContentRect:NSMakeRect(x, y, 260, 140) styleMask:style backing:NSBackingStoreBuffered defer:NO];
    one.title = title;
    one.releasedWhenClosed = NO;
    [kept addObject:one];
    return one;
}
// Says each time that what the window server has of a window changes.
static void follow(NSWindow *one) {
    NSNumber *number = @(one.windowNumber);
    NSString *title = one.title;
    double from = now();
    [NSThread detachNewThreadWithBlock:^{
        NSString *last = @"";
        while (now() - from < 9000) @autoreleasepool {
            NSString *is = [NSString stringWithFormat:@"desktops %@; %@", desktops(number, 7), marks(@[ number ])[number]];
            if (![is isEqualToString:last]) say([NSString stringWithFormat:@"  %@ after %.0f ms: %@", title, now() - from, is]);
            last = is;
            usleep(10000);
        }
    }];
}
static void own(double seconds, NSString *file) {
    [NSApplication sharedApplication];
    [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
    kept = [NSMutableArray array];
    NSUInteger usual = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable;
    NSUInteger utility = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskUtilityWindow;
    NSWindow *plain = window(NSWindow.class, @"plain", usual, 100, 500), *away = window(NSWindow.class, @"ordered out", usual, 400, 500), *closed = window(NSWindow.class, @"closed", usual, 700, 500);
    NSWindow *minimized = window(NSWindow.class, @"minimized", usual, 100, 300), *asks = window(NSWindow.class, @"has a sheet", usual, 400, 300), *parent = window(NSWindow.class, @"has a child", usual, 700, 300);
    NSWindow *never = window(NSWindow.class, @"never shown", usual, 100, 100), *picture = window(NSWindow.class, @"picture", NSWindowStyleMaskBorderless, 400, 100);
    NSPanel *hides = (NSPanel *)window(NSPanel.class, @"panel that hides", utility, 700, 100), *stays = (NSPanel *)window(NSPanel.class, @"panel that stays", utility | NSWindowStyleMaskNonactivatingPanel, 700, 200);
    NSWindow *sheet = window(NSWindow.class, @"sheet", NSWindowStyleMaskTitled, 0, 0), *child = window(NSWindow.class, @"child", NSWindowStyleMaskBorderless, 720, 320);
    hides.floatingPanel = YES; hides.hidesOnDeactivate = YES; stays.floatingPanel = YES; stays.hidesOnDeactivate = NO;
    for (NSWindow *one in @[ plain, away, closed, minimized, asks, parent, picture, hides, stays ]) [one orderFront:nil];
    [parent addChildWindow:child ordered:NSWindowAbove];
    [asks beginSheet:sheet completionHandler:^(NSModalResponse answer) { }];
    NSPopover *popover = [[NSPopover alloc] init];
    NSViewController *inside = [[NSViewController alloc] init];
    inside.view = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 120, 60)];
    popover.contentViewController = inside; popover.behavior = NSPopoverBehaviorApplicationDefined;
    [plain makeKeyAndOrderFront:nil];
    [NSApp activateIgnoringOtherApps:YES];
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC), dispatch_get_main_queue(), ^{
        [popover showRelativeToRect:NSMakeRect(20, 20, 40, 20) ofView:plain.contentView preferredEdge:NSRectEdgeMaxY];
        [minimized miniaturize:nil];
        NSMutableString *lines = [NSMutableString string];
        for (NSWindow *one in kept) [lines appendFormat:@"%ld %@\n", (long)one.windowNumber, one.title];
        [lines appendFormat:@"%ld popover\n", (long)inside.view.window.windowNumber];
        [lines writeToFile:file atomically:YES encoding:NSUTF8StringEncoding error:nil];
        follow(away); follow(closed);
    });
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{ [away orderOut:nil]; [closed close]; });
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(seconds * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{ exit(0); });
    [NSApp run];
}

// An ordinary window, and a question that its app waits for.
static void asks(double seconds, NSString *file, BOOL saves) {
    [NSApplication sharedApplication];
    [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
    kept = [NSMutableArray array];
    NSUInteger usual = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable;
    NSWindow *plain = window(NSWindow.class, @"plain", usual, 100, saves ? 200 : 500);
    [plain makeKeyAndOrderFront:nil];
    [NSApp activateIgnoringOtherApps:YES];
    NSAlert *alert = [[NSAlert alloc] init];
    alert.messageText = @"Really?";
    [alert addButtonWithTitle:@"OK"];
    NSSavePanel *panel = saves ? [NSSavePanel savePanel] : nil;
    // Also while the question has its own loop.
    void (^later)(double, void (^)(void)) = ^(double after, void (^what)(void)) {
        NSTimer *timer = [NSTimer timerWithTimeInterval:after repeats:NO block:^(NSTimer *it) { what(); }];
        [NSRunLoop.mainRunLoop addTimer:timer forMode:NSRunLoopCommonModes];
    };
    later(seconds, ^{ exit(0); });
    later(3, ^{
        NSWindow *asked = saves ? (NSWindow *)panel : alert.window;
        NSString *lines = [NSString stringWithFormat:@"%ld beside\n%ld the %@\n", (long)plain.windowNumber, (long)asked.windowNumber, saves ? @"save panel" : @"alert"];
        [lines writeToFile:file atomically:YES encoding:NSUTF8StringEncoding error:nil];
    });
    later(1, ^{ if (saves) [panel runModal]; else [alert runModal]; });
    [NSApp run];
}

// Asks over and over on a thread of its own, and says when an answer took long.
static void over(NSString *what, double seconds, double long_, void (^question)(void)) {
    double from = now();
    [NSThread detachNewThreadWithBlock:^{
        double longest = 0; NSUInteger count = 0;
        while (now() - from < seconds * 1000) @autoreleasepool {
            double start = now();
            question();
            double took = now() - start;
            if (took > long_) say([NSString stringWithFormat:@"    %@: asked at %.0f ms, answered after %.0f ms", what, start - from, took]);
            longest = MAX(longest, took); count += 1;
            usleep(50000);
        }
        say([NSString stringWithFormat:@"  %@: %lu times, at most %.0f ms", what, (unsigned long)count, longest]);
    }];
}
static NSArray *owners(void) {
    NSMutableOrderedSet *pids = [NSMutableOrderedSet orderedSet];
    for (NSDictionary *window in everywhere()) if (isOne(window)) [pids addObject:window[(id)kCGWindowOwnerPID]];
    return pids.array;
}
static void slow(double seconds, NSArray<NSString *> *apps) {
    typedef int16_t (*Front)(void *);
    Front front = (Front)find("GetFrontProcess");
    over(@"the window list", seconds, 100, ^{ everywhere(); });
    over(@"the process in front", seconds, 100, ^{ uint32_t it[2]; front(it); });
    over(@"who opens addresses", seconds, 100, ^{ CFBridgingRelease(LSCopyAllHandlersForURLScheme(CFSTR("https"))); });
    over(@"who opens pages", seconds, 100, ^{ CFBridgingRelease(LSCopyAllRoleHandlersForContentType(CFSTR("public.html"), kLSRolesViewer)); });
    over(@"what the apps are", seconds, 100, ^{ for (NSNumber *pid in owners()) { NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:pid.intValue]; (void)app.bundleIdentifier; (void)app.activationPolicy; } });
    over(@"which apps run by a name", seconds, 100, ^{ (void)[NSRunningApplication runningApplicationsWithBundleIdentifier:@"com.apple.dt.Xcode"]; });
    over(@"the desktops", seconds, 100, ^{ for (NSDictionary *window in everywhere()) if (isOne(window)) desktops(window[(id)kCGWindowNumber], 7); });
    over(@"the marks", seconds, 100, ^{ NSMutableArray *all = [NSMutableArray array]; for (NSDictionary *window in everywhere()) if (isOne(window)) [all addObject:window[(id)kCGWindowNumber]]; marks(all); });
    over(@"every app's windows, at most a second each", seconds, 1000, ^{ for (NSNumber *pid in owners()) { double start = now(); ask(appOf(pid.intValue), @"AXWindows"); double took = now() - start; if (took > 300) say([NSString stringWithFormat:@"    %@ answered for its windows after %.0f ms", nameOf(pid.intValue), took]); } });
    double from = now();
    for (NSString *app in apps) {
        sleep(1);
        NSTask *task = [[NSTask alloc] init];
        task.executableURL = [NSURL fileURLWithPath:@"/usr/bin/open"];
        task.arguments = @[ @"-a", app ];
        double start = now();
        [task launchAndReturnError:nil];
        while (task.running && now() - start < 9000) usleep(5000);
        say([NSString stringWithFormat:@"  %@ asked for at %.0f ms, open over after %.0f", app.lastPathComponent, start - from, now() - start]);
        sleep(8);
    }
    while (now() - from < (seconds + 5) * 1000) usleep(100000);
}

int main(int count, const char **arguments) {
    @autoreleasepool {
        NSString *what = count > 1 ? @(arguments[1]) : @"all";
        if ([what isEqualToString:@"all"]) all(count > 2 ? @(arguments[2]) : nil);
        else if ([what isEqualToString:@"own"]) own(atof(arguments[2]), @(arguments[3]));
        else if ([what isEqualToString:@"alert"] || [what isEqualToString:@"save"]) asks(atof(arguments[2]), @(arguments[3]), [what isEqualToString:@"save"]);
        else if ([what isEqualToString:@"slow"]) {
            NSMutableArray *apps = [NSMutableArray array];
            for (int nth = 3; nth < count; nth += 1) [apps addObject:@(arguments[nth])];
            slow(atof(arguments[2]), apps);
        } else if ([what isEqualToString:@"close"]) {
            id window = mainOf(atoi(arguments[2]));
            say([NSString stringWithFormat:@"  close '%@': %d", ask(window, @"AXTitle"), AXUIElementPerformAction((__bridge AXUIElementRef)ask(window, @"AXCloseButton"), kAXPressAction)]);
        } else if ([what isEqualToString:@"set"]) {
            pid_t pid = atoi(arguments[2]);
            NSString *name = @(arguments[3]);
            id element = [name isEqualToString:@"AXHidden"] ? appOf(pid) : mainOf(pid);
            AXError error = AXUIElementSetAttributeValue((__bridge AXUIElementRef)element, (__bridge CFStringRef)name, atoi(arguments[4]) ? kCFBooleanTrue : kCFBooleanFalse);
            say([NSString stringWithFormat:@"  %@ of %@ '%@' to %s: %d", name, nameOf(pid), ask(element, @"AXTitle"), arguments[4], error]);
        }
    }
    return 0;
}
