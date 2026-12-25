// TRIAL, never merged: plays a film with the system's own player, in a window or in full-screen
// mode, as the files in its folder say, until there is none called `open`.
#import <AVFoundation/AVFoundation.h>
#import <AVKit/AVKit.h>
#import <AppKit/AppKit.h>

static NSString *folder;

static BOOL has(NSString *name) {
    return [NSFileManager.defaultManager fileExistsAtPath:[folder stringByAppendingPathComponent:name]];
}

int main(int count, const char **args) {
    @autoreleasepool {
        if (count < 3) return 1;
        folder = @(args[1]);
        NSApplication *app = NSApplication.sharedApplication;
        [app setActivationPolicy:NSApplicationActivationPolicyRegular];
        [app finishLaunching];
        NSRect place = NSMakeRect(100, 150, 640, 400);
        NSWindow *window = [[NSWindow alloc] initWithContentRect:place styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskResizable backing:NSBackingStoreBuffered defer:NO];
        window.releasedWhenClosed = NO;
        window.collectionBehavior = NSWindowCollectionBehaviorFullScreenPrimary;
        AVPlayerView *view = [[AVPlayerView alloc] initWithFrame:NSMakeRect(0, 0, 640, 400)];
        AVPlayer *player = [AVPlayer playerWithURL:[NSURL fileURLWithPath:@(args[2])]];
        player.preventsDisplaySleepDuringVideoPlayback = YES;
        view.player = player;
        window.contentView = view;
        [window makeKeyAndOrderFront:nil];
        [app activateIgnoringOtherApps:YES];
        BOOL plays = NO, moves = NO;
        NSString *before = @"";
        while (has(@"open")) {
            @autoreleasepool {
                NSEvent *event = [app nextEventMatchingMask:NSEventMaskAny untilDate:[NSDate dateWithTimeIntervalSinceNow:0.05] inMode:NSDefaultRunLoopMode dequeue:YES];
                if (event) [app sendEvent:event];
                if (has(@"play") != plays) {
                    plays = !plays;
                    if (plays) [player play];
                    else [player pause];
                }
                BOOL full = (window.styleMask & NSWindowStyleMaskFullScreen) != 0;
                if (has(@"full") == full) moves = NO;
                else if (!moves) {
                    [window toggleFullScreen:nil];
                    moves = YES;
                }
                NSString *now = [NSString stringWithFormat:@"rate %g, full %d, status %ld, keeps awake %d, in front %d", player.rate, full, (long)player.status, player.preventsDisplaySleepDuringVideoPlayback, app.active];
                if (![now isEqual:before]) {
                    [now writeToFile:[folder stringByAppendingPathComponent:@"state"] atomically:YES encoding:NSUTF8StringEncoding error:NULL];
                    before = now;
                }
            }
        }
        [player pause];
    }
    return 0;
}
