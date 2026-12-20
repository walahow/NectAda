#include "oboe_engine.h"

#include <android/log.h>

#include <algorithm>
#include <cmath>
#include <cstring>

namespace nectada {

namespace {

constexpr const char* kTag = "NectAdaOboe";
constexpr float kInvI16 = 1.0f / 32768.0f;
constexpr float kInvI24 = 1.0f / 8388608.0f;
constexpr double kMaxDriftCorrection = 0.0012;  // ±0.12% (~2 cents, inaudible)
constexpr int32_t kFadeInLength = 96;          // 2.0 ms smooth anti-pop crossfade @ 48 kHz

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
    currentGain_ = speakerGain_.load(std::memory_order_relaxed);
    fadeInFrames_ = 0;
    speakerPrimedTelemetry_.store(false, std::memory_order_relaxed);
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
    // Triple-burst hardware DMA buffer stays glitch-free during concurrent 1080p camera + GC pauses.
    const int32_t desiredBuf = std::min(burst * 3, stream->getBufferCapacityInFrames());
    if (desiredBuf > 0) {
        stream->setBufferSizeInFrames(desiredBuf);
    }

    speakerSampleRate_.store(stream->getSampleRate(), std::memory_order_relaxed);
    nativeBurstFrames_.store(burst, std::memory_order_relaxed);
    speakerSharingMode_.store(
        stream->getSharingMode() == oboe::SharingMode::Exclusive ? 1 : 2,
        std::memory_order_relaxed);
    speakerApi_.store(
        stream->getAudioApi() == oboe::AudioApi::AAudio ? 1 : 2,
        std::memory_order_relaxed);

    speakerRing_.clear();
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
                        "Speaker started: api=%d sharing=%d sr=%d burst=%d fmt=%d",
                        speakerApi_.load(std::memory_order_relaxed),
                        speakerSharingMode_.load(std::memory_order_relaxed),
                        speakerSampleRate_.load(std::memory_order_relaxed),
                        burst,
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
    speakerRing_.clear();
    resetSpeakerPlaybackState();
}

void OboeEngine::pushSpeakerPcm(const uint8_t* data,
                                int32_t lengthBytes,
                                bool is24Bit,
                                bool isStereo) {
    if (!data || lengthBytes <= 0) return;

    const int32_t bytesPerSample = is24Bit ? 3 : 2;
    const int32_t channels = isStereo ? 2 : 1;
    const int32_t bytesPerFrame = bytesPerSample * channels;
    const int32_t totalFrames = lengthBytes / bytesPerFrame;
    if (totalFrames <= 0) return;

    constexpr int32_t kScratchFrames = 256;
    StereoFrame scratch[kScratchFrames];

    int32_t offsetFrames = 0;
    while (offsetFrames < totalFrames) {
        const int32_t batch = std::min(totalFrames - offsetFrames, kScratchFrames);
        for (int32_t i = 0; i < batch; ++i) {
            const uint8_t* p = data + (offsetFrames + i) * bytesPerFrame;
            if (is24Bit) {
                const float l = static_cast<float>(readLeI24(p)) * kInvI24;
                const float r = isStereo ? (static_cast<float>(readLeI24(p + 3)) * kInvI24) : l;
                scratch[i] = {l, r};
            } else {
                const float l = static_cast<float>(readLeI16(p)) * kInvI16;
                const float r = isStereo ? (static_cast<float>(readLeI16(p + 2)) * kInvI16) : l;
                scratch[i] = {l, r};
            }
        }

        const size_t pushed = speakerRing_.push(scratch, static_cast<size_t>(batch));
        if (pushed < static_cast<size_t>(batch)) {
            speakerOverruns_.fetch_add(1, std::memory_order_relaxed);
        }
        offsetFrames += batch;
    }
}

void OboeEngine::setSpeakerGain(float gain) {
    speakerGain_.store(std::clamp(gain, 0.0f, 2.0f), std::memory_order_relaxed);
}

void OboeEngine::setTargetBufferMs(float targetMs) {
    targetBufferMs_.store(std::clamp(targetMs, 2.0f, 80.0f), std::memory_order_relaxed);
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
    micRing_.clear();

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
    std::shared_ptr<oboe::AudioStream> toClose;
    {
        std::lock_guard<std::mutex> lock(micMutex_);
        toClose = std::move(micStream_);
    }
    if (toClose) {
        toClose->close();
    }
    micRing_.clear();
}

int32_t OboeEngine::readMicPcm(int16_t* dst, int32_t framesRequested) {
    if (!dst || framesRequested <= 0) return 0;
    const int32_t ch = std::max(micChannels_.load(std::memory_order_relaxed), 1);
    const size_t samplesNeeded = static_cast<size_t>(framesRequested) * static_cast<size_t>(ch);
    if (micRing_.availableRead() < samplesNeeded) {
        return 0;
    }
    const size_t popped = micRing_.pop(dst, samplesNeeded);
    return static_cast<int32_t>(popped / static_cast<size_t>(ch));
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
        engine_.fracPos_ = 0.0;
        avail = engine_.speakerRing_.availableRead();
    }

    if (!engine_.primed_) {
        const size_t primeThreshold = std::max<size_t>(2, static_cast<size_t>(targetFrames));
        if (avail >= primeThreshold &&
            engine_.speakerRing_.pop(&engine_.prevFrame_, 1) == 1 &&
            engine_.speakerRing_.pop(&engine_.curFrame_, 1) == 1) {
            engine_.primed_ = true;
            engine_.speakerPrimedTelemetry_.store(true, std::memory_order_relaxed);
            engine_.fracPos_ = 0.0;
            engine_.ewmaFillFrames_ = static_cast<double>(avail);
            engine_.fadeInFrames_ = kFadeInLength;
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
        }
    }

    const float targetGain = engine_.speakerGain_.load(std::memory_order_relaxed);
    bool underrunLogged = false;

    for (int32_t i = 0; i < numFrames; ++i) {
        float l = 0.0f;
        float r = 0.0f;

        if (engine_.primed_) {
            const float t = static_cast<float>(engine_.fracPos_);
            l = engine_.prevFrame_.l + (engine_.curFrame_.l - engine_.prevFrame_.l) * t;
            r = engine_.prevFrame_.r + (engine_.curFrame_.r - engine_.prevFrame_.r) * t;

            if (engine_.fadeInFrames_ > 0) {
                const float ramp = static_cast<float>(kFadeInLength - engine_.fadeInFrames_ + 1) /
                                   static_cast<float>(kFadeInLength);
                l = engine_.lastOutL_ * (1.0f - ramp) + l * ramp;
                r = engine_.lastOutR_ * (1.0f - ramp) + r * ramp;
                --engine_.fadeInFrames_;
            }

            engine_.currentGain_ += 0.01f * (targetGain - engine_.currentGain_);
            l = std::clamp(l * engine_.currentGain_, -1.0f, 1.0f);
            r = std::clamp(r * engine_.currentGain_, -1.0f, 1.0f);

            engine_.fracPos_ += step;
            while (engine_.fracPos_ >= 1.0) {
                engine_.fracPos_ -= 1.0;
                engine_.prevFrame_ = engine_.curFrame_;
                if (engine_.speakerRing_.pop(&engine_.curFrame_, 1) == 0) {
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
            // Gentle ~2 ms exponential decay on underrun prevents sharp "3.5 mm jack" pops.
            engine_.lastOutL_ *= 0.96f;
            engine_.lastOutR_ *= 0.96f;
            l = engine_.lastOutL_;
            r = engine_.lastOutR_;
        }

        engine_.lastOutL_ = l;
        engine_.lastOutR_ = r;

        if (outFloat) {
            outFloat[i * 2] = l;
            outFloat[i * 2 + 1] = r;
        } else {
            outI16[i * 2] = static_cast<int16_t>(std::lrintf(l * 32767.0f));
            outI16[i * 2 + 1] = static_cast<int16_t>(std::lrintf(r * 32767.0f));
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
