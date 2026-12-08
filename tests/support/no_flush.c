// A test-only library that skips "flush to disk" calls.
//
// jj and SQLite ask macOS to push every saved file all the way to the disk
// with `fcntl(F_FULLFSYNC)`, so that a power cut loses nothing. That call
// waits for the disk itself, and macOS runs one at a time for the whole
// machine. With dozens of tests at once, each test waited seconds for its
// turn, and tests that wait with a time limit failed.
//
// A test kills programs but never cuts the power, so these calls protect
// nothing there. The test kit builds this file once and loads it into every
// program a test runs, with `DYLD_INSERT_LIBRARIES`. Each call below then
// succeeds at once. Files are still written and renamed as before.
//
// fsync and F_FULLFSYNC: https://developer.apple.com/library/archive/documentation/System/Conceptual/ManPages_iPhoneOS/man2/fsync.2.html
// interposing: https://github.com/apple-oss-distributions/dyld/blob/main/include/mach-o/dyld-interposing.h

#include <fcntl.h>
#include <stdarg.h>
#include <unistd.h>

static int skip_fsync(int fd) {
    (void)fd;
    return 0;
}

static int skip_full_fsync(int fd, int cmd, ...) {
    va_list rest;
    va_start(rest, cmd);
    void *arg = va_arg(rest, void *);
    va_end(rest);
    if (cmd == F_FULLFSYNC || cmd == F_BARRIERFSYNC) {
        return 0;
    }
    return fcntl(fd, cmd, arg);
}

// Each pair names our function and the one it stands in for. The loader
// reads this section and sends every call to the second to the first.
__attribute__((used)) static struct {
    const void *ours;
    const void *theirs;
} interpose[] __attribute__((section("__DATA,__interpose"))) = {
    {(const void *)skip_fsync, (const void *)fsync},
    {(const void *)skip_full_fsync, (const void *)fcntl},
};
