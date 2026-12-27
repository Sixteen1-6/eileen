// What the window server has of each window, which desktops it is on, and how soon an app is known. It never merges.
// spaces all                      the windows of the usual levels: those that show, then each that does not
// spaces time                     how long it takes to ask on which desktops those are that do not show
// spaces set <pid> <name> <0|1>   AXFullScreen or AXMinimized of the main window, or AXHidden of the app
// spaces close <pid>              presses the button that closes the main window
// spaces open <bundle> <id>       opens it, and says when the running app is known
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <dlfcn.h>
#import <libproc.h>

extern AXError _AXUIElementGetWindow(AXUIElementRef element, CGWindowID *number);
typedef int (*Connection)(void);
typedef CFArrayRef (*Spaces)(int, int, CFArrayRef);
typedef int (*Type)(int, uint64_t);
typedef uint64_t (*Active)(int);

static double now(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1e6; }
static void say(NSString *line) { puts(line.UTF8String); fflush(stdout); }
static void *find(const char *name) { void *it = dlsym(RTLD_DEFAULT, name); if (!it) say([NSString stringWithFormat:@"  there is no %s", name]); return it; }
static id ask(id element, NSString *name) {
    CFTypeRef value = NULL;
    if (element == nil) return nil;
    return AXUIElementCopyAttributeValue((__bridge AXUIElementRef)element, (__bridge CFStringRef)name, &value) == 0 ? CFBridgingRelease(value) : nil;
}
static id appOf(pid_t pid) { id app = CFBridgingRelease(AXUIElementCreateApplication(pid)); AXUIElementSetMessagingTimeout((__bridge AXUIElementRef)app, 1); return app; }
static NSString *nameOf(pid_t pid) {
    char path[4096] = { 0 };
    proc_pidpath(pid, path, sizeof path);
    NSArray *parts = [@(path) componentsSeparatedByString:@"/"];
    for (NSString *part in parts.reverseObjectEnumerator) if ([part hasSuffix:@".app"]) return part;
    return parts.lastObject;
}
static NSArray *spacesOf(NSNumber *number, int mask) {
    static Connection connection; static Spaces spaces;
    if (!connection) { connection = (Connection)find("CGSMainConnectionID"); spaces = (Spaces)find("CGSCopySpacesForWindows"); }
    return CFBridgingRelease(spaces(connection(), mask, (__bridge CFArrayRef)@[ number ]));
}
static NSString *told(NSArray *spaces) {
    static Type type;
    if (!type) type = (Type)find("CGSSpaceGetType");
    NSMutableArray *all = [NSMutableArray array];
    for (NSNumber *space in spaces) [all addObject:[NSString stringWithFormat:@"%@%@", space, type(((Connection)dlsym(RTLD_DEFAULT, "CGSMainConnectionID"))(), space.unsignedLongLongValue) == 4 ? @" (full screen)" : @""]];
    return all.count ? [all componentsJoinedByString:@", "] : @"none";
}
static BOOL isOne(NSDictionary *window) {
    int level = [window[(id)kCGWindowLayer] intValue];
    CGRect at = CGRectZero;
    CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)window[(id)kCGWindowBounds], &at);
    return (level == 0 || level == 3 || level == 8) && [window[(id)kCGWindowAlpha] doubleValue] > 0 && at.size.width >= 40 && at.size.height >= 40;
}
static NSArray *everywhere(void) { return CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionAll | kCGWindowListExcludeDesktopElements, 0)); }
static id mainOf(pid_t pid) { id app = appOf(pid), window = ask(app, @"AXMainWindow"); return window ?: [ask(app, @"AXWindows") firstObject]; }

static void all(void) {
    Active active = (Active)find("CGSGetActiveSpace");
    say([NSString stringWithFormat:@"  the desktop in sight: %llu; in front: %@", active ? active(((Connection)dlsym(RTLD_DEFAULT, "CGSMainConnectionID"))()) : 0, NSWorkspace.sharedWorkspace.frontmostApplication.localizedName]);
    NSMutableDictionary<NSNumber *, NSMutableDictionary *> *says = [NSMutableDictionary dictionary];
    NSUInteger shown = 0;
    for (NSDictionary *window in everywhere()) {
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
        shown += shows;
        say([NSString stringWithFormat:@"  %@ %@ %@ level %@ alpha %@ %@x%@ at %@,%@: its app says %@; desktops %@", shows ? @"SHOWS" : @"away ", number, nameOf(pid.intValue), window[(id)kCGWindowLayer], window[(id)kCGWindowAlpha], at[@"Width"], at[@"Height"], at[@"X"], at[@"Y"], says[pid][number] ?: (says[pid].count ? @"nothing of it" : @"of none"), told(spacesOf(number, 7))]);
    }
}
static void timed(void) {
    NSMutableArray *away = [NSMutableArray array];
    for (NSDictionary *window in everywhere()) if (isOne(window) && ![window[(id)kCGWindowIsOnscreen] boolValue]) [away addObject:window[(id)kCGWindowNumber]];
    for (int round = 0; round < 2; round += 1) {
        double from = now(), longest = 0; NSUInteger on = 0;
        for (NSNumber *number in away) { double start = now(); on += spacesOf(number, 7).count > 0; longest = MAX(longest, now() - start); }
        say([NSString stringWithFormat:@"  %lu windows away, %lu on a desktop: %.2f ms, the longest %.2f ms", (unsigned long)away.count, (unsigned long)on, now() - from, longest]);
    }
}
static NSArray *running(NSString *id) { return [NSRunningApplication runningApplicationsWithBundleIdentifier:id]; }
static void opened(NSString *bundle, NSString *id) {
    say([NSString stringWithFormat:@"  %@: %lu of it run", bundle.lastPathComponent, (unsigned long)running(id).count]);
    NSTask *task = [[NSTask alloc] init];
    NSPipe *wrong = [NSPipe pipe];
    task.executableURL = [NSURL fileURLWithPath:@"/usr/bin/open"];
    task.arguments = @[ @"-a", bundle ];
    task.environment = @{};
    task.standardError = wrong;
    double start = now(), over = 0, known = 0, front = 0;
    pid_t pid = 0;
    [task launchAndReturnError:nil];
    while (now() - start < 6000 && !(over && known && front)) @autoreleasepool {
        if (!over && !task.running) over = now() - start;
        NSRunningApplication *app = running(id).firstObject;
        if (app && !known) { known = now() - start; pid = app.processIdentifier; say([NSString stringWithFormat:@"    known as %d at %@, finished launching %d", pid, app.bundleURL.path, app.finishedLaunching]); }
        if (app && !front && app.active) front = now() - start;
        usleep(1000);
    }
    if (task.running) { [task terminate]; say(@"    open did not end"); }
    NSString *said = [[NSString alloc] initWithData:[wrong.fileHandleForReading readDataToEndOfFile] encoding:NSUTF8StringEncoding];
    say([NSString stringWithFormat:@"    open over after %.0f ms (%d), known after %.0f, active after %.0f; %lu of it run %@", over, task.running ? -1 : task.terminationStatus, known, front, (unsigned long)running(id).count, [said stringByTrimmingCharactersInSet:NSCharacterSet.newlineCharacterSet]]);
}

int main(int count, const char **arguments) {
    @autoreleasepool {
        NSString *what = count > 1 ? @(arguments[1]) : @"all";
        if ([what isEqualToString:@"all"]) all();
        else if ([what isEqualToString:@"time"]) timed();
        else if ([what isEqualToString:@"open"]) opened(@(arguments[2]), @(arguments[3]));
        else if ([what isEqualToString:@"close"]) {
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
