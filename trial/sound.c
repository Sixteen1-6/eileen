// Lists the sound devices and how each says it is connected. It never merges.
#include <CoreAudio/CoreAudio.h>
#include <stdio.h>

static void four(UInt32 code) { printf("'%c%c%c%c'", code >> 24, code >> 16 & 255, code >> 8 & 255, code & 255); }

static UInt32 number(AudioObjectID object, UInt32 what, UInt32 where) {
    AudioObjectPropertyAddress address = { what, where, 0 };
    UInt32 value = 0, size = sizeof value;
    OSStatus status = AudioObjectGetPropertyData(object, &address, 0, NULL, &size, &value);
    if (status) { printf("[error %d] ", (int)status); return 0; }
    return value;
}

static void text(AudioObjectID object, UInt32 what) {
    AudioObjectPropertyAddress address = { what, kAudioObjectPropertyScopeGlobal, 0 };
    CFStringRef value = NULL;
    UInt32 size = sizeof value;
    char bytes[200] = "?";
    if (AudioObjectGetPropertyData(object, &address, 0, NULL, &size, &value) == 0 && value) CFStringGetCString(value, bytes, sizeof bytes, kCFStringEncodingUTF8);
    printf(" \"%s\"", bytes);
}

static UInt32 streams(AudioObjectID object, UInt32 scope) {
    AudioObjectPropertyAddress address = { kAudioDevicePropertyStreams, scope, 0 };
    UInt32 size = 0;
    return AudioObjectGetPropertyDataSize(object, &address, 0, NULL, &size) ? 0 : size / sizeof(AudioObjectID);
}

int main(void) {
    printf("  default input %u, output %u\n", number(kAudioObjectSystemObject, kAudioHardwarePropertyDefaultInputDevice, kAudioObjectPropertyScopeGlobal),
           number(kAudioObjectSystemObject, kAudioHardwarePropertyDefaultOutputDevice, kAudioObjectPropertyScopeGlobal));
    AudioObjectPropertyAddress all = { kAudioHardwarePropertyDevices, kAudioObjectPropertyScopeGlobal, 0 };
    AudioObjectID devices[64];
    UInt32 size = sizeof devices;
    if (AudioObjectGetPropertyData(kAudioObjectSystemObject, &all, 0, NULL, &size, devices)) return 1;
    for (UInt32 nth = 0; nth < size / sizeof(AudioObjectID); nth++) {
        printf("  device %u is ", devices[nth]);
        four(number(devices[nth], kAudioDevicePropertyTransportType, kAudioObjectPropertyScopeGlobal));
        printf(", in %u, out %u:", streams(devices[nth], kAudioObjectPropertyScopeInput), streams(devices[nth], kAudioObjectPropertyScopeOutput));
        text(devices[nth], kAudioObjectPropertyName);
        text(devices[nth], kAudioDevicePropertyDeviceUID);
        printf("\n");
    }
    return 0;
}
