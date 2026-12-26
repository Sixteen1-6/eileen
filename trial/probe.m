// Prints what macOS says of windows. It never merges.
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <AudioToolbox/AudioToolbox.h>
#import <CoreAudio/CoreAudio.h>
#import <dlfcn.h>
#import <unistd.h>

typedef AXError (*WindowOf)(AXUIElementRef, CGWindowID *);
typedef int (*Connection)(void);
typedef CFArrayRef (*SpacesOf)(int, int, CFArrayRef);
typedef uint64_t (*ActiveSpace)(int);
typedef short (*FrontProcess)(ProcessSerialNumber *);
typedef int (*ProcessPid)(const ProcessSerialNumber *, pid_t *);

static WindowOf windowOf;
static Connection connection;
static SpacesOf spacesOf;
static ActiveSpace activeSpace;
static FrontProcess frontProcess;
static ProcessPid processPid;

static double now(void) {
    return [[NSProcessInfo processInfo] systemUptime] * 1000;
}

static void say(NSString *line) {
    printf("%s\n", [line UTF8String]);
    fflush(stdout);
}

static CGWindowID numberOf(AXUIElementRef element) {
    CGWindowID number = 0;
    if (windowOf != NULL) {
        windowOf(element, &number);
    }
    return number;
}

static id ask(AXUIElementRef element, NSString *name, AXError *error) {
    CFTypeRef value = NULL;
    AXError code = AXUIElementCopyAttributeValue(element, (__bridge CFStringRef)name, &value);
    if (error != NULL) {
        *error = code;
    }
    return code == kAXErrorSuccess ? CFBridgingRelease(value) : nil;
}

static NSString *shown(id value) {
    if (value == nil) {
        return @"-";
    }
    CFTypeRef raw = (__bridge CFTypeRef)value;
    if (CFGetTypeID(raw) == AXUIElementGetTypeID()) {
        return [NSString stringWithFormat:@"<element in %u>", numberOf((AXUIElementRef)raw)];
    }
    if (CFGetTypeID(raw) == AXValueGetTypeID()) {
        AXValueRef boxed = (AXValueRef)raw;
        if (AXValueGetType(boxed) == kAXValueTypeCGPoint) {
            CGPoint point = CGPointZero;
            AXValueGetValue(boxed, kAXValueTypeCGPoint, &point);
            return [NSString stringWithFormat:@"(%g,%g)", point.x, point.y];
        }
        if (AXValueGetType(boxed) == kAXValueTypeCGSize) {
            CGSize size = CGSizeZero;
            AXValueGetValue(boxed, kAXValueTypeCGSize, &size);
            return [NSString stringWithFormat:@"%gx%g", size.width, size.height];
        }
        return @"<value>";
    }
    if ([value isKindOfClass:[NSArray class]]) {
        NSArray *items = value;
        if (items.count > 0 && [items[0] isKindOfClass:[NSString class]]) {
            return [NSString stringWithFormat:@"[%@]", [items componentsJoinedByString:@" "]];
        }
        return [NSString stringWithFormat:@"[%lu]", (unsigned long)items.count];
    }
    NSString *text = [value description];
    text = [text stringByReplacingOccurrencesOfString:@"\n" withString:@"\\n"];
    if (text.length > 160) {
        text = [[text substringToIndex:160] stringByAppendingString:@"..."];
    }
    if ([value isKindOfClass:[NSString class]]) {
        return [NSString stringWithFormat:@"'%@'", text];
    }
    return text;
}

static NSArray *itemsOf(AXUIElementRef element, NSString *name, AXError *error) {
    id items = ask(element, name, error);
    return [items isKindOfClass:[NSArray class]] ? items : @[];
}

static AXUIElementRef elementAt(NSArray *items, NSUInteger index) {
    return (__bridge AXUIElementRef)items[index];
}

static NSString *lineOf(AXUIElementRef window) {
    NSArray *names = @[
        @"AXTitle", @"AXIdentifier", @"AXSubrole", @"AXMinimized", @"AXFullScreen", @"AXModal",
        @"AXMain", @"AXFocused", @"AXPosition", @"AXSize", @"AXDocument"
    ];
    NSMutableString *line = [NSMutableString stringWithFormat:@"window %u", numberOf(window)];
    for (NSString *name in names) {
        id value = ask(window, name, NULL);
        if (value != nil) {
            [line appendFormat:@" %@=%@", [name substringFromIndex:2], shown(value)];
        }
    }
    return line;
}

static NSArray *listed(CGWindowListOption option) {
    CFArrayRef list = CGWindowListCopyWindowInfo(option, kCGNullWindowID);
    return list == NULL ? @[] : CFBridgingRelease(list);
}

static NSString *serverLine(NSDictionary *window) {
    CGRect bounds = CGRectZero;
    NSDictionary *box = window[(__bridge NSString *)kCGWindowBounds];
    CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)box, &bounds);
    return [NSString stringWithFormat:@"%@ pid=%@ level=%@ alpha=%@ (%g,%g) %gx%g on=%@ owner=%@ name=%@",
        window[(__bridge NSString *)kCGWindowNumber], window[(__bridge NSString *)kCGWindowOwnerPID],
        window[(__bridge NSString *)kCGWindowLayer], window[(__bridge NSString *)kCGWindowAlpha],
        bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height,
        window[(__bridge NSString *)kCGWindowIsOnscreen],
        shown(window[(__bridge NSString *)kCGWindowOwnerName]),
        shown(window[(__bridge NSString *)kCGWindowName])];
}

static BOOL isLarge(NSDictionary *window) {
    CGRect bounds = CGRectZero;
    NSDictionary *box = window[(__bridge NSString *)kCGWindowBounds];
    CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)box, &bounds);
    int level = [window[(__bridge NSString *)kCGWindowLayer] intValue];
    return bounds.size.width >= 40 && bounds.size.height >= 40 && level >= 0 && level < 20;
}

static pid_t front(void) {
    ProcessSerialNumber number = {0, 0};
    pid_t pid = 0;
    if (frontProcess != NULL && processPid != NULL && frontProcess(&number) == 0) {
        processPid(&number, &pid);
    }
    return pid;
}

static NSString *spaces(CGWindowID number) {
    if (spacesOf == NULL || connection == NULL) {
        return @"?";
    }
    CFArrayRef found = spacesOf(connection(), 7, (__bridge CFArrayRef)@[ @(number) ]);
    NSArray *list = found == NULL ? @[] : CFBridgingRelease(found);
    return [NSString stringWithFormat:@"{%@}", [list componentsJoinedByString:@","]];
}

static void list(void) {
    say([NSString stringWithFormat:@"front process %d, active space %llu", front(),
        activeSpace == NULL ? 0ULL : (unsigned long long)activeSpace(connection())]);
    for (NSDictionary *window in listed(kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements)) {
        CGWindowID number = [window[(__bridge NSString *)kCGWindowNumber] unsignedIntValue];
        say([NSString stringWithFormat:@"  on  %@ spaces=%@", serverLine(window), spaces(number)]);
    }
    for (NSDictionary *window in listed(kCGWindowListOptionAll)) {
        BOOL isOn = [window[(__bridge NSString *)kCGWindowIsOnscreen] boolValue];
        if (!isOn && isLarge(window)) {
            CGWindowID number = [window[(__bridge NSString *)kCGWindowNumber] unsignedIntValue];
            say([NSString stringWithFormat:@"  off %@ spaces=%@", serverLine(window), spaces(number)]);
        }
    }
}

static void owners(void) {
    NSMutableDictionary<NSNumber *, NSNumber *> *counts = [NSMutableDictionary dictionary];
    for (NSDictionary *window in listed(kCGWindowListOptionAll)) {
        if (isLarge(window)) {
            NSNumber *pid = window[(__bridge NSString *)kCGWindowOwnerPID];
            counts[pid] = @(counts[pid].intValue + 1);
        }
    }
    for (NSNumber *pid in counts) {
        double start = now();
        NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:pid.intValue];
        long policy = app == nil ? -1 : (long)app.activationPolicy;
        double launch = now() - start;
        AXUIElementRef element = AXUIElementCreateApplication(pid.intValue);
        AXUIElementSetMessagingTimeout(element, 1.0);
        AXError error = kAXErrorSuccess;
        start = now();
        NSArray *windows = itemsOf(element, @"AXWindows", &error);
        say([NSString stringWithFormat:@"  pid=%@ windows=%@ policy=%ld (%.2f ms) ax=%d said=%lu (%.2f ms) %@ hidden=%d",
            pid, counts[pid], policy, launch, error, (unsigned long)windows.count, now() - start,
            app.bundleIdentifier, app.hidden]);
        CFRelease(element);
    }
}

static NSString *state(pid_t pid) {
    NSMutableString *all = [NSMutableString stringWithFormat:@"front=%d", front()];
    [all appendString:@" server:"];
    int place = 0;
    for (NSDictionary *window in listed(kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements)) {
        if ([window[(__bridge NSString *)kCGWindowOwnerPID] intValue] == pid && isLarge(window)) {
            CGRect bounds = CGRectZero;
            NSDictionary *box = window[(__bridge NSString *)kCGWindowBounds];
            CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)box, &bounds);
            [all appendFormat:@" %@@%d(%g,%g %gx%g)", window[(__bridge NSString *)kCGWindowNumber], place,
                bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height];
        }
        place += 1;
    }
    AXUIElementRef app = AXUIElementCreateApplication(pid);
    AXUIElementSetMessagingTimeout(app, 1.0);
    AXError error = kAXErrorSuccess;
    NSArray *windows = itemsOf(app, @"AXWindows", &error);
    [all appendFormat:@"\n      ax=%d focused=%@ main=%@ frontmost=%@ hidden=%@", error,
        shown(ask(app, @"AXFocusedWindow", NULL)), shown(ask(app, @"AXMainWindow", NULL)),
        shown(ask(app, @"AXFrontmost", NULL)), shown(ask(app, @"AXHidden", NULL))];
    for (NSUInteger index = 0; index < windows.count; index += 1) {
        [all appendFormat:@"\n      %@", lineOf(elementAt(windows, index))];
    }
    CFRelease(app);
    return all;
}

static void watch(pid_t pid, double length) {
    double start = now();
    NSString *last = nil;
    while (now() - start < length) {
        double asked = now();
        NSString *found = state(pid);
        if (![found isEqualToString:last]) {
            say([NSString stringWithFormat:@"  +%.0f ms (at %.0f, read in %.1f ms) %@", asked - start, asked, now() - asked, found]);
            last = found;
        }
        usleep(10000);
    }
}

static void heard(AXObserverRef observer, AXUIElementRef element, CFStringRef name, void *context) {
    (void)observer; (void)element; (void)context;
    say([NSString stringWithFormat:@"  at %.0f heard %@", now(), (__bridge NSString *)name]);
}

static NSString *spacesBy(CGWindowID number, int mask) {
    if (spacesOf == NULL || connection == NULL) return @"?";
    CFArrayRef found = spacesOf(connection(), mask, (__bridge CFArrayRef)@[ @(number) ]);
    NSArray *list = found == NULL ? @[ @"null" ] : CFBridgingRelease(found);
    return [NSString stringWithFormat:@"{%@}", [list componentsJoinedByString:@","]];
}

static AXUIElementRef copyWindow(pid_t pid, CGWindowID number);

// What a window's own element goes on to say after the window has gone somewhere else.
static void follow(pid_t pid, CGWindowID number, double length) {
    AXUIElementRef window = copyWindow(pid, number);
    if (window == NULL) { say(@"  no such window"); return; }
    AXUIElementSetMessagingTimeout(window, 1.0);
    AXObserverRef observer = NULL;
    AXError made = AXObserverCreate(pid, heard, &observer);
    for (NSString *name in @[ @"AXUIElementDestroyed", @"AXWindowMiniaturized", @"AXWindowDeminiaturized" ]) {
        AXError added = AXObserverAddNotification(observer, window, (__bridge CFStringRef)name, NULL);
        if (added != 0 || made != 0) say([NSString stringWithFormat:@"  observer %d, %@ %d", made, name, added]);
    }
    CFRunLoopAddSource(CFRunLoopGetCurrent(), AXObserverGetRunLoopSource(observer), kCFRunLoopDefaultMode);
    double start = now();
    NSString *last = nil;
    while (now() - start < length) {
        AXError codes[4] = {0};
        ask(window, @"AXRole", &codes[0]);
        id place = ask(window, @"AXPosition", &codes[1]);
        id minimized = ask(window, @"AXMinimized", &codes[2]);
        CGWindowID known = 0;
        codes[3] = windowOf(window, &known);
        AXUIElementRef again = copyWindow(pid, number);
        BOOL isOn = NO, isThere = NO;
        for (NSDictionary *each in listed(kCGWindowListOptionOnScreenOnly))
            isOn |= [each[(__bridge NSString *)kCGWindowNumber] unsignedIntValue] == number;
        for (NSDictionary *each in listed(kCGWindowListOptionAll))
            isThere |= [each[(__bridge NSString *)kCGWindowNumber] unsignedIntValue] == number;
        NSString *found = [NSString stringWithFormat:@"role %d, place %d %@, minimized %d %@, number %d %u | named %d, on screen %d, listed %d | desktops all %@ now %@ visible %@ others %@, active %llu",
            codes[0], codes[1], shown(place), codes[2], shown(minimized), codes[3], known, again != NULL, isOn, isThere,
            spacesBy(number, 7), spacesBy(number, 5), spacesBy(number, 0x10007), spacesBy(number, 3), activeSpace(connection())];
        if (again != NULL) CFRelease(again);
        if (![found isEqualToString:last]) { say([NSString stringWithFormat:@"  at %.0f %@", now(), found]); last = found; }
        CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.02, true);
    }
    CFRelease(window);
}

static NSString *joined(CFArrayRef list) {
    NSArray *found = list == NULL ? @[] : CFBridgingRelease(list);
    return [[found sortedArrayUsingSelector:@selector(compare:)] componentsJoinedByString:@" "];
}

// Which apps open web pages.
static void browsers(void) {
    for (int turn = 0; turn < 2; turn++) {
        double start = now();
        NSString *links = joined(LSCopyAllHandlersForURLScheme(CFSTR("https")));
        double one = now() - start; start = now();
        NSString *plain = joined(LSCopyAllHandlersForURLScheme(CFSTR("http")));
        double two = now() - start; start = now();
        NSString *views = joined(LSCopyAllRoleHandlersForContentType(CFSTR("public.html"), kLSRolesViewer));
        double three = now() - start; start = now();
        NSString *all = joined(LSCopyAllRoleHandlersForContentType(CFSTR("public.html"), kLSRolesAll));
        double four = now() - start; start = now();
        NSArray<NSURL *> *apps = [NSWorkspace.sharedWorkspace URLsForApplicationsToOpenURL:[NSURL URLWithString:@"https://example.com/"]];
        double five = now() - start;
        if (turn == 0) {
            say([NSString stringWithFormat:@"  https: %@", links]);
            say([NSString stringWithFormat:@"  http: %@", plain]);
            say([NSString stringWithFormat:@"  html, to look at: %@", views]);
            say([NSString stringWithFormat:@"  html, in any role: %@", all]);
            say([NSString stringWithFormat:@"  apps for a web address: %@", [[apps valueForKey:@"path"] componentsJoinedByString:@" | "]]);
        }
        say([NSString stringWithFormat:@"  took %.1f, %.1f, %.1f, %.1f and %.1f ms", one, two, three, four, five]);
    }
}

static int left;

static void tree(AXUIElementRef element, int depth, int deepest, BOOL intoPages) {
    if (left <= 0 || depth > deepest) {
        return;
    }
    left -= 1;
    NSMutableString *line = [NSMutableString string];
    for (int level = 0; level < depth; level += 1) {
        [line appendString:@"  "];
    }
    NSString *role = ask(element, @"AXRole", NULL);
    [line appendFormat:@"%@", role];
    for (NSString *name in @[ @"AXSubrole", @"AXIdentifier", @"AXTitle", @"AXDescription", @"AXValue", @"AXHelp", @"AXRoleDescription", @"AXDOMIdentifier", @"AXDOMClassList" ]) {
        id value = ask(element, name, NULL);
        if (value != nil && !([value isKindOfClass:[NSString class]] && [value length] == 0)) {
            [line appendFormat:@" %@=%@", [name substringFromIndex:2], shown(value)];
        }
    }
    say(line);
    if ([role isEqualToString:@"AXWebArea"] && !intoPages) {
        return;
    }
    NSArray *children = itemsOf(element, @"AXChildren", NULL);
    for (NSUInteger index = 0; index < children.count; index += 1) {
        tree(elementAt(children, index), depth + 1, deepest, intoPages);
    }
}

static AXUIElementRef copyWindow(pid_t pid, CGWindowID number) {
    AXUIElementRef app = AXUIElementCreateApplication(pid);
    NSArray *windows = itemsOf(app, @"AXWindows", NULL);
    AXUIElementRef found = NULL;
    for (NSUInteger index = 0; index < windows.count; index += 1) {
        AXUIElementRef window = elementAt(windows, index);
        if (found == NULL && (number == 0 || numberOf(window) == number)) {
            found = (AXUIElementRef)CFRetain(window);
        }
    }
    CFRelease(app);
    return found;
}

static AXUIElementRef copyMenuItem(AXUIElementRef parent, NSString *key, int modifiers, int depth) {
    if (depth > 4) {
        return NULL;
    }
    NSArray *children = itemsOf(parent, @"AXChildren", NULL);
    for (NSUInteger index = 0; index < children.count; index += 1) {
        AXUIElementRef child = elementAt(children, index);
        NSString *mark = ask(child, @"AXMenuItemCmdChar", NULL);
        NSNumber *held = ask(child, @"AXMenuItemCmdModifiers", NULL);
        if ([mark isKindOfClass:[NSString class]] && [mark isEqualToString:key] && held.intValue == modifiers) {
            return (AXUIElementRef)CFRetain(child);
        }
        AXUIElementRef found = copyMenuItem(child, key, modifiers, depth + 1);
        if (found != NULL) {
            return found;
        }
    }
    return NULL;
}

static void change(pid_t pid, NSArray<NSString *> *words) {
    NSString *verb = words[0];
    CGWindowID number = words.count > 1 ? (CGWindowID)words[1].intValue : 0;
    double start = now();
    AXError error = kAXErrorSuccess;
    if ([verb isEqualToString:@"front"]) {
        AXUIElementRef app = AXUIElementCreateApplication(pid);
        error = AXUIElementSetAttributeValue(app, CFSTR("AXFrontmost"), kCFBooleanTrue);
        CFRelease(app);
    } else if ([verb isEqualToString:@"enhanced"]) {
        AXUIElementRef app = AXUIElementCreateApplication(pid);
        error = AXUIElementSetAttributeValue(app, CFSTR("AXEnhancedUserInterface"), words[1].intValue ? kCFBooleanTrue : kCFBooleanFalse);
        say([NSString stringWithFormat:@"  enhanced is %@", shown(ask(app, @"AXEnhancedUserInterface", NULL))]);
        CFRelease(app);
    } else if ([verb isEqualToString:@"unhide"]) {
        AXUIElementRef app = AXUIElementCreateApplication(pid);
        error = AXUIElementSetAttributeValue(app, CFSTR("AXHidden"), kCFBooleanFalse);
        CFRelease(app);
    } else if ([verb isEqualToString:@"activate"]) {
        NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:pid];
        error = [app activateWithOptions:NSApplicationActivateIgnoringOtherApps] ? 0 : 1;
    } else if ([verb isEqualToString:@"menu"]) {
        AXUIElementRef app = AXUIElementCreateApplication(pid);
        CFTypeRef bar = NULL;
        AXUIElementCopyAttributeValue(app, CFSTR("AXMenuBar"), &bar);
        AXUIElementRef item = bar == NULL ? NULL : copyMenuItem((AXUIElementRef)bar, words[1], words[2].intValue, 0);
        say([NSString stringWithFormat:@"  menu item %@", item == NULL ? @"none" : shown(ask(item, @"AXTitle", NULL))]);
        error = item == NULL ? 1 : AXUIElementPerformAction(item, CFSTR("AXPress"));
        CFRelease(app);
    } else {
        AXUIElementRef window = copyWindow(pid, number);
        if (window == NULL) {
            say(@"  no such window");
            return;
        }
        if ([verb isEqualToString:@"minimize"]) {
            error = AXUIElementSetAttributeValue(window, CFSTR("AXMinimized"), kCFBooleanTrue);
        } else if ([verb isEqualToString:@"restore"]) {
            error = AXUIElementSetAttributeValue(window, CFSTR("AXMinimized"), kCFBooleanFalse);
        } else if ([verb isEqualToString:@"full"]) {
            error = AXUIElementSetAttributeValue(window, CFSTR("AXFullScreen"), kCFBooleanTrue);
        } else if ([verb isEqualToString:@"unfull"]) {
            error = AXUIElementSetAttributeValue(window, CFSTR("AXFullScreen"), kCFBooleanFalse);
        } else if ([verb isEqualToString:@"main"]) {
            error = AXUIElementSetAttributeValue(window, CFSTR("AXMain"), kCFBooleanTrue);
        } else if ([verb isEqualToString:@"raise"]) {
            error = AXUIElementPerformAction(window, CFSTR("AXRaise"));
        } else if ([verb isEqualToString:@"close"]) {
            id button = ask(window, @"AXCloseButton", NULL);
            if (button != nil) {
                say([NSString stringWithFormat:@"  the button is enabled: %@", shown(ask((__bridge AXUIElementRef)button, @"AXEnabled", NULL))]);
                AXUIElementSetMessagingTimeout((__bridge AXUIElementRef)button, 1);
                start = now();
            }
            error = button == nil ? 1 : AXUIElementPerformAction((__bridge AXUIElementRef)button, CFSTR("AXPress"));
        } else if ([verb isEqualToString:@"place"]) {
            CGPoint point = CGPointMake(words[2].doubleValue, words[3].doubleValue);
            CGSize size = CGSizeMake(words[4].doubleValue, words[5].doubleValue);
            AXValueRef where = AXValueCreate(kAXValueTypeCGPoint, &point);
            AXValueRef large = AXValueCreate(kAXValueTypeCGSize, &size);
            AXError first = AXUIElementSetAttributeValue(window, CFSTR("AXPosition"), where);
            double half = now();
            error = AXUIElementSetAttributeValue(window, CFSTR("AXSize"), large);
            say([NSString stringWithFormat:@"  position %d in %.1f ms", first, half - start]);
            CFRelease(where);
            CFRelease(large);
        }
        CFRelease(window);
    }
    say([NSString stringWithFormat:@"  %@ gave %d in %.1f ms (at %.0f)", verb, error, now() - start, start]);
}

static NSString *property(AudioObjectID object, AudioObjectPropertySelector selector, AudioObjectPropertyScope scope, UInt32 element, UInt32 size) {
    AudioObjectPropertyAddress address = {selector, scope, element};
    Boolean settable = false;
    BOOL has = AudioObjectHasProperty(object, &address);
    OSStatus asked = AudioObjectIsPropertySettable(object, &address, &settable);
    union { UInt32 whole; Float32 part; CFStringRef text; } value = {0};
    UInt32 room = size;
    double start = now();
    OSStatus error = AudioObjectGetPropertyData(object, &address, 0, NULL, &room, &value);
    NSString *read = size == sizeof(CFStringRef) ? (error == 0 && value.text != NULL ? (__bridge NSString *)value.text : @"-")
        : [NSString stringWithFormat:@"%u or %g", value.whole, value.part];
    return [NSString stringWithFormat:@"has=%d settable=%d (%d) read %d: %@ in %.2f ms", has, settable, asked, error, read, now() - start];
}

static void put(AudioObjectID object, AudioObjectPropertySelector selector, UInt32 element, UInt32 size, const void *value) {
    AudioObjectPropertyAddress address = {selector, kAudioObjectPropertyScopeOutput, element};
    double start = now();
    OSStatus error = AudioObjectSetPropertyData(object, &address, 0, NULL, size, value);
    say([NSString stringWithFormat:@"  set %d in %.2f ms", error, now() - start]);
}

static void volume(NSArray<NSString *> *words) {
    AudioObjectPropertyAddress address = {kAudioHardwarePropertyDefaultOutputDevice, kAudioObjectPropertyScopeGlobal, 0};
    AudioObjectID device = 0;
    UInt32 room = sizeof(device);
    OSStatus error = AudioObjectGetPropertyData(kAudioObjectSystemObject, &address, 0, NULL, &room, &device);
    say([NSString stringWithFormat:@"  default output %u, error %d", device, error]);
    UInt32 mute = words.count > 2 ? (UInt32)words[2].intValue : 0;
    Float32 level = words.count > 1 ? words[1].floatValue : 0;
    if (words.count > 1) {
        put(device, 'vmvc', 0, sizeof(level), &level);
        put(device, kAudioDevicePropertyMute, 0, sizeof(mute), &mute);
    }
    AudioObjectPropertyScope out = kAudioObjectPropertyScopeOutput;
    say([NSString stringWithFormat:@"  name %@", property(device, kAudioObjectPropertyName, kAudioObjectPropertyScopeGlobal, 0, sizeof(CFStringRef))]);
    say([NSString stringWithFormat:@"  virtual main volume %@", property(device, 'vmvc', out, 0, 4)]);
    for (UInt32 element = 0; element < 3; element += 1) {
        say([NSString stringWithFormat:@"  element %u volume %@", element, property(device, kAudioDevicePropertyVolumeScalar, out, element, 4)]);
        say([NSString stringWithFormat:@"  element %u mute %@", element, property(device, kAudioDevicePropertyMute, out, element, 4)]);
    }
    say([NSString stringWithFormat:@"  running somewhere %@", property(device, kAudioDevicePropertyDeviceIsRunningSomewhere, kAudioObjectPropertyScopeGlobal, 0, 4)]);
}

static void slow(pid_t pid) {
    for (int turn = 0; turn < 3; turn += 1) {
        AXUIElementRef app = AXUIElementCreateApplication(pid);
        AXUIElementSetMessagingTimeout(app, 0.25);
        AXError error = kAXErrorSuccess;
        double start = now();
        NSArray *windows = itemsOf(app, @"AXWindows", &error);
        say([NSString stringWithFormat:@"  answer %d with %lu windows in %.1f ms", error, (unsigned long)windows.count, now() - start]);
        CFRelease(app);
    }
}

static void speed(pid_t pid) {
    AXUIElementRef app = AXUIElementCreateApplication(pid);
    NSArray *windows = itemsOf(app, @"AXWindows", NULL);
    NSArray *names = @[ @"AXTitle", @"AXSubrole", @"AXMinimized", @"AXFullScreen", @"AXPosition", @"AXSize" ];
    for (int turn = 0; turn < 3; turn += 1) {
        double start = now();
        itemsOf(app, @"AXWindows", NULL);
        double list = now() - start;
        start = now();
        for (NSUInteger index = 0; index < windows.count; index += 1) {
            for (NSString *name in names) {
                ask(elementAt(windows, index), name, NULL);
            }
        }
        double single = now() - start;
        start = now();
        CFArrayRef values = NULL;
        for (NSUInteger index = 0; index < windows.count; index += 1) {
            AXError error = AXUIElementCopyMultipleAttributeValues(elementAt(windows, index), (__bridge CFArrayRef)names, 0, &values);
            if (error == kAXErrorSuccess && values != NULL) {
                CFRelease(values);
            }
        }
        double together = now() - start;
        start = now();
        front();
        double process = now() - start;
        start = now();
        listed(kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements);
        double server = now() - start;
        start = now();
        listed(kCGWindowListOptionAll);
        say([NSString stringWithFormat:@"  %lu windows: list %.2f ms, six values one by one %.2f, together %.2f; front process %.2f, on screen %.2f, all %.2f",
            (unsigned long)windows.count, list, single, together, process, server, now() - start]);
    }
    CFRelease(app);
}

int main(int count, char **given) {
    @autoreleasepool {
        windowOf = (WindowOf)dlsym(RTLD_DEFAULT, "_AXUIElementGetWindow");
        connection = (Connection)dlsym(RTLD_DEFAULT, "CGSMainConnectionID");
        spacesOf = (SpacesOf)dlsym(RTLD_DEFAULT, "CGSCopySpacesForWindows");
        activeSpace = (ActiveSpace)dlsym(RTLD_DEFAULT, "CGSGetActiveSpace");
        frontProcess = (FrontProcess)dlsym(RTLD_DEFAULT, "GetFrontProcess");
        processPid = (ProcessPid)dlsym(RTLD_DEFAULT, "GetProcessPID");
        NSMutableArray<NSString *> *words = [NSMutableArray array];
        for (int index = 1; index < count; index += 1) {
            [words addObject:[NSString stringWithUTF8String:given[index]]];
        }
        if (words.count == 0) {
            say([NSString stringWithFormat:@"trusted=%d window=%d connection=%d spaces=%d active=%d", AXIsProcessTrusted(),
                windowOf != NULL, connection != NULL, spacesOf != NULL, activeSpace != NULL]);
            return 0;
        }
        NSString *verb = words[0];
        pid_t pid = words.count > 1 ? words[1].intValue : 0;
        if ([verb isEqualToString:@"pid"]) {
            NSArray *apps = [NSRunningApplication runningApplicationsWithBundleIdentifier:words[1]];
            if (apps.count > 0) {
                say([NSString stringWithFormat:@"%d", [apps.lastObject processIdentifier]]);
            }
        } else if ([verb isEqualToString:@"list"]) {
            list();
        } else if ([verb isEqualToString:@"owners"]) {
            owners();
        } else if ([verb isEqualToString:@"state"]) {
            say([NSString stringWithFormat:@"  %@", state(pid)]);
        } else if ([verb isEqualToString:@"watch"]) {
            watch(pid, words[2].doubleValue);
        } else if ([verb isEqualToString:@"follow"]) {
            follow(pid, (CGWindowID)words[2].intValue, words[3].doubleValue);
        } else if ([verb isEqualToString:@"browsers"]) {
            browsers();
        } else if ([verb isEqualToString:@"tree"]) {
            AXUIElementRef app = AXUIElementCreateApplication(pid);
            NSArray *windows = itemsOf(app, @"AXWindows", NULL);
            for (NSUInteger index = 0; index < windows.count; index += 1) {
                left = words[3].intValue;
                tree(elementAt(windows, index), 1, words[2].intValue, NO);
            }
            CFRelease(app);
        } else if ([verb isEqualToString:@"names"]) {
            AXUIElementRef window = copyWindow(pid, 0);
            CFArrayRef names = NULL;
            if (window != NULL && AXUIElementCopyAttributeNames(window, &names) == kAXErrorSuccess) {
                for (NSString *name in (NSArray *)CFBridgingRelease(names)) {
                    say([NSString stringWithFormat:@"  %@ = %@", name, shown(ask(window, name, NULL))]);
                }
                CFRelease(window);
            }
        } else if ([verb isEqualToString:@"slow"]) {
            slow(pid);
        } else if ([verb isEqualToString:@"speed"]) {
            speed(pid);
        } else if ([verb isEqualToString:@"volume"]) {
            volume(words);
        } else if ([verb isEqualToString:@"options"]) {
            [NSApplication sharedApplication];
            say([NSString stringWithFormat:@"  presentation options %lu", (unsigned long)[NSApp currentSystemPresentationOptions]]);
        } else if ([verb isEqualToString:@"idle"]) {
            say([NSString stringWithFormat:@"  idle by hand %.3f s, by hand or program %.3f s",
                CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateHIDSystemState, kCGAnyInputEventType),
                CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateCombinedSessionState, kCGAnyInputEventType)]);
        } else {
            NSArray<NSString *> *rest = [words subarrayWithRange:NSMakeRange(2, words.count - 2)];
            change(pid, [@[ verb ] arrayByAddingObjectsFromArray:rest]);
        }
    }
    return 0;
}
