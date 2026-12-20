#include "oboe_engine.h"

#include <android/log.h>
#include <dlfcn.h>
#include <time.h>
#include <unistd.h>

#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstring>

namespace nectada {

namespace {

constexpr const char* kTag = "NectAdaOboe";
constexpr float kInvI16 = 1.0f / 32768.0f;
constexpr float kInvI24 = 1.0f / 8388608.0f;
constexpr double kMaxDriftCorrection = 0.0012;  // ±0.12% (~2 cents, inaudible)
constexpr int32_t kFadeInLength = 96;          // 2.0 ms smooth anti-pop crossfade @ 48 kHz
constexpr float kDenormalThreshold = 1e-6f;
constexpr int64_t kAdpfTargetDurationNs = 4'000'000LL;  // 4.0 ms (192 frames @ 48 kHz)
constexpr int32_t kAdpfReportCadence = 64;              // ~256 ms between ADPF reports

struct AdpfApi {
    using GetManagerFn = APerformanceHintManager* (*)();
    using CreateSessionFn = APerformanceHintSession* (*)(
        APerformanceHintManager*, const int32_t*, size_t, int64_t);
    using ReportActualWorkDurationFn = int (*)(APerformanceHintSession*, int64_t);
    using CloseSessionFn = void (*)(APerformanceHintSession*);

    GetManagerFn getManager{nullptr};
    CreateSessionFn createSession{nullptr};
    ReportActualWorkDurationFn reportActualWorkDuration{nullptr};
    CloseSessionFn closeSession{nullptr};
    APerformanceHintManager* manager{nullptr};
    bool available{false};

    AdpfApi() {
        void* handle = dlopen("libandroid.so", RTLD_NOW);
        if (!handle) {
            return;
        }
        getManager = reinterpret_cast<GetManagerFn>(
            dlsym(handle, "APerformanceHint_getManager"));
        createSession = reinterpret_cast<CreateSessionFn>(
            dlsym(handle, "APerformanceHint_createSession"));
        reportActualWorkDuration = reinterpret_cast<ReportActualWorkDurationFn>(
            dlsym(handle, "APerformanceHint_reportActualWorkDuration"));
        closeSession = reinterpret_cast<CloseSessionFn>(
            dlsym(handle, "APerformanceHint_closeSession"));
        if (getManager && createSession && reportActualWorkDuration && closeSession) {
            manager = getManager();
            available = (manager != nullptr);
        }
        __android_log_print(ANDROID_LOG_INFO, kTag,
                            "ADPF performance hint API %s",
                            available ? "available" : "unavailable (Android < 13 or unsupported)");
    }

    static const AdpfApi& instance() {
        static const AdpfApi api;
        return api;
    }
};

inline int64_t monotonicNowNs() noexcept {
    struct timespec ts{};
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return static_cast<int64_t>(ts.tv_sec) * 1'000'000'000LL +
           static_cast<int64_t>(ts.tv_nsec);
}

inline float flushDenormal(float x) noexcept {
    return (std::fabs(x) < kDenormalThreshold) ? 0.0f : x;
}

inline int16_t readLeI16(const uint8_t* p) noexcept {
    const uint16_t u = static_cast<uint16_t>(p[0]) |
                       (static_cast<uint16_t>(p[1]) << 8);
    return static_cast<int16_t>(u);
}

inline int32_t readLeI24(const uint8_t* p) noexcept {
    const uint32_t u = static_cast<uint32_t>(p[0]) |
                       (static_cast<uint32_t>(p[1]) << 8) |
                       (static_cast<uint32_t>(p[2]) << 16);
    // Sign-extend from 24-bit two's complement to 32-bit signed.
    if (u & 0x00800000U) {
        return static_cast<int32_t>(u | 0xFF000000U);
    }
    return static_cast<int32_t>(u);
}

}  // namespace

OboeEngine::OboeEngine()
    : speakerDataCb_(*this),
      speakerErrorCb_(*this),
      micDataCb_(*this),
      micErrorCb_(*this) {}

OboeEngine::~OboeEngine() {
    stopSpeaker();
    stopMic();
}

void OboeEngine::resetSpeakerPlaybackState() {
    primed_ = false;
    fracPos_ = 0.0;
    ewmaFillFrames_ = 0.0;
    prevFrame_ = {0.0f, 0.0f};
    curFrame_ = {0.0f, 0.0f};
    lastOutL_ = 0.0f;
    lastOutR_ = 0.0f;
    currentGain_ = flushDenormal(speakerGain_.load(std::memory_order_relaxed));
    fadeInFrames_ = 0;
    speakerPrimedTelemetry_.store(false, std::memory_order_relaxed);
}

void OboeEngine::wakeMicWaiters() {
    {
        std::lock_guard<std::mutex> lk(micWaitMu_);
        micWakeNeeded_.store(false, std::memory_order_release);
    }
    micWaitCv_.notify_all();
}

void OboeEngine::ensureAdpfSessionCreated() {
    if (adpfSessionAttempted_.load(std::memory_order_acquire)) {
        return;
    }
    const int32_t tid = adpfTid_.load(std::memory_order_acquire);
    if (tid <= 0) {
        return;
    }
    const auto& api = AdpfApi::instance();
    if (!api.available) {
        adpfSessionAttempted_.store(true, std::memory_order_release);
        return;
    }
    std::lock_guard<std::mutex> lk(adpfMutex_);
    if (adpfSessionAttempted_.load(std::memory_order_relaxed)) {
        return;
    }
    adpfSessionAttempted_.store(true, std::memory_order_release);
    if (!speakerDesired_.load(std::memory_order_acquire)) {
        return;
    }
    const int32_t tids[1] = {tid};
    APerformanceHintSession* session =
        api.createSession(api.manager, tids, 1, kAdpfTargetDurationNs);
    if (session) {
        adpfSession_.store(session, std::memory_order_release);
        __android_log_print(ANDROID_LOG_INFO, kTag,
                            "ADPF hint session created (tid=%d target=%lldns)",
                            tid, static_cast<long long>(kAdpfTargetDurationNs));
    } else {
        __android_log_print(ANDROID_LOG_WARN, kTag,
                            "ADPF createSession returned null (tid=%d)", tid);
    }
}

void OboeEngine::closeAdpfSession() {
    std::lock_guard<std::mutex> lk(adpfMutex_);
    APerformanceHintSession* session =
        adpfSession_.exchange(nullptr, std::memory_order_acq_rel);
    adpfTid_.store(0, std::memory_order_release);
    adpfSessionAttempted_.store(false, std::memory_order_release);
    adpfCallbackCount_ = 0;
    adpfMaxWorkNs_ = 0;
    if (session) {
        const auto& api = AdpfApi::instance();
        if (api.closeSession) {
            api.closeSession(session);
        }
    }
}

bool OboeEngine::openSpeakerLocked(float targetBufferMs) {
    targetBufferMs_.store(std::clamp(targetBufferMs, 2.0f, 80.0f), std::memory_order_relaxed);

    auto tryOpen = [this](oboe::AudioApi api,
                          oboe::SharingMode sharing,
                          oboe::AudioFormat format) -> std::shared_ptr<oboe::AudioStream> {
        oboe::AudioStreamBuilder builder;
        builder.setDirection(oboe::Direction::Output)
            ->setAudioApi(api)
            ->setPerformanceMode(oboe::PerformanceMode::LowLatency)
            ->setSharingMode(sharing)
            ->setFormat(format)
            ->setFormatConversionAllowed(true)
            ->setChannelCount(oboe::ChannelCount::Stereo)
            ->setSampleRate(kTargetSampleRate)
            ->setSampleRateConversionQuality(oboe::SampleRateConversionQuality::Medium)
            ->setUsage(oboe::Usage::Game)
            ->setContentType(oboe::ContentType::Sonification)
            ->setDataCallback(&speakerDataCb_)
            ->setErrorCallback(&speakerErrorCb_);

        std::shared_ptr<oboe::AudioStream> stream;
        const oboe::Result result = builder.openStream(stream);
        if (result != oboe::Result::OK || !stream) {
            __android_log_print(ANDROID_LOG_WARN, kTag,
                                "Speaker open failed (api=%d sharing=%d fmt=%d): %s",
                                static_cast<int>(api),
                                static_cast<int>(sharing),
                                static_cast<int>(format),
                                oboe::convertToText(result));
            return nullptr;
        }
        return stream;
    };

    // Priority chain: AAudio Exclusive Float -> AAudio Shared Float -> OpenSLES Shared I16
    std::shared_ptr<oboe::AudioStream> stream =
        tryOpen(oboe::AudioApi::AAudio, oboe::SharingMode::Exclusive, oboe::AudioFormat::Float);
    if (!stream) {
        stream = tryOpen(oboe::AudioApi::AAudio, oboe::SharingMode::Shared, oboe::AudioFormat::Float);
    }
    if (!stream) {
        stream = tryOpen(oboe::AudioApi::OpenSLES, oboe::SharingMode::Shared, oboe::AudioFormat::I16);
    }
    if (!stream) {
        speakerSharingMode_.store(0, std::memory_order_relaxed);
        speakerApi_.store(0, std::memory_order_relaxed);
        return false;
    }

    const int32_t burst = std::max(stream->getFramesPerBurst(), 64);
    const int32_t capacity = stream->getBufferCapacityInFrames();
    // Adaptive hardware DMA burst sizing: start at 2x burst (-4 ms HW latency) on low-latency USB
    // when underrun-free, and automatically expand to 3x burst if any underrun occurs.
    const bool useDoubleBurst = (targetBufferMs <= 14.0f) &&
                                (speakerUnderruns_.load(std::memory_order_relaxed) == 0);
    const int32_t burstMult = useDoubleBurst ? 2 : 3;
    const int32_t desiredBuf = std::min(burst * burstMult, capacity);
    if (desiredBuf > 0) {
        stream->setBufferSizeInFrames(desiredBuf);
    }
    speakerBurstMultiplier_.store(burstMult, std::memory_order_relaxed);
    const auto xrunInit = stream->getXRunCount();
    initialStreamXRuns_ = xrunInit ? xrunInit.value() : 0;

    speakerSampleRate_.store(stream->getSampleRate(), std::memory_order_relaxed);
    nativeBurstFrames_.store(burst, std::memory_order_relaxed);
    speakerSharingMode_.store(
        stream->getSharingMode() == oboe::SharingMode::Exclusive ? 1 : 2,
        std::memory_order_relaxed);
    speakerApi_.store(
        stream->getAudioApi() == oboe::AudioApi::AAudio ? 1 : 2,
        std::memory_order_relaxed);

    // Stream is not started yet (consumer inactive); serialize against producer before clearing.
    {
        std::lock_guard<std::mutex> pushLock(speakerPushMutex_);
        speakerRing_.clear();
        closeAdpfSession();
    }
    speakerResetRequested_.store(false, std::memory_order_release);
    resetSpeakerPlaybackState();

    const oboe::Result startRes = stream->requestStart();
    if (startRes != oboe::Result::OK) {
        __android_log_print(ANDROID_LOG_ERROR, kTag,
                            "Speaker requestStart failed: %s",
                            oboe::convertToText(startRes));
        stream->close();
        speakerSharingMode_.store(0, std::memory_order_relaxed);
        speakerApi_.store(0, std::memory_order_relaxed);
        return false;
    }

    speakerStream_ = std::move(stream);
    __android_log_print(ANDROID_LOG_INFO, kTag,
                        "Speaker started: api=%d sharing=%d sr=%d burst=%d dma=%dx fmt=%d",
                        speakerApi_.load(std::memory_order_relaxed),
                        speakerSharingMode_.load(std::memory_order_relaxed),
                        speakerSampleRate_.load(std::memory_order_relaxed),
                        burst,
                        burstMult,
                        static_cast<int>(speakerStream_->getFormat()));
    return true;
}

bool OboeEngine::startSpeaker(float targetBufferMs) {
    speakerDesired_.store(true, std::memory_order_release);
    std::lock_guard<std::mutex> lock(speakerMutex_);
    if (speakerStream_) {
        targetBufferMs_.store(std::clamp(targetBufferMs, 2.0f, 80.0f), std::memory_order_relaxed);
        return true;
    }
    return openSpeakerLocked(targetBufferMs);
}

void OboeEngine::stopSpeaker() {
    speakerDesired_.store(false, std::memory_order_release);
    std::shared_ptr<oboe::AudioStream> toClose;
    {
        std::lock_guard<std::mutex> lock(speakerMutex_);
        toClose = std::move(speakerStream_);
        speakerSharingMode_.store(0, std::memory_order_relaxed);
        speakerApi_.store(0, std::memory_order_relaxed);
    }
    if (toClose) {
        toClose->close();
    }
    // Consumer stream is fully closed and speakerDesired_ is false; acquire push lock to ensure
    // any in-flight producer exits before clearing SPSC indices and closing the ADPF session.
    {
        std::lock_guard<std::mutex> pushLock(speakerPushMutex_);
        speakerRing_.clear();
        closeAdpfSession();
    }
    speakerResetRequested_.store(false, std::memory_order_release);
    resetSpeakerPlaybackState();
}

void OboeEngine::pushSpeakerPcm(const uint8_t* data,
                                int32_t lengthBytes,
                                bool is24Bit,
                                bool isStereo) {
    if (!data || lengthBytes <= 0) return;
    if (!speakerDesired_.load(std::memory_order_acquire)) return;

    const int32_t bytesPerSample = is24Bit ? 3 : 2;
    const int32_t channels = isStereo ? 2 : 1;
    const int32_t bytesPerFrame = bytesPerSample * channels;
    const int32_t totalFrames = lengthBytes / bytesPerFrame;
    if (totalFrames <= 0) return;

    std::lock_guard<std::mutex> pushLock(speakerPushMutex_);
    // Re-check under speakerPushMutex_ so stopSpeaker() cannot race with a queued producer.
    if (!speakerDesired_.load(std::memory_order_acquire)) return;

    // Create Android 13+/16 ADPF session lazily off the real-time audio thread once RT TID is known.
    if (!adpfSessionAttempted_.load(std::memory_order_relaxed) &&
        adpfTid_.load(std::memory_order_acquire) > 0) {
        ensureAdpfSessionCreated();
    }

    constexpr int32_t kScratchFrames = 256;
    StereoFrame scratch[kScratchFrames];

    int32_t offsetFrames = 0;
    if (!is24Bit && isStereo) {
        // Hot path: 16-bit stereo PCM (4 bytes/frame), hoisted for clean NEON auto-vectorization.
        while (offsetFrames < totalFrames) {
            const int32_t batch = std::min(totalFrames - offsetFrames, kScratchFrames);
            const uint8_t* p = data + offsetFrames * 4;
            for (int32_t i = 0; i < batch; ++i) {
                scratch[i].l = static_cast<float>(readLeI16(p)) * kInvI16;
                scratch[i].r = static_cast<float>(readLeI16(p + 2)) * kInvI16;
                p += 4;
            }
            const size_t pushed = speakerRing_.push(scratch, static_cast<size_t>(batch));
            if (pushed < static_cast<size_t>(batch)) {
                speakerOverruns_.fetch_add(1, std::memory_order_relaxed);
            }
            offsetFrames += batch;
        }
    } else if (is24Bit && isStereo) {
        // 24-bit stereo PCM (6 bytes/frame)
        while (offsetFrames < totalFrames) {
            const int32_t batch = std::min(totalFrames - offsetFrames, kScratchFrames);
            const uint8_t* p = data + offsetFrames * 6;
            for (int32_t i = 0; i < batch; ++i) {
                scratch[i].l = static_cast<float>(readLeI24(p)) * kInvI24;
                scratch[i].r = static_cast<float>(readLeI24(p + 3)) * kInvI24;
                p += 6;
            }
            const size_t pushed = speakerRing_.push(scratch, static_cast<size_t>(batch));
            if (pushed < static_cast<size_t>(batch)) {
                speakerOverruns_.fetch_add(1, std::memory_order_relaxed);
            }
            offsetFrames += batch;
        }
    } else if (!is24Bit) {
        // 16-bit mono PCM (2 bytes/frame)
        while (offsetFrames < totalFrames) {
            const int32_t batch = std::min(totalFrames - offsetFrames, kScratchFrames);
            const uint8_t* p = data + offsetFrames * 2;
            for (int32_t i = 0; i < batch; ++i) {
                const float s = static_cast<float>(readLeI16(p)) * kInvI16;
                scratch[i].l = s;
                scratch[i].r = s;
                p += 2;
            }
            const size_t pushed = speakerRing_.push(scratch, static_cast<size_t>(batch));
            if (pushed < static_cast<size_t>(batch)) {
                speakerOverruns_.fetch_add(1, std::memory_order_relaxed);
            }
            offsetFrames += batch;
        }
    } else {
        // 24-bit mono PCM (3 bytes/frame)
        while (offsetFrames < totalFrames) {
            const int32_t batch = std::min(totalFrames - offsetFrames, kScratchFrames);
            const uint8_t* p = data + offsetFrames * 3;
            for (int32_t i = 0; i < batch; ++i) {
                const float s = static_cast<float>(readLeI24(p)) * kInvI24;
                scratch[i].l = s;
                scratch[i].r = s;
                p += 3;
            }
            const size_t pushed = speakerRing_.push(scratch, static_cast<size_t>(batch));
            if (pushed < static_cast<size_t>(batch)) {
                speakerOverruns_.fetch_add(1, std::memory_order_relaxed);
            }
            offsetFrames += batch;
        }
    }
}

void OboeEngine::setSpeakerGain(float gain) {
    speakerGain_.store(std::clamp(gain, 0.0f, 2.0f), std::memory_order_relaxed);
}

void OboeEngine::setTargetBufferMs(float targetMs) {
    const float clamped = std::clamp(targetMs, 2.0f, 80.0f);
    targetBufferMs_.store(clamped, std::memory_order_relaxed);
    if (clamped > 14.0f && speakerBurstMultiplier_.load(std::memory_order_relaxed) == 2) {
        std::lock_guard<std::mutex> lock(speakerMutex_);
        if (speakerStream_ && speakerBurstMultiplier_.load(std::memory_order_relaxed) == 2) {
            const int32_t burst = std::max(speakerStream_->getFramesPerBurst(), 64);
            const int32_t expanded =
                std::min(burst * 3, speakerStream_->getBufferCapacityInFrames());
            if (expanded > 0) {
                speakerStream_->setBufferSizeInFrames(expanded);
            }
            speakerBurstMultiplier_.store(3, std::memory_order_relaxed);
        }
    }
}

bool OboeEngine::openMicLocked(int32_t channels) {
    const int32_t desiredCh = (channels == 2) ? 2 : 1;

    auto tryOpen = [this](oboe::AudioApi api,
                          oboe::SharingMode sharing,
                          oboe::InputPreset preset,
                          int32_t ch) -> std::shared_ptr<oboe::AudioStream> {
        oboe::AudioStreamBuilder builder;
        builder.setDirection(oboe::Direction::Input)
            ->setAudioApi(api)
            ->setPerformanceMode(oboe::PerformanceMode::LowLatency)
            ->setSharingMode(sharing)
            ->setInputPreset(preset)
            ->setFormat(oboe::AudioFormat::I16)
            ->setFormatConversionAllowed(true)
            ->setChannelCount(ch)
            ->setSampleRate(kTargetSampleRate)
            ->setDataCallback(&micDataCb_)
            ->setErrorCallback(&micErrorCb_);

        std::shared_ptr<oboe::AudioStream> stream;
        const oboe::Result res = builder.openStream(stream);
        if (res != oboe::Result::OK || !stream) {
            __android_log_print(ANDROID_LOG_WARN, kTag,
                                "Mic open failed (api=%d sharing=%d preset=%d ch=%d): %s",
                                static_cast<int>(api),
                                static_cast<int>(sharing),
                                static_cast<int>(preset),
                                ch,
                                oboe::convertToText(res));
            return nullptr;
        }
        return stream;
    };

    // Prefer VoiceRecognition / Camcorder over AAudio so Android engages the hardware analog
    // mic preamp (+18..24 dB SNR at full 48 kHz wideband, without telephony narrowband roll-off);
    // fall back to Unprocessed / OpenSLES if needed.
    std::shared_ptr<oboe::AudioStream> stream = tryOpen(
        oboe::AudioApi::AAudio, oboe::SharingMode::Exclusive, oboe::InputPreset::VoiceRecognition, desiredCh);
    if (!stream) {
        stream = tryOpen(
            oboe::AudioApi::AAudio, oboe::SharingMode::Shared, oboe::InputPreset::VoiceRecognition, desiredCh);
    }
    if (!stream) {
        stream = tryOpen(
            oboe::AudioApi::AAudio, oboe::SharingMode::Shared, oboe::InputPreset::Camcorder, desiredCh);
    }
    if (!stream) {
        stream = tryOpen(
            oboe::AudioApi::AAudio, oboe::SharingMode::Shared, oboe::InputPreset::Unprocessed, desiredCh);
    }
    if (!stream && desiredCh == 2) {
        stream = tryOpen(
            oboe::AudioApi::AAudio, oboe::SharingMode::Shared, oboe::InputPreset::VoiceRecognition, 1);
    }
    if (!stream) {
        stream = tryOpen(
            oboe::AudioApi::OpenSLES, oboe::SharingMode::Shared, oboe::InputPreset::VoiceRecognition, 1);
    }
    if (!stream) {
        return false;
    }

    micChannels_.store(stream->getChannelCount(), std::memory_order_relaxed);
    // Stream is not started yet (producer inactive); guard against concurrent consumer reads.
    {
        std::lock_guard<std::mutex> consumerLock(micConsumerMutex_);
        micRing_.clear();
        micResetRequested_.store(false, std::memory_order_release);
    }

    const oboe::Result startRes = stream->requestStart();
    if (startRes != oboe::Result::OK) {
        __android_log_print(ANDROID_LOG_ERROR, kTag,
                            "Mic requestStart failed: %s",
                            oboe::convertToText(startRes));
        stream->close();
        return false;
    }

    micStream_ = std::move(stream);
    __android_log_print(ANDROID_LOG_INFO, kTag,
                        "Mic started: api=%d preset=%d sr=%d ch=%d burst=%d",
                        static_cast<int>(micStream_->getAudioApi()),
                        static_cast<int>(micStream_->getInputPreset()),
                        micStream_->getSampleRate(),
                        micStream_->getChannelCount(),
                        micStream_->getFramesPerBurst());
    return true;
}

bool OboeEngine::startMic(int32_t channels) {
    micDesired_.store(true, std::memory_order_release);
    std::lock_guard<std::mutex> lock(micMutex_);
    if (micStream_) {
        return true;
    }
    return openMicLocked(channels);
}

void OboeEngine::stopMic() {
    micDesired_.store(false, std::memory_order_release);
    micResetRequested_.store(true, std::memory_order_release);
    wakeMicWaiters();
    std::shared_ptr<oboe::AudioStream> toClose;
    {
        std::lock_guard<std::mutex> lock(micMutex_);
        toClose = std::move(micStream_);
    }
    if (toClose) {
        toClose->close();
    }
    // Wake any waiter that raced with stopMic, then safely clear while producer is stopped
    // and consumer is serialized by micConsumerMutex_.
    wakeMicWaiters();
    {
        std::lock_guard<std::mutex> consumerLock(micConsumerMutex_);
        micRing_.clear();
        micResetRequested_.store(false, std::memory_order_release);
    }
}

int32_t OboeEngine::readMicPcm(int16_t* dst, int32_t framesRequested) {
    if (!dst || framesRequested <= 0) return 0;
    std::lock_guard<std::mutex> consumerLock(micConsumerMutex_);
    if (micResetRequested_.exchange(false, std::memory_order_acq_rel)) {
        micRing_.discard(micRing_.availableRead());
    }
    const int32_t ch = std::max(micChannels_.load(std::memory_order_relaxed), 1);
    const size_t samplesNeeded = static_cast<size_t>(framesRequested) * static_cast<size_t>(ch);
    if (micRing_.availableRead() < samplesNeeded) {
        return 0;
    }
    const size_t popped = micRing_.pop(dst, samplesNeeded);
    return static_cast<int32_t>(popped / static_cast<size_t>(ch));
}

int32_t OboeEngine::waitAndReadMicPcm(int16_t* dst,
                                      int32_t maxFrames,
                                      int32_t timeoutMs,
                                      int32_t* outChannels) {
    if (!dst || maxFrames <= 0) return 0;

    const auto deadline = std::chrono::steady_clock::now() +
                          std::chrono::milliseconds(std::clamp(timeoutMs, 1, 1000));

    while (true) {
        int32_t ch = 1;
        size_t samplesNeeded = 0;
        {
            std::lock_guard<std::mutex> consumerLock(micConsumerMutex_);
            if (micResetRequested_.exchange(false, std::memory_order_acq_rel)) {
                micRing_.discard(micRing_.availableRead());
            }
            ch = std::max(micChannels_.load(std::memory_order_relaxed), 1);
            samplesNeeded = static_cast<size_t>(maxFrames) * static_cast<size_t>(ch);
            if (micRing_.availableRead() >= samplesNeeded) {
                const size_t popped = micRing_.pop(dst, samplesNeeded);
                if (outChannels) *outChannels = ch;
                return static_cast<int32_t>(popped / static_cast<size_t>(ch));
            }
        }

        if (!micDesired_.load(std::memory_order_acquire)) {
            return 0;
        }
        const auto now = std::chrono::steady_clock::now();
        if (now >= deadline) {
            return 0;
        }

        std::unique_lock<std::mutex> lk(micWaitMu_);
        micWaitSamplesNeeded_.store(samplesNeeded, std::memory_order_relaxed);
        micWakeNeeded_.store(true, std::memory_order_seq_cst);

        if (!micDesired_.load(std::memory_order_acquire)) {
            micWakeNeeded_.store(false, std::memory_order_relaxed);
            return 0;
        }
        if (micRing_.availableRead() >= samplesNeeded) {
            micWakeNeeded_.store(false, std::memory_order_relaxed);
            continue;
        }

        const auto remaining = deadline - now;
        micWaitCv_.wait_for(lk, remaining);
        micWakeNeeded_.store(false, std::memory_order_relaxed);
    }
}

void OboeEngine::setMicGain(float gain) {
    micGain_.store(std::clamp(gain, 0.0f, 4.0f), std::memory_order_relaxed);
}

float OboeEngine::getBufferFillMs() const {
    const int32_t sr = std::max(speakerSampleRate_.load(std::memory_order_relaxed), 1);
    size_t frames = speakerRing_.sizeApprox();
    if (speakerPrimedTelemetry_.load(std::memory_order_relaxed)) {
        frames += 2;
    }
    return static_cast<float>(frames) * 1000.0f / static_cast<float>(sr);
}

int64_t OboeEngine::getUnderrunCount() const {
    return speakerUnderruns_.load(std::memory_order_relaxed);
}

int64_t OboeEngine::getOverrunCount() const {
    return speakerOverruns_.load(std::memory_order_relaxed) +
           micOverruns_.load(std::memory_order_relaxed);
}

int32_t OboeEngine::getNativeSampleRate() const {
    return speakerSampleRate_.load(std::memory_order_relaxed);
}

int32_t OboeEngine::getNativeBurstFrames() const {
    return nativeBurstFrames_.load(std::memory_order_relaxed);
}

int32_t OboeEngine::getSpeakerSharingMode() const {
    return speakerSharingMode_.load(std::memory_order_relaxed);
}

int32_t OboeEngine::getSpeakerApi() const {
    return speakerApi_.load(std::memory_order_relaxed);
}

int32_t OboeEngine::getMicChannels() const {
    return micChannels_.load(std::memory_order_relaxed);
}

void OboeEngine::resetStats() {
    speakerUnderruns_.store(0, std::memory_order_relaxed);
    speakerOverruns_.store(0, std::memory_order_relaxed);
    micOverruns_.store(0, std::memory_order_relaxed);
}

oboe::DataCallbackResult OboeEngine::SpeakerDataCallback::onAudioReady(
    oboe::AudioStream* stream,
    void* audioData,
    int32_t numFrames) {
    if (!audioData || numFrames <= 0) {
        return oboe::DataCallbackResult::Continue;
    }

    const int64_t cbStartNs = monotonicNowNs();
    if (engine_.adpfTid_.load(std::memory_order_relaxed) == 0) {
        engine_.adpfTid_.store(static_cast<int32_t>(gettid()), std::memory_order_release);
    }

    if (engine_.speakerResetRequested_.exchange(false, std::memory_order_acq_rel)) {
        engine_.speakerRing_.discard(engine_.speakerRing_.availableRead());
        engine_.resetSpeakerPlaybackState();
    }

    const int32_t sr = std::max(stream->getSampleRate(), 8000);
    const bool isFloat = (stream->getFormat() == oboe::AudioFormat::Float);
    float* outFloat = isFloat ? static_cast<float*>(audioData) : nullptr;
    int16_t* outI16 = isFloat ? nullptr : static_cast<int16_t*>(audioData);

    const double targetFrames = std::clamp(
        static_cast<double>(engine_.targetBufferMs_.load(std::memory_order_relaxed)) *
            (static_cast<double>(sr) / 1000.0),
        48.0,
        4800.0);
    const size_t hardCapFrames = static_cast<size_t>(std::max(targetFrames * 6.0, 4800.0));

    size_t avail = engine_.speakerRing_.availableRead();
    // Prevent runaway latency after Wi-Fi stalls by trimming down to target headroom.
    if (avail > hardCapFrames) {
        const size_t toDrop = avail - static_cast<size_t>(targetFrames);
        engine_.speakerRing_.discard(toDrop);
        engine_.speakerOverruns_.fetch_add(1, std::memory_order_relaxed);
        engine_.primed_ = false;
        engine_.speakerPrimedTelemetry_.store(false, std::memory_order_relaxed);
        engine_.fracPos_ = 0.0;
        avail = engine_.speakerRing_.availableRead();
    }

    if (!engine_.primed_) {
        const size_t primeThreshold = std::max<size_t>(2, static_cast<size_t>(targetFrames));
        StereoFrame initFrames[2];
        if (avail >= primeThreshold && engine_.speakerRing_.pop(initFrames, 2) == 2) {
            engine_.prevFrame_ = initFrames[0];
            engine_.curFrame_ = initFrames[1];
            engine_.primed_ = true;
            engine_.speakerPrimedTelemetry_.store(true, std::memory_order_relaxed);
            engine_.fracPos_ = 0.0;
            engine_.ewmaFillFrames_ = static_cast<double>(avail);
            engine_.fadeInFrames_ = kFadeInLength;
            avail -= 2;
        }
    }

    double step = 1.0;
    if (engine_.primed_) {
        // ~0.67 s EWMA time constant filters burst jitter while tracking crystal clock drift.
        const double alpha = std::clamp(
            (static_cast<double>(numFrames) / static_cast<double>(sr)) * 1.5, 0.002, 0.05);
        engine_.ewmaFillFrames_ += alpha * (static_cast<double>(avail) - engine_.ewmaFillFrames_);

        const double error = engine_.ewmaFillFrames_ - targetFrames;
        const double deadband = std::max(24.0, targetFrames * 0.08);
        if (error > deadband) {
            const double norm = std::min((error - deadband) / (5.0 * deadband), 1.0);
            step = 1.0 + (kMaxDriftCorrection * norm);
        } else if (error < -deadband) {
            const double norm = std::min((-error - deadband) / (5.0 * deadband), 1.0);
            step = 1.0 - (kMaxDriftCorrection * norm);
        } else if (std::fabs(engine_.fracPos_) < 1e-6) {
            engine_.fracPos_ = 0.0;
        }
    }

    const float targetGain = flushDenormal(engine_.speakerGain_.load(std::memory_order_relaxed));
    bool underrunLogged = false;

    // Single batch-pop per callback chunk into stack buffer (reduces atomic barriers ~192x).
    constexpr int32_t kBatchBufSize = 1024;
    constexpr int32_t kMaxChunkFrames = 1000;
    StereoFrame batch[kBatchBufSize];

    int32_t outOffset = 0;
    while (outOffset < numFrames) {
        const int32_t n = std::min(numFrames - outOffset, kMaxChunkFrames);

        if (!engine_.primed_) {
            // Gentle ~2 ms exponential decay on underrun prevents sharp pops; flush denormals to 0.
            float lastL = flushDenormal(engine_.lastOutL_);
            float lastR = flushDenormal(engine_.lastOutR_);
            int32_t i = 0;
            if (isFloat) {
                float* dst = outFloat + outOffset * 2;
                while (i < n && (lastL != 0.0f || lastR != 0.0f)) {
                    lastL = flushDenormal(lastL * 0.96f);
                    lastR = flushDenormal(lastR * 0.96f);
                    dst[i * 2] = lastL;
                    dst[i * 2 + 1] = lastR;
                    ++i;
                }
                if (i < n) {
                    std::memset(dst + i * 2, 0, static_cast<size_t>(n - i) * 2 * sizeof(float));
                }
            } else {
                int16_t* dst = outI16 + outOffset * 2;
                while (i < n && (lastL != 0.0f || lastR != 0.0f)) {
                    lastL = flushDenormal(lastL * 0.96f);
                    lastR = flushDenormal(lastR * 0.96f);
                    dst[i * 2] = static_cast<int16_t>(std::lrintf(lastL * 32767.0f));
                    dst[i * 2 + 1] = static_cast<int16_t>(std::lrintf(lastR * 32767.0f));
                    ++i;
                }
                if (i < n) {
                    std::memset(dst + i * 2, 0, static_cast<size_t>(n - i) * 2 * sizeof(int16_t));
                }
            }
            engine_.lastOutL_ = lastL;
            engine_.lastOutR_ = lastR;
            outOffset += n;
            continue;
        }

        // Fast steady-state path: unity step, zero fractional phase, no fade-in -> single batch pop + NEON loop.
        if (step == 1.0 && engine_.fracPos_ == 0.0 && engine_.fadeInFrames_ == 0) {
            batch[0] = engine_.prevFrame_;
            batch[1] = engine_.curFrame_;
            const size_t needed = static_cast<size_t>(n);
            const size_t popped = engine_.speakerRing_.pop(&batch[2], needed);

            if (popped == needed) {
                const bool gainStable = std::fabs(targetGain - engine_.currentGain_) < 1e-5f;
                if (gainStable) {
                    const float g = targetGain;
                    engine_.currentGain_ = g;
                    const StereoFrame* __restrict src = batch;
                    if (isFloat) {
                        float* __restrict dst = outFloat + outOffset * 2;
                        for (int32_t i = 0; i < n; ++i) {
                            dst[i * 2] = std::clamp(src[i].l * g, -1.0f, 1.0f);
                            dst[i * 2 + 1] = std::clamp(src[i].r * g, -1.0f, 1.0f);
                        }
                        engine_.lastOutL_ = flushDenormal(dst[(n - 1) * 2]);
                        engine_.lastOutR_ = flushDenormal(dst[(n - 1) * 2 + 1]);
                    } else {
                        int16_t* __restrict dst = outI16 + outOffset * 2;
                        for (int32_t i = 0; i < n; ++i) {
                            const float l = std::clamp(src[i].l * g, -1.0f, 1.0f);
                            const float r = std::clamp(src[i].r * g, -1.0f, 1.0f);
                            dst[i * 2] = static_cast<int16_t>(std::lrintf(l * 32767.0f));
                            dst[i * 2 + 1] = static_cast<int16_t>(std::lrintf(r * 32767.0f));
                        }
                        engine_.lastOutL_ = flushDenormal(std::clamp(src[n - 1].l * g, -1.0f, 1.0f));
                        engine_.lastOutR_ = flushDenormal(std::clamp(src[n - 1].r * g, -1.0f, 1.0f));
                    }
                } else {
                    float g = engine_.currentGain_;
                    float lastL = engine_.lastOutL_;
                    float lastR = engine_.lastOutR_;
                    if (isFloat) {
                        float* __restrict dst = outFloat + outOffset * 2;
                        for (int32_t i = 0; i < n; ++i) {
                            g += 0.01f * (targetGain - g);
                            lastL = std::clamp(batch[i].l * g, -1.0f, 1.0f);
                            lastR = std::clamp(batch[i].r * g, -1.0f, 1.0f);
                            dst[i * 2] = lastL;
                            dst[i * 2 + 1] = lastR;
                        }
                    } else {
                        int16_t* __restrict dst = outI16 + outOffset * 2;
                        for (int32_t i = 0; i < n; ++i) {
                            g += 0.01f * (targetGain - g);
                            lastL = std::clamp(batch[i].l * g, -1.0f, 1.0f);
                            lastR = std::clamp(batch[i].r * g, -1.0f, 1.0f);
                            dst[i * 2] = static_cast<int16_t>(std::lrintf(lastL * 32767.0f));
                            dst[i * 2 + 1] = static_cast<int16_t>(std::lrintf(lastR * 32767.0f));
                        }
                    }
                    engine_.currentGain_ = flushDenormal(g);
                    engine_.lastOutL_ = flushDenormal(lastL);
                    engine_.lastOutR_ = flushDenormal(lastR);
                }

                engine_.prevFrame_ = batch[n];
                engine_.curFrame_ = batch[n + 1];
                outOffset += n;
                continue;
            }

            // Partial pop (underrun within this chunk): render available frames then decay smoothly.
            const int32_t availOut = static_cast<int32_t>(popped) + 1;  // batch[0..popped]
            float g = engine_.currentGain_;
            float lastL = engine_.lastOutL_;
            float lastR = engine_.lastOutR_;
            for (int32_t i = 0; i < n; ++i) {
                if (i < availOut) {
                    g += 0.01f * (targetGain - g);
                    lastL = std::clamp(batch[i].l * g, -1.0f, 1.0f);
                    lastR = std::clamp(batch[i].r * g, -1.0f, 1.0f);
                } else {
                    lastL = flushDenormal(lastL * 0.96f);
                    lastR = flushDenormal(lastR * 0.96f);
                }
                if (isFloat) {
                    outFloat[(outOffset + i) * 2] = lastL;
                    outFloat[(outOffset + i) * 2 + 1] = lastR;
                } else {
                    outI16[(outOffset + i) * 2] = static_cast<int16_t>(std::lrintf(lastL * 32767.0f));
                    outI16[(outOffset + i) * 2 + 1] = static_cast<int16_t>(std::lrintf(lastR * 32767.0f));
                }
            }
            engine_.prevFrame_ = batch[popped + 1];
            engine_.curFrame_ = {0.0f, 0.0f};
            engine_.primed_ = false;
            engine_.speakerPrimedTelemetry_.store(false, std::memory_order_relaxed);
            engine_.fracPos_ = 0.0;
            engine_.currentGain_ = flushDenormal(g);
            engine_.lastOutL_ = flushDenormal(lastL);
            engine_.lastOutR_ = flushDenormal(lastR);
            if (!underrunLogged) {
                engine_.speakerUnderruns_.fetch_add(1, std::memory_order_relaxed);
                underrunLogged = true;
            }
            outOffset += n;
            continue;
        }

        // General path: EWMA drift micro-resampling and/or anti-pop fade-in, still using ONE batch pop.
        double simFrac = engine_.fracPos_;
        size_t exactAdvances = 0;
        for (int32_t i = 0; i < n; ++i) {
            simFrac += step;
            while (simFrac >= 1.0) {
                simFrac -= 1.0;
                ++exactAdvances;
            }
        }

        batch[0] = engine_.prevFrame_;
        batch[1] = engine_.curFrame_;
        const size_t popped = (exactAdvances > 0)
                                  ? engine_.speakerRing_.pop(&batch[2], exactAdvances)
                                  : 0;
        const size_t totalValid = 2 + popped;
        size_t cursor = 0;

        float g = engine_.currentGain_;
        float lastL = engine_.lastOutL_;
        float lastR = engine_.lastOutR_;

        for (int32_t i = 0; i < n; ++i) {
            float l = 0.0f;
            float r = 0.0f;

            if (engine_.primed_) {
                const float t = static_cast<float>(engine_.fracPos_);
                const StereoFrame& f0 = batch[cursor];
                const StereoFrame& f1 = batch[cursor + 1];
                l = f0.l + (f1.l - f0.l) * t;
                r = f0.r + (f1.r - f0.r) * t;

                if (engine_.fadeInFrames_ > 0) {
                    const float ramp = static_cast<float>(kFadeInLength - engine_.fadeInFrames_ + 1) /
                                       static_cast<float>(kFadeInLength);
                    l = lastL * (1.0f - ramp) + l * ramp;
                    r = lastR * (1.0f - ramp) + r * ramp;
                    --engine_.fadeInFrames_;
                }

                g += 0.01f * (targetGain - g);
                l = std::clamp(l * g, -1.0f, 1.0f);
                r = std::clamp(r * g, -1.0f, 1.0f);

                engine_.fracPos_ += step;
                while (engine_.fracPos_ >= 1.0) {
                    engine_.fracPos_ -= 1.0;
                    ++cursor;
                    if (cursor + 1 >= totalValid) {
                        engine_.prevFrame_ = batch[cursor];
                        engine_.curFrame_ = {0.0f, 0.0f};
                        engine_.primed_ = false;
                        engine_.speakerPrimedTelemetry_.store(false, std::memory_order_relaxed);
                        engine_.fracPos_ = 0.0;
                        if (!underrunLogged) {
                            engine_.speakerUnderruns_.fetch_add(1, std::memory_order_relaxed);
                            underrunLogged = true;
                        }
                        break;
                    }
                }
            } else {
                lastL = flushDenormal(lastL * 0.96f);
                lastR = flushDenormal(lastR * 0.96f);
                l = lastL;
                r = lastR;
            }

            lastL = flushDenormal(l);
            lastR = flushDenormal(r);

            if (isFloat) {
                outFloat[(outOffset + i) * 2] = lastL;
                outFloat[(outOffset + i) * 2 + 1] = lastR;
            } else {
                outI16[(outOffset + i) * 2] = static_cast<int16_t>(std::lrintf(lastL * 32767.0f));
                outI16[(outOffset + i) * 2 + 1] = static_cast<int16_t>(std::lrintf(lastR * 32767.0f));
            }
        }

        if (engine_.primed_) {
            engine_.prevFrame_ = batch[cursor];
            engine_.curFrame_ = batch[cursor + 1];
        }
        engine_.currentGain_ = flushDenormal(g);
        engine_.lastOutL_ = lastL;
        engine_.lastOutR_ = lastR;
        outOffset += n;
    }

    // Adaptive Hardware DMA Burst Sizing: automatically expand 2x -> 3x burst on any underrun.
    if (engine_.speakerBurstMultiplier_.load(std::memory_order_relaxed) == 2) {
        bool needExpand = underrunLogged;
        if (!needExpand && (engine_.adpfCallbackCount_ & 15) == 0) {
            const auto xrunRes = stream->getXRunCount();
            if (xrunRes && xrunRes.value() > engine_.initialStreamXRuns_) {
                needExpand = true;
            }
        }
        if (needExpand) {
            const int32_t burst = std::max(stream->getFramesPerBurst(), 64);
            const int32_t expanded = std::min(burst * 3, stream->getBufferCapacityInFrames());
            if (expanded > 0) {
                stream->setBufferSizeInFrames(expanded);
            }
            engine_.speakerBurstMultiplier_.store(3, std::memory_order_relaxed);
        }
    }

    // Android 13+/16 ADPF: report peak callback work duration every ~64 callbacks (~256 ms).
    const int64_t workNs = std::max<int64_t>(monotonicNowNs() - cbStartNs, 1000LL);
    if (workNs > engine_.adpfMaxWorkNs_) {
        engine_.adpfMaxWorkNs_ = workNs;
    }
    if (++engine_.adpfCallbackCount_ >= kAdpfReportCadence) {
        engine_.adpfCallbackCount_ = 0;
        const int64_t reportNs = std::clamp<int64_t>(engine_.adpfMaxWorkNs_, 1000LL, 50'000'000LL);
        engine_.adpfMaxWorkNs_ = 0;
        if (APerformanceHintSession* session =
                engine_.adpfSession_.load(std::memory_order_acquire)) {
            const auto& api = AdpfApi::instance();
            if (api.reportActualWorkDuration) {
                api.reportActualWorkDuration(session, reportNs);
            }
        }
    }

    return oboe::DataCallbackResult::Continue;
}

void OboeEngine::SpeakerErrorCallback::onErrorAfterClose(oboe::AudioStream* /*stream*/,
                                                         oboe::Result error) {
    __android_log_print(ANDROID_LOG_WARN, kTag,
                        "Speaker stream closed unexpectedly: %s",
                        oboe::convertToText(error));
    if (!engine_.speakerDesired_.load(std::memory_order_acquire)) {
        return;
    }
    if (error == oboe::Result::ErrorDisconnected) {
        std::lock_guard<std::mutex> lock(engine_.speakerMutex_);
        if (engine_.speakerDesired_.load(std::memory_order_acquire)) {
            engine_.speakerStream_.reset();
            engine_.openSpeakerLocked(engine_.targetBufferMs_.load(std::memory_order_relaxed));
        }
    }
}

oboe::DataCallbackResult OboeEngine::MicDataCallback::onAudioReady(
    oboe::AudioStream* stream,
    void* audioData,
    int32_t numFrames) {
    if (!audioData || numFrames <= 0) {
        return oboe::DataCallbackResult::Continue;
    }

    const int32_t ch = std::max(stream->getChannelCount(), 1);
    const int32_t totalSamples = numFrames * ch;
    const float gain = engine_.micGain_.load(std::memory_order_relaxed);
    const bool unityGain = std::fabs(gain - 1.0f) < 1e-4f;

    if (stream->getFormat() == oboe::AudioFormat::I16) {
        const auto* src = static_cast<const int16_t*>(audioData);
        if (unityGain) {
            const size_t pushed = engine_.micRing_.push(src, static_cast<size_t>(totalSamples));
            if (pushed < static_cast<size_t>(totalSamples)) {
                engine_.micOverruns_.fetch_add(1, std::memory_order_relaxed);
            }
        } else {
            constexpr int32_t kChunk = 256;
            int16_t tmp[kChunk];
            int32_t idx = 0;
            while (idx < totalSamples) {
                const int32_t n = std::min(totalSamples - idx, kChunk);
                for (int32_t i = 0; i < n; ++i) {
                    const float scaled = std::clamp(static_cast<float>(src[idx + i]) * gain,
                                                    -32768.0f, 32767.0f);
                    tmp[i] = static_cast<int16_t>(std::lrintf(scaled));
                }
                const size_t pushed = engine_.micRing_.push(tmp, static_cast<size_t>(n));
                if (pushed < static_cast<size_t>(n)) {
                    engine_.micOverruns_.fetch_add(1, std::memory_order_relaxed);
                    break;
                }
                idx += n;
            }
        }
    } else if (stream->getFormat() == oboe::AudioFormat::Float) {
        const auto* src = static_cast<const float*>(audioData);
        constexpr int32_t kChunk = 256;
        int16_t tmp[kChunk];
        int32_t idx = 0;
        while (idx < totalSamples) {
            const int32_t n = std::min(totalSamples - idx, kChunk);
            for (int32_t i = 0; i < n; ++i) {
                const float scaled = std::clamp(src[idx + i] * gain * 32767.0f,
                                                -32768.0f, 32767.0f);
                tmp[i] = static_cast<int16_t>(std::lrintf(scaled));
            }
            const size_t pushed = engine_.micRing_.push(tmp, static_cast<size_t>(n));
            if (pushed < static_cast<size_t>(n)) {
                engine_.micOverruns_.fetch_add(1, std::memory_order_relaxed);
                break;
            }
            idx += n;
        }
    }

    // Lock-free wake of event-driven mic consumer when a full packet is available.
    // On Android Bionic, notify_one() without locking micWaitMu_ is a non-blocking futex wake.
    std::atomic_thread_fence(std::memory_order_seq_cst);
    if (engine_.micWakeNeeded_.load(std::memory_order_relaxed)) {
        const size_t needed = engine_.micWaitSamplesNeeded_.load(std::memory_order_relaxed);
        const size_t threshold = (needed > 0)
                                     ? needed
                                     : static_cast<size_t>(kMicPacketFrames) * static_cast<size_t>(ch);
        if (engine_.micRing_.availableRead() >= threshold) {
            engine_.micWaitCv_.notify_one();
        }
    }

    return oboe::DataCallbackResult::Continue;
}

void OboeEngine::MicErrorCallback::onErrorAfterClose(oboe::AudioStream* /*stream*/,
                                                     oboe::Result error) {
    __android_log_print(ANDROID_LOG_WARN, kTag,
                        "Mic stream closed unexpectedly: %s",
                        oboe::convertToText(error));
    if (!engine_.micDesired_.load(std::memory_order_acquire)) {
        return;
    }
    if (error == oboe::Result::ErrorDisconnected) {
        std::lock_guard<std::mutex> lock(engine_.micMutex_);
        if (engine_.micDesired_.load(std::memory_order_acquire)) {
            engine_.micStream_.reset();
            engine_.openMicLocked(engine_.micChannels_.load(std::memory_order_relaxed));
        }
    }
}

}  // namespace nectada
