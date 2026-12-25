// TRIAL, never merged: a mouse that a program makes as a driver does, and presses that programs
// make in other ways, each at a place of the screen.
#include <ApplicationServices/ApplicationServices.h>
#include <IOKit/IOKitLib.h>
#include <IOKit/hidsystem/IOHIDLib.h>
#include <IOKit/hidsystem/IOHIDParameter.h>
#include <dispatch/dispatch.h>
#include <dlfcn.h>
#include <mach/mach_time.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

typedef void *Device;
typedef void *Hid;

static void *find(const char *name) {
    void *found = dlsym(RTLD_DEFAULT, name);
    if (!found) printf("no function %s; ", name);
    return found;
}

// Three buttons, and how far it moved.
static const uint8_t descriptor[] = {
    0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x09, 0x01, 0xA1, 0x00, 0x05, 0x09, 0x19, 0x01,
    0x29, 0x03, 0x15, 0x00, 0x25, 0x01, 0x95, 0x03, 0x75, 0x01, 0x81, 0x02, 0x95, 0x01,
    0x75, 0x05, 0x81, 0x03, 0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x15, 0x81, 0x25, 0x7F,
    0x75, 0x08, 0x95, 0x02, 0x81, 0x06, 0xC0, 0xC0};

static Device device;
static IOReturn (*handle)(Device, uint64_t, const uint8_t *, CFIndex);

static int plug_in(void) {
    int vendor = 0x05AC + 0x1000, product = 1;
    CFMutableDictionaryRef has = CFDictionaryCreateMutable(
        NULL, 0, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    CFDictionarySetValue(has, CFSTR("ReportDescriptor"), CFDataCreate(NULL, descriptor, sizeof descriptor));
    CFDictionarySetValue(has, CFSTR("VendorID"), CFNumberCreate(NULL, kCFNumberIntType, &vendor));
    CFDictionarySetValue(has, CFSTR("ProductID"), CFNumberCreate(NULL, kCFNumberIntType, &product));
    CFDictionarySetValue(has, CFSTR("Product"), CFSTR("A trial mouse"));
    CFDictionarySetValue(has, CFSTR("Transport"), CFSTR("USB"));
    Device (*create)(CFAllocatorRef, CFDictionaryRef, IOOptionBits) = find("IOHIDUserDeviceCreateWithProperties");
    if (!create) create = find("IOHIDUserDeviceCreateWithOptions");
    void (*queue)(Device, dispatch_queue_t) = find("IOHIDUserDeviceSetDispatchQueue");
    void (*cancel)(Device, dispatch_block_t) = find("IOHIDUserDeviceSetCancelHandler");
    void (*activate)(Device) = find("IOHIDUserDeviceActivate");
    handle = find("IOHIDUserDeviceHandleReportWithTimeStamp");
    if (!create || !handle) return 0;
    device = create(NULL, has, 0);
    printf("device %s; ", device ? "made" : "refused");
    if (!device) return 0;
    if (queue && cancel && activate) {
        queue(device, dispatch_queue_create("mouse", NULL));
        cancel(device, ^{});
        activate(device);
    }
    sleep(3);
    return 1;
}

static void report(uint8_t buttons, int8_t x, int8_t y) {
    uint8_t bytes[3] = {buttons, (uint8_t)x, (uint8_t)y};
    IOReturn error = handle(device, mach_absolute_time(), bytes, sizeof bytes);
    if (error) printf("report %x; ", error);
    usleep(100000);
}

static void by_hand(CGPoint at) {
    CGWarpMouseCursorPosition(at);
    usleep(600000);
    report(0, 1, 0);
    report(0, -1, 0);
    CGEventRef now = CGEventCreate(NULL);
    CGPoint is = CGEventGetLocation(now);
    printf("the pointer is at %g %g; ", is.x, is.y);
    report(1, 0, 0);
    report(0, 0, 0);
    usleep(500000);
}

static CGEventRef caught;

static CGEventRef tapped(CGEventTapProxy proxy, CGEventType type, CGEventRef event, void *info) {
    if (type == kCGEventLeftMouseDown && !caught) caught = CGEventCreateCopy(event);
    return event;
}

static void press(CGEventRef down, CGPoint at, int tap, pid_t pid) {
    CGEventSetLocation(down, at);
    CGEventSetTimestamp(down, clock_gettime_nsec_np(CLOCK_UPTIME_RAW));
    CGEventRef up = CGEventCreateMouseEvent(NULL, kCGEventLeftMouseUp, at, 0);
    if (tap == 3) {
        CGEventPostToPid(pid, down);
        CGEventPostToPid(pid, up);
    } else {
        CGEventPost(tap, down);
        CGEventPost(tap, up);
    }
    usleep(500000);
}

int main(int count, char **args) {
    const char *how = args[1];
    CGPoint at = {atof(args[2]), atof(args[3])};
    pid_t pid = atoi(args[4]);
    setbuf(stdout, NULL);
    if (!strcmp(how, "hand")) {
        if (!plug_in()) return 1;
        by_hand(at);
        by_hand(at);
    } else if (!strcmp(how, "replay")) {
        // A press by that mouse on the label beside the button, caught and posted on the button.
        if (!plug_in()) return 1;
        CFMachPortRef tap = CGEventTapCreate(kCGSessionEventTap, kCGHeadInsertEventTap,
            kCGEventTapOptionListenOnly, CGEventMaskBit(kCGEventLeftMouseDown), tapped, NULL);
        printf("tap %s; ", tap ? "made" : "refused");
        if (!tap) return 1;
        CFRunLoopAddSource(CFRunLoopGetCurrent(), CFMachPortCreateRunLoopSource(NULL, tap, 0), kCFRunLoopCommonModes);
        dispatch_async(dispatch_get_global_queue(0, 0), ^{ by_hand(CGPointMake(at.x + 180, at.y)); });
        CFRunLoopRunInMode(kCFRunLoopDefaultMode, 4, false);
        printf("caught %s; ", caught ? "one" : "none");
        if (!caught) return 1;
        Hid (*copies)(CGEventRef) = find("CGEventCopyIOHIDEvent");
        void (*sets)(CGEventRef, Hid) = find("CGEventSetIOHIDEvent");
        Hid hid = copies ? copies(caught) : NULL;
        printf("its HID event is %s; ", hid ? "there" : "missing");
        for (int tap = 0; tap < 4; tap++) {
            printf("replayed at %d; ", tap);
            press(CGEventCreateCopy(caught), at, tap, pid);
        }
        if (hid && sets) {
            for (int tap = 0; tap < 4; tap++) {
                CGEventRef forged = CGEventCreateMouseEvent(NULL, kCGEventLeftMouseDown, at, 0);
                sets(forged, hid);
                CGEventSetIntegerValueField(forged, kCGEventSourceUnixProcessID, 0);
                CGEventSetIntegerValueField(forged, kCGEventSourceStateID, 1);
                CGEventSetIntegerValueField(forged, kCGEventSourceUserID, 0);
                printf("with its HID event at %d; ", tap);
                press(forged, at, tap, pid);
            }
        }
    } else if (!strcmp(how, "twice")) {
        CGError (*post)(CGPoint, boolean_t, CGButtonCount, boolean_t, ...) = find("CGPostMouseEvent");
        if (!post) return 1;
        for (int down = 1; down < 7; down++) {
            printf("%d: %d; ", down != 3 && down != 6, post(at, true, 1, down != 3 && down != 6));
            usleep(400000);
        }
    } else if (!strcmp(how, "kernel")) {
        io_connect_t connect = 0;
        io_service_t system = IOServiceGetMatchingService(0, IOServiceMatching(kIOHIDSystemClass));
        printf("open %x; ", IOServiceOpen(system, mach_task_self(), kIOHIDParamConnectType, &connect));
        CGWarpMouseCursorPosition(at);
        usleep(600000);
        NXEventData data;
        memset(&data, 0, sizeof data);
        data.mouse.click = 1;
        data.mouse.eventNum = 1;
        data.mouse.pressure = 255;
        IOGPoint place = {(SInt16)at.x, (SInt16)at.y};
        for (int options = 0; options < 9; options += 8) {
            printf("down %x; ", IOHIDPostEvent(connect, NX_LMOUSEDOWN, place, &data, kNXEventDataVersion, 0, options));
            usleep(200000);
            data.mouse.pressure = 0;
            printf("up %x; ", IOHIDPostEvent(connect, NX_LMOUSEUP, place, &data, kNXEventDataVersion, 0, options));
            usleep(400000);
        }
    } else if (!strcmp(how, "keys")) {
        void *access = dlopen("/System/Library/PrivateFrameworks/UniversalAccess.framework/UniversalAccess", RTLD_NOW);
        void (*set)(boolean_t) = access ? dlsym(access, "UAMouseKeysSetEnabled") : NULL;
        boolean_t (*is)(void) = access ? dlsym(access, "UAMouseKeysIsEnabled") : NULL;
        printf("library %d, set %d, is %d; ", access != NULL, set != NULL, is != NULL);
        if (set) set(true);
        sleep(1);
        if (is) printf("on: %d; ", is());
        CGWarpMouseCursorPosition(at);
        usleep(600000);
        for (int again = 0; again < 2; again++) {
            for (int down = 1; down >= 0; down--) {
                CGEventRef key = CGEventCreateKeyboardEvent(NULL, 87, down);
                CGEventSetFlags(key, kCGEventFlagMaskNumericPad);
                CGEventPost(kCGHIDEventTap, key);
                usleep(200000);
            }
        }
        sleep(1);
        if (set) set(false);
    }
    printf("done\n");
    return 0;
}
