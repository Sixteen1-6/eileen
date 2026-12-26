// mic list | mic listen <seconds>: which programs macOS says use the microphone or play. It never merges.
#import <AVFoundation/AVFoundation.h>
#import <AudioToolbox/AudioToolbox.h>
#import <CoreAudio/CoreAudio.h>
#import <Foundation/Foundation.h>
#import <libproc.h>

static double now(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1e6; }

static UInt32 number(AudioObjectID object, AudioObjectPropertySelector what) {
    AudioObjectPropertyAddress address = {what, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain};
    UInt32 value = 0, size = sizeof value;
    return AudioObjectGetPropertyData(object, &address, 0, NULL, &size, &value) ? 99 : value;
}

static NSString *text(AudioObjectID object, AudioObjectPropertySelector what) {
    AudioObjectPropertyAddress address = {what, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain};
    CFStringRef value = NULL;
    UInt32 size = sizeof value;
    OSStatus status = AudioObjectGetPropertyData(object, &address, 0, NULL, &size, &value);
    return status ? [NSString stringWithFormat:@"<%d>", (int)status] : CFBridgingRelease(value);
}

static void list(void) {
    double start = now();
    AudioObjectPropertyAddress address = {kAudioHardwarePropertyProcessObjectList, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain};
    UInt32 size = 0;
    OSStatus status = AudioObjectGetPropertyDataSize(kAudioObjectSystemObject, &address, 0, NULL, &size);
    AudioObjectID objects[256];
    size = MIN(size, (UInt32)sizeof objects);
    if (!status) status = AudioObjectGetPropertyData(kAudioObjectSystemObject, &address, 0, NULL, &size, objects);
    NSMutableString *says = [NSMutableString string];
    for (UInt32 nth = 0; !status && nth < size / sizeof objects[0]; nth++) {
        char path[PROC_PIDPATHINFO_MAXSIZE] = "?";
        pid_t pid = (pid_t)number(objects[nth], kAudioProcessPropertyPID);
        proc_pidpath(pid, path, sizeof path);
        [says appendFormat:@"  pid %d id '%@' runs %u in %u out %u %s\n", pid, text(objects[nth], kAudioProcessPropertyBundleID),
            number(objects[nth], kAudioProcessPropertyIsRunning), number(objects[nth], kAudioProcessPropertyIsRunningInput),
            number(objects[nth], kAudioProcessPropertyIsRunningOutput), path];
    }
    printf("  processes: status %d, %.1f ms\n%s", (int)status, now() - start, says.UTF8String);
}

static void heard(void *nothing, AudioQueueRef queue, AudioQueueBufferRef sound, const AudioTimeStamp *since, UInt32 count, const AudioStreamPacketDescription *packets) {
    (void)nothing, (void)since, (void)count, (void)packets;
    AudioQueueEnqueueBuffer(queue, sound, 0, NULL);
}

static void hear(double seconds) {
    AudioStreamBasicDescription format = {.mSampleRate = 16000, .mFormatID = kAudioFormatLinearPCM,
        .mFormatFlags = kLinearPCMFormatFlagIsSignedInteger | kLinearPCMFormatFlagIsPacked, .mBytesPerPacket = 2,
        .mFramesPerPacket = 1, .mBytesPerFrame = 2, .mChannelsPerFrame = 1, .mBitsPerChannel = 16};
    AudioQueueRef queue = NULL;
    double start = now();
    OSStatus made = AudioQueueNewInput(&format, heard, NULL, NULL, NULL, 0, &queue);
    for (int nth = 0; !made && nth < 3; nth++) {
        AudioQueueBufferRef sound;
        AudioQueueAllocateBuffer(queue, 3200, &sound);
        AudioQueueEnqueueBuffer(queue, sound, 0, NULL);
    }
    OSStatus started = made ? made : AudioQueueStart(queue, NULL);
    printf("  opening the microphone: made %d, started %d, %.0f ms\n", (int)made, (int)started, now() - start);
    fflush(stdout);
    [NSThread sleepForTimeInterval:seconds];
}

int main(int count, const char **words) {
    @autoreleasepool {
        if (count > 2 && strcmp(words[1], "listen") == 0) { hear(atof(words[2])); return 0; }
        AudioObjectID input = number(kAudioObjectSystemObject, kAudioHardwarePropertyDefaultInputDevice);
        AudioObjectID output = number(kAudioObjectSystemObject, kAudioHardwarePropertyDefaultOutputDevice);
        NSString *names[] = {@"not asked yet", @"restricted", @"denied", @"allowed"};
        long may = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio];
        printf("  the microphone is %s; default input %u '%s', default output %u '%s'\n", names[may & 3].UTF8String,
            input, input && input != 99 ? text(input, kAudioObjectPropertyName).UTF8String : "none", output,
            output && output != 99 ? text(output, kAudioObjectPropertyName).UTF8String : "none");
        list();
        list();
    }
    return 0;
}
