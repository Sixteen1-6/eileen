// Whether NSScreen follows a display's change in a program with a plain loop. It never merges.
#import <AppKit/AppKit.h>
#import <pthread.h>
#import <unistd.h>

static unsigned active(void) {
    uint32_t count = 0;
    CGGetActiveDisplayList(0, NULL, &count);
    return count;
}

static void *look(void *unused) {
    (void)unused;
    CGDirectDisplayID display = CGMainDisplayID();
    CFArrayRef modes = CGDisplayCopyAllDisplayModes(display, NULL);
    CGDisplayModeRef old = CGDisplayCopyDisplayMode(display);
    CGDisplayModeRef other = NULL;
    for (CFIndex index = 0; modes != NULL && index < CFArrayGetCount(modes); index += 1) {
        CGDisplayModeRef mode = (CGDisplayModeRef)CFArrayGetValueAtIndex(modes, index);
        if (CGDisplayModeGetWidth(mode) != CGDisplayModeGetWidth(old)) {
            other = mode;
        }
    }
    printf("  %ld modes, now %zu x %zu\n", modes == NULL ? 0L : (long)CFArrayGetCount(modes), CGDisplayModeGetWidth(old), CGDisplayModeGetHeight(old));
    CFUUIDRef uuid = CGDisplayCreateUUIDFromDisplayID(display);
    NSString *named = uuid == NULL ? @"none" : CFBridgingRelease(CFUUIDCreateString(NULL, uuid));
    printf("  uuid %s, %u active\n", named.UTF8String, active());
    for (int turn = 0; turn < 44; turn += 1) {
        if (turn == 6 && other != NULL) {
            printf("  set %d\n", CGDisplaySetDisplayMode(display, other, NULL));
        }
        if (turn == 16) {
            printf("  set back %d\n", CGDisplaySetDisplayMode(display, old, NULL));
        }
        if (turn == 22 || turn == 34) {
            NSString *hides = turn == 22 ? @"true" : @"false";
            NSString *order = [NSString stringWithFormat:@"defaults write com.apple.dock autohide -bool %@; killall Dock", hides];
            printf("  the Dock hides itself: %s, %d\n", hides.UTF8String, system(order.UTF8String));
        }
        __block NSRect frame = NSZeroRect;
        __block NSRect visible = NSZeroRect;
        __block NSString *name = nil;
        dispatch_semaphore_t answered = dispatch_semaphore_create(0);
        dispatch_async(dispatch_get_main_queue(), ^{
            NSScreen *screen = NSScreen.screens.firstObject;
            frame = screen.frame;
            visible = screen.visibleFrame;
            name = screen.localizedName;
            dispatch_semaphore_signal(answered);
        });
        long late = dispatch_semaphore_wait(answered, dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC));
        CGRect bounds = CGDisplayBounds(display);
        NSRect here = NSScreen.screens.firstObject.visibleFrame;
        printf("  %2d late=%ld screen=%s free=%s name=%s bounds=%g x %g asked here: free=%s\n", turn, late, NSStringFromRect(frame).UTF8String,
            NSStringFromRect(visible).UTF8String, name.UTF8String, bounds.size.width, bounds.size.height, NSStringFromRect(here).UTF8String);
        fflush(stdout);
        usleep(150000);
    }
    exit(0);
}

int main(int count, char **given) {
    (void)given;
    @autoreleasepool {
        printf("  before a loop: %s\n", NSStringFromRect(NSScreen.mainScreen.frame).UTF8String);
        pthread_t thread;
        pthread_create(&thread, NULL, look, NULL);
        if (count > 1) {
            [[NSApplication sharedApplication] setActivationPolicy:NSApplicationActivationPolicyProhibited];
            [NSApp run];
        } else {
            CFRunLoopRun();
        }
    }
    printf("  the loop ended\n");
    return 0;
}
