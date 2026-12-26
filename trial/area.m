// Prints the free area of the first screen, and with a number of seconds every change of it for that long, each
// time as a new process sees it. It never merges.
#import <AppKit/AppKit.h>

static double now(void) { return fmod(NSDate.date.timeIntervalSince1970 * 1000, 1e7); }

int main(int count, const char **arguments) {
    @autoreleasepool {
        if (count == 1) {
            NSRect all = NSScreen.screens[0].frame, free = NSScreen.screens[0].visibleFrame;
            printf("%g,%g %gx%g", free.origin.x, NSMaxY(all) - NSMaxY(free), free.size.width, free.size.height);
            return 0;
        }
        double begin = now();
        NSString *last = @"";
        while (now() - begin < atof(arguments[1]) * 1000) {
            NSTask *task = [[NSTask alloc] init];
            task.executableURL = [NSURL fileURLWithPath:@(arguments[0])];
            NSPipe *pipe = [NSPipe pipe];
            task.standardOutput = pipe;
            double asked = now();
            if (![task launchAndReturnError:nil]) return 1;
            NSData *data = [pipe.fileHandleForReading readDataToEndOfFile];
            NSString *said = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
            if (![said isEqualToString:last]) { printf("  %.0f free: %s\n", asked, said.UTF8String); fflush(stdout); }
            last = said;
            usleep(20000);
        }
        printf("  %.0f the last one\n", now());
    }
    return 0;
}
