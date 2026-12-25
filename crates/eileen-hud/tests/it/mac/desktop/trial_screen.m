// TRIAL, never merged: changes the displays for a few seconds. Another mode of the first one, or a
// second one with two pixels for each point, beside the first one or with the menu bar.
#import <AppKit/AppKit.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

@interface CGVirtualDisplayMode : NSObject
- (instancetype)initWithWidth:(unsigned)width height:(unsigned)height refreshRate:(double)rate;
@end
@interface CGVirtualDisplaySettings : NSObject
@property(nonatomic) unsigned hiDPI;
@property(retain, nonatomic) NSArray *modes;
@end
@interface CGVirtualDisplayDescriptor : NSObject
@property(retain, nonatomic) dispatch_queue_t queue;
@property(retain, nonatomic) NSString *name;
@property(nonatomic) unsigned maxPixelsWide;
@property(nonatomic) unsigned maxPixelsHigh;
@property(nonatomic) CGSize sizeInMillimeters;
@property(nonatomic) unsigned vendorID;
@property(nonatomic) unsigned productID;
@property(nonatomic) unsigned serialNum;
@end
@interface CGVirtualDisplay : NSObject
@property(readonly, nonatomic) unsigned displayID;
- (instancetype)initWithDescriptor:(CGVirtualDisplayDescriptor *)descriptor;
- (BOOL)applySettings:(CGVirtualDisplaySettings *)settings;
@end

static void wait_for(double seconds) {
    [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:seconds]];
}

static void lists(const char *when) {
    CGDirectDisplayID all[8];
    uint32_t count = 0;
    CGGetActiveDisplayList(8, all, &count);
    printf("%s:", when);
    for (uint32_t at = 0; at < count; at++) {
        CGRect is = CGDisplayBounds(all[at]);
        printf(" %u%s at %g %g of %g %g,", all[at], all[at] == CGMainDisplayID() ? " (main)" : "", is.origin.x, is.origin.y, is.size.width, is.size.height);
    }
    printf("; ");
}

static int another_mode(double seconds) {
    CGDirectDisplayID display = CGMainDisplayID();
    size_t now = CGDisplayPixelsWide(display);
    NSArray *modes = CFBridgingRelease(CGDisplayCopyAllDisplayModes(display, NULL));
    printf("modes");
    CGDisplayModeRef other = NULL;
    for (id each in modes) {
        CGDisplayModeRef mode = (__bridge CGDisplayModeRef)each;
        size_t wide = CGDisplayModeGetWidth(mode), high = CGDisplayModeGetHeight(mode);
        printf(" %zux%zu(%zu)", wide, high, CGDisplayModeGetPixelWidth(mode));
        if (wide != now && wide > 1000 && !other) other = mode;
    }
    printf("; ");
    if (!other) return 1;
    printf("set %d; ", CGDisplaySetDisplayMode(display, other, NULL));
    wait_for(seconds);
    lists("then");
    return 0;
}

static int another_display(double seconds, BOOL has_the_menu_bar) {
    CGDirectDisplayID first = CGMainDisplayID();
    CGVirtualDisplayDescriptor *is = [[NSClassFromString(@"CGVirtualDisplayDescriptor") alloc] init];
    CGVirtualDisplaySettings *has = [[NSClassFromString(@"CGVirtualDisplaySettings") alloc] init];
    printf("classes %d %d; ", is != nil, has != nil);
    if (!is || !has) return 1;
    is.queue = dispatch_get_main_queue();
    is.name = @"A trial display";
    is.maxPixelsWide = 3024;
    is.maxPixelsHigh = 1964;
    is.sizeInMillimeters = CGSizeMake(302, 196);
    is.vendorID = 0x1234;
    is.productID = 1;
    is.serialNum = 1;
    CGVirtualDisplay *display = [[NSClassFromString(@"CGVirtualDisplay") alloc] initWithDescriptor:is];
    has.hiDPI = 1;
    has.modes = @[[[NSClassFromString(@"CGVirtualDisplayMode") alloc] initWithWidth:1512 height:982 refreshRate:60]];
    printf("applied %d as %u; ", [display applySettings:has], display.displayID);
    if (!display.displayID) return 1;
    wait_for(has_the_menu_bar ? 2 : seconds);
    lists("beside");
    if (!has_the_menu_bar) return 0;
    CGDisplayConfigRef change;
    CGBeginDisplayConfiguration(&change);
    CGConfigureDisplayOrigin(change, display.displayID, 0, 0);
    CGConfigureDisplayOrigin(change, first, 1512, 0);
    printf("main %d; ", CGCompleteDisplayConfiguration(change, kCGConfigureForAppOnly));
    wait_for(seconds);
    lists("then");
    return 0;
}

int main(int count, const char **args) {
    @autoreleasepool {
        if (count < 3) return 1;
        setbuf(stdout, NULL);
        lists("before");
        double seconds = atof(args[2]);
        int error = strcmp(args[1], "mode") ? another_display(seconds, !strcmp(args[1], "second")) : another_mode(seconds);
        printf("done\n");
        return error;
    }
}
