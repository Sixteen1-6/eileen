//! Clicks by a program, which macOS lets the tests make only with the user's yes to controlling the
//! computer.

use super::{Folder, built, ended, script};

/// Clicks once at this place with the main button, as a program does, and answers whether macOS
/// lets it.
pub(super) async fn click(x: f64, y: f64) -> bool {
    let click = "
        ObjC.import('Cocoa');
        ObjC.bindFunction('CGPreflightPostEventAccess', ['bool', []]);
        function run([x, y]) {
            if (!$.CGPreflightPostEventAccess()) return false;
            for (const kind of [$.kCGEventLeftMouseDown, $.kCGEventLeftMouseUp]) {
                const event = $.CGEventCreateMouseEvent($(), kind, { x: +x, y: +y }, 0);
                $.CGEventPost($.kCGHIDEventTap, event);
            }
            return true;
        }";
    script(click, &[&x.to_string(), &y.to_string()]).await == "true"
}

/// Does the same with all on the click that one of a mouse has: the event of a device, and no
/// process. Gives the number of the device, or `None` where macOS lets no program click.
pub(super) async fn click_as_a_mouse(x: f64, y: f64) -> Option<String> {
    const CLICKS: &str = "
        #include <ApplicationServices/ApplicationServices.h>
        #include <IOKit/IOKitLib.h>
        #include <dlfcn.h>
        #include <mach/mach_time.h>
        #include <stdio.h>
        #include <stdlib.h>
        // Apple documents none of the three.
        typedef CFTypeRef (*Makes)(CFAllocatorRef, uint64_t, double, double, double, uint32_t,
                                   uint32_t, uint32_t);
        typedef void (*Numbers)(CFTypeRef, uint64_t);
        typedef void (*Attaches)(CGEventRef, CFTypeRef);
        int main(int count, char **args) {
            if (!CGPreflightPostEventAccess()) return 0;
            Makes makes = (Makes)dlsym(RTLD_DEFAULT, \"IOHIDEventCreateRelativePointerEvent\");
            Numbers numbers = (Numbers)dlsym(RTLD_DEFAULT, \"IOHIDEventSetSenderID\");
            Attaches attaches = (Attaches)dlsym(RTLD_DEFAULT, \"SLEventSetIOHIDEvent\");
            if (!makes || !numbers || !attaches) return 1;
            uint64_t device = 0;
            CFDictionaryRef any = IOServiceMatching(\"IOHIDEventService\");
            io_service_t service = IOServiceGetMatchingService(0, any);
            if (IORegistryEntryGetRegistryEntryID(service, &device)) return 2;
            CGPoint at = {atof(args[1]), atof(args[2])};
            for (int up = 0; up < 2; up++) {
                CGEventType kind = up ? kCGEventLeftMouseUp : kCGEventLeftMouseDown;
                CGEventRef click = CGEventCreateMouseEvent(NULL, kind, at, kCGMouseButtonLeft);
                CFTypeRef event = makes(NULL, mach_absolute_time(), 0, 0, 0, !up, up, 0);
                numbers(event, device);
                attaches(click, event);
                CGEventSetIntegerValueField(click, kCGEventSourceUnixProcessID, 0);
                CGEventPost(kCGHIDEventTap, click);
            }
            return printf(\"%#llx\", device) < 0;
        }";
    let folder = Folder::new("clicks");
    let clicks = built(&folder, CLICKS).await;
    let device = ended(clicks.args([x.to_string(), y.to_string()])).await;
    (!device.is_empty()).then_some(device)
}
