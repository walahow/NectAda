#include <jni.h>

#include <algorithm>
#include <cstdint>
#include <cstring>

#include "oboe_engine.h"

namespace {

nectada::OboeEngine& engine() {
    static nectada::OboeEngine instance;
    return instance;
}

}  // namespace

extern "C" {

JNIEXPORT jboolean JNICALL
Java_com_nectada_audio_AudioBridge_nativeStartSpeaker(JNIEnv* /*env*/,
                                                      jobject /*thiz*/,
                                                      jfloat targetBufferMs) {
    return engine().startSpeaker(targetBufferMs) ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT void JNICALL
Java_com_nectada_audio_AudioBridge_nativeStopSpeaker(JNIEnv* /*env*/, jobject /*thiz*/) {
    engine().stopSpeaker();
}

JNIEXPORT void JNICALL
Java_com_nectada_audio_AudioBridge_nativePushSpeakerPcm(JNIEnv* env,
                                                        jobject /*thiz*/,
                                                        jbyteArray data,
                                                        jint offset,
                                                        jint length,
                                                        jboolean is24Bit,
                                                        jboolean isStereo) {
    if (!data || offset < 0 || length <= 0) return;

    const jsize arrayLen = env->GetArrayLength(data);
    if (offset >= arrayLen) return;
    const jint clampedLen = std::min(length, arrayLen - offset);

    // Copy via stack buffer to avoid pinning Java heap arrays on the hot path.
    constexpr jint kMaxStackBytes = 2048;
    if (clampedLen <= kMaxStackBytes) {
        uint8_t stackBuf[kMaxStackBytes];
        env->GetByteArrayRegion(data, offset, clampedLen, reinterpret_cast<jbyte*>(stackBuf));
        engine().pushSpeakerPcm(stackBuf, clampedLen, is24Bit == JNI_TRUE, isStereo == JNI_TRUE);
    } else {
        // Align chunk boundaries to a multiple of frame byte width (6 B handles 24-bit stereo).
        const jint bytesPerFrame = (is24Bit == JNI_TRUE ? 3 : 2) * (isStereo == JNI_TRUE ? 2 : 1);
        const jint chunkMax = (kMaxStackBytes / bytesPerFrame) * bytesPerFrame;
        uint8_t stackBuf[kMaxStackBytes];
        jint pos = 0;
        while (pos < clampedLen) {
            const jint take = std::min(clampedLen - pos, chunkMax);
            env->GetByteArrayRegion(data, offset + pos, take, reinterpret_cast<jbyte*>(stackBuf));
            engine().pushSpeakerPcm(stackBuf, take, is24Bit == JNI_TRUE, isStereo == JNI_TRUE);
            pos += take;
        }
    }
}

JNIEXPORT void JNICALL
Java_com_nectada_audio_AudioBridge_nativeSetSpeakerGain(JNIEnv* /*env*/,
                                                        jobject /*thiz*/,
                                                        jfloat gain) {
    engine().setSpeakerGain(gain);
}

JNIEXPORT void JNICALL
Java_com_nectada_audio_AudioBridge_nativeSetTargetBufferMs(JNIEnv* /*env*/,
                                                           jobject /*thiz*/,
                                                           jfloat targetMs) {
    engine().setTargetBufferMs(targetMs);
}

JNIEXPORT jboolean JNICALL
Java_com_nectada_audio_AudioBridge_nativeStartMic(JNIEnv* /*env*/,
                                                  jobject /*thiz*/,
                                                  jint channels) {
    return engine().startMic(channels) ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT void JNICALL
Java_com_nectada_audio_AudioBridge_nativeStopMic(JNIEnv* /*env*/, jobject /*thiz*/) {
    engine().stopMic();
}

JNIEXPORT jint JNICALL
Java_com_nectada_audio_AudioBridge_nativeReadMicPcm(JNIEnv* env,
                                                    jobject /*thiz*/,
                                                    jbyteArray outBytes,
                                                    jint framesRequested) {
    if (!outBytes || framesRequested <= 0) return 0;
    const jint activeCh = std::max(engine().getMicChannels(), 1);
    const jint maxBytes = env->GetArrayLength(outBytes);
    const jint requestedBytes = framesRequested * activeCh * 2;
    if (requestedBytes <= 0 || requestedBytes > maxBytes || requestedBytes > 4096) return 0;

    int16_t stackSamples[2048];
    const int32_t framesRead = engine().readMicPcm(stackSamples, framesRequested);
    if (framesRead <= 0) return 0;

    const jint bytesRead = framesRead * activeCh * 2;
    env->SetByteArrayRegion(outBytes, 0, bytesRead, reinterpret_cast<const jbyte*>(stackSamples));
    return framesRead;
}

JNIEXPORT jint JNICALL
Java_com_nectada_audio_AudioBridge_nativeWaitAndReadMicPcm(JNIEnv* env,
                                                           jobject /*thiz*/,
                                                           jbyteArray outBytes,
                                                           jint dstOffset,
                                                           jint maxFrames,
                                                           jint timeoutMs) {
    if (!outBytes || dstOffset < 0 || maxFrames <= 0) return 0;
    const jint maxBytes = env->GetArrayLength(outBytes);
    if (dstOffset >= maxBytes) return 0;

    // Worst-case 2-channel check up front; actual activeCh is returned by waitAndReadMicPcm.
    const jint activeChHint = std::max(engine().getMicChannels(), 1);
    const jint requestedBytesHint = maxFrames * activeChHint * 2;
    if (requestedBytesHint <= 0 || requestedBytesHint > 4096 ||
        dstOffset > maxBytes - requestedBytesHint) {
        return 0;
    }

    int16_t stackSamples[2048];
    int32_t readCh = activeChHint;
    const int32_t framesRead =
        engine().waitAndReadMicPcm(stackSamples, maxFrames, timeoutMs, &readCh);
    if (framesRead <= 0) return 0;

    const jint bytesRead = framesRead * std::max(readCh, 1) * 2;
    if (bytesRead <= 0 || bytesRead > 4096 || dstOffset > maxBytes - bytesRead) return 0;

    env->SetByteArrayRegion(outBytes, dstOffset, bytesRead,
                            reinterpret_cast<const jbyte*>(stackSamples));
    return framesRead;
}

JNIEXPORT jint JNICALL
Java_com_nectada_audio_AudioBridge_nativeGetMicChannels(JNIEnv* /*env*/, jobject /*thiz*/) {
    return engine().getMicChannels();
}

JNIEXPORT void JNICALL
Java_com_nectada_audio_AudioBridge_nativeSetMicGain(JNIEnv* /*env*/,
                                                    jobject /*thiz*/,
                                                    jfloat gain) {
    engine().setMicGain(gain);
}

JNIEXPORT jfloat JNICALL
Java_com_nectada_audio_AudioBridge_nativeGetBufferFillMs(JNIEnv* /*env*/, jobject /*thiz*/) {
    return engine().getBufferFillMs();
}

JNIEXPORT jlong JNICALL
Java_com_nectada_audio_AudioBridge_nativeGetUnderrunCount(JNIEnv* /*env*/, jobject /*thiz*/) {
    return engine().getUnderrunCount();
}

JNIEXPORT jlong JNICALL
Java_com_nectada_audio_AudioBridge_nativeGetOverrunCount(JNIEnv* /*env*/, jobject /*thiz*/) {
    return engine().getOverrunCount();
}

JNIEXPORT jint JNICALL
Java_com_nectada_audio_AudioBridge_nativeGetNativeSampleRate(JNIEnv* /*env*/, jobject /*thiz*/) {
    return engine().getNativeSampleRate();
}

JNIEXPORT jint JNICALL
Java_com_nectada_audio_AudioBridge_nativeGetNativeBurstFrames(JNIEnv* /*env*/, jobject /*thiz*/) {
    return engine().getNativeBurstFrames();
}

JNIEXPORT jint JNICALL
Java_com_nectada_audio_AudioBridge_nativeGetSpeakerSharingMode(JNIEnv* /*env*/, jobject /*thiz*/) {
    return engine().getSpeakerSharingMode();
}

JNIEXPORT jint JNICALL
Java_com_nectada_audio_AudioBridge_nativeGetSpeakerApi(JNIEnv* /*env*/, jobject /*thiz*/) {
    return engine().getSpeakerApi();
}

JNIEXPORT void JNICALL
Java_com_nectada_audio_AudioBridge_nativeResetStats(JNIEnv* /*env*/, jobject /*thiz*/) {
    engine().resetStats();
}

}  // extern "C"
