#pragma once

#include <poll.h>
#include <unistd.h>

#include <cerrno>
#include <chrono>
#include <cstddef>
#include <cstdint>
#include <deque>
#include <mutex>
#include <utility>

namespace omastudio_rhi {

/// Matches `VK_FORMAT_R16G16B16A16_SFLOAT` (verified by `static_assert` in `viewport_rhi_item.cpp`).
inline constexpr std::uint32_t kVkFormatR16G16B16A16Sfloat = 97;

/// Minimum frames a retired Vulkan DMA-BUF image stays alive before `vkDestroyImage`/`vkFreeMemory`
/// without `vkDeviceWaitIdle` (safely covers 2-frame and 3-frame swapchains in flight).
inline constexpr std::uint64_t kDefaultRetireDelayFrames = 3;

/// Hard cap on deferred retired textures before falling back to a single `vkDeviceWaitIdle`.
inline constexpr std::size_t kDefaultMaxPendingRetire = 8;

inline constexpr bool is_supported_dmabuf_vk_format(std::uint32_t vk_format) noexcept {
    return vk_format == kVkFormatR16G16B16A16Sfloat;
}

inline constexpr bool should_accept_import_result(
    std::int64_t requested_gen,
    std::int64_t result_gen
) noexcept {
    return requested_gen > 0 && result_gen == requested_gen;
}

/// Waits for an explicit Vulkan `SYNC_FD` to become readable (`POLLIN`, without `POLLERR`/`POLLNVAL`)
/// up to `timeout_ms` using a monotonic `steady_clock` deadline so repeated `EINTR` cannot extend
/// the wait indefinitely. Always closes `sync_fd` when `sync_fd >= 0`.
/// Returns `true` when `sync_fd < 0` (already signaled / no fence) or the fence signaled cleanly.
inline bool wait_and_close_sync_fd(int sync_fd, int timeout_ms = 2000) noexcept {
    if (sync_fd < 0) {
        return true;
    }
    const int clamped_ms = timeout_ms < 0 ? 0 : timeout_ms;
    const auto deadline =
        std::chrono::steady_clock::now() + std::chrono::milliseconds(clamped_ms);
    bool signaled = false;

    for (;;) {
        const auto now = std::chrono::steady_clock::now();
        int remaining_ms = 0;
        if (now < deadline) {
            const auto diff_ms =
                std::chrono::duration_cast<std::chrono::milliseconds>(deadline - now).count();
            const auto cap = static_cast<std::chrono::milliseconds::rep>(clamped_ms);
            if (diff_ms <= 0) {
                remaining_ms = 1;
            } else if (diff_ms > cap) {
                remaining_ms = clamped_ms;
            } else {
                remaining_ms = static_cast<int>(diff_ms);
            }
        }

        struct pollfd pfd {};
        pfd.fd = sync_fd;
        pfd.events = POLLIN;
        const int rc = ::poll(&pfd, 1, remaining_ms);
        if (rc < 0 && errno == EINTR) {
            if (std::chrono::steady_clock::now() >= deadline) {
                break;
            }
            continue;
        }
        if (rc > 0
            && (pfd.revents & POLLIN) != 0
            && (pfd.revents & (POLLERR | POLLNVAL)) == 0) {
            signaled = true;
        }
        break;
    }

    ::close(sync_fd);
    return signaled;
}

/// Thread-safe relay between the Qt Scene Graph render thread (`OmaRhiViewportRenderer`) and the
/// GUI-thread `OmaRhiViewport` item, preventing cross-thread `QPointer` UAF during teardown.
///
/// Protocol:
/// - Render thread posts via `postIfAlive(fn)` (holds `m_mutex` only while posting an async queued
///   event — never invokes item slots directly while locked).
/// - GUI thread detaches in `~OmaRhiViewport()` (before `~QObject()`) and `releaseResources()`,
///   blocking until any in-flight `postIfAlive` returns.
/// - Queued GUI-thread callback calls `peekOnOwnerThread()`, which unlocks `m_mutex` BEFORE
///   invoking `reportImportResult(...)`, preventing deadlock on re-entrant `detach()`.
template <typename Item>
class ResultRelay {
public:
    explicit ResultRelay(Item *item) noexcept
        : m_item(item) {}

    ResultRelay(const ResultRelay &) = delete;
    ResultRelay &operator=(const ResultRelay &) = delete;
    ResultRelay(ResultRelay &&) = delete;
    ResultRelay &operator=(ResultRelay &&) = delete;

    void detach() noexcept {
        std::lock_guard<std::mutex> lock(m_mutex);
        m_item = nullptr;
    }

    template <typename Fn>
    bool postIfAlive(Fn &&fn) {
        std::lock_guard<std::mutex> lock(m_mutex);
        if (!m_item) {
            return false;
        }
        fn(m_item);
        return true;
    }

    Item *peekOnOwnerThread() const noexcept {
        std::lock_guard<std::mutex> lock(m_mutex);
        return m_item;
    }

private:
    mutable std::mutex m_mutex;
    Item *m_item = nullptr;
};

/// Defers destruction of retired GPU textures by `delay_frames` frames so normal playback avoids
/// per-frame `vkDeviceWaitIdle`, while exposing `exceedsCap()` and `drainAll()` for bounded VRAM
/// and teardown flushes.
template <typename Resource>
class DeferredRetireQueue {
public:
    explicit DeferredRetireQueue(
        std::uint64_t delay_frames = kDefaultRetireDelayFrames,
        std::size_t max_pending = kDefaultMaxPendingRetire
    ) noexcept
        : m_delayFrames(delay_frames == 0 ? 1 : delay_frames)
        , m_maxPending(max_pending == 0 ? 1 : max_pending) {}

    void retire(Resource resource, std::uint64_t current_frame) {
        m_pending.push_back(Entry { std::move(resource), current_frame });
    }

    bool exceedsCap() const noexcept {
        return m_pending.size() > m_maxPending;
    }

    bool empty() const noexcept {
        return m_pending.empty();
    }

    std::size_t size() const noexcept {
        return m_pending.size();
    }

    template <typename DestroyFn>
    std::size_t collect(std::uint64_t current_frame, DestroyFn &&destroy_fn) {
        std::size_t destroyed = 0;
        while (!m_pending.empty()) {
            const std::uint64_t retired_at = m_pending.front().retiredFrame;
            if (current_frame <= retired_at || (current_frame - retired_at) < m_delayFrames) {
                break;
            }
            Resource res = std::move(m_pending.front().resource);
            m_pending.pop_front();
            destroy_fn(res);
            ++destroyed;
        }
        return destroyed;
    }

    template <typename DestroyFn>
    std::size_t drainAll(DestroyFn &&destroy_fn) {
        std::size_t destroyed = 0;
        while (!m_pending.empty()) {
            Resource res = std::move(m_pending.front().resource);
            m_pending.pop_front();
            destroy_fn(res);
            ++destroyed;
        }
        return destroyed;
    }

private:
    struct Entry {
        Resource resource;
        std::uint64_t retiredFrame = 0;
    };

    std::uint64_t m_delayFrames = kDefaultRetireDelayFrames;
    std::size_t m_maxPending = kDefaultMaxPendingRetire;
    std::deque<Entry> m_pending;
};

} // namespace omastudio_rhi
