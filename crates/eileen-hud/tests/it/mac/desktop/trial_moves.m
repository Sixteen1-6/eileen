// TRIAL, never merged: tries to move the windows of the app of this name through the accessibility
// interface, as a program with the user's yes to controlling the computer can, and says where they
// are before and after it, and what that interface finds at the first one's button.
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#include <stdio.h>

static CGRect places(const char *when, NSString *name, pid_t *pid) {
    NSArray *list = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly, 0));
    CGRect first = CGRectNull;
    printf("%s:", when);
    for (NSDictionary *window in list) {
        if (![window[(__bridge id)kCGWindowOwnerName] isEqual:name]) continue;
        if ([window[(__bridge id)kCGWindowAlpha] doubleValue] < 0.1) continue;
        if (pid) *pid = [window[(__bridge id)kCGWindowOwnerPID] intValue];
        CGRect is = CGRectNull;
        CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)window[(__bridge id)kCGWindowBounds], &is);
        if (CGRectIsNull(first)) first = is;
        printf(" %g,%g,%g,%g at level %d;", is.origin.x, is.origin.y, is.size.width, is.size.height, [window[(__bridge id)kCGWindowLayer] intValue]);
    }
    printf("\n");
    return first;
}

static NSString *value(AXUIElementRef element, CFStringRef name) {
    CFTypeRef value = NULL;
    AXError error = AXUIElementCopyAttributeValue(element, name, &value);
    if (error || !value) return [NSString stringWithFormat:@"(error %d)", error];
    return [[CFBridgingRelease(value) description] stringByReplacingOccurrencesOfString:@"\n" withString:@" "];
}

static NSString *names(AXUIElementRef element, BOOL actions) {
    CFArrayRef names = NULL;
    AXError error = actions ? AXUIElementCopyActionNames(element, &names) : AXUIElementCopyAttributeNames(element, &names);
    if (error || !names) return [NSString stringWithFormat:@"(error %d)", error];
    return [CFBridgingRelease(names) componentsJoinedByString:@" "];
}

int main(int count, const char **args) {
    @autoreleasepool {
        if (count < 2) return 1;
        setbuf(stdout, NULL);
        NSString *name = @(args[1]);
        pid_t pid = 0;
        printf("%s, trusted %d; ", args[1], AXIsProcessTrusted());
        CGRect first = places("before", name, &pid);
        if (!pid) return 1;
        AXUIElementRef app = AXUIElementCreateApplication(pid);
        AXUIElementSetMessagingTimeout(app, 3);
        printf("the app: %s; %s\n", value(app, kAXRoleAttribute).UTF8String, names(app, NO).UTF8String);
        CFTypeRef windows = NULL;
        AXError error = AXUIElementCopyAttributeValue(app, kAXWindowsAttribute, &windows);
        CFIndex many = windows ? CFArrayGetCount(windows) : 0;
        printf("windows: error %d, %ld of them\n", error, (long)many);
        for (CFIndex at = 0; at < many; at++) {
            AXUIElementRef window = CFArrayGetValueAtIndex(windows, at);
            Boolean moves = 0, grows = 0;
            AXUIElementIsAttributeSettable(window, kAXPositionAttribute, &moves);
            AXUIElementIsAttributeSettable(window, kAXSizeAttribute, &grows);
            printf("window %ld: %s %s at %s, settable %d %d, does %s;", (long)at, value(window, kAXRoleAttribute).UTF8String, value(window, kAXSubroleAttribute).UTF8String,
                value(window, kAXPositionAttribute).UTF8String, moves, grows, names(window, YES).UTF8String);
            CGPoint to = { 200, 300 };
            CGSize size = { 500, 200 };
            AXValueRef place = AXValueCreate(kAXValueTypeCGPoint, &to), big = AXValueCreate(kAXValueTypeCGSize, &size);
            printf(" set %d", AXUIElementSetAttributeValue(window, kAXPositionAttribute, place));
            printf(" and %d;", AXUIElementSetAttributeValue(window, kAXSizeAttribute, big));
            printf(" now at %s of %s\n", value(window, kAXPositionAttribute).UTF8String, value(window, kAXSizeAttribute).UTF8String);
        }
        [NSThread sleepForTimeInterval:0.5];
        places("after", name, NULL);
        AXUIElementRef all = AXUIElementCreateSystemWide(), there = NULL;
        error = AXUIElementCopyElementAtPosition(all, first.origin.x + 24, first.origin.y + 24, &there);
        pid_t whose = 0;
        if (there) AXUIElementGetPid(there, &whose);
        printf("at its button: error %d, %s of %d, does %s\n", error, there ? value(there, kAXRoleAttribute).UTF8String : "nothing", whose == pid, there ? names(there, YES).UTF8String : "nothing");
    }
    return 0;
}
