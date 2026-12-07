#include "viewport_rhi_logic.h"

#include <QtGui/QImage>

#ifdef OMASTUDIO_TEST_BRIDGE
#include "viewport_rhi_bridge.h"

#include <QtCore/QByteArray>
#include <QtCore/QObject>
#include <QtCore/QString>
#include <QtCore/QVariant>
#include <QtGui/QColor>
#endif

#include <fcntl.h>
#include <sys/eventfd.h>
#include <unistd.h>

#include <atomic>
#include <cassert>
#include <cerrno>
#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <memory>
#include <thread>
#include <vector>

namespace {

bool fd_is_closed(int fd) noexcept {
    errno = 0;
    return ::fcntl(fd, F_GETFD) == -1 && errno == EBADF;
}

void test_owned_qimage_lifetime() {
    QImage queued;
    {
        QImage clearImg(1, 1, QImage::Format_RGBA8888);
        assert(!clearImg.isNull());
        clearImg.fill(Qt::transparent);
        queued = clearImg;
    }
    // Reading after inner scope exit exercises ASan -fsanitize-address-use-after-scope.
    assert(!queued.isNull());
    assert(queued.width() == 1);
    assert(queued.height() == 1);
    assert(queued.format() == QImage::Format_RGBA8888);
    const std::uint8_t *bits = queued.constBits();
    assert(bits != nullptr);
    assert((reinterpret_cast<std::uintptr_t>(bits) % 4u) == 0u);
    assert(bits[0] == 0 && bits[1] == 0 && bits[2] == 0 && bits[3] == 0);
}

struct FakeViewport {
    std::atomic<int> counter { 0 };
    std::shared_ptr<omastudio_rhi::ResultRelay<FakeViewport>> relay;
};

void test_result_relay_lifecycle_and_concurrency() {
    // 1. Basic post/peek/detach
    {
        FakeViewport vp;
        auto relay = std::make_shared<omastudio_rhi::ResultRelay<FakeViewport>>(&vp);
        int invoked = 0;
        const bool posted = relay->postIfAlive([&invoked](FakeViewport *live) {
            assert(live != nullptr);
            ++invoked;
        });
        assert(posted);
        assert(invoked == 1);
        assert(relay->peekOnOwnerThread() == &vp);

        relay->detach();
        assert(relay->peekOnOwnerThread() == nullptr);
        const bool posted_after = relay->postIfAlive([&invoked](FakeViewport *) { ++invoked; });
        assert(!posted_after);
        assert(invoked == 1);
    }

    // 2. releaseResources() detach+reset followed by createRenderer() re-arm
    {
        FakeViewport vp;
        auto old_relay = std::make_shared<omastudio_rhi::ResultRelay<FakeViewport>>(&vp);
        vp.relay = old_relay;

        // Simulate releaseResources()
        vp.relay->detach();
        vp.relay.reset();

        // Simulate createRenderer() re-arm
        auto new_relay = std::make_shared<omastudio_rhi::ResultRelay<FakeViewport>>(&vp);
        vp.relay = new_relay;

        int old_hits = 0;
        int new_hits = 0;
        const bool old_posted = old_relay->postIfAlive([&old_hits](FakeViewport *) { ++old_hits; });
        const bool new_posted = new_relay->postIfAlive([&new_hits](FakeViewport *live) {
            if (live) {
                ++new_hits;
            }
        });
        assert(!old_posted);
        assert(new_posted);
        assert(old_hits == 0);
        assert(new_hits == 1);
        vp.relay->detach();
    }

    // 3. Re-entrant detach() after peekOnOwnerThread() unlocks mutex must not deadlock
    {
        FakeViewport vp;
        auto relay = std::make_shared<omastudio_rhi::ResultRelay<FakeViewport>>(&vp);
        vp.relay = relay;
        if (FakeViewport *live = relay->peekOnOwnerThread()) {
            live->relay->detach();
        }
        assert(relay->peekOnOwnerThread() == nullptr);
    }

    // 4. Multi-threaded ASan/UBSan teardown stress test
    for (int iter = 0; iter < 200; ++iter) {
        auto *vp = new FakeViewport();
        auto relay = std::make_shared<omastudio_rhi::ResultRelay<FakeViewport>>(vp);
        std::atomic<bool> start { false };
        std::atomic<bool> stop { false };

        std::thread render_thread([relay, &start, &stop]() {
            while (!start.load(std::memory_order_acquire)) {
                std::this_thread::yield();
            }
            while (!stop.load(std::memory_order_relaxed)) {
                if (!relay->postIfAlive([](FakeViewport *live) {
                        live->counter.fetch_add(1, std::memory_order_relaxed);
                    })) {
                    break;
                }
            }
        });

        start.store(true, std::memory_order_release);
        std::this_thread::yield();
        relay->detach();
        delete vp;
        assert(relay->peekOnOwnerThread() == nullptr);
        stop.store(true, std::memory_order_relaxed);
        render_thread.join();
    }
}

void test_wait_and_close_sync_fd() {
    // Negative FDs mean no fence -> signaled immediately
    assert(omastudio_rhi::wait_and_close_sync_fd(-1, 500));
    assert(omastudio_rhi::wait_and_close_sync_fd(-42, 0));

    // Signaled eventfd with positive, zero, and negative timeouts
    for (const int timeout : { 500, 0, -5 }) {
        const int fd = ::eventfd(1, EFD_CLOEXEC);
        assert(fd >= 0);
        assert(omastudio_rhi::wait_and_close_sync_fd(fd, timeout));
        assert(fd_is_closed(fd));
    }

    // Unsignaled eventfd times out and still closes the fd
    {
        const int fd = ::eventfd(0, EFD_CLOEXEC);
        assert(fd >= 0);
        assert(!omastudio_rhi::wait_and_close_sync_fd(fd, 20));
        assert(fd_is_closed(fd));
    }

    // Delayed signal from another thread via dup(fd)
    {
        const int fd = ::eventfd(0, EFD_CLOEXEC);
        assert(fd >= 0);
        const int writer_fd = ::dup(fd);
        assert(writer_fd >= 0);
        std::thread signaler([writer_fd]() {
            std::this_thread::sleep_for(std::chrono::milliseconds(15));
            const std::uint64_t one = 1;
            const ssize_t n = ::write(writer_fd, &one, sizeof(one));
            assert(n == static_cast<ssize_t>(sizeof(one)));
            ::close(writer_fd);
        });
        assert(omastudio_rhi::wait_and_close_sync_fd(fd, 500));
        // Join signaler before probing fd_is_closed(): during thread teardown under
        // -fsanitize=address, libasan calls pipe2() and can transiently reuse the
        // just-closed FD number concurrently with fcntl(fd, F_GETFD).
        signaler.join();
        assert(fd_is_closed(fd));
        assert(fd_is_closed(writer_fd));
    }

    // POLLERR: write end of pipe whose read end is closed
    {
        int p[2] = { -1, -1 };
        assert(::pipe(p) == 0);
        ::close(p[0]);
        assert(!omastudio_rhi::wait_and_close_sync_fd(p[1], 200));
        assert(fd_is_closed(p[1]));
    }

    // POLLNVAL: already-closed fd
    {
        const int bad = ::eventfd(0, EFD_CLOEXEC);
        assert(bad >= 0);
        ::close(bad);
        assert(!omastudio_rhi::wait_and_close_sync_fd(bad, 200));
    }
}

void test_dmabuf_vk_format_validation() {
    assert(omastudio_rhi::kVkFormatR16G16B16A16Sfloat == 97u);
    assert(omastudio_rhi::is_supported_dmabuf_vk_format(97u));
    for (const std::uint32_t bad : { 0u, 37u, 44u, 96u, 98u, 100u, UINT32_MAX }) {
        assert(!omastudio_rhi::is_supported_dmabuf_vk_format(bad));
    }
}

void test_generation_gating() {
    assert(!omastudio_rhi::should_accept_import_result(0, 0));
    assert(!omastudio_rhi::should_accept_import_result(0, 1));
    assert(!omastudio_rhi::should_accept_import_result(-1, -1));
    assert(!omastudio_rhi::should_accept_import_result(5, 0));
    assert(!omastudio_rhi::should_accept_import_result(5, 4));
    assert(!omastudio_rhi::should_accept_import_result(5, 6));
    assert(omastudio_rhi::should_accept_import_result(1, 1));
    assert(omastudio_rhi::should_accept_import_result(5, 5));
}

void test_deferred_retire_queue() {
    assert(omastudio_rhi::kDefaultRetireDelayFrames == 3u);
    assert(omastudio_rhi::kDefaultMaxPendingRetire == 8u);

    // Delay semantics: retired at frame 1 survives frames 1..3, destroys at frame 4
    {
        omastudio_rhi::DeferredRetireQueue<std::unique_ptr<int>> q;
        std::vector<int> destroyed_ids;
        auto destroy_fn = [&destroyed_ids](std::unique_ptr<int> &res) {
            if (res) {
                destroyed_ids.push_back(*res);
                res.reset();
            }
        };

        q.retire(std::make_unique<int>(101), 1);
        assert(!q.empty());
        assert(q.size() == 1);
        assert(q.collect(1, destroy_fn) == 0);
        assert(q.collect(2, destroy_fn) == 0);
        assert(q.collect(3, destroy_fn) == 0);
        assert(destroyed_ids.empty());

        assert(q.collect(4, destroy_fn) == 1);
        assert(q.empty());
        assert(destroyed_ids.size() == 1 && destroyed_ids[0] == 101);
    }

    // 60-frame steady-state streaming: never exceeds cap, zero leaks, zero double-destroys
    {
        omastudio_rhi::DeferredRetireQueue<std::unique_ptr<int>> q;
        std::size_t total_destroyed = 0;
        auto destroy_fn = [&total_destroyed](std::unique_ptr<int> &res) {
            assert(res != nullptr);
            res.reset();
            ++total_destroyed;
        };

        for (std::uint64_t frame = 1; frame <= 60; ++frame) {
            q.collect(frame, destroy_fn);
            q.retire(std::make_unique<int>(static_cast<int>(frame)), frame);
            assert(!q.exceedsCap());
            assert(q.size() <= 3u);
        }
        assert(q.drainAll(destroy_fn) == 3u);
        assert(q.empty());
        assert(total_destroyed == 60u);
    }

    // Cap overflow at > 8 and drainAll cleanup
    {
        omastudio_rhi::DeferredRetireQueue<std::unique_ptr<int>> q;
        for (int i = 0; i < 8; ++i) {
            q.retire(std::make_unique<int>(i), 10);
            assert(!q.exceedsCap());
        }
        q.retire(std::make_unique<int>(8), 10);
        assert(q.exceedsCap());

        std::size_t drained = 0;
        const std::size_t drain_count = q.drainAll([&drained](std::unique_ptr<int> &res) {
            assert(res != nullptr);
            res.reset();
            ++drained;
        });
        assert(drain_count == 9u);
        assert(drained == 9u);
        assert(q.empty());
    }

    // Backward frame counter guard (no unsigned underflow)
    {
        omastudio_rhi::DeferredRetireQueue<std::unique_ptr<int>> q;
        q.retire(std::make_unique<int>(42), 10);
        const std::size_t collected = q.collect(5, [](std::unique_ptr<int> &) { assert(false); });
        assert(collected == 0u);
        assert(q.size() == 1u);
        const std::size_t drained = q.drainAll([](std::unique_ptr<int> &res) { res.reset(); });
        assert(drained == 1u);
    }
}

#ifdef OMASTUDIO_TEST_BRIDGE
void test_encode_grab_result_png() {
    QImage img(4, 3, QImage::Format_RGBA8888);
    assert(!img.isNull());
    img.fill(QColor(12, 34, 56, 255));

    const QByteArray png = encode_grab_result_png(QVariant::fromValue(img));
    assert(!png.isEmpty());
    static constexpr char kPngSig[8] = { '\x89', 'P', 'N', 'G', '\r', '\n', '\x1a', '\n' };
    assert(png.size() > 8 && std::memcmp(png.constData(), kPngSig, 8) == 0);

    const QImage decoded = QImage::fromData(png, "PNG");
    assert(!decoded.isNull());
    assert(decoded.width() == 4);
    assert(decoded.height() == 3);
    assert(decoded.pixelColor(0, 0) == QColor(12, 34, 56, 255));

    assert(encode_grab_result_png(QVariant()).isEmpty());
    assert(encode_grab_result_png(QVariant::fromValue(QImage())).isEmpty());
    assert(encode_grab_result_png(QVariant(42)).isEmpty());
    assert(encode_grab_result_png(QVariant(QStringLiteral("x"))).isEmpty());
    QObject plainObj;
    assert(encode_grab_result_png(QVariant::fromValue<QObject *>(&plainObj)).isEmpty());
}
#endif

} // namespace

int main() {
    test_owned_qimage_lifetime();
    test_result_relay_lifecycle_and_concurrency();
    test_wait_and_close_sync_fd();
    test_dmabuf_vk_format_validation();
    test_generation_gating();
    test_deferred_retire_queue();
#ifdef OMASTUDIO_TEST_BRIDGE
    test_encode_grab_result_png();
#endif
    std::printf("viewport_rhi_logic_test: ALL PASSED\n");
    return 0;
}
