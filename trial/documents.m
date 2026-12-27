// What tells an app that keeps documents from others. It never merges.
// documents types       what each app says of the kinds of files that it opens, and who edits some kinds of texts
// documents menu <pid>  the items of an app's menus, by their identifiers, that have to do with documents
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <dlfcn.h>

static double now(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1e6; }
static void say(NSString *line) { puts(line.UTF8String); fflush(stdout); }
static id ask(id element, NSString *name) {
    CFTypeRef value = NULL;
    if (element == nil) return nil;
    return AXUIElementCopyAttributeValue((__bridge AXUIElementRef)element, (__bridge CFStringRef)name, &value) == 0 ? CFBridgingRelease(value) : nil;
}

static void types(void) {
    NSMutableArray<NSString *> *all = [NSMutableArray array];
    for (NSString *folder in @[ @"/System/Applications", @"/System/Applications/Utilities", @"/System/Cryptexes/App/System/Applications", @"/Applications", @"/Applications/Utilities", @"/System/Library/CoreServices/Applications" ])
        for (NSString *name in [[NSFileManager.defaultManager contentsOfDirectoryAtPath:folder error:nil] sortedArrayUsingSelector:@selector(compare:)])
            if ([name hasSuffix:@".app"] && ![name hasPrefix:@"Xcode_"]) [all addObject:[folder stringByAppendingPathComponent:name]];
    double from = now();
    for (NSString *path in all) {
        NSDictionary *info = CFBridgingRelease(CFBundleCopyInfoDictionaryInDirectory((__bridge CFURLRef)[NSURL fileURLWithPath:path]));
        NSMutableSet *edits = [NSMutableSet set], *classes = [NSMutableSet set];
        NSUInteger shows = 0, none = 0;
        for (NSDictionary *type in info[@"CFBundleDocumentTypes"]) {
            if (![type isKindOfClass:[NSDictionary class]]) continue;
            NSString *role = type[@"CFBundleTypeRole"];
            if (type[@"NSDocumentClass"]) [classes addObject:type[@"NSDocumentClass"]];
            if ([role isEqual:@"Editor"]) [edits addObjectsFromArray:type[@"LSItemContentTypes"] ?: type[@"CFBundleTypeExtensions"] ?: @[ type[@"CFBundleTypeName"] ?: @"?" ]];
            else if (role) shows += 1; else none += 1;
        }
        if (edits.count || classes.count) {
            NSString *kinds = [[edits.allObjects sortedArrayUsingSelector:@selector(compare:)] componentsJoinedByString:@" "];
            say([NSString stringWithFormat:@"  %@ | edits %lu: %@ | classes %@ | %lu others, %lu without a role", info[@"CFBundleIdentifier"], (unsigned long)edits.count, kinds.length > 160 ? [kinds substringToIndex:160] : kinds, [classes.allObjects componentsJoinedByString:@" "], (unsigned long)shows, (unsigned long)none]);
        } else if (shows || none) say([NSString stringWithFormat:@"  %@ | only shows %lu, %lu without a role", info[@"CFBundleIdentifier"], (unsigned long)shows, (unsigned long)none]);
    }
    say([NSString stringWithFormat:@"  %lu apps in %.0f ms", (unsigned long)all.count, now() - from]);
    CFArrayRef (*handlers)(CFStringRef, UInt32) = dlsym(RTLD_DEFAULT, "LSCopyAllRoleHandlersForContentType");
    for (NSString *type in @[ @"public.text", @"public.plain-text", @"public.rtf", @"com.apple.rtfd", @"public.html", @"public.source-code", @"org.openxmlformats.wordprocessingml.document", @"net.daringfireball.markdown", @"public.data", @"public.item" ]) {
        double asked = now();
        NSArray *who = handlers ? CFBridgingRelease(handlers((__bridge CFStringRef)type, 4)) : nil;
        say([NSString stringWithFormat:@"  edits %@ (%.1f ms): %@", type, now() - asked, [who componentsJoinedByString:@" "]]);
    }
}

static NSUInteger items;
static NSMutableArray *found;
static void walk(id element, NSUInteger depth) {
    if (depth > 4 || items > 2000) return;
    for (id child in ask(element, @"AXChildren")) {
        items += 1;
        NSString *is = ask(child, @"AXIdentifier");
        if (is && ([is rangeOfString:@"ocument" options:0].length || [is rangeOfString:@"save" options:NSCaseInsensitiveSearch].length)) [found addObject:[NSString stringWithFormat:@"%@ '%@'%s", is, ask(child, @"AXTitle"), [ask(child, @"AXEnabled") boolValue] ? "" : " grey"]];
        walk(child, depth + 1);
    }
}

int main(int count, const char **arguments) {
    @autoreleasepool {
        if ([@(arguments[1]) isEqualToString:@"types"]) { types(); return 0; }
        id app = CFBridgingRelease(AXUIElementCreateApplication(atoi(arguments[2])));
        AXUIElementSetMessagingTimeout((__bridge AXUIElementRef)app, 5);
        found = [NSMutableArray array];
        double from = now();
        id bar = ask(app, @"AXMenuBar");
        // The menu of the system comes first, then the app's own, and the third is the one for files.
        NSArray *menus = ask(bar, @"AXChildren");
        walk(bar, 0);
        say([NSString stringWithFormat:@"  %lu items of %lu menus in %.0f ms: %@", (unsigned long)items, (unsigned long)menus.count, now() - from, [found componentsJoinedByString:@", "]]);
    }
    return 0;
}
