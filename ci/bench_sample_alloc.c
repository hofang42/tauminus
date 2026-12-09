// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// Linux x86-64 diagnostic. Count only WebContent; sample libc requests and mmap separately.
#define _GNU_SOURCE
#include <errno.h>
#include <dlfcn.h>
#include <execinfo.h>
#include <stdint.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

extern void *__libc_malloc(size_t);
extern void *__libc_calloc(size_t, size_t);
extern void *__libc_realloc(void *, size_t);
extern void *__libc_memalign(size_t, size_t);
static int active;
static __thread int busy;
static __thread uint64_t since[2];
static atomic_uint samples[2];
static const size_t threshold = 512 * 1024;

__attribute__((constructor)) static void begin(void) {
    char exe[512];
    ssize_t n = readlink("/proc/self/exe", exe, sizeof(exe)-1);
    if (n <= 0 || n >= (ssize_t)sizeof(exe)-1) return;
    exe[n] = 0;
    const char *name = strrchr(exe, '/');
    active = name && !strcmp(name + 1, "WebKitWebProcess");
    if (active) dprintf(2, "TAUMINUS_ALLOC_PROFILER %d\n", getpid());
}
static void sample(int group, const char *kind, size_t size) {
    if (!active || busy) return;
    since[group] += size;
    if (since[group] < threshold) return;
    const uint64_t weight = since[group];
    since[group] = 0;
    if (atomic_fetch_add(&samples[group], 1) >= 24000) return;
    const int saved = errno;
    busy = 1;
    struct timespec ts;
    clock_gettime(CLOCK_REALTIME, &ts);
    void *pc[18]; int count = backtrace(pc, 18);
    char line[1600];
    int len = snprintf(line, sizeof(line), "TAUMINUS_ALLOC %lld %d %s %zu %llu",
        (long long)ts.tv_sec*1000+ts.tv_nsec/1000000, getpid(), kind, size, (unsigned long long)weight);
    for (int i=2; i<count && len>0 && len<(int)sizeof(line)-130; ++i) {
        Dl_info d={0};
        if (dladdr(pc[i], &d) && d.dli_fname) {
            const char *path = strrchr(d.dli_fname,'/');
            len += snprintf(line+len,sizeof(line)-len," %.43s+%lx:%.45s",
                path ? path+1 : d.dli_fname,(unsigned long)((uintptr_t)pc[i]-(uintptr_t)d.dli_fbase),
                d.dli_sname?d.dli_sname:"-");
        } else len += snprintf(line+len,sizeof(line)-len," JIT/unknown");
    }
    if (len > 0 && len < (int)sizeof(line)-1) {
        line[len++]='\n';
        size_t sent=0;
        while (sent < (size_t)len) {
            ssize_t n=write(STDERR_FILENO, line+sent, (size_t)len-sent);
            if (n > 0) sent+=(size_t)n;
            else if (n == 0 || errno != EINTR) break;
        }
    }
    busy=0; errno=saved;
}
void *malloc(size_t n){ void *p=__libc_malloc(n); if(p)sample(0,"malloc",n); return p; }
void *calloc(size_t n,size_t m){ void *p=__libc_calloc(n,m); if(p)sample(0,"calloc",n*m); return p; }
void *realloc(void *x,size_t n){ void *p=__libc_realloc(x,n); if(p)sample(0,"realloc",n);return p; }
void *memalign(size_t a,size_t n){ void *p=__libc_memalign(a,n);if(p)sample(0,"memalign",n);return p; }
void *mmap(void *addr,size_t n,int prot,int flags,int fd,off_t off) {
    void *p=(void*)syscall(SYS_mmap,addr,n,prot,flags,fd,off);
    if (p!=MAP_FAILED && (flags&MAP_ANONYMOUS)) sample(1,"anon_map",n);
    return p;
}
