// SPDX-License-Identifier: AGPL-3.0-only
// Records loose Git object and old operation-index reads and ref lock opens.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void record_object(const char *path, int flags, int fd) {
#ifdef __APPLE__
    const char *program = getprogname();
#else
    extern char *program_invocation_short_name;
    const char *program = program_invocation_short_name;
#endif
    const char *file = getenv("TRAIL_TEST_OBJECT_READS");
    const char *object = strstr(path, "/objects/");
    const char *old_index = strstr(path, "trail/opindex");
    const char *ref_lock = strstr(path, "/refs/trail/data.lock");
    const char *entry = ref_lock ? "data.lock" : old_index ? old_index : object ? object + strlen("/objects/") : NULL;
    if (!file || !entry || strcmp(program, "trail") != 0 || (!old_index && (fd < 0 || (!ref_lock && (flags & O_ACCMODE) != O_RDONLY)))) {
        return;
    }
    FILE *out = fopen(file, "a");
    if (!out) {
        abort();
    }
    fprintf(out, "%s\n", entry);
    fclose(out);
}

#ifdef __APPLE__
static int intercept_open(const char *path, int flags, ...) {
    va_list args;
    va_start(args, flags);
    int mode = (flags & O_CREAT) ? va_arg(args, int) : 0;
    va_end(args);
    int fd = open(path, flags, mode);
    record_object(path, flags, fd);
    return fd;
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
        int fd = next(path, flags, mode); \
        record_object(path, flags, fd); \
        return fd; \
    }
INTERCEPT(open)
INTERCEPT(open64)
#endif
