// What an app does with a text that was put into it without the keyboard, and what its windows are. It never merges.
// apps <pid> menu <title>   presses the item of its menus that is called that
// apps <pid> fields         the fields of its windows
// apps <pid> holds <text>   where in its windows this text stands
// apps <pid> quit           asks it to end, as the user does, and waits for that for 10 s at most
// apps <pid> windows        its windows, by what it says and by what the window server has of it
// apps <pid> sheet          the buttons of its sheets, and presses the one that says no
// apps <pid> all            every text in its windows
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#include <signal.h>

extern AXError _AXUIElementGetWindow(AXUIElementRef element, CGWindowID *number);

static double now(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1e6; }
static void say(NSString *line) { puts(line.UTF8String); fflush(stdout); }
static AXError why;
static id ask(id element, NSString *name) {
    CFTypeRef value = NULL;
    if (element == nil) return nil;
    why = AXUIElementCopyAttributeValue((__bridge AXUIElementRef)element, (__bridge CFStringRef)name, &value);
    return why == 0 ? CFBridgingRelease(value) : nil;
}
static NSString *brief(id value) {
    if (value == nil) return @"nothing";
    NSString *all = [[value description] stringByReplacingOccurrencesOfString:@"\n" withString:@"\\n"];
    return [NSString stringWithFormat:@"'%@'", all.length > 60 ? [all substringToIndex:60] : all];
}
static NSString *frame(id element) {
    id at = ask(element, @"AXPosition"), as = ask(element, @"AXSize");
    CGPoint p = { -1, -1 }; CGSize s = { -1, -1 };
    if (at) AXValueGetValue((__bridge AXValueRef)at, kAXValueTypeCGPoint, &p);
    if (as) AXValueGetValue((__bridge AXValueRef)as, kAXValueTypeCGSize, &s);
    return [NSString stringWithFormat:@"%g,%g %gx%g", p.x, p.y, s.width, s.height];
}
static BOOL settable(id element, NSString *name) {
    Boolean is = false;
    return AXUIElementIsAttributeSettable((__bridge AXUIElementRef)element, (__bridge CFStringRef)name, &is) == 0 && is;
}
static id item(id holder, NSString *title, NSUInteger depth) {
    for (id child in ask(holder, @"AXChildren")) {
        if ([ask(child, @"AXRole") isEqual:@"AXMenuItem"] && [ask(child, @"AXTitle") isEqual:title]) return child;
        id found = depth < 6 ? item(child, title, depth + 1) : nil;
        if (found) return found;
    }
    return nil;
}
static NSUInteger walked;
static void walk(id element, NSUInteger depth, void (^each)(id)) {
    if (depth > 40 || walked > 3000) return;
    walked += 1;
    each(element);
    for (id child in ask(element, @"AXChildren")) walk(child, depth + 1, each);
}

int main(int count, const char **arguments) {
    @autoreleasepool {
        pid_t pid = atoi(arguments[1]);
        id app = CFBridgingRelease(AXUIElementCreateApplication(pid));
        AXUIElementSetMessagingTimeout((__bridge AXUIElementRef)app, 5);
        NSString *what = @(arguments[2]);
        if ([what isEqualToString:@"menu"]) {
            id found = item(ask(app, @"AXMenuBar"), @(arguments[3]), 0);
            if (found == nil) { say([NSString stringWithFormat:@"  no item '%s' in its menus", arguments[3]]); return 1; }
            say([NSString stringWithFormat:@"  item '%s' (enabled %@): %d", arguments[3], ask(found, @"AXEnabled"), AXUIElementPerformAction((__bridge AXUIElementRef)found, kAXPressAction)]);
            return 0;
        }
        if ([what isEqualToString:@"fields"] || [what isEqualToString:@"holds"]) {
            NSString *text = count > 3 ? @(arguments[3]) : nil;
            for (id window in ask(app, @"AXWindows")) {
                NSString *title = brief(ask(window, @"AXTitle"));
                walk(window, 0, ^(id element) {
                    NSString *role = ask(element, @"AXRole");
                    id value = ask(element, @"AXValue");
                    BOOL isField = [@[ @"AXTextField", @"AXTextArea", @"AXComboBox" ] containsObject:role ?: @""];
                    if (text == nil && !isField) return;
                    if (text != nil) {
                        BOOL has = NO;
                        for (NSString *name in @[ @"AXValue", @"AXTitle", @"AXDescription" ]) { id it = ask(element, name); has |= [it isKindOfClass:NSString.class] && [it containsString:text]; }
                        if (!has) return;
                    }
                    say([NSString stringWithFormat:@"    %@ in %@: %@ '%@' holds %@, settable %d, focused %@", role, title, ask(element, @"AXSubrole") ?: @"", ask(element, @"AXDescription") ?: ask(element, @"AXPlaceholderValue") ?: ask(element, @"AXIdentifier") ?: @"", brief(value), settable(element, @"AXValue"), ask(element, @"AXFocused")]);
                });
            }
            say([NSString stringWithFormat:@"    of %lu elements", (unsigned long)walked]);
            return 0;
        }
        if ([what isEqualToString:@"all"]) {
            for (id window in ask(app, @"AXWindows")) walk(window, 0, ^(id element) {
                NSMutableArray *says = [NSMutableArray array];
                for (NSString *name in @[ @"AXTitle", @"AXDescription", @"AXValue" ]) { id it = ask(element, name); if ([it isKindOfClass:NSString.class] && [it length]) [says addObject:brief(it)]; }
                if (says.count) say([NSString stringWithFormat:@"    %@ %@", ask(element, @"AXRole"), [says componentsJoinedByString:@" "]]);
            });
            return 0;
        }
        if ([what isEqualToString:@"sheet"]) {
            __block id no = nil;
            for (id window in ask(app, @"AXWindows")) for (id part in ask(window, @"AXChildren")) {
                if (![ask(part, @"AXRole") isEqual:@"AXSheet"]) continue;
                walk(part, 0, ^(id element) {
                    if (![ask(element, @"AXRole") isEqual:@"AXButton"]) return;
                    NSString *title = ask(element, @"AXTitle") ?: ask(element, @"AXDescription") ?: @"";
                    say([NSString stringWithFormat:@"    its sheet has the button %@", brief(title)]);
                    if ([@[ @"Not Now", @"Cancel", @"Later", @"Close", @"Skip", @"No", @"Don\u2019t Turn On", @"Maybe Later" ] containsObject:title]) no = element;
                });
            }
            if (no) say([NSString stringWithFormat:@"    pressed: %d", AXUIElementPerformAction((__bridge AXUIElementRef)no, kAXPressAction)]);
            return 0;
        }
        if ([what isEqualToString:@"quit"]) {
            double from = now();
            BOOL is = [[NSRunningApplication runningApplicationWithProcessIdentifier:pid] terminate];
            while (kill(pid, 0) == 0 && now() - from < 10000) usleep(50000);
            BOOL runs = kill(pid, 0) == 0;
            say([NSString stringWithFormat:@"  asked to end (%d): %@ after %.0f ms", is, runs ? @"it still runs" : @"it has ended", now() - from]);
            if (runs) for (id window in ask(app, @"AXWindows")) for (id part in ask(window, @"AXChildren")) if ([ask(part, @"AXRole") isEqual:@"AXSheet"]) say(@"    it asks something in a sheet");
            return runs;
        }
        for (id window in ask(app, @"AXWindows")) {
            CGWindowID number = 0;
            AXError error = _AXUIElementGetWindow((__bridge AXUIElementRef)window, &number);
            NSArray *holds = ask(window, @"AXChildren");
            NSMutableArray *roles = [NSMutableArray array];
            for (id each in holds) [roles addObject:[NSString stringWithFormat:@"%@%@", ask(each, @"AXRole"), ask(each, @"AXSubrole") ? [@"/" stringByAppendingString:ask(each, @"AXSubrole")] : @""]];
            say([NSString stringWithFormat:@"  says: %u (%d) %@ %@/%@ at %@, main %@, focused %@, holds %lu: %@", number, error, brief(ask(window, @"AXTitle")), ask(window, @"AXRole"), ask(window, @"AXSubrole"), frame(window), ask(window, @"AXMain"), ask(window, @"AXFocused"), (unsigned long)holds.count, [roles componentsJoinedByString:@" "]]);
        }
        for (NSString *name in @[ @"AXMainWindow", @"AXFocusedWindow" ]) { CGWindowID number = 0; id window = ask(app, name); if (window) _AXUIElementGetWindow((__bridge AXUIElementRef)window, &number); say([NSString stringWithFormat:@"  %@: %u", name, number]); }
        for (NSDictionary *window in CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionAll, 0))) {
            if ([window[(id)kCGWindowOwnerPID] intValue] != pid) continue;
            NSDictionary *at = window[(id)kCGWindowBounds];
            say([NSString stringWithFormat:@"  has: %@ %@ level %@ at %@,%@ %@x%@ alpha %@%@", window[(id)kCGWindowNumber], brief(window[(id)kCGWindowName]), window[(id)kCGWindowLayer], at[@"X"], at[@"Y"], at[@"Width"], at[@"Height"], window[(id)kCGWindowAlpha], window[(id)kCGWindowIsOnscreen] ? @", on the screen" : @""]);
        }
    }
    return 0;
}
