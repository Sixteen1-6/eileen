// Tells which large parts of an app's first window hold nothing, and watches them fill. It never merges.
// first <pid> <for how many ms it watches>
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>

static double now(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1e6; }
static void say(NSString *line) { puts(line.UTF8String); fflush(stdout); }

static id ask(id element, NSString *name) {
    CFTypeRef value = NULL;
    if (element == nil) return nil;
    return AXUIElementCopyAttributeValue((__bridge AXUIElementRef)element, (__bridge CFStringRef)name, &value) == 0 ? CFBridgingRelease(value) : nil;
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

static NSUInteger counted(id element, NSUInteger depth, NSMutableString *path) {
    if (depth > 30) return 0;
    NSArray *holds = ask(element, @"AXChildren");
    NSUInteger all = 0;
    for (id child in holds) {
        if (all == 0 && path && depth < 5) [path appendFormat:@" > %@", role(child)];
        all += 1 + counted(child, depth + 1, all == 0 ? path : nil);
        if (all > 400) break;
    }
    return all;
}

static NSUInteger walked;

static void hollow(id element, NSUInteger depth, BOOL isInPage, NSMutableArray *found) {
    if (depth > 40 || walked > 3000) return;
    walked += 1;
    NSString *is = role(element);
    if ([@[ @"Table", @"Outline", @"List", @"ScrollBar", @"Menu", @"PopUpButton" ] containsObject:is]) return;
    NSArray *holds = ask(element, @"AXChildren");
    CGSize all = size(element);
    if (holds.count == 0 && all.width >= 100 && all.height >= 100 && !isInPage) {
        say([NSString stringWithFormat:@"  holds nothing: %@ '%@' #'%@' %gx%g, %lu deep", is, ask(element, @"AXDescription") ?: @"", ask(element, @"AXIdentifier") ?: @"", all.width, all.height, (unsigned long)depth]);
        [found addObject:element];
    }
    BOOL isPage = isInPage || [is isEqualToString:@"WebArea"];
    for (id child in holds) hollow(child, depth + 1, isPage, found);
}

int main(int count, const char **arguments) {
    @autoreleasepool {
        AXUIElementRef app = AXUIElementCreateApplication(atoi(arguments[1]));
        AXUIElementSetMessagingTimeout(app, 5);
        double from = now(), most = atof(arguments[2]);
        id window = [ask((__bridge id)app, @"AXWindows") firstObject];
        NSMutableArray *found = [NSMutableArray array];
        hollow(window, 0, NO, found);
        say([NSString stringWithFormat:@"  %lu elements in %.0f ms, %lu large ones without anything in them", (unsigned long)walked, now() - from, (unsigned long)found.count]);
        NSMutableArray<NSString *> *last = [NSMutableArray array];
        for (id part in found) { (void)part; [last addObject:@"0 below:"]; }
        while (now() - from < most && found.count) {
            for (NSUInteger nth = 0; nth < found.count; nth++) {
                NSMutableString *path = [NSMutableString string];
                double asked = now();
                NSUInteger below = counted(found[nth], 0, path);
                NSString *line = [NSString stringWithFormat:@"%lu below:%@", (unsigned long)below, path];
                if (![line isEqualToString:last[nth]]) say([NSString stringWithFormat:@"  %.0f ms (asked for %.0f): part %lu has %@", now() - from, now() - asked, (unsigned long)nth, line]);
                last[nth] = line;
            }
            usleep(10000);
        }
    }
    return 0;
}
