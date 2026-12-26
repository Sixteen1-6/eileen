// Reads what is in a window as Eileen will, presses and fills in what it finds, and times it. It never merges.
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>

extern AXError _AXUIElementGetWindow(AXUIElementRef, CGWindowID *);

static double now(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1e6; }
static void say(NSString *line) { puts(line.UTF8String); fflush(stdout); }

static NSString *shown(id value) {
    if (value == nil) return @"nil";
    CFTypeID kind = CFGetTypeID((__bridge CFTypeRef)value);
    if (kind == AXUIElementGetTypeID()) return @"<element>";
    if (kind == AXValueGetTypeID()) {
        AXValueRef box = (__bridge AXValueRef)value;
        AXValueType type = AXValueGetType(box);
        CGPoint point; CGSize size; CGRect rect; CFRange range; AXError error;
        if (type == kAXValueTypeCGPoint && AXValueGetValue(box, type, &point)) return [NSString stringWithFormat:@"(%g,%g)", point.x, point.y];
        if (type == kAXValueTypeCGSize && AXValueGetValue(box, type, &size)) return [NSString stringWithFormat:@"%gx%g", size.width, size.height];
        if (type == kAXValueTypeCGRect && AXValueGetValue(box, type, &rect)) return [NSString stringWithFormat:@"(%g,%g %gx%g)", rect.origin.x, rect.origin.y, rect.size.width, rect.size.height];
        if (type == kAXValueTypeCFRange && AXValueGetValue(box, type, &range)) return [NSString stringWithFormat:@"%ld+%ld", range.location, range.length];
        if (type == kAXValueTypeAXError && AXValueGetValue(box, type, &error)) return [NSString stringWithFormat:@"error %d", error];
        return @"<value>";
    }
    if ([value isKindOfClass:[NSString class]]) {
        NSString *text = [value stringByReplacingOccurrencesOfString:@"\n" withString:@"\\n"];
        return [NSString stringWithFormat:@"'%@'%@", text.length > 40 ? [text substringToIndex:40] : text, [value isKindOfClass:[NSAttributedString class]] ? @"(rich)" : @""];
    }
    if ([value isKindOfClass:[NSArray class]]) return [NSString stringWithFormat:@"[%lu]", (unsigned long)[value count]];
    NSString *text = [[value description] stringByReplacingOccurrencesOfString:@"\n" withString:@" "];
    return text.length > 50 ? [text substringToIndex:50] : text;
}

static BOOL isError(id value) {
    return value != nil && CFGetTypeID((__bridge CFTypeRef)value) == AXValueGetTypeID() && AXValueGetType((__bridge AXValueRef)value) == kAXValueTypeAXError;
}

static id ask(AXUIElementRef element, NSString *name) {
    CFTypeRef value = NULL;
    if (element == NULL) return nil;
    return AXUIElementCopyAttributeValue(element, (__bridge CFStringRef)name, &value) == 0 ? CFBridgingRelease(value) : nil;
}

static NSArray *batch(AXUIElementRef element, NSArray<NSString *> *names, AXError *error) {
    CFArrayRef values = NULL;
    AXError got = AXUIElementCopyMultipleAttributeValues(element, (__bridge CFArrayRef)names, 0, &values);
    if (error) *error = got;
    return got == 0 && values ? CFBridgingRelease(values) : nil;
}

static AXUIElementRef copyWindow(pid_t pid, CGWindowID wanted) {
    AXUIElementRef app = AXUIElementCreateApplication(pid);
    AXUIElementSetMessagingTimeout(app, 5);
    NSArray *windows = ask(app, @"AXWindows");
    id found = nil;
    for (id window in windows) {
        CGWindowID number = 0;
        _AXUIElementGetWindow((__bridge AXUIElementRef)window, &number);
        if (wanted == 0 || number == wanted) { found = window; break; }
    }
    CFRelease(app);
    return found ? (AXUIElementRef)CFBridgingRetain(found) : NULL;
}

static NSArray<NSString *> *actions(AXUIElementRef element) {
    CFArrayRef names = NULL;
    return AXUIElementCopyActionNames(element, &names) == 0 && names ? CFBridgingRelease(names) : @[];
}

static BOOL settable(AXUIElementRef element, NSString *name) {
    Boolean is = false;
    return AXUIElementIsAttributeSettable(element, (__bridge CFStringRef)name, &is) == 0 && is;
}

// ---- the walk, level by level
static NSArray<NSString *> *basic(void) {
    return @[ @"AXRole", @"AXSubrole", @"AXTitle", @"AXDescription", @"AXIdentifier", @"AXDOMIdentifier", @"AXPosition", @"AXSize", @"AXEnabled", @"AXPlaceholderValue", @"AXTitleUIElement", @"AXChildren" ];
}

static NSUInteger walk(AXUIElementRef window, NSUInteger most, NSArray<NSString *> *names, BOOL visible, NSMutableArray *kept, BOOL prints) {
    NSMutableArray *queue = [NSMutableArray arrayWithObject:@[ (__bridge id)window, @0 ]];
    NSMutableDictionary<NSString *, NSNumber *> *roles = [NSMutableDictionary dictionary];
    NSUInteger at = 0, unread = 0, deepest = 0;
    double start = now(), slowest = 0, children = 0;
    NSString *slow = @"";
    NSUInteger last = [names indexOfObject:@"AXChildren"];
    while (at < queue.count && at < most) {
        id element = queue[at][0];
        NSUInteger depth = [queue[at][1] unsignedIntegerValue];
        at += 1;
        double asked = now();
        NSArray *values = batch((__bridge AXUIElementRef)element, names, NULL);
        double took = now() - asked;
        if (values == nil) { unread += 1; continue; }
        NSString *role = [values[0] isKindOfClass:[NSString class]] ? values[0] : @"?";
        if (took > slowest) { slowest = took; slow = role; }
        deepest = MAX(deepest, depth);
        roles[role] = @(roles[role].intValue + 1);
        [kept addObject:element];
        NSArray *inside = last != NSNotFound && [values[last] isKindOfClass:[NSArray class]] ? values[last] : nil;
        if (visible && ([role isEqualToString:@"AXTable"] || [role isEqualToString:@"AXOutline"])) {
            double from = now();
            NSArray *rows = ask((__bridge AXUIElementRef)element, @"AXVisibleRows");
            NSArray *header = ask((__bridge AXUIElementRef)element, @"AXHeader");
            children += now() - from;
            inside = header ? [@[ header ] arrayByAddingObjectsFromArray:rows ?: @[]] : rows;
        }
        if ([role isEqualToString:@"AXScrollBar"] || (visible && [role isEqualToString:@"AXColumn"])) continue;
        for (id child in inside) [queue addObject:@[ child, @(depth + 1) ]];
    }
    double took = now() - start;
    if (prints) {
        NSArray *sorted = [roles keysSortedByValueUsingComparator:^NSComparisonResult(NSNumber *a, NSNumber *b) { return [b compare:a]; }];
        NSMutableString *line = [NSMutableString string];
        for (NSString *role in sorted) [line appendFormat:@" %@ %@", [role hasPrefix:@"AX"] ? [role substringFromIndex:2] : role, roles[role]];
        say([NSString stringWithFormat:@"  %lu of %lu elements in %.0f ms (%.2f each), %lu unread, %lu deep, the slowest %.1f ms (%@):%@", (unsigned long)at, (unsigned long)queue.count, took, took / MAX(at, 1), (unsigned long)unread, (unsigned long)deepest, slowest, slow, line]);
    }
    return at;
}

static void timed(AXUIElementRef window, NSUInteger most) {
    NSArray *with = [basic() arrayByAddingObject:@"AXValue"];
    for (int round = 0; round < 2; round += 1) {
        say(@" without values:"); walk(window, most, basic(), NO, [NSMutableArray array], YES);
        say(@" with values:"); walk(window, most, with, NO, [NSMutableArray array], YES);
        say(@" rows in sight only:"); walk(window, most, with, YES, [NSMutableArray array], YES);
    }
    NSMutableArray *all = [NSMutableArray array];
    walk(window, most, @[ @"AXRole", @"AXChildren" ], YES, all, YES);
    double start = now();
    NSCountedSet *kinds = [NSCountedSet set];
    for (id element in all) [kinds addObject:[actions((__bridge AXUIElementRef)element) componentsJoinedByString:@","]];
    double took = now() - start;
    say([NSString stringWithFormat:@" actions of %lu in %.0f ms", (unsigned long)all.count, took]);
    for (NSString *kind in kinds) say([NSString stringWithFormat:@"   %lu: %@", (unsigned long)[kinds countForObject:kind], kind.length > 160 ? [kind substringToIndex:160] : kind]);
    start = now();
    NSUInteger can = 0;
    for (id element in all) can += settable((__bridge AXUIElementRef)element, @"AXValue");
    say([NSString stringWithFormat:@" whether a value can be set, of %lu (%lu can) in %.0f ms", (unsigned long)all.count, (unsigned long)can, now() - start]);
    // The same elements at a second look.
    NSMutableArray *again = [NSMutableArray array];
    walk(window, most, @[ @"AXRole", @"AXChildren" ], YES, again, NO);
    NSUInteger same = 0, hashed = 0, count = MIN(all.count, again.count);
    for (NSUInteger index = 0; index < count; index += 1) {
        same += CFEqual((__bridge CFTypeRef)all[index], (__bridge CFTypeRef)again[index]);
        hashed += CFHash((__bridge CFTypeRef)all[index]) == CFHash((__bridge CFTypeRef)again[index]);
    }
    say([NSString stringWithFormat:@" a second look has %lu, of which %lu are the same and %lu have the same hash", (unsigned long)again.count, (unsigned long)same, (unsigned long)hashed]);
    NSCountedSet *hashes = [NSCountedSet set];
    for (id element in all) [hashes addObject:@(CFHash((__bridge CFTypeRef)element))];
    say([NSString stringWithFormat:@" %lu elements have %lu different hashes", (unsigned long)all.count, (unsigned long)hashes.count]);
}

// ---- everything that an element says, for a person to read
static int left;
static void show(AXUIElementRef element, int depth, int beside, BOOL whole) {
    if (left <= 0) return;
    left -= 1;
    NSString *role = ask(element, @"AXRole") ?: @"?";
    NSMutableString *line = [NSMutableString string];
    for (int level = 0; level < depth; level += 1) [line appendString:@" "];
    [line appendString:[role hasPrefix:@"AX"] ? [role substringFromIndex:2] : role];
    NSArray *names = whole ? @[ @"AXSubrole", @"AXRoleDescription", @"AXTitle", @"AXDescription", @"AXLabel", @"AXValue", @"AXValueDescription", @"AXPlaceholderValue", @"AXHelp", @"AXIdentifier", @"AXDOMIdentifier", @"AXEnabled", @"AXSelected", @"AXExpanded", @"AXDisclosing", @"AXDisclosureLevel", @"AXHidden", @"AXURL", @"AXFrame", @"AXMinValue", @"AXMaxValue", @"AXElementBusy", @"AXVisited" ]
                           : @[ @"AXSubrole", @"AXTitle", @"AXDescription", @"AXValue", @"AXPlaceholderValue", @"AXIdentifier", @"AXDOMIdentifier", @"AXSelected", @"AXExpanded", @"AXDisclosing", @"AXFrame" ];
    for (NSString *name in names) {
        id value = ask(element, name);
        if (value == nil || ([value isKindOfClass:[NSString class]] && [value length] == 0)) continue;
        [line appendFormat:@" %@=%@", [name substringFromIndex:2], shown(value)];
    }
    if ([ask(element, @"AXEnabled") isEqual:@NO]) [line appendString:@" GREY"];
    id label = ask(element, @"AXTitleUIElement");
    if (label) [line appendFormat:@" labelled=%@/%@", shown(ask((__bridge AXUIElementRef)label, @"AXValue")), shown(ask((__bridge AXUIElementRef)label, @"AXTitle"))];
    NSArray *can = actions(element);
    if (can.count) [line appendFormat:@" can=%@", [[can componentsJoinedByString:@","] stringByReplacingOccurrencesOfString:@"\n" withString:@"|"]];
    NSMutableArray *sets = [NSMutableArray array];
    for (NSString *name in @[ @"AXValue", @"AXSelected", @"AXFocused", @"AXExpanded", @"AXDisclosing", @"AXSelectedRows", @"AXSelectedChildren" ]) if (settable(element, name)) [sets addObject:[name substringFromIndex:2]];
    if (sets.count) [line appendFormat:@" sets=%@", [sets componentsJoinedByString:@","]];
    say(line);
    NSArray *children = ask(element, @"AXChildren");
    NSArray *navigation = whole ? ask(element, @"AXChildrenInNavigationOrder") : nil;
    if (navigation && navigation.count != children.count) say([NSString stringWithFormat:@"  (%lu children, %lu in navigation order)", (unsigned long)children.count, (unsigned long)navigation.count]);
    int nth = 0;
    for (id child in children) {
        if (nth++ >= beside) { say([NSString stringWithFormat:@"%*s... %lu more", depth + 1, "", (unsigned long)children.count - beside]); break; }
        show((__bridge AXUIElementRef)child, depth + 1, beside, whole);
    }
}

// ---- tables
static void tables(AXUIElementRef window) {
    NSMutableArray *all = [NSMutableArray array];
    walk(window, 4000, @[ @"AXRole", @"AXChildren" ], YES, all, NO);
    for (id each in all) {
        AXUIElementRef element = (__bridge AXUIElementRef)each;
        NSString *role = ask(element, @"AXRole");
        if (![@[ @"AXTable", @"AXOutline", @"AXList", @"AXBrowser", @"AXGrid", @"AXCollection" ] containsObject:role ?: @""]) continue;
        NSMutableString *line = [NSMutableString stringWithFormat:@"  %@ '%@' %@:", role, ask(element, @"AXDescription") ?: @"", shown(ask(element, @"AXFrame"))];
        for (NSString *name in @[ @"AXChildren", @"AXRows", @"AXVisibleRows", @"AXVisibleChildren", @"AXColumns", @"AXVisibleColumns", @"AXVisibleCells", @"AXSelectedRows", @"AXSelectedChildren", @"AXHeader", @"AXContents" ]) {
            CFIndex count = -1;
            double start = now();
            AXUIElementGetAttributeValueCount(element, (__bridge CFStringRef)name, &count);
            double counted = now() - start;
            start = now();
            id value = ask(element, name);
            if (value) [line appendFormat:@" %@ %ld (%.1f ms) %@ (%.1f ms)", [name substringFromIndex:2], count, counted, shown(value), now() - start];
        }
        say(line);
        for (id child in [ask(element, @"AXChildren") reverseObjectEnumerator]) {
            NSString *kind = ask((__bridge AXUIElementRef)child, @"AXRole");
            if ([kind isEqualToString:@"AXColumn"]) { left = 12; say(@"   its last column:"); show((__bridge AXUIElementRef)child, 4, 4, NO); break; }
        }
    }
}

// ---- acting
static id named(AXUIElementRef window, NSString *what, NSString *wanted) {
    NSMutableArray *all = [NSMutableArray array];
    walk(window, 4000, @[ @"AXRole", @"AXChildren" ], NO, all, NO);
    for (id each in all) {
        AXUIElementRef element = (__bridge AXUIElementRef)each;
        if (what.length && ![ask(element, @"AXRole") isEqual:what]) continue;
        for (NSString *name in @[ @"AXTitle", @"AXDescription", @"AXValue", @"AXPlaceholderValue", @"AXIdentifier", @"AXDOMIdentifier" ]) {
            id value = ask(element, name);
            if ([value isKindOfClass:[NSString class]] && [value isEqualToString:wanted]) return each;
        }
    }
    return nil;
}

// The nearest element above one that has this role.
static id above(id each, NSString *role) {
    for (int step = 0; step < 6 && each != nil; step += 1) {
        if ([ask((__bridge AXUIElementRef)each, @"AXRole") isEqual:role]) return each;
        each = ask((__bridge AXUIElementRef)each, @"AXParent");
    }
    return nil;
}

static void state(AXUIElementRef element, NSString *when) {
    NSMutableString *line = [NSMutableString stringWithFormat:@"   %@:", when];
    for (NSString *name in @[ @"AXRole", @"AXTitle", @"AXValue", @"AXSelected", @"AXExpanded", @"AXDisclosing", @"AXFocused" ]) {
        id value = ask(element, name);
        if (value) [line appendFormat:@" %@=%@", [name substringFromIndex:2], shown(value)];
    }
    say(line);
}

static void act(AXUIElementRef window, NSArray<NSString *> *words) {
    NSString *verb = words[0], *role = words[1], *wanted = words[2], *value = words.count > 3 ? words[3] : nil;
    id each = [role isEqualToString:@"AXRow"] ? above(named(window, @"", wanted), role) : named(window, role, wanted);
    if (each == nil) { say([NSString stringWithFormat:@"  no %@ '%@'", role, wanted]); return; }
    AXUIElementRef element = (__bridge AXUIElementRef)each;
    AXUIElementSetMessagingTimeout(element, 2);
    say([NSString stringWithFormat:@"  %@ %@ '%@' %@", verb, role, wanted, value ?: @""]);
    state(element, @"before");
    double start = now();
    AXError error;
    if ([verb isEqualToString:@"do"]) error = AXUIElementPerformAction(element, (__bridge CFStringRef)value);
    else {
        NSString *name = [verb substringFromIndex:4];
        id put = value;
        if ([value isEqualToString:@"yes"]) put = @YES;
        if ([value isEqualToString:@"no"]) put = @NO;
        if ([ask(element, @"AXValue") isKindOfClass:[NSNumber class]] && [name isEqualToString:@"AXValue"]) put = @(value.doubleValue);
        error = AXUIElementSetAttributeValue(element, (__bridge CFStringRef)name, (__bridge CFTypeRef)put);
    }
    say([NSString stringWithFormat:@"   answered %d in %.1f ms", error, now() - start]);
    usleep(300000);
    state(element, @"after");
}

// ---- whether each element says that it is in the one that it was found in, and whether that leads up to the window
static void chains(AXUIElementRef window, NSUInteger most) {
    NSMutableArray *queue = [NSMutableArray arrayWithObject:@[ (__bridge id)window, NSNull.null, @"" ]];
    NSCountedSet *others = [NSCountedSet set], *lost = [NSCountedSet set], *strangers = [NSCountedSet set];
    NSUInteger at = 0, wrong = 0, away = 0, strange = 0, steps = 0;
    double spent = 0;
    while (at < queue.count && at < most) {
        id element = queue[at][0], found = queue[at][1];
        NSString *foundIn = queue[at][2];
        at += 1;
        AXUIElementRef it = (__bridge AXUIElementRef)element;
        NSString *role = ask(it, @"AXRole") ?: @"?";
        if (found != NSNull.null) {
            id parent = ask(it, @"AXParent");
            if (parent == nil || !CFEqual((__bridge CFTypeRef)parent, (__bridge CFTypeRef)found)) {
                wrong += 1;
                [others addObject:[NSString stringWithFormat:@"%@ found in %@ says %@", role, foundIn, parent ? ask((__bridge AXUIElementRef)parent, @"AXRole") ?: @"<no role>" : @"nothing"]];
            }
            double start = now();
            id up = element;
            int depth = 0;
            while (up != nil && !CFEqual((__bridge CFTypeRef)up, window) && depth++ < 100) up = ask((__bridge AXUIElementRef)up, @"AXParent");
            spent += now() - start;
            steps += depth;
            if (up == nil || depth > 100) {
                away += 1;
                [lost addObject:[NSString stringWithFormat:@"%@ in %@", role, foundIn]];
            }
            id own = ask(it, @"AXWindow");
            if (own == nil || !CFEqual((__bridge CFTypeRef)own, window)) {
                strange += 1;
                [strangers addObject:[NSString stringWithFormat:@"%@ in %@ has the window %@", role, foundIn, own ? ask((__bridge AXUIElementRef)own, @"AXRole") : @"nothing"]];
            }
        }
        NSArray *inside = nil;
        if ([role isEqualToString:@"AXTable"] || [role isEqualToString:@"AXOutline"]) inside = ask(it, @"AXVisibleRows");
        if (inside == nil) inside = ask(it, @"AXChildren");
        if ([role isEqualToString:@"AXScrollBar"] || [role isEqualToString:@"AXColumn"]) continue;
        for (id child in inside) [queue addObject:@[ child, element, role ]];
    }
    say([NSString stringWithFormat:@"  %lu elements: %lu name another holder, %lu do not lead up to the window, %lu have another window or none; %lu steps up in %.0f ms", (unsigned long)at, (unsigned long)wrong, (unsigned long)away, (unsigned long)strange, (unsigned long)steps, spent]);
    for (NSCountedSet *each in @[ others, lost, strangers ]) for (NSString *line in each) say([NSString stringWithFormat:@"    %lu %@", (unsigned long)[each countForObject:line], line]);
}

// ---- what elements answer after their app has shown something else
static void keep(AXUIElementRef window, double seconds, NSString *role, NSString *name) {
    NSMutableArray *all = [NSMutableArray array], *said = [NSMutableArray array];
    walk(window, 2000, @[ @"AXRole", @"AXChildren" ], YES, all, NO);
    for (id each in all) [said addObject:[NSString stringWithFormat:@"%@ %@ %@", ask((__bridge AXUIElementRef)each, @"AXRole"), ask((__bridge AXUIElementRef)each, @"AXTitle") ?: @"", ask((__bridge AXUIElementRef)each, @"AXDescription") ?: @""]];
    id row = [role isEqualToString:@"AXRow"] ? above(named(window, @"", name), role) : named(window, role, name);
    AXError error = row ? ([role isEqualToString:@"AXRow"] ? AXUIElementSetAttributeValue((__bridge AXUIElementRef)row, CFSTR("AXSelected"), kCFBooleanTrue) : AXUIElementPerformAction((__bridge AXUIElementRef)row, CFSTR("AXPress"))) : -1;
    usleep((useconds_t)(seconds * 1e6));
    NSUInteger gone = 0, same = 0, other = 0, apart = 0;
    NSMutableArray *examples = [NSMutableArray array];
    for (NSUInteger index = 0; index < all.count; index += 1) {
        AXUIElementRef it = (__bridge AXUIElementRef)all[index];
        NSString *kind = ask(it, @"AXRole");
        if (kind == nil) { gone += 1; continue; }
        NSString *line = [NSString stringWithFormat:@"%@ %@ %@", kind, ask(it, @"AXTitle") ?: @"", ask(it, @"AXDescription") ?: @""];
        id up = all[index];
        int depth = 0;
        while (up != nil && !CFEqual((__bridge CFTypeRef)up, window) && depth++ < 100) up = ask((__bridge AXUIElementRef)up, @"AXParent");
        BOOL isSame = [line isEqualToString:said[index]];
        if (up == nil || depth > 100) { apart += 1; if (examples.count < 12) [examples addObject:[NSString stringWithFormat:@"    out of the window: %@, with the window %@", line, shown(ask(it, @"AXWindow"))]]; }
        else if (isSame) same += 1;
        else { other += 1; if (examples.count < 12) [examples addObject:[NSString stringWithFormat:@"    was %@, is %@", said[index], line]]; }
    }
    say([NSString stringWithFormat:@"  after %@ '%@' (%d): of %lu elements %lu are gone, %lu say the same, %lu say something else, %lu are out of the window", role, name, error, (unsigned long)all.count, (unsigned long)gone, (unsigned long)same, (unsigned long)other, (unsigned long)apart]);
    for (NSString *line in examples) say(line.length > 200 ? [line substringToIndex:200] : line);
}

// ---- what an app says of its windows and their questions
static void questions(pid_t pid) {
    AXUIElementRef app = AXUIElementCreateApplication(pid);
    AXUIElementSetMessagingTimeout(app, 1);
    say([NSString stringWithFormat:@"  focused %@, main %@", shown(ask((__bridge AXUIElementRef)ask(app, @"AXFocusedWindow"), @"AXTitle")), shown(ask((__bridge AXUIElementRef)ask(app, @"AXMainWindow"), @"AXTitle"))]);
    for (id each in ask(app, @"AXWindows")) {
        AXUIElementRef it = (__bridge AXUIElementRef)each;
        NSMutableString *line = [NSMutableString stringWithFormat:@"  window %@ %@ modal=%@ main=%@ focused=%@ in it:", shown(ask(it, @"AXTitle")), ask(it, @"AXSubrole"), ask(it, @"AXModal"), ask(it, @"AXMain"), ask(it, @"AXFocused")];
        for (id child in ask(it, @"AXChildren")) [line appendFormat:@" %@%@", ask((__bridge AXUIElementRef)child, @"AXRole"), [ask((__bridge AXUIElementRef)child, @"AXModal") boolValue] ? @"(modal)" : @""];
        say(line);
    }
    CFRelease(app);
}

int main(int count, const char **arguments) {
    @autoreleasepool {
        NSMutableArray<NSString *> *words = [NSMutableArray array];
        for (int index = 1; index < count; index += 1) [words addObject:@(arguments[index])];
        pid_t pid = words[0].intValue;
        NSString *verb = words[2];
        if ([verb isEqualToString:@"enhance"]) {
            AXUIElementRef app = AXUIElementCreateApplication(pid);
            double start = now();
            AXError error = AXUIElementSetAttributeValue(app, (__bridge CFStringRef)words[3], (__bridge CFTypeRef)([words[4] isEqualToString:@"yes"] ? @YES : @NO));
            say([NSString stringWithFormat:@"  %@ %@: %d in %.1f ms", words[3], words[4], error, now() - start]);
            return 0;
        }
        if ([verb isEqualToString:@"questions"]) { questions(pid); return 0; }
        AXUIElementRef window = copyWindow(pid, (CGWindowID)words[1].intValue);
        if (window == NULL) { say(@"  no window"); return 0; }
        AXUIElementSetMessagingTimeout(window, 5);
        NSUInteger most = words.count > 3 ? (NSUInteger)words[3].integerValue : 2000;
        if ([verb isEqualToString:@"walk"]) timed(window, most);
        else if ([verb isEqualToString:@"once"]) walk(window, most, [basic() arrayByAddingObject:@"AXValue"], YES, [NSMutableArray array], YES);
        else if ([verb isEqualToString:@"show"] || [verb isEqualToString:@"whole"]) { left = (int)most; show(window, 1, words.count > 4 ? words[4].intValue : 12, [verb isEqualToString:@"whole"]); }
        else if ([verb isEqualToString:@"tables"]) tables(window);
        else if ([verb isEqualToString:@"chains"]) chains(window, most);
        else if ([verb isEqualToString:@"keep"]) keep(window, words[3].doubleValue, words[4], words[5]);
        else act(window, [words subarrayWithRange:NSMakeRange(2, words.count - 2)]);
        CFRelease(window);
    }
    return 0;
}
