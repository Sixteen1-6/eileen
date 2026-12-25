// TRIAL, never merged: clicks once at a place, and then ends at once (`ends`), after the system has
// counted the click (`counted`), or a tenth of a second later (`stays`).
#include <ApplicationServices/ApplicationServices.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

static uint32_t ups(void) {
    return CGEventSourceCounterForEventType(kCGEventSourceStateCombinedSessionState, kCGEventLeftMouseUp);
}

int main(int count, char **args) {
    if (count < 4) return 1;
    CGPoint at = CGPointMake(atof(args[1]), atof(args[2]));
    uint32_t before = ups();
    uint64_t start = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
    CGEventPost(kCGHIDEventTap, CGEventCreateMouseEvent(NULL, kCGEventLeftMouseDown, at, 0));
    CGEventPost(kCGHIDEventTap, CGEventCreateMouseEvent(NULL, kCGEventLeftMouseUp, at, 0));
    double posted = (clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - start) / 1e6;
    if (!strcmp(args[3], "stays")) usleep(100000);
    if (!strcmp(args[3], "counted")) {
        while (ups() == before && clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - start < 2000000000ull) usleep(500);
    }
    printf("posted in %.2f ms, counted %u after %.2f ms\n", posted, ups() - before, (clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - start) / 1e6);
    return 0;
}
