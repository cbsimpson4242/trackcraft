/* SPDX-License-Identifier: GPL-3.0-or-later
 * Deliberately broken LADSPA binary: crashes when asked for a descriptor.
 * Used to prove the scanner isolates plugin crashes in a child process. */
#include <signal.h>
__attribute__((visibility("default"))) const void *ladspa_descriptor(unsigned long i) { (void)i; raise(SIGSEGV); return 0; }
