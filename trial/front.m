// front <pid> <window number> <how>: brings a window forward, and says how long each step takes.
#import <Cocoa/Cocoa.h>
#import <ApplicationServices/ApplicationServices.h>
#import <dlfcn.h>
#import <mach/mach_time.h>
#import <pthread.h>

typedef AXError (*WindowOf)(AXUIElementRef, CGWindowID *);
typedef OSErr (*Front)(ProcessSerialNumber *);
typedef OSStatus (*PidOf)(const ProcessSerialNumber *, pid_t *);
typedef OSStatus (*OfPid)(pid_t, ProcessSerialNumber *);
typedef OSStatus (*SetFront)(const ProcessSerialNumber *, OptionBits);

static double now(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1e6; }

static pid_t frontPid(void) {
    ProcessSerialNumber number;
    pid_t pid = 0;
    if (((Front)dlsym(RTLD_DEFAULT, "GetFrontProcess"))(&number) != 0) return 0;
    ((PidOf)dlsym(RTLD_DEFAULT, "GetProcessPID"))(&number, &pid);
    return pid;
}

static CGWindowID numberOf(AXUIElementRef window) {
    CGWindowID number = 0;
    ((WindowOf)dlsym(RTLD_DEFAULT, "_AXUIElementGetWindow"))(window, &number);
    return number;
}

static CGWindowID focused(pid_t pid) {
    AXUIElementRef app = AXUIElementCreateApplication(pid);
    CFTypeRef window = NULL;
    AXUIElementCopyAttributeValue(app, CFSTR("AXFocusedWindow"), &window);
    CGWindowID number = window == NULL ? 0 : numberOf((AXUIElementRef)window);
    if (window != NULL) CFRelease(window);
    CFRelease(app);
    return number;
}

static NSString *order(void) {
    NSMutableArray *all = [NSMutableArray array];
    NSArray *list = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, 0));
    for (NSDictionary *each in list) if ([each[@"kCGWindowLayer"] intValue] == 0) [all addObject:each[@"kCGWindowNumber"]];
    return [all componentsJoinedByString:@" "];
}

static void who(void) {
    @autoreleasepool {
        NSMutableString *says = [NSMutableString stringWithFormat:@"    front %d, order %@;", frontPid(), order()];
        for (NSRunningApplication *each in NSWorkspace.sharedWorkspace.runningApplications) {
            if (each.activationPolicy != NSApplicationActivationPolicyRegular) continue;
            [says appendFormat:@" %d %@%s%s", each.processIdentifier, each.localizedName, each.active ? " active" : "", each.hidden ? " hidden" : ""];
        }
        printf("%s\n", says.UTF8String);
    }
}

static BOOL isOver;

static void bring(const char **words) {
    @autoreleasepool {
        pid_t pid = atoi(words[1]);
        CGWindowID wanted = (CGWindowID)atoi(words[2]);
        NSString *how = @(words[3]);
        NSMutableString *says = [NSMutableString stringWithFormat:@"  %-9s", words[3]];
        double start = now();
        AXUIElementRef app = AXUIElementCreateApplication(pid);
        CFArrayRef windows = NULL;
        AXUIElementCopyAttributeValue(app, CFSTR("AXWindows"), (CFTypeRef *)&windows);
        for (CFIndex nth = 0; windows != NULL && nth < CFArrayGetCount(windows); nth++) {
            AXUIElementRef window = (AXUIElementRef)CFArrayGetValueAtIndex(windows, nth);
            if (numberOf(window) != wanted) continue;
            double asked = now();
            AXError error = AXUIElementPerformAction(window, CFSTR("AXRaise"));
            [says appendFormat:@" raise %d in %.1f ms,", error, now() - asked];
        }
        double asked = now();
        NSRunningApplication *it = [NSRunningApplication runningApplicationWithProcessIdentifier:pid];
        [says appendFormat:@" found in %.1f ms,", now() - asked];
        asked = now();
        if ([how isEqualToString:@"plain"]) [says appendFormat:@" activate %d", [it activateWithOptions:0]];
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        if ([how isEqualToString:@"ignoring"]) [says appendFormat:@" activate %d", [it activateWithOptions:NSApplicationActivateIgnoringOtherApps]];
        if ([how isEqualToString:@"unhide"]) {
            AXError error = AXUIElementSetAttributeValue(app, CFSTR("AXHidden"), kCFBooleanFalse);
            [says appendFormat:@" unhide %d in %.1f ms,", error, now() - asked];
        }
        if ([how isEqualToString:@"carbon"] || [how isEqualToString:@"unhide"]) {
            ProcessSerialNumber number;
            OSStatus found = ((OfPid)dlsym(RTLD_DEFAULT, "GetProcessForPID"))(pid, &number);
            OSStatus set = ((SetFront)dlsym(RTLD_DEFAULT, "SetFrontProcessWithOptions"))(&number, 1);
            [says appendFormat:@" set front %d %d", (int)found, (int)set];
        }
        [says appendFormat:@" in %.1f ms,", now() - asked];
        double isFront = 0, isFocused = 0;
        while (now() - start < 3000 && (isFront == 0 || isFocused == 0)) {
            if (isFront == 0 && frontPid() == pid) isFront = now() - start;
            if (isFocused == 0 && focused(pid) == wanted) isFocused = now() - start;
            usleep(3000);
        }
        [says appendFormat:@" front after %.0f ms, focused after %.0f ms; order %@", isFront, isFocused, order()];
        printf("%s\n", says.UTF8String);
    }
}

static void *apart(void *words) { bring(words); isOver = YES; return NULL; }

// front <pid> <window number> <how> [thread|loop]
int main(int count, const char **words) {
    if (count < 3) { who(); return 0; }
    if (count < 5) { bring(words); return 0; }
    BOOL takes = strcmp(words[4], "loop") == 0;
    if (takes) {
        [NSApplication.sharedApplication setActivationPolicy:NSApplicationActivationPolicyProhibited];
        [NSApp finishLaunching];
    }
    pthread_t thread;
    pthread_create(&thread, NULL, apart, words);
    while (takes && !isOver) @autoreleasepool {
        NSEvent *event = [NSApp nextEventMatchingMask:NSEventMaskAny untilDate:[NSDate dateWithTimeIntervalSinceNow:0.01] inMode:NSDefaultRunLoopMode dequeue:YES];
        if (event) [NSApp sendEvent:event];
    }
    pthread_join(thread, NULL);
    return 0;
}
