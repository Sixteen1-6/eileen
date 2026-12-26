// Lists the apps of a Mac in a few ways, and times what `open` does to one. It never merges.
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <dlfcn.h>

static double now(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1e6; }
static void say(NSString *line) { puts(line.UTF8String); fflush(stdout); }

// ---- the apps that are there
static NSArray<NSString *> *bundles(BOOL prints) {
    NSArray<NSString *> *folders = @[ @"/Applications", @"/System/Applications", @"/System/Library/CoreServices/Applications", @"/System/Cryptexes/App/System/Applications", [NSHomeDirectory() stringByAppendingPathComponent:@"Applications"] ];
    NSMutableArray *all = [NSMutableArray array];
    for (NSString *folder in folders) {
        double start = now();
        NSUInteger before = all.count;
        NSMutableArray<NSString *> *left = [NSMutableArray arrayWithObject:folder];
        while (left.count) {
            NSString *at = left[0];
            [left removeObjectAtIndex:0];
            for (NSString *name in [NSFileManager.defaultManager contentsOfDirectoryAtPath:at error:nil]) {
                NSString *path = [at stringByAppendingPathComponent:name];
                BOOL isFolder = NO;
                if ([name hasSuffix:@".app"]) [all addObject:path];
                else if (![name hasPrefix:@"."] && [path componentsSeparatedByString:@"/"].count < [folder componentsSeparatedByString:@"/"].count + 3
                         && [NSFileManager.defaultManager fileExistsAtPath:path isDirectory:&isFolder] && isFolder && name.pathExtension.length == 0) [left addObject:path];
            }
        }
        if (prints) say([NSString stringWithFormat:@"  %@: %lu in %.1f ms", folder, (unsigned long)(all.count - before), now() - start]);
    }
    return all;
}

static void list(void) {
    NSArray<NSString *> *all = bundles(YES);
    for (int round = 0; round < 2; round += 1) {
        double start = now();
        NSUInteger read = 0;
        for (NSString *path in all) @autoreleasepool {
            NSData *data = [NSData dataWithContentsOfFile:[path stringByAppendingPathComponent:@"Contents/Info.plist"]];
            read += data && [NSPropertyListSerialization propertyListWithData:data options:0 format:NULL error:nil] != nil;
        }
        say([NSString stringWithFormat:@"  %lu Info.plist files read by hand in %.1f ms", (unsigned long)read, now() - start]);
        start = now(); read = 0;
        for (NSString *path in all) {
            CFDictionaryRef info = CFBundleCopyInfoDictionaryForURL((__bridge CFURLRef)[NSURL fileURLWithPath:path]);
            if (info) { read += 1; CFRelease(info); }
        }
        say([NSString stringWithFormat:@"  %lu by CFBundleCopyInfoDictionaryForURL in %.1f ms", (unsigned long)read, now() - start]);
        start = now(); read = 0;
        for (NSString *path in all) {
            CFBundleRef bundle = CFBundleCreate(NULL, (__bridge CFURLRef)[NSURL fileURLWithPath:path]);
            if (bundle) { read += CFBundleGetValueForInfoDictionaryKey(bundle, CFSTR("CFBundleDisplayName")) != NULL; CFRelease(bundle); }
        }
        say([NSString stringWithFormat:@"  %lu names by CFBundle in the user's language in %.1f ms", (unsigned long)read, now() - start]);
        start = now(); read = 0;
        for (NSString *path in all) {
            CFTypeRef name = NULL;
            read += CFURLCopyResourcePropertyForKey((__bridge CFURLRef)[NSURL fileURLWithPath:path], kCFURLLocalizedNameKey, &name, NULL) && name != NULL;
            if (name) CFRelease(name);
        }
        say([NSString stringWithFormat:@"  %lu names as the Finder has them in %.1f ms", (unsigned long)read, now() - start]);
    }
    NSArray<NSString *> *more = [[NSFileManager.defaultManager contentsOfDirectoryAtPath:@"/System/Library/CoreServices" error:nil] sortedArrayUsingSelector:@selector(compare:)];
    for (NSString *name in more) if ([name hasSuffix:@".app"]) all = [all arrayByAddingObject:[@"/System/Library/CoreServices" stringByAppendingPathComponent:name]];
    for (NSString *path in all) {
        NSBundle *bundle = [NSBundle bundleWithPath:path];
        NSDictionary *info = bundle.infoDictionary;
        NSString *file = path.lastPathComponent.stringByDeletingPathExtension, *shown = [NSFileManager.defaultManager displayNameAtPath:path];
        NSMutableString *line = [NSMutableString stringWithFormat:@"  %@ | %@", bundle.bundleIdentifier, file];
        for (NSString *key in @[ @"CFBundleName", @"CFBundleDisplayName", @"CFBundleSpokenName" ]) if (info[key] && ![info[key] isEqual:file]) [line appendFormat:@" %@=%@", [key substringFromIndex:8], info[key]];
        if (![shown isEqualToString:file]) [line appendFormat:@" shown=%@", shown];
        for (NSString *key in @[ @"LSUIElement", @"LSBackgroundOnly" ]) if ([info[key] boolValue]) [line appendFormat:@" %@", key];
        if (info[@"LSApplicationCategoryType"]) [line appendFormat:@" (%@)", [info[@"LSApplicationCategoryType"] stringByReplacingOccurrencesOfString:@"public.app-category." withString:@""]];
        if (info[@"CFBundleAlternateNames"]) [line appendFormat:@" also=%@", [info[@"CFBundleAlternateNames"] componentsJoinedByString:@","]];
        say(line);
    }
}

// ---- what `open` does
typedef OSErr (*Front)(ProcessSerialNumber *);
typedef OSStatus (*PidOf)(const ProcessSerialNumber *, pid_t *);

static pid_t frontPid(void) {
    ProcessSerialNumber number;
    pid_t pid = 0;
    if (((Front)dlsym(RTLD_DEFAULT, "GetFrontProcess"))(&number) != 0) return 0;
    ((PidOf)dlsym(RTLD_DEFAULT, "GetProcessPID"))(&number, &pid);
    return pid;
}

static NSUInteger onScreen(pid_t pid) {
    NSArray *all = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, 0));
    NSUInteger count = 0;
    for (NSDictionary *each in all) count += [each[@"kCGWindowOwnerPID"] intValue] == pid && [each[@"kCGWindowLayer"] intValue] == 0;
    return count;
}

static NSUInteger named(pid_t pid) {
    AXUIElementRef app = AXUIElementCreateApplication(pid);
    AXUIElementSetMessagingTimeout(app, 0.5);
    CFTypeRef windows = NULL;
    AXUIElementCopyAttributeValue(app, CFSTR("AXWindows"), &windows);
    NSUInteger count = windows ? (NSUInteger)CFArrayGetCount(windows) : 0;
    if (windows) CFRelease(windows);
    CFRelease(app);
    return count;
}

static pid_t running(NSString *path) {
    // The list of running apps is kept current only by a run loop, so each look asks for the processes anew.
    NSString *program = [NSBundle bundleWithPath:path].executablePath;
    NSTask *task = [[NSTask alloc] init];
    NSPipe *out = [NSPipe pipe];
    task.executableURL = [NSURL fileURLWithPath:@"/usr/bin/pgrep"];
    task.arguments = @[ @"-nf", [@"^" stringByAppendingString:program ?: @"?"] ];
    task.standardOutput = out;
    [task launchAndReturnError:nil];
    NSString *told = [[NSString alloc] initWithData:[out.fileHandleForReading readDataToEndOfFile] encoding:NSUTF8StringEncoding];
    [task waitUntilExit];
    return told.intValue;
}

// open <seconds> <bundle> <arguments of open ...>
static void opened(NSArray<NSString *> *words) {
    double most = words[0].doubleValue * 1000;
    NSString *bundle = words[1];
    NSTask *task = [[NSTask alloc] init];
    NSPipe *wrong = [NSPipe pipe];
    task.executableURL = [NSURL fileURLWithPath:@"/usr/bin/open"];
    task.arguments = [words subarrayWithRange:NSMakeRange(2, words.count - 2)];
    task.standardError = wrong;
    double start = now(), over = 0, there = 0, front = 0, shown = 0, listed = 0;
    [task launchAndReturnError:nil];
    pid_t pid = 0;
    while (now() - start < most && !(over && front && shown && listed)) @autoreleasepool {
        if (!over && !task.running) over = now() - start;
        if (!pid) { pid = running(bundle); if (pid) there = now() - start; }
        if (pid && !front && frontPid() == pid) front = now() - start;
        if (pid && !shown && onScreen(pid)) shown = now() - start;
        if (pid && !listed && named(pid)) listed = now() - start;
        if (over && task.terminationStatus != 0) break;
        usleep(4000);
    }
    NSString *said = task.running ? @"" : [[NSString alloc] initWithData:[wrong.fileHandleForReading readDataToEndOfFile] encoding:NSUTF8StringEncoding];
    say([NSString stringWithFormat:@"  open %@: over after %.0f ms with %d, process %d after %.0f, in front after %.0f, a window on the screen after %.0f, named after %.0f (%lu on screen, %lu named) %@",
        [task.arguments componentsJoinedByString:@" "], over, task.running ? -1 : task.terminationStatus, pid, there, front, shown, listed, (unsigned long)onScreen(pid), (unsigned long)named(pid), said]);
}

int main(int count, const char **arguments) {
    @autoreleasepool {
        NSMutableArray<NSString *> *words = [NSMutableArray array];
        for (int index = 1; index < count; index += 1) [words addObject:@(arguments[index])];
        if ([words[0] isEqualToString:@"list"]) list();
        else opened([words subarrayWithRange:NSMakeRange(1, words.count - 1)]);
    }
    return 0;
}
