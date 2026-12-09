// SPDX-License-Identifier: AGPL-3.0-only
// The write_pin test loads this library to advance a ref during a board read.

#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void advance_ref(const char *path) {
    const char *object = getenv("TRAIL_TEST_OBJECT");
    if (object && strstr(path, object)) {
        const char *next_ref = getenv("TRAIL_TEST_NEXT_REF");
        const char *live_ref = getenv("TRAIL_TEST_LIVE_REF");
        if (rename(next_ref, live_ref) != 0 && errno != ENOENT) {
            perror("advance ref");
            abort();
        }
    }
}

#ifdef __APPLE__
static int intercept_open(const char *path, int flags, ...) {
    va_list args;
    va_start(args, flags);
    int mode = (flags & O_CREAT) ? va_arg(args, int) : 0;
    va_end(args);
    advance_ref(path);
    return open(path, flags, mode);
}

__attribute__((used, section("__DATA,__interpose")))
static const struct { const void *replacement, *original; } entry = {intercept_open, open};
#else
#define INTERCEPT(name) \
    int name(const char *path, int flags, ...) { \
        va_list args; \
        va_start(args, flags); \
        int mode = (flags & O_CREAT) ? va_arg(args, int) : 0; \
        va_end(args); \
        int (*next)(const char *, int, ...) = dlsym(RTLD_NEXT, #name); \
        advance_ref(path); \
        return next(path, flags, mode); \
    }

INTERCEPT(open)
INTERCEPT(open64)
#endif
