// names <pid> <identifier in its page> : what this element can be asked, and what it names of itself.
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>

static id ask(id element, NSString *name) {
    CFTypeRef value = NULL;
    return element && AXUIElementCopyAttributeValue((__bridge AXUIElementRef)element, (__bridge CFStringRef)name, &value) == 0 ? CFBridgingRelease(value) : nil;
}
static id find(id element, NSString *name, int depth) {
    if ([ask(element, @"AXDOMIdentifier") isEqual:name]) return element;
    if (depth < 25) for (id child in ask(element, @"AXChildren")) { id found = find(child, name, depth + 1); if (found) return found; }
    return nil;
}
static void list(NSString *what, NSArray *names) {
    printf("  %s: %lu\n", what.UTF8String, names.count);
    NSMutableString *line = [NSMutableString stringWithString:@"   "];
    for (NSString *name in names) {
        [line appendFormat:@" %@", name];
        if (line.length > 700) { puts(line.UTF8String); [line setString:@"   "]; }
    }
    puts(line.UTF8String);
}
int main(int count, const char **arguments) {
    @autoreleasepool {
        id app = CFBridgingRelease(AXUIElementCreateApplication(atoi(arguments[1]))), found = nil;
        for (id window in ask(app, @"AXWindows")) if (!found) found = find(window, @(arguments[2]), 0);
        printf("%s: %s\n", arguments[2], [[ask(found, @"AXRole") description] UTF8String]);
        if (!found) return 1;
        CFArrayRef names = NULL;
        AXUIElementCopyParameterizedAttributeNames((__bridge AXUIElementRef)found, &names);
        list(@"it can be asked", (NSArray *)CFBridgingRelease(names));
        names = NULL;
        AXUIElementCopyAttributeNames((__bridge AXUIElementRef)found, &names);
        list(@"it names", (NSArray *)CFBridgingRelease(names));
    }
    return 0;
}
