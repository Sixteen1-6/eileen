// TRIAL, never merged: makes a film of 60 seconds, a picture that changes ten times a second over a
// low tone. Each track is fed when it asks, since the file takes the two in turns.
#import <AVFoundation/AVFoundation.h>
#import <CoreVideo/CoreVideo.h>
#include <math.h>
#include <stdio.h>
#include <string.h>

int main(int count, const char **args) {
    @autoreleasepool {
        if (count < 2) return 1;
        const int width = 640, height = 360, rate = 44100;
        NSError *error = nil;
        AVAssetWriter *writer = [AVAssetWriter assetWriterWithURL:[NSURL fileURLWithPath:@(args[1])] fileType:AVFileTypeMPEG4 error:&error];
        AVAssetWriterInput *input = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo outputSettings:@{AVVideoCodecKey: AVVideoCodecTypeH264, AVVideoWidthKey: @(width), AVVideoHeightKey: @(height)}];
        AVAssetWriterInputPixelBufferAdaptor *adaptor = [AVAssetWriterInputPixelBufferAdaptor assetWriterInputPixelBufferAdaptorWithAssetWriterInput:input sourcePixelBufferAttributes:@{
            (__bridge id)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA), (__bridge id)kCVPixelBufferWidthKey: @(width), (__bridge id)kCVPixelBufferHeightKey: @(height),
        }];
        [writer addInput:input];
        AVAssetWriterInput *sound = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeAudio outputSettings:@{AVFormatIDKey: @(kAudioFormatMPEG4AAC), AVSampleRateKey: @(rate), AVNumberOfChannelsKey: @1, AVEncoderBitRateKey: @32000}];
        [writer addInput:sound];
        const AudioStreamBasicDescription pcm = {rate, kAudioFormatLinearPCM, kLinearPCMFormatFlagIsSignedInteger | kLinearPCMFormatFlagIsPacked, 2, 1, 2, 1, 16, 0};
        CMAudioFormatDescriptionRef format = NULL;
        CMAudioFormatDescriptionCreate(NULL, &pcm, 0, NULL, 0, NULL, NULL, &format);
        if (![writer startWriting]) {
            printf("no film: %s\n", writer.error.description.UTF8String);
            return 1;
        }
        [writer startSessionAtSourceTime:kCMTimeZero];
        dispatch_group_t both = dispatch_group_create();
        __block int frame = 0, second = 0;
        dispatch_group_enter(both);
        [input requestMediaDataWhenReadyOnQueue:dispatch_queue_create("pictures", NULL) usingBlock:^{
            while (input.readyForMoreMediaData) {
                if (frame == 600 || writer.status != AVAssetWriterStatusWriting) {
                    [input markAsFinished];
                    dispatch_group_leave(both);
                    return;
                }
                CVPixelBufferRef picture = NULL;
                CVPixelBufferPoolCreatePixelBuffer(NULL, adaptor.pixelBufferPool, &picture);
                CVPixelBufferLockBaseAddress(picture, 0);
                memset(CVPixelBufferGetBaseAddress(picture), 60 + frame * 5 % 120, CVPixelBufferGetBytesPerRow(picture) * height);
                CVPixelBufferUnlockBaseAddress(picture, 0);
                [adaptor appendPixelBuffer:picture withPresentationTime:CMTimeMake(frame, 10)];
                CVPixelBufferRelease(picture);
                frame++;
            }
        }];
        dispatch_group_enter(both);
        [sound requestMediaDataWhenReadyOnQueue:dispatch_queue_create("sound", NULL) usingBlock:^{
            while (sound.readyForMoreMediaData) {
                if (second == 60 || writer.status != AVAssetWriterStatusWriting) {
                    [sound markAsFinished];
                    dispatch_group_leave(both);
                    return;
                }
                static short tone[44100];
                for (int at = 0; at < rate; at++) tone[at] = 300 * sin(2 * M_PI * 220 * at / rate);
                CMBlockBufferRef block = NULL;
                CMBlockBufferCreateWithMemoryBlock(NULL, NULL, sizeof tone, NULL, NULL, 0, sizeof tone, kCMBlockBufferAssureMemoryNowFlag, &block);
                CMBlockBufferReplaceDataBytes(tone, block, 0, sizeof tone);
                CMSampleBufferRef sample = NULL;
                CMAudioSampleBufferCreateReadyWithPacketDescriptions(NULL, block, format, rate, CMTimeMake(second, 1), NULL, &sample);
                [sound appendSampleBuffer:sample];
                CFRelease(sample);
                CFRelease(block);
                second++;
            }
        }];
        long late = dispatch_group_wait(both, dispatch_time(DISPATCH_TIME_NOW, 12 * NSEC_PER_SEC));
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        if (!late) [writer finishWritingWithCompletionHandler:^{ dispatch_semaphore_signal(done); }];
        dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC));
        printf("film status %ld, %d pictures, %d seconds of sound %s\n", (long)writer.status, frame, second, writer.error.description.UTF8String ?: "");
        return writer.status == AVAssetWriterStatusCompleted ? 0 : 1;
    }
}
