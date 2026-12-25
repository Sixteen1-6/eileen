// TRIAL, never merged: makes a film of 60 seconds, a picture that changes ten times a second over a
// silent sound track.
#import <AVFoundation/AVFoundation.h>
#import <CoreVideo/CoreVideo.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

int main(int count, const char **args) {
    @autoreleasepool {
        if (count < 2) return 1;
        const int width = 640, height = 360;
        NSError *error = nil;
        AVAssetWriter *writer = [AVAssetWriter assetWriterWithURL:[NSURL fileURLWithPath:@(args[1])] fileType:AVFileTypeMPEG4 error:&error];
        AVAssetWriterInput *input = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo outputSettings:@{AVVideoCodecKey: AVVideoCodecTypeH264, AVVideoWidthKey: @(width), AVVideoHeightKey: @(height)}];
        AVAssetWriterInputPixelBufferAdaptor *adaptor = [AVAssetWriterInputPixelBufferAdaptor assetWriterInputPixelBufferAdaptorWithAssetWriterInput:input sourcePixelBufferAttributes:@{
            (__bridge id)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA), (__bridge id)kCVPixelBufferWidthKey: @(width), (__bridge id)kCVPixelBufferHeightKey: @(height),
        }];
        [writer addInput:input];
        AVAssetWriterInput *sound = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeAudio outputSettings:@{AVFormatIDKey: @(kAudioFormatMPEG4AAC), AVSampleRateKey: @44100, AVNumberOfChannelsKey: @1, AVEncoderBitRateKey: @32000}];
        [writer addInput:sound];
        const AudioStreamBasicDescription pcm = {44100, kAudioFormatLinearPCM, kLinearPCMFormatFlagIsSignedInteger | kLinearPCMFormatFlagIsPacked, 2, 1, 2, 1, 16, 0};
        CMAudioFormatDescriptionRef format = NULL;
        CMAudioFormatDescriptionCreate(NULL, &pcm, 0, NULL, 0, NULL, NULL, &format);
        if (![writer startWriting]) {
            printf("no film: %s\n", writer.error.description.UTF8String);
            return 1;
        }
        [writer startSessionAtSourceTime:kCMTimeZero];
        for (int frame = 0; frame < 600 && writer.status == AVAssetWriterStatusWriting; frame++) {
            if (frame % 10 == 0) {
                while (!sound.readyForMoreMediaData && writer.status == AVAssetWriterStatusWriting) usleep(1000);
                CMBlockBufferRef block = NULL;
                CMBlockBufferCreateWithMemoryBlock(NULL, NULL, 88200, NULL, NULL, 0, 88200, kCMBlockBufferAssureMemoryNowFlag, &block);
                CMBlockBufferFillDataBytes(0, block, 0, 88200);
                CMSampleBufferRef second = NULL;
                CMAudioSampleBufferCreateReadyWithPacketDescriptions(NULL, block, format, 44100, CMTimeMake(frame / 10, 1), NULL, &second);
                [sound appendSampleBuffer:second];
                CFRelease(second);
                CFRelease(block);
            }
            while (!input.readyForMoreMediaData && writer.status == AVAssetWriterStatusWriting) usleep(1000);
            CVPixelBufferRef picture = NULL;
            CVPixelBufferPoolCreatePixelBuffer(NULL, adaptor.pixelBufferPool, &picture);
            if (!picture) break;
            CVPixelBufferLockBaseAddress(picture, 0);
            memset(CVPixelBufferGetBaseAddress(picture), frame * 5 % 256, CVPixelBufferGetBytesPerRow(picture) * height);
            CVPixelBufferUnlockBaseAddress(picture, 0);
            [adaptor appendPixelBuffer:picture withPresentationTime:CMTimeMake(frame, 10)];
            CVPixelBufferRelease(picture);
        }
        [input markAsFinished];
        [sound markAsFinished];
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        [writer finishWritingWithCompletionHandler:^{ dispatch_semaphore_signal(done); }];
        dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 15 * NSEC_PER_SEC));
        printf("film status %ld %s\n", (long)writer.status, writer.error.description.UTF8String ?: "");
        return writer.status == AVAssetWriterStatusCompleted ? 0 : 1;
    }
}
