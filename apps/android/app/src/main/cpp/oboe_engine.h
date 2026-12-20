#pragma once

#include <oboe/Oboe.h>

#include <atomic>
#include <condition_variable>
#include <cstdint>
#include <memory>
#include <mutex>

#include "ring_buffer.h"

struct APerformanceHintManager;
struct APerformanceHintSession;

namespace nectada {

struct StereoFrame {
    float l;
    float r;
};

class OboeEngine {
public:
    static constexpr int32_t kTargetSampleRate = 48000;
    static constexpr int32_t kMicPacketFrames = 192;
    // 16384 stereo frames @ 48 kHz = ~341 ms max buffer headroom (128 KB).
    static constexpr size_t kSpeakerRingFrames = 16384;
    // 32768 int16 samples @ 48 kHz = ~682 ms mono / ~341 ms stereo (64 KB).
    static constexpr size_t kMicRingSamples = 32768;

    OboeEngine();
    ~OboeEngine();

    OboeEngine(const OboeEngine&) = delete;
    OboeEngine& operator=(const OboeEngine&) = delete;

    // Speaker output (PC -> Phone)
    bool startSpeaker(float targetBufferMs);
    void stopSpeaker();
    void pushSpeakerPcm(const uint8_t* data, int32_t lengthBytes, bool is24Bit, bool isStereo);
    void setSpeakerGain(float gain);
    void setTargetBufferMs(float targetMs);

    // Mic input (Phone -> PC)
    bool startMic(int32_t channels);
    void stopMic();
    int32_t readMicPcm(int16_t* dst, int32_t framesRequested);
    int32_t waitAndReadMicPcm(int16_t* dst,
                              int32_t maxFrames,
                              int32_t timeoutMs,
                              int32_t* outChannels = nullptr);
    void setMicGain(float gain);

    // Telemetry & hardware capabilities
    float getBufferFillMs() const;
    int64_t getUnderrunCount() const;
    int64_t getOverrunCount() const;
    int32_t getNativeSampleRate() const;
    int32_t getNativeBurstFrames() const;
    int32_t getSpeakerSharingMode() const;  // 0=stopped, 1=exclusive, 2=shared
    int32_t getSpeakerApi() const;          // 0=none, 1=AAudio, 2=OpenSLES
    int32_t getMicChannels() const;
    void resetStats();

private:
    class SpeakerDataCallback final : public oboe::AudioStreamDataCallback {
    public:
        explicit SpeakerDataCallback(OboeEngine& engine) : engine_(engine) {}
        oboe::DataCallbackResult onAudioReady(oboe::AudioStream* stream,
                                              void* audioData,
                                              int32_t numFrames) override;
    private:
        OboeEngine& engine_;
    };

    class SpeakerErrorCallback final : public oboe::AudioStreamErrorCallback {
    public:
        explicit SpeakerErrorCallback(OboeEngine& engine) : engine_(engine) {}
        void onErrorAfterClose(oboe::AudioStream* stream, oboe::Result error) override;
    private:
        OboeEngine& engine_;
    };

    class MicDataCallback final : public oboe::AudioStreamDataCallback {
    public:
        explicit MicDataCallback(OboeEngine& engine) : engine_(engine) {}
        oboe::DataCallbackResult onAudioReady(oboe::AudioStream* stream,
                                              void* audioData,
                                              int32_t numFrames) override;
    private:
        OboeEngine& engine_;
    };

    class MicErrorCallback final : public oboe::AudioStreamErrorCallback {
    public:
        explicit MicErrorCallback(OboeEngine& engine) : engine_(engine) {}
        void onErrorAfterClose(oboe::AudioStream* stream, oboe::Result error) override;
    private:
        OboeEngine& engine_;
    };

    bool openSpeakerLocked(float targetBufferMs);
    bool openMicLocked(int32_t channels);
    void resetSpeakerPlaybackState();
    void wakeMicWaiters();
    void ensureAdpfSessionCreated();
    void closeAdpfSession();

    // Lock-free SPSC buffers (owned solely by producer/consumer threads)
    SpscRingBuffer<StereoFrame, kSpeakerRingFrames> speakerRing_;
    SpscRingBuffer<int16_t, kMicRingSamples> micRing_;

    // Speaker callback state (touched only on audio thread or while stream is closed)
    bool primed_{false};
    double fracPos_{0.0};
    double ewmaFillFrames_{0.0};
    StereoFrame prevFrame_{0.0f, 0.0f};
    StereoFrame curFrame_{0.0f, 0.0f};
    float lastOutL_{0.0f};
    float lastOutR_{0.0f};
    float currentGain_{1.0f};
    int32_t fadeInFrames_{0};

    // Shared lock-free parameters & telemetry
    std::atomic<float> speakerGain_{1.0f};
    std::atomic<float> micGain_{1.0f};
    std::atomic<float> targetBufferMs_{8.0f};
    std::atomic<int32_t> speakerSampleRate_{kTargetSampleRate};
    std::atomic<int32_t> nativeBurstFrames_{192};
    std::atomic<int32_t> speakerSharingMode_{0};
    std::atomic<int32_t> speakerApi_{0};
    std::atomic<int32_t> micChannels_{1};
    std::atomic<bool> speakerDesired_{false};
    std::atomic<bool> micDesired_{false};
    std::atomic<bool> speakerPrimedTelemetry_{false};
    std::atomic<bool> speakerResetRequested_{false};
    std::atomic<bool> micResetRequested_{false};

    std::atomic<int64_t> speakerUnderruns_{0};
    std::atomic<int64_t> speakerOverruns_{0};
    std::atomic<int64_t> micOverruns_{0};

    // Android 13+/16 ADPF (APerformanceHintManager) session state
    std::mutex adpfMutex_;
    std::atomic<int32_t> adpfTid_{0};
    std::atomic<bool> adpfSessionAttempted_{false};
    std::atomic<APerformanceHintSession*> adpfSession_{nullptr};
    int32_t adpfCallbackCount_{0};
    int64_t adpfMaxWorkNs_{0};

    // Adaptive hardware DMA burst sizing (2x on low-latency USB -> auto-expand to 3x on underrun)
    std::atomic<int32_t> speakerBurstMultiplier_{3};
    int32_t initialStreamXRuns_{0};

    // Stream lifecycle guards (never locked inside onAudioReady!)
    std::mutex speakerMutex_;
    std::mutex speakerPushMutex_;  // Serializes pushSpeakerPcm() vs quiesced clear() across threads
    std::shared_ptr<oboe::AudioStream> speakerStream_;
    SpeakerDataCallback speakerDataCb_;
    SpeakerErrorCallback speakerErrorCb_;

    std::mutex micMutex_;
    std::mutex micConsumerMutex_;  // Serializes consumer reads vs quiesced clear() (never locked on RT thread)
    std::mutex micWaitMu_;
    std::condition_variable micWaitCv_;
    std::atomic<bool> micWakeNeeded_{false};
    std::atomic<size_t> micWaitSamplesNeeded_{static_cast<size_t>(kMicPacketFrames)};
    std::shared_ptr<oboe::AudioStream> micStream_;
    MicDataCallback micDataCb_;
    MicErrorCallback micErrorCb_;
};

}  // namespace nectada
