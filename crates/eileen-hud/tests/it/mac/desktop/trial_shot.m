// TRIAL, never merged: what ScreenCaptureKit gives of a part of the first display, as a picture
// with all of the display's pixels.
#import <AppKit/AppKit.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#include <stdio.h>
#include <stdlib.h>

int main(int count, const char **args) {
    @autoreleasepool {
        if (count < 7) return 1;
        setbuf(stdout, NULL);
        [NSApplication sharedApplication];
        NSString *path = @(args[1]);
        pid_t pid = atoi(args[2]);
        CGRect part = CGRectMake(atof(args[3]), atof(args[4]), atof(args[5]), atof(args[6]));
        CGFloat scale = NSScreen.screens.firstObject.backingScaleFactor;
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        [SCShareableContent getShareableContentExcludingDesktopWindows:NO onScreenWindowsOnly:YES completionHandler:^(SCShareableContent *content, NSError *error) {
            if (!content) {
                printf("no content: %s; ", error.description.UTF8String);
                dispatch_semaphore_signal(done);
                return;
            }
            for (SCWindow *window in content.windows) {
                if (window.owningApplication.processID == pid) printf("lists window %u; ", window.windowID);
            }
            SCDisplay *display = content.displays.firstObject;
            for (SCDisplay *each in content.displays) {
                if (each.displayID == CGMainDisplayID()) display = each;
            }
            SCContentFilter *filter = [[SCContentFilter alloc] initWithDisplay:display excludingWindows:@[]];
            SCStreamConfiguration *how = [[SCStreamConfiguration alloc] init];
            how.sourceRect = part;
            how.width = part.size.width * scale;
            how.height = part.size.height * scale;
            how.showsCursor = NO;
            [SCScreenshotManager captureImageWithFilter:filter configuration:how completionHandler:^(CGImageRef image, NSError *error) {
                if (image) {
                    NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithCGImage:image];
                    NSData *png = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
                    printf("saved %d; ", [png writeToFile:path atomically:YES]);
                } else {
                    printf("no image: %s; ", error.description.UTF8String);
                }
                dispatch_semaphore_signal(done);
            }];
        }];
        long late = dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 15 * NSEC_PER_SEC));
        printf("%s\n", late ? "too late" : "done");
    }
    return 0;
}
