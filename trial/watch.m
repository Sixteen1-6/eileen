// Prints whether somebody watches the screen, as the window server knows it. It never merges.
#import <AppKit/AppKit.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <dlfcn.h>

typedef bool (*Watched)(void);
static double now(void) { return fmod(NSDate.date.timeIntervalSince1970 * 1000, 1e7); }

@interface Output : NSObject <SCStreamOutput>
@property int frames;
@end
@implementation Output
- (void)stream:(SCStream *)stream didOutputSampleBuffer:(CMSampleBufferRef)buffer ofType:(SCStreamOutputType)type { self.frames++; }
@end

static void stream(bool one, int ms) {
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    __block SCShareableContent *content = nil;
    [SCShareableContent getShareableContentExcludingDesktopWindows:NO onScreenWindowsOnly:YES completionHandler:^(SCShareableContent *found, NSError *error) {
        content = found; if (error) printf("  no content: %s\n", error.description.UTF8String); dispatch_semaphore_signal(done);
    }];
    dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 8 * NSEC_PER_SEC));
    if (!content) return;
    SCWindow *window = nil;
    for (SCWindow *each in content.windows) if (each.windowLayer == 0 && each.frame.size.width > 200) { window = each; break; }
    SCContentFilter *filter = one && window ? [[SCContentFilter alloc] initWithDesktopIndependentWindow:window]
        : [[SCContentFilter alloc] initWithDisplay:content.displays.firstObject excludingWindows:@[]];
    if (one) printf("  the window: %s\n", window ? [NSString stringWithFormat:@"%u %@ of %@", window.windowID, window.title, window.owningApplication.applicationName].UTF8String : "none");
    SCStreamConfiguration *how = [SCStreamConfiguration new];
    how.width = 640; how.height = 400;
    SCStream *stream = [[SCStream alloc] initWithFilter:filter configuration:how delegate:nil];
    Output *output = [Output new];
    NSError *error = nil;
    [stream addStreamOutput:output type:SCStreamOutputTypeScreen sampleHandlerQueue:dispatch_get_global_queue(0, 0) error:&error];
    [stream startCaptureWithCompletionHandler:^(NSError *error) { printf("  at %.0f the stream starts: %s\n", now(), error ? error.description.UTF8String : "well"); fflush(stdout); dispatch_semaphore_signal(done); }];
    dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 8 * NSEC_PER_SEC));
    usleep(ms * 1000);
    [stream stopCaptureWithCompletionHandler:^(NSError *error) { printf("  at %.0f the stream has ended, %d frames\n", now(), output.frames); fflush(stdout); dispatch_semaphore_signal(done); }];
    dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 8 * NSEC_PER_SEC));
}

int main(int count, const char **arguments) {
    @autoreleasepool {
        NSString *what = @(arguments[1]);
        int ms = count > 2 ? atoi(arguments[2]) : 1000;
        if ([what isEqualToString:@"screen"]) { [NSApplication sharedApplication]; stream(false, ms); return 0; }
        if ([what isEqualToString:@"window"]) { [NSApplication sharedApplication]; stream(true, ms); return 0; }
        if ([what isEqualToString:@"idle"]) {
            double begin = now();
            for (int at = 0; at < 3; at++) {
                printf("  any %.3f s, any of the session %.3f s, moved %.3f s, key %.3f s, buttons %d%d%d\n",
                    CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateHIDSystemState, kCGAnyInputEventType),
                    CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateCombinedSessionState, kCGAnyInputEventType),
                    CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateHIDSystemState, kCGEventMouseMoved),
                    CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateHIDSystemState, kCGEventKeyDown),
                    CGEventSourceButtonState(kCGEventSourceStateHIDSystemState, 0), CGEventSourceButtonState(kCGEventSourceStateHIDSystemState, 1), CGEventSourceButtonState(kCGEventSourceStateHIDSystemState, 2));
                usleep(300000);
            }
            CGEventRef move = CGEventCreateMouseEvent(NULL, kCGEventMouseMoved, CGPointMake(400, 300), 0);
            CGEventPost(kCGHIDEventTap, move); usleep(50000);
            printf("  50 ms after a move that was posted at the HID tap: %.3f s, session %.3f s\n", CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateHIDSystemState, kCGAnyInputEventType), CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateCombinedSessionState, kCGAnyInputEventType));
            usleep(700000);
            CGEventPost(kCGSessionEventTap, move); usleep(50000);
            printf("  50 ms after one that was posted to the session: %.3f s, session %.3f s\n", CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateHIDSystemState, kCGAnyInputEventType), CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateCombinedSessionState, kCGAnyInputEventType));
            usleep(700000);
            CGEventPostToPid(NSProcessInfo.processInfo.processIdentifier, move); usleep(50000);
            printf("  50 ms after one that was posted to a process: %.3f s, session %.3f s; %.0f ms in all\n", CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateHIDSystemState, kCGAnyInputEventType), CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateCombinedSessionState, kCGAnyInputEventType), now() - begin);
            return 0;
        }
        if ([what isEqualToString:@"now"]) return ((Watched)dlsym(RTLD_DEFAULT, "CGSIsScreenWatcherPresent"))() ? 0 : 1;
        void *skylight = dlopen("/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight", RTLD_LAZY);
        const char *names[] = {"CGSIsScreenWatcherPresent", "SLSIsScreenWatcherPresent"};
        Watched ask[4]; int found = 0;
        for (int at = 0; at < 2; at++) {
            Watched here = (Watched)dlsym(RTLD_DEFAULT, names[at]), there = skylight ? (Watched)dlsym(skylight, names[at]) : NULL;
            printf("  %s: %s here, %s in SkyLight\n", names[at], here ? "found" : "not", there ? "found" : "not");
            if (here || there) ask[found++] = here ?: there;
        }
        fflush(stdout);
        if (!found) return 0;
        double begin = now(), slowest = 0; int last = -1, looks = 0;
        while (now() - begin < ms) {
            double from = now();
            bool is = ask[0](), also = found > 1 ? ask[1]() : is;
            double took = now() - from; if (took > slowest) slowest = took;
            looks++;
            int state = is * 2 + also;
            if (state != last) { printf("  at %.0f watched: %d %d (%.3f ms)\n", now(), is, also, took); fflush(stdout); last = state; }
            usleep(10000);
        }
        printf("  at %.0f %d looks, the slowest %.3f ms\n", now(), looks, slowest);
    }
    return 0;
}
