// An app that shows the kinds of windows that apps show while they start, each called what it is. It never merges.
#import <AppKit/AppKit.h>

static NSMutableArray *all;

static NSWindow *made(Class class, NSWindowStyleMask style, NSInteger level, NSString *title) {
    NSRect frame = NSMakeRect(60 + 40 * all.count, 60 + 40 * all.count, 320, 200);
    NSWindow *window = [[class alloc] initWithContentRect:frame styleMask:style backing:NSBackingStoreBuffered defer:NO];
    window.title = title;
    window.level = level;
    window.releasedWhenClosed = NO;
    window.hidesOnDeactivate = NO;
    window.contentView = [NSTextField labelWithString:title];
    [window orderFrontRegardless];
    [all addObject:window];
    return window;
}

int main(int count, const char **arguments) {
    @autoreleasepool {
        all = [NSMutableArray array];
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        NSWindowStyleMask none = NSWindowStyleMaskBorderless, titled = NSWindowStyleMaskTitled;
        made(NSPanel.class, none, NSNormalWindowLevel, @"panel without a frame");
        made(NSPanel.class, none | NSWindowStyleMaskNonactivatingPanel, NSNormalWindowLevel, @"panel that takes no keys");
        made(NSPanel.class, none, NSFloatingWindowLevel, @"panel without a frame, floating");
        made(NSPanel.class, none, NSModalPanelWindowLevel, @"panel without a frame, as an alert");
        made(NSPanel.class, none, NSPopUpMenuWindowLevel, @"panel without a frame, as a menu");
        made(NSWindow.class, none, NSNormalWindowLevel, @"window without a frame");
        made(NSWindow.class, none, NSFloatingWindowLevel, @"window without a frame, floating");
        made(NSWindow.class, none, NSModalPanelWindowLevel, @"window without a frame, as an alert");
        made(NSPanel.class, titled, NSNormalWindowLevel, @"panel with a title only");
        made(NSWindow.class, titled, NSNormalWindowLevel, @"window with a title only");
        NSWindow *bare = made(NSWindow.class, titled | NSWindowStyleMaskFullSizeContentView, NSNormalWindowLevel, @"window that hides its title");
        bare.titleVisibility = NSWindowTitleHidden;
        bare.titlebarAppearsTransparent = YES;
        for (NSWindowButton button = NSWindowCloseButton; button <= NSWindowZoomButton; button += 1) [bare standardWindowButton:button].hidden = YES;
        NSWindow *whole = made(NSWindow.class, titled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable, NSNormalWindowLevel, @"ordinary window");
        if (count > 1) [whole makeKeyAndOrderFront:nil];
        [NSApp performSelector:@selector(terminate:) withObject:nil afterDelay:60];
        [NSApp run];
    }
    return 0;
}
