// What macOS calls the apps, asked in several ways, by a program that has no language of its own. It never merges.
// names <app> …     what each way gives for these apps
// names             how long each way takes for all apps
#import <AppKit/AppKit.h>

static double now(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1e6; }
static void say(NSString *line) { puts(line.UTF8String); fflush(stdout); }

static NSString *shown(NSURL *url) {
    NSString *name = nil;
    [url getResourceValue:&name forKey:NSURLLocalizedNameKey error:nil];
    return name;
}
static NSString *own(NSBundle *bundle, NSString *key) { return [bundle objectForInfoDictionaryKey:key]; }
static NSString *in(NSBundle *bundle, NSString *key, NSArray *languages) { return [bundle localizedStringForKey:key value:@"-" table:@"InfoPlist" localizations:languages]; }

int main(int count, const char **arguments) {
    @autoreleasepool {
        NSArray *languages = CFBridgingRelease(CFLocaleCopyPreferredLanguages());
        if (count > 1) say([NSString stringWithFormat:@"  the user's languages: %@; this program's: %@", [languages componentsJoinedByString:@" "], [NSBundle.mainBundle.preferredLocalizations componentsJoinedByString:@" "]]);
        for (int nth = 1; nth < count; nth += 1) {
            NSURL *url = [NSURL fileURLWithPath:@(arguments[nth]) isDirectory:YES];
            NSBundle *bundle = [NSBundle bundleWithURL:url];
            NSArray *best = [NSBundle preferredLocalizationsFromArray:bundle.localizations forPreferences:languages];
            say([NSString stringWithFormat:@"  %@: shown '%@'; for its folder '%@'; its own '%@' '%@'; in the user's language '%@' '%@'; best of %lu: %@; marked %@", url.lastPathComponent, shown(url), [NSFileManager.defaultManager displayNameAtPath:url.path], own(bundle, @"CFBundleDisplayName"), own(bundle, @"CFBundleName"), in(bundle, @"CFBundleDisplayName", languages), in(bundle, @"CFBundleName", languages), (unsigned long)bundle.localizations.count, [best componentsJoinedByString:@" "], bundle.infoDictionary[@"LSHasLocalizedDisplayName"]]);
        }
        if (count > 1) return 0;
        NSMutableArray *all = [NSMutableArray array];
        for (NSString *folder in @[ @"/Applications", @"/System/Applications", @"/System/Applications/Utilities", @"/System/Library/CoreServices/Applications" ])
            for (NSURL *url in [NSFileManager.defaultManager contentsOfDirectoryAtURL:[NSURL fileURLWithPath:folder] includingPropertiesForKeys:nil options:0 error:nil]) if ([url.pathExtension isEqualToString:@"app"]) [all addObject:url];
        for (int round = 0; round < 2; round += 1) {
            double from = now(); NSUInteger other = 0;
            for (NSURL *url in all) @autoreleasepool { other += ![shown(url) isEqualToString:url.lastPathComponent.stringByDeletingPathExtension]; }
            say([NSString stringWithFormat:@"  the names shown of %lu apps: %.0f ms, %lu other than the file's", (unsigned long)all.count, now() - from, (unsigned long)other]);
            from = now(); other = 0;
            for (NSURL *url in all) @autoreleasepool {
                NSBundle *bundle = [NSBundle bundleWithURL:url];
                NSString *name = in(bundle, @"CFBundleDisplayName", languages), *second = in(bundle, @"CFBundleName", languages);
                other += ![name isEqualToString:@"-"] || ![second isEqualToString:@"-"];
            }
            say([NSString stringWithFormat:@"  those in the user's language: %.0f ms, %lu have one", now() - from, (unsigned long)other]);
        }
    }
    return 0;
}
