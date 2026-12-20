#pragma once

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <type_traits>

namespace nectada {

/**
 * Lock-free Single-Producer Single-Consumer (SPSC) ring buffer.
 * - Power-of-two capacity with monotonically wrapping indices (no wasted slot).
 * - Acquire/release atomics only; zero mutexes and zero heap allocations.
 * - Cache-line aligned indices to eliminate false sharing across CPU cores.
 */
template <typename T, size_t Capacity>
class SpscRingBuffer {
    static_assert(Capacity >= 2 && (Capacity & (Capacity - 1)) == 0,
                  "SpscRingBuffer capacity must be a power of two >= 2");
    static_assert(std::is_trivially_copyable_v<T>,
                  "SpscRingBuffer element type must be trivially copyable");

public:
    static constexpr size_t kCapacity = Capacity;
    static constexpr size_t kMask = Capacity - 1;

    SpscRingBuffer() = default;
    SpscRingBuffer(const SpscRingBuffer&) = delete;
    SpscRingBuffer& operator=(const SpscRingBuffer&) = delete;

    /** Producer: returns number of items that can currently be pushed. */
    size_t availableWrite() const noexcept {
        const size_t w = writeIdx_.load(std::memory_order_relaxed);
        const size_t r = readIdx_.load(std::memory_order_acquire);
        return Capacity - (w - r);
    }

    /** Consumer (or approximate telemetry): returns readable item count. */
    size_t availableRead() const noexcept {
        const size_t w = writeIdx_.load(std::memory_order_acquire);
        const size_t r = readIdx_.load(std::memory_order_relaxed);
        return w - r;
    }

    /** Thread-safe approximate snapshot for UI/telemetry from any thread. */
    size_t sizeApprox() const noexcept {
        const size_t w = writeIdx_.load(std::memory_order_acquire);
        const size_t r = readIdx_.load(std::memory_order_acquire);
        return w >= r ? (w - r) : 0;
    }

    /** Producer: pushes up to `count` items. Returns items actually pushed. */
    size_t push(const T* src, size_t count) noexcept {
        if (count == 0) return 0;
        const size_t w = writeIdx_.load(std::memory_order_relaxed);
        const size_t r = readIdx_.load(std::memory_order_acquire);
        const size_t freeSpace = Capacity - (w - r);
        const size_t toWrite = count < freeSpace ? count : freeSpace;
        if (toWrite == 0) return 0;

        const size_t start = w & kMask;
        const size_t first = (Capacity - start) < toWrite ? (Capacity - start) : toWrite;
        std::memcpy(&buffer_[start], src, first * sizeof(T));
        const size_t second = toWrite - first;
        if (second > 0) {
            std::memcpy(&buffer_[0], src + first, second * sizeof(T));
        }

        writeIdx_.store(w + toWrite, std::memory_order_release);
        return toWrite;
    }

    /** Consumer: pops up to `count` items into `dst`. Returns items actually popped. */
    size_t pop(T* dst, size_t count) noexcept {
        if (count == 0) return 0;
        const size_t r = readIdx_.load(std::memory_order_relaxed);
        const size_t w = writeIdx_.load(std::memory_order_acquire);
        const size_t avail = w - r;
        const size_t toRead = count < avail ? count : avail;
        if (toRead == 0) return 0;

        const size_t start = r & kMask;
        const size_t first = (Capacity - start) < toRead ? (Capacity - start) : toRead;
        std::memcpy(dst, &buffer_[start], first * sizeof(T));
        const size_t second = toRead - first;
        if (second > 0) {
            std::memcpy(dst + first, &buffer_[0], second * sizeof(T));
        }

        readIdx_.store(r + toRead, std::memory_order_release);
        return toRead;
    }

    /** Consumer: discards up to `count` oldest items without copying. */
    size_t discard(size_t count) noexcept {
        const size_t r = readIdx_.load(std::memory_order_relaxed);
        const size_t w = writeIdx_.load(std::memory_order_acquire);
        const size_t avail = w - r;
        const size_t toDrop = count < avail ? count : avail;
        readIdx_.store(r + toDrop, std::memory_order_release);
        return toDrop;
    }

    /** Reset indices. Caller must ensure neither producer nor consumer is active. */
    void clear() noexcept {
        readIdx_.store(0, std::memory_order_relaxed);
        writeIdx_.store(0, std::memory_order_relaxed);
    }

private:
    alignas(64) std::atomic<size_t> writeIdx_{0};
    alignas(64) std::atomic<size_t> readIdx_{0};
    alignas(64) T buffer_[Capacity]{};
};

}  // namespace nectada
