// asks <pid> <order> : what comes of the cursor of a letter when a text goes into the field above it, and the cursor
// back. The order is a list of steps: S gives "Subject" the cursor, v fills it in, P gives it to the page, L to the part
// of the page with the letter, r keeps what is marked in the page, R marks that again, g and G the same by the range of
// the letter's part, x types an x, w waits 60 ms, W a second, and ? shows who says what.
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>

static double now(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1e6; }
static void say(NSString *line) { puts([NSString stringWithFormat:@"%.0f %@", now(), line].UTF8String); fflush(stdout); }
static id ask(id element, NSString *name) {
    CFTypeRef value = NULL;
    return element && AXUIElementCopyAttributeValue((__bridge AXUIElementRef)element, (__bridge CFStringRef)name, &value) == 0 ? CFBridgingRelease(value) : nil;
}
static AXError put(id element, NSString *name, id value) {
    return element && value ? AXUIElementSetAttributeValue((__bridge AXUIElementRef)element, (__bridge CFStringRef)name, (__bridge CFTypeRef)value) : 1;
}
static id with(id element, NSString *name, id what) {
    CFTypeRef value = NULL;
    return element && what && AXUIElementCopyParameterizedAttributeValue((__bridge AXUIElementRef)element, (__bridge CFStringRef)name, (__bridge CFTypeRef)what, &value) == 0 ? CFBridgingRelease(value) : nil;
}
static id find(id element, NSString *role, NSString *name, int depth) {
    if ([ask(element, @"AXRole") isEqual:role] && (!name || [ask(element, @"AXDescription") isEqual:name])) return element;
    if (depth < 12) for (id child in ask(element, @"AXChildren")) { id found = find(child, role, name, depth + 1); if (found) return found; }
    return nil;
}
static NSString *part(id element) {
    id box = ask(element, @"AXSelectedTextRange");
    CFRange range = { -1, -1 };
    return box && AXValueGetValue((__bridge AXValueRef)box, kAXValueTypeCFRange, &range) ? [NSString stringWithFormat:@"%ld+%ld", range.location, range.length] : @"none";
}
static id app, page, subject, letter;
static NSString *who(id element) {
    if (!element) return @"nobody";
    NSString *is = [element isEqual:page] ? @" (the page)" : [element isEqual:subject] ? @" (Subject)" : [element isEqual:letter] ? @" (the letter)" : @"";
    return [NSString stringWithFormat:@"%@%@", ask(element, @"AXRole"), is];
}
static void show(void) {
    id window = ask(app, @"AXFocusedWindow"), named = ask(app, @"AXFocusedUIElement"), range = ask(page, @"AXSelectedTextMarkerRange");
    say([NSString stringWithFormat:@"  the app names %@ in %@; focused: the page %@, the letter %@, Subject %@, the named one %@; marked: page %@ '%@' (%@ letters), letter %@, Subject %@",
        who(named), ask(window, @"AXTitle"), ask(page, @"AXFocused"), ask(letter, @"AXFocused"), ask(subject, @"AXFocused"), ask(named, @"AXFocused"), part(page), with(page, @"AXStringForTextMarkerRange", range), ask(page, @"AXNumberOfCharacters"), part(letter), part(subject)]);
}
// What the app answers when it is asked for its window and its element with one question.
static void batch(void) {
    CFArrayRef all = NULL;
    AXError error = AXUIElementCopyMultipleAttributeValues((__bridge AXUIElementRef)app, (__bridge CFArrayRef)@[ @"AXFocusedWindow", @"AXFocusedUIElement" ], 0, &all);
    NSArray *both = CFBridgingRelease(all);
    NSMutableArray *says = [NSMutableArray array];
    for (id each in both) {
        AXError inner = 0;
        if (CFGetTypeID((__bridge CFTypeRef)each) == AXUIElementGetTypeID()) [says addObject:who(each)];
        else if (CFGetTypeID((__bridge CFTypeRef)each) == AXValueGetTypeID() && AXValueGetValue((__bridge AXValueRef)each, kAXValueTypeAXError, &inner)) [says addObject:[NSString stringWithFormat:@"error %d", inner]];
        else [says addObject:[each description]];
    }
    say([NSString stringWithFormat:@"  both at once: %d, %@", error, [says componentsJoinedByString:@" and "]]);
}
int main(int count, const char **arguments) {
    @autoreleasepool {
        pid_t pid = atoi(arguments[1]);
        app = CFBridgingRelease(AXUIElementCreateApplication(pid));
        id window = [ask(app, @"AXWindows") firstObject];
        for (int nth = 0; nth < 40 && !(page = find(window, @"AXWebArea", nil, 0)); nth += 1) usleep(100000);
        subject = find(window, @"AXTextField", @"Subject", 0);
        letter = find(page, @"AXTextArea", nil, 0);
        say([NSString stringWithFormat:@"%s: page %@, letter %@", arguments[2], page ? @"found" : @"missing", letter ? @"found" : @"missing"]);
        id kept = nil, range = nil;
        for (const char *step = arguments[2]; *step; step += 1) {
            double from = now();
            AXError error = 0;
            if (*step == '?') { show(); continue; }
            if (*step == 'b') { batch(); continue; }
            if (*step == 'w') { usleep(60000); continue; }
            if (*step == 'W') { usleep(1000000); continue; }
            if (*step == 'S') error = put(subject, @"AXFocused", @YES);
            if (*step == 'v') error = put(subject, @"AXValue", @"Lunch");
            if (*step == 'P') error = put(page, @"AXFocused", @YES);
            if (*step == 'L') error = put(letter, @"AXFocused", @YES);
            if (*step == 'r') kept = ask(page, @"AXSelectedTextMarkerRange");
            if (*step == 'R') error = put(page, @"AXSelectedTextMarkerRange", kept);
            if (*step == 'g') range = ask(letter, @"AXSelectedTextRange");
            if (*step == 'G') error = put(letter, @"AXSelectedTextRange", range);
            if (*step == 'x') for (int down = 1; down >= 0; down -= 1) {
                CGEventRef key = CGEventCreateKeyboardEvent(NULL, 7, down);
                CGEventPostToPid(pid, key); CFRelease(key); usleep(20000);
            }
            say([NSString stringWithFormat:@"%c: %d in %.1f ms", *step, error, now() - from]);
        }
        CFBooleanRef takes = NULL;
        Boolean is = 0;
        for (id each in @[ page ?: @0, letter ?: @0 ]) for (NSString *name in @[ @"AXFocused", @"AXSelectedTextMarkerRange", @"AXSelectedTextRange" ])
            if (each != (id)@0) say([NSString stringWithFormat:@"%@ takes %@: %d %d", who(each), name, AXUIElementIsAttributeSettable((__bridge AXUIElementRef)each, (__bridge CFStringRef)name, &is), is]);
    }
    return 0;
}
