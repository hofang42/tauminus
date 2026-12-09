// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later
#include <sys/mman.h>
#include <unistd.h>
#ifdef FIXTURE_LIBRARY
void *pas_page_malloc_fixture(size_t len) {
    void *mapping = mmap(NULL, len, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    return mapping;
}
#else
#include <assert.h>
#include <stdio.h>
#include <string.h>
extern void *pas_page_malloc_fixture(size_t);
static void check(unsigned kib, unsigned resident) {
    FILE *stream = fopen("/proc/self/smaps", "r");
    assert(stream);
    unsigned size = 0, rss = 0;
    int watched = 0;
    char line[1024];
    while (fgets(line, sizeof(line), stream)) {
        unsigned long low, high;
        unsigned value;
        if (sscanf(line, "%lx-%lx", &low, &high) == 2)
            watched = strstr(line, "[anon:tm231-libpas-1]") != NULL;
        else if (watched && sscanf(line, "Size: %u", &value) == 1) size += value;
        else if (watched && sscanf(line, "Rss: %u", &value) == 1) rss += value;
    }
    fclose(stream);
    fprintf(stderr, "Fixture region: %u KiB mapped, %u KiB resident; expected %u, %u\n", size, rss, kib, resident);
    assert(size == kib && rss == resident);
}
int main(void) {
    const size_t p = (size_t)sysconf(_SC_PAGESIZE);
    char *mapping = pas_page_malloc_fixture(16*p);
    assert(mapping != MAP_FAILED);
    for (unsigned i=0; i<7; ++i) mapping[i*p]=17;
    check(16*p/1024, 7*p/1024);
    assert(mprotect(mapping+8*p, 4*p, PROT_READ) == 0);
    check(16*p/1024, 7*p/1024);
    assert(madvise(mapping, 4*p, MADV_DONTNEED) == 0);
    check(16*p/1024, 3*p/1024);
    assert(munmap(mapping, 16*p) == 0);
    check(0,0);
    return 0;
}
#endif
