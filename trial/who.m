// Whom an app names as the element with the cursor, and which parts of its windows say so themselves. It never merges.
// who <pid> <ms>        whom it names now, and each change of that within so many ms
// who <pid> walk        which elements of its windows say that they have the cursor
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>

static double now(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1e6; }
static void say(NSString *line) { puts(line.UTF8String); fflush(stdout); }

static AXError why;
static id ask(id element, NSString *name) {
    CFTypeRef value = NULL;
    if (element == nil) return nil;
    why = AXUIElementCopyAttributeValue((__bridge AXUIElementRef)element, (__bridge CFStringRef)name, &value);
    return why == 0 ? CFBridgingRelease(value) : nil;
}

static NSString *who(id element) {
    if (element == nil) return [NSString stringWithFormat:@"nobody (%d)", why];
    NSString *name = @"";
    for (NSString *each in @[ @"AXDOMIdentifier", @"AXDescription", @"AXTitle", @"AXPlaceholderValue", @"AXIdentifier" ]) {
        id value = ask(element, each);
        if ([value isKindOfClass:[NSString class]] && [value length] > 0) { name = value; break; }
    }
    id box = ask(element, @"AXSelectedTextRange");
    CFRange range = { -1, -1 };
    if (box) AXValueGetValue((__bridge AXValueRef)box, kAXValueTypeCFRange, &range);
    return [NSString stringWithFormat:@"%@ '%@' %ld+%ld, which says %@ itself", ask(element, @"AXRole"), name, range.location, range.length, ask(element, @"AXFocused") ?: @"nothing"];
}

static NSUInteger walked, fields;
static double asking;
static void walk(id element, NSUInteger depth) {
    if (depth > 40 || walked > 3000) return;
    walked += 1;
    NSString *role = ask(element, @"AXRole");
    double from = now();
    id has = ask(element, @"AXFocused");
    if ([@[ @"AXTextField", @"AXTextArea", @"AXComboBox" ] containsObject:role ?: @""]) { fields += 1; asking += now() - from; }
    if ([has boolValue]) say([NSString stringWithFormat:@"    %@", who(element)]);
    for (id child in ask(element, @"AXChildren")) walk(child, depth + 1);
}

int main(int count, const char **arguments) {
    @autoreleasepool {
        id app = CFBridgingRelease(AXUIElementCreateApplication(atoi(arguments[1])));
        AXUIElementSetMessagingTimeout((__bridge AXUIElementRef)app, 5);
        if ([@(arguments[2]) isEqualToString:@"walk"]) {
            double from = now();
            for (id window in ask(app, @"AXWindows")) { say([NSString stringWithFormat:@"  in '%@':", ask(window, @"AXTitle")]); for (id child in ask(window, @"AXChildren")) walk(child, 0); }
            say([NSString stringWithFormat:@"  %lu elements in %.0f ms; %lu fields said whether they have it in %.1f ms", (unsigned long)walked, now() - from, (unsigned long)fields, asking]);
            return 0;
        }
        double from = now();
        NSString *last = nil;
        do {
            double asked = now();
            id window = ask(app, @"AXFocusedWindow"), element = ask(app, @"AXFocusedUIElement");
            double took = now() - asked;
            NSString *line = [NSString stringWithFormat:@"%@, in '%@'", who(element), ask(window, @"AXTitle") ?: @"no window"];
            if (![line isEqualToString:last]) say([NSString stringWithFormat:@"  after %.0f ms the app names %@ (%.1f ms)", asked - from, line, took]);
            last = line;
            usleep(20000);
        } while (now() - from < atof(arguments[2]));
    }
    return 0;
}
