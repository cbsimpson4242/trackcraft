/* SPDX-License-Identifier: GPL-3.0-or-later
 * A VST3 file that never says what is in it: it ends its process, or never
 * answers with -DSTUCK. */
#include <stdlib.h>
#include <unistd.h>
#define OUT __attribute__((visibility("default")))
OUT _Bool ModuleEntry(void *library) { (void)library; return 1; }
OUT _Bool ModuleExit(void) { return 1; }
OUT void *GetPluginFactory(void) {
#ifdef STUCK
    for (;;) sleep(1);
#endif
    abort();
}
