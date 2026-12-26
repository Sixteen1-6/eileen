// Looks at the parts of an app's windows without any code of Eileen's. It never merges.
// parts <pid> hollow <ms>        the large parts of its windows that hold nothing, and how they fill
// parts <pid> rows               each table and list, with how many it says it has and shows
// parts <pid> choose <ways> <n>… chooses rows of its first table, one after the other: s by AXSelected, r by AXSelectedRows
// parts <pid> windows            its windows, and the ones that it calls its main and focused ones
// parts <pid> names              what the elements say that an app names for others as their labels
// parts <pid> lists              what copying the parts of its lists gives, and how long it takes
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>

static double now(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1e6; }
static void say(NSString *line) { puts(line.UTF8String); fflush(stdout); }

static id ask(id element, NSString *name) {
    CFTypeRef value = NULL;
    if (element == nil) return nil;
    return AXUIElementCopyAttributeValue((__bridge AXUIElementRef)element, (__bridge CFStringRef)name, &value) == 0 ? CFBridgingRelease(value) : nil;
}

static AXError set(id element, NSString *name, id value) {
    return AXUIElementSetAttributeValue((__bridge AXUIElementRef)element, (__bridge CFStringRef)name, (__bridge CFTypeRef)value);
}

static BOOL settable(id element, NSString *name) {
    Boolean is = false;
    return AXUIElementIsAttributeSettable((__bridge AXUIElementRef)element, (__bridge CFStringRef)name, &is) == 0 && is;
}

static NSString *count(id element, NSString *name) {
    CFIndex count = -1;
    double from = now();
    AXError error = AXUIElementGetAttributeValueCount((__bridge AXUIElementRef)element, (__bridge CFStringRef)name, &count);
    return error ? [NSString stringWithFormat:@"%@ %d", name, error] : [NSString stringWithFormat:@"%@ %ld in %.1f ms", name, count, now() - from];
}

static CGSize size(id element) {
    id box = ask(element, @"AXSize");
    CGSize size = CGSizeZero;
    if (box) AXValueGetValue((__bridge AXValueRef)box, kAXValueTypeCGSize, &size);
    return size;
}

static NSString *role(id element) {
    NSString *role = ask(element, @"AXRole");
    return [role hasPrefix:@"AX"] ? [role substringFromIndex:2] : role ?: @"?";
}

static NSString *texts(id element, NSUInteger depth) {
    id value = [role(element) isEqualToString:@"StaticText"] ? ask(element, @"AXValue") : nil;
    if (value) return [value description];
    NSMutableArray *all = [NSMutableArray array];
    if (depth < 5) for (id child in ask(element, @"AXChildren")) { NSString *text = texts(child, depth + 1); if (text.length) [all addObject:text]; }
    return [all componentsJoinedByString:@" "];
}

static NSUInteger counted(id element, NSUInteger depth, NSMutableString *path) {
    if (depth > 30) return 0;
    NSUInteger all = 0;
    for (id child in ask(element, @"AXChildren")) {
        if (all == 0 && path && depth < 5) [path appendFormat:@" > %@", role(child)];
        all += 1 + counted(child, depth + 1, all == 0 ? path : nil);
        if (all > 400) break;
    }
    return all;
}

static NSUInteger walked;

static void hollow(id element, NSUInteger depth, NSMutableArray *found) {
    if (depth > 40 || walked > 3000) return;
    walked += 1;
    NSString *is = role(element);
    if ([@[ @"Table", @"Outline", @"List", @"ScrollBar", @"Menu", @"PopUpButton" ] containsObject:is]) return;
    NSArray *holds = ask(element, @"AXChildren");
    CGSize all = size(element);
    if (holds.count == 0 && all.width >= 100 && all.height >= 100) {
        CFArrayRef names = NULL;
        double from = now();
        AXError error = AXUIElementCopyParameterizedAttributeNames((__bridge AXUIElementRef)element, &names);
        NSArray *asks = names ? CFBridgingRelease(names) : @[];
        say([NSString stringWithFormat:@"  holds nothing: %@ '%@' #'%@' %gx%g, %lu deep, answers (%d, %.1f ms) %@", is, ask(element, @"AXDescription") ?: @"", ask(element, @"AXIdentifier") ?: @"", all.width, all.height, (unsigned long)depth, error, now() - from, [asks componentsJoinedByString:@" "]]);
        [found addObject:element];
    }
    if ([is isEqualToString:@"WebArea"]) { say([NSString stringWithFormat:@"  a page: '%@' with %lu below", ask(element, @"AXTitle") ?: @"", (unsigned long)counted(element, 0, nil)]); return; }
    for (id child in holds) hollow(child, depth + 1, found);
}

static void watch(id app, double most) {
    double from = now();
    NSMutableArray *found = [NSMutableArray array];
    for (id window in ask(app, @"AXWindows")) hollow(window, 0, found);
    say([NSString stringWithFormat:@"  %lu elements in %.0f ms, %lu large ones without anything in them", (unsigned long)walked, now() - from, (unsigned long)found.count]);
    NSMutableArray<NSString *> *last = [NSMutableArray array];
    for (id part in found) { (void)part; [last addObject:@"0 below:"]; }
    while (now() - from < most && found.count) {
        for (NSUInteger nth = 0; nth < found.count; nth++) {
            NSMutableString *path = [NSMutableString string];
            NSString *line = [NSString stringWithFormat:@"%lu below:%@", (unsigned long)counted(found[nth], 0, path), path];
            if (![line isEqualToString:last[nth]]) say([NSString stringWithFormat:@"  %.0f ms: part %lu has %@", now() - from, (unsigned long)nth, line]);
            last[nth] = line;
        }
        usleep(10000);
    }
}

static NSString *shown(id element) {
    id value = ask(element, @"AXValue");
    NSString *text = value ? [[value description] stringByReplacingOccurrencesOfString:@"\n" withString:@"\\n"] : nil;
    return [NSString stringWithFormat:@"%@/%@ title '%@' description '%@' value %@ (%@), can set%s%s", ask(element, @"AXRole"), ask(element, @"AXSubrole") ?: @"-", ask(element, @"AXTitle") ?: @"", ask(element, @"AXDescription") ?: @"",
        text ? [NSString stringWithFormat:@"'%@'", text.length > 40 ? [text substringToIndex:40] : text] : @"none", value ? NSStringFromClass([value class]) : @"-", settable(element, @"AXValue") ? " AXValue" : " nothing", settable(element, @"AXFocused") ? " AXFocused" : ""];
}

static NSUInteger named;

static void names(id element, NSUInteger depth) {
    if (depth > 40 || walked > 3000 || named >= 12) return;
    walked += 1;
    id label = ask(element, @"AXTitleUIElement");
    if (label) {
        named += 1;
        say([NSString stringWithFormat:@"  %@", shown(element)]);
        say([NSString stringWithFormat:@"    is named by %@", shown(label)]);
    }
    for (id child in ask(element, @"AXChildren")) names(child, depth + 1);
}

static NSString *copied(id element, NSString *name) {
    CFTypeRef value = NULL;
    double from = now();
    AXError error = AXUIElementCopyAttributeValue((__bridge AXUIElementRef)element, (__bridge CFStringRef)name, &value);
    double took = now() - from;
    id got = error == 0 ? CFBridgingRelease(value) : nil;
    if (![got isKindOfClass:[NSArray class]]) return [NSString stringWithFormat:@"%@ %d%@ in %.1f ms", name, error, got ? [NSString stringWithFormat:@" (%@)", NSStringFromClass([got class])] : @"", took];
    return [NSString stringWithFormat:@"%@ %lu in %.1f ms%@", name, (unsigned long)[got count], took, [got count] ? [NSString stringWithFormat:@" (the first is %@ '%@')", role([got firstObject]), texts([got firstObject], 0)] : @""];
}

static NSMutableArray *lists;

static void collect(id element, NSUInteger depth) {
    if (depth > 30 || lists.count > 12) return;
    NSString *is = role(element);
    if ([@[ @"Table", @"Outline", @"List", @"Browser", @"Grid" ] containsObject:is]) [lists addObject:element];
    if ([@[ @"Table", @"Outline", @"WebArea", @"MenuBar" ] containsObject:is]) return;
    NSArray *holds = ask(element, @"AXChildren");
    for (NSUInteger nth = 0; nth < holds.count && nth < 40; nth++) collect(holds[nth], depth + 1);
}

int main(int counts, const char **arguments) {
    @autoreleasepool {
        id app = CFBridgingRelease(AXUIElementCreateApplication(atoi(arguments[1])));
        AXUIElementSetMessagingTimeout((__bridge AXUIElementRef)app, 5);
        NSString *what = @(arguments[2]);
        if ([what isEqualToString:@"hollow"]) { watch(app, atof(arguments[3])); return 0; }
        if ([what isEqualToString:@"windows"]) {
            NSArray *listed = ask(app, @"AXWindows");
            NSMutableArray *all = [NSMutableArray arrayWithArray:listed ?: @[]];
            for (NSString *name in @[ @"AXMainWindow", @"AXFocusedWindow" ]) {
                id window = ask(app, name);
                say([NSString stringWithFormat:@"  %@: '%@'%@", name, ask(window, @"AXTitle") ?: @"nothing", window && ![listed containsObject:window] ? @", which is not listed" : @""]);
                if (window && ![all containsObject:window]) [all addObject:window];
            }
            for (id window in all) {
                say([NSString stringWithFormat:@"  '%@' %@ %@ modal %@, edited %@, document %@", ask(window, @"AXTitle"), role(window), ask(window, @"AXSubrole"), ask(window, @"AXModal"), ask(ask(window, @"AXCloseButton"), @"AXEdited") ?: @"-", ask(window, @"AXDocument") ?: @"-"]);
                for (id part in ask(window, @"AXChildren")) if ([role(part) isEqualToString:@"Sheet"]) say([NSString stringWithFormat:@"    a sheet: %@", texts(part, 0)]);
            }
            return 0;
        }
        if ([what isEqualToString:@"names"]) {
            for (id window in ask(app, @"AXWindows")) names(window, 0);
            say([NSString stringWithFormat:@"  %lu named by another among %lu elements", (unsigned long)named, (unsigned long)walked]);
            return 0;
        }
        lists = [NSMutableArray array];
        for (id window in ask(app, @"AXWindows")) collect(window, 0);
        if ([what isEqualToString:@"rows"]) {
            for (id list in lists) {
                NSMutableString *line = [NSMutableString stringWithFormat:@"  %@ '%@' %gx%g:", role(list), ask(list, @"AXDescription") ?: @"", size(list).width, size(list).height];
                for (NSString *name in @[ @"AXRows", @"AXVisibleRows", @"AXChildren", @"AXVisibleChildren", @"AXContents", @"AXColumns", @"AXSelectedRows", @"AXSelectedChildren" ]) [line appendFormat:@" %@,", count(list, name)];
                [line appendFormat:@" can set%s%s; the first holds %@", settable(list, @"AXSelectedRows") ? " AXSelectedRows" : "", settable(list, @"AXSelectedChildren") ? " AXSelectedChildren" : "", role([ask(list, @"AXChildren") firstObject])];
                say(line);
            }
            return 0;
        }
        if ([what isEqualToString:@"lists"]) {
            for (id list in lists) {
                id box = ask(list, @"AXPosition");
                CGPoint at = CGPointZero;
                if (box) AXValueGetValue((__bridge AXValueRef)box, kAXValueTypeCGPoint, &at);
                say([NSString stringWithFormat:@"  %@ '%@' at %g,%g %gx%g: %@; %@; %@; %@", role(list), ask(list, @"AXDescription") ?: @"", at.x, at.y, size(list).width, size(list).height, copied(list, @"AXVisibleRows"), copied(list, @"AXVisibleChildren"), copied(list, @"AXRows"), copied(list, @"AXChildren")]);
            }
            return 0;
        }
        id table = nil; // The longest one: the Finder's window has its sidebar too.
        CFIndex most = -1;
        for (id list in lists) {
            CFIndex has = 0;
            if (AXUIElementGetAttributeValueCount((__bridge AXUIElementRef)list, CFSTR("AXRows"), &has) != 0) has = 0;
            if (has > most) { most = has; table = list; }
        }
        const char *ways = arguments[3];
        for (int nth = 4; nth < counts; nth++) {
            NSArray *rows = ask(table, @"AXVisibleRows") ?: ask(table, @"AXChildren");
            NSUInteger at = (NSUInteger)atoi(arguments[nth]);
            if (at >= rows.count) { say([NSString stringWithFormat:@"  no row %lu among %lu", (unsigned long)at, (unsigned long)rows.count]); return 1; }
            char way = ways[(nth - 4) % (int)strlen(ways)];
            double from = now();
            AXError error = way == 'r' ? set(table, @"AXSelectedRows", @[ rows[at] ]) : way == 'c' ? set(table, @"AXSelectedChildren", @[ rows[at] ]) : set(rows[at], @"AXSelected", @YES);
            double took = now() - from;
            usleep(300000);
            NSMutableArray *chosen = [NSMutableArray array];
            for (id row in ask(table, @"AXSelectedRows") ?: ask(table, @"AXSelectedChildren")) [chosen addObject:texts(row, 0)];
            say([NSString stringWithFormat:@"  %c on '%@': %d in %.1f ms, it says chosen %@; chosen now: %@", way, texts(rows[at], 0), error, took, ask(rows[at], @"AXSelected"), [chosen componentsJoinedByString:@", "]]);
        }
    }
    return 0;
}
