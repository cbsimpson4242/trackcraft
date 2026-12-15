/* SPDX-License-Identifier: GPL-3.0-or-later
 * Minimal LADSPA test plugin "tc_gain": mono gain with one control port.
 * Self-contained: declares the LADSPA 1.1 ABI locally, no SDK header needed. */
#include <stdlib.h>
typedef void *Handle;
typedef struct { int hint; float lower, upper; } Hint;
typedef struct Desc {
  unsigned long id; const char *label; int properties;
  const char *name, *maker, *copyright;
  unsigned long port_count; const int *port_descriptors;
  const char *const *port_names; const Hint *port_hints; void *impl;
  Handle (*instantiate)(const struct Desc *, unsigned long);
  void (*connect_port)(Handle, unsigned long, float *);
  void (*activate)(Handle);
  void (*run)(Handle, unsigned long);
  void (*run_adding)(Handle, unsigned long);
  void (*set_run_adding_gain)(Handle, float);
  void (*deactivate)(Handle);
  void (*cleanup)(Handle);
} Desc;
typedef struct { float *gain, *in, *out; } Gain;
static Handle instantiate(const Desc *d, unsigned long rate) { (void)d; (void)rate; return calloc(1, sizeof(Gain)); }
static void connect_port(Handle h, unsigned long p, float *x) {
  Gain *g = h; if (p == 0) g->gain = x; else if (p == 1) g->in = x; else g->out = x;
}
static void run(Handle h, unsigned long n) {
  Gain *g = h; float k = *g->gain;
  for (unsigned long i = 0; i < n; i++) g->out[i] = g->in[i] * k;
}
static void cleanup(Handle h) { free(h); }
static const int ports[3] = {1 | 4, 1 | 8, 2 | 8};
static const char *const names[3] = {"Gain", "Input", "Output"};
/* bounded 0..4, default 1 */
static const Hint hints[3] = {{1 | 2 | 0x240, 0.f, 4.f}, {0, 0.f, 0.f}, {0, 0.f, 0.f}};
static const Desc desc = {4242, "tc_gain", 0, "TrackCraft test gain", "TrackCraft contributors",
  "GPL-3.0-or-later", 3, ports, names, hints, 0, instantiate, connect_port, 0, run, 0, 0, 0, cleanup};
__attribute__((visibility("default"))) const Desc *ladspa_descriptor(unsigned long i) { return i == 0 ? &desc : 0; }
