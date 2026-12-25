// TRIAL, never merged: what ScreenCaptureKit gives of a part of the first display, as a picture
// with all of the display's pixels: a screenshot, or the last frame of a stream, which is what a
// call or a recorder shares.
#import <AppKit/AppKit.h>
#import <CoreImage/CoreImage.h>
#import <CoreMedia/CoreMedia.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void save(CGImageRef image, NSString *path) {
    NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithCGImage:image];
    NSData *png = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
    printf("saved %d; ", [png writeToFile:path atomically:YES]);
}

@interface Frames : NSObject <SCStreamOutput, SCStreamDelegate>
@property(strong) id last;
@property int count;
@end
@implementation Frames
- (void)stream:(SCStream *)stream didOutputSampleBuffer:(CMSampleBufferRef)sample ofType:(SCStreamOutputType)type {
    CVImageBufferRef pixels = CMSampleBufferGetImageBuffer(sample);
    if (!pixels) return;
    CIImage *image = [CIImage imageWithCVImageBuffer:pixels];
    self.last = CFBridgingRelease([[CIContext context] createCGImage:image fromRect:image.extent]);
    self.count++;
}
- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error {
    printf("stopped: %s; ", error.description.UTF8String);
}
@end

int main(int count, const char **args) {
    @autoreleasepool {
        if (count < 8) return 1;
        setbuf(stdout, NULL);
        [NSApplication sharedApplication];
        BOOL streams = !strcmp(args[1], "stream");
        NSString *path = @(args[2]);
        pid_t pid = atoi(args[3]);
        CGRect part = CGRectMake(atof(args[4]), atof(args[5]), atof(args[6]), atof(args[7]));
        CGFloat scale = NSScreen.screens.firstObject.backingScaleFactor;
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        Frames *frames = [Frames new];
        __block SCStream *stream;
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
            if (streams) {
                stream = [[SCStream alloc] initWithFilter:filter configuration:how delegate:frames];
                NSError *error = nil;
                dispatch_queue_t queue = dispatch_queue_create("frames", DISPATCH_QUEUE_SERIAL);
                [stream addStreamOutput:frames type:SCStreamOutputTypeScreen sampleHandlerQueue:queue error:&error];
                [stream startCaptureWithCompletionHandler:^(NSError *error) {
                    if (error) printf("no stream: %s; ", error.description.UTF8String);
                    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 1500 * NSEC_PER_MSEC), queue, ^{
                        printf("%d frames; ", frames.count);
                        if (frames.last) save((__bridge CGImageRef)frames.last, path);
                        dispatch_semaphore_signal(done);
                    });
                }];
                return;
            }
            [SCScreenshotManager captureImageWithFilter:filter configuration:how completionHandler:^(CGImageRef image, NSError *error) {
                if (image) save(image, path); else printf("no image: %s; ", error.description.UTF8String);
                dispatch_semaphore_signal(done);
            }];
        }];
        long late = dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 15 * NSEC_PER_SEC));
        printf("%s\n", late ? "too late" : "done");
    }
    return 0;
}
