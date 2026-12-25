// TRIAL, never merged: what else another program can do to the app of this process number through the
// accessibility interface: what of its windows it can set, and whether it can minimize or hide them,
// or bring the app to the front.
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#include <stdio.h>
#include <stdlib.h>

static void after(const char *what, AXError error, pid_t pid) {
    [NSThread sleepForTimeInterval:0.4];
    NSArray *list = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly, 0));
    printf("%s: error %d;", what, error);
    for (NSDictionary *window in list) {
        if ([window[(__bridge id)kCGWindowOwnerPID] intValue] != pid) continue;
        CGRect is = CGRectNull;
        CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)window[(__bridge id)kCGWindowBounds], &is);
        printf(" %g,%g,%g,%g", is.origin.x, is.origin.y, is.size.width, is.size.height);
    }
    CFTypeRef app = NULL;
    pid_t front = 0;
    AXUIElementCopyAttributeValue(AXUIElementCreateSystemWide(), kAXFocusedApplicationAttribute, &app);
    if (app) AXUIElementGetPid(app, &front);
    printf("; the app in front: %s\n", front == pid ? "this one" : [NSRunningApplication runningApplicationWithProcessIdentifier:front].localizedName.UTF8String);
}

static void sets(AXUIElementRef element, const char *which) {
    CFArrayRef names = NULL;
    AXUIElementCopyAttributeNames(element, &names);
    printf("%s can set:", which);
    for (NSString *name in CFBridgingRelease(names)) {
        Boolean can = 0;
        AXUIElementIsAttributeSettable(element, (__bridge CFStringRef)name, &can);
        if (can) printf(" %s", name.UTF8String);
    }
    printf("\n");
}

int main(int count, const char **args) {
    @autoreleasepool {
        if (count < 2) return 1;
        setbuf(stdout, NULL);
        pid_t pid = atoi(args[1]);
        AXUIElementRef app = AXUIElementCreateApplication(pid);
        CFTypeRef windows = NULL;
        AXUIElementCopyAttributeValue(app, kAXWindowsAttribute, &windows);
        if (!windows) return 1;
        sets(app, "the app");
        after("at first", 0, pid);
        for (CFIndex at = 0; at < CFArrayGetCount(windows); at++) {
            AXUIElementRef window = CFArrayGetValueAtIndex(windows, at);
            sets(window, "a window");
            after("minimized", AXUIElementSetAttributeValue(window, kAXMinimizedAttribute, kCFBooleanTrue), pid);
            after("raised", AXUIElementPerformAction(window, kAXRaiseAction), pid);
            after("main", AXUIElementSetAttributeValue(window, kAXMainAttribute, kCFBooleanTrue), pid);
            after("focused", AXUIElementSetAttributeValue(window, kAXFocusedAttribute, kCFBooleanTrue), pid);
        }
        after("hidden", AXUIElementSetAttributeValue(app, kAXHiddenAttribute, kCFBooleanTrue), pid);
        after("frontmost", AXUIElementSetAttributeValue(app, kAXFrontmostAttribute, kCFBooleanTrue), pid);
    }
    return 0;
}
