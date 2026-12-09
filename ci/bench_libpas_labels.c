// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// Ubuntu x86-64 benchmark only. Expose anonymous region ordinals, never addresses or contents.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <stdatomic.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

#ifndef PR_SET_VMA
#define PR_SET_VMA 0x53564d41
#define PR_SET_VMA_ANON_NAME 0
#endif
static int enabled;
static _Thread_local int inspecting;
static atomic_uint sequence;

__attribute__((constructor)) static void start(void) {
    char exe[512];
    ssize_t n = readlink("/proc/self/exe", exe, sizeof(exe)-1);
    if (n < 1 || n >= (ssize_t)sizeof(exe)-1) return;
    exe[n] = 0;
    const char *base = strrchr(exe, '/');
    enabled = base && strcmp(base+1, "WebKitWebProcess") == 0;
    if (enabled) dprintf(2, "TM231_TAGGER %d\n", getpid());
}

static void label(void *mapping, size_t length, void *caller) {
    if (!enabled || inspecting) return;
    inspecting = 1;
    Dl_info site = {0};
    if (dladdr(caller, &site) && site.dli_sname && site.dli_fname &&
        strstr(site.dli_fname, "/libjavascriptcoregtk-4.1.so") &&
        !strncmp(site.dli_sname, "pas_page_malloc_", sizeof("pas_page_malloc_")-1)) {
        unsigned id = atomic_fetch_add_explicit(&sequence, 1, memory_order_relaxed) + 1;
        if (id <= 1024) {
            char name[64];
            snprintf(name, sizeof(name), "tm231-libpas-%u", id);
            int result = prctl(PR_SET_VMA, PR_SET_VMA_ANON_NAME, mapping, length, name);
            int error = result == -1 ? errno : 0;
            struct timespec t;
            clock_gettime(CLOCK_REALTIME, &t);
            dprintf(2, "TM231_REGION %lld %d %u %zu %d\n",
                (long long)t.tv_sec*1000+t.tv_nsec/1000000, getpid(), id, length, error);
        } else if (id == 1025) dprintf(2, "TM231_TAG_LIMIT %d\n", getpid());
    }
    inspecting = 0;
}

static void *map_and_label(void *addr, size_t len, int prot, int flags, int fd,
                           off_t off, void *caller) {
    void *mapping = (void *)syscall(SYS_mmap, addr, len, prot, flags, fd, off);
    if (mapping != MAP_FAILED && (flags & MAP_ANONYMOUS) && (flags & MAP_PRIVATE)) {
        const int saved = errno;
        label(mapping, len, caller);
        errno = saved;
    }
    return mapping;
}
void *mmap(void *addr, size_t len, int prot, int flags, int fd, off_t off) {
    return map_and_label(addr, len, prot, flags, fd, off, __builtin_return_address(0));
}
void *mmap64(void *addr, size_t len, int prot, int flags, int fd, off64_t off) {
    return map_and_label(addr, len, prot, flags, fd, off, __builtin_return_address(0));
}
