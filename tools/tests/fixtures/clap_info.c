/* SPDX-License-Identifier: GPL-3.0-or-later
 * Minimal CLAP test binary: exports clap_entry with a plugin factory that
 * describes one plugin. It cannot be instantiated; it exists for scan tests.
 * Declares the needed CLAP 1.x ABI locally, no SDK header needed. */
#include <stdbool.h>
#include <stdint.h>
#include <string.h>
typedef struct { uint32_t major, minor, revision; } Version;
typedef struct {
  Version version; const char *id, *name, *vendor, *url, *manual_url, *support_url, *ver, *description;
  const char *const *features;
} Descriptor;
typedef struct Factory {
  uint32_t (*count)(const struct Factory *);
  const Descriptor *(*get)(const struct Factory *, uint32_t);
  const void *(*create)(const struct Factory *, const void *, const char *);
} Factory;
typedef struct {
  Version version; bool (*init)(const char *); void (*deinit)(void); const void *(*get_factory)(const char *);
} Entry;
static const char *const features[] = {"audio-effect", "utility", 0};
static const Descriptor descriptor = {{1, 2, 0}, "org.trackcraft.test-gain", "TrackCraft Test Gain",
  "TrackCraft contributors", "", "", "", "0.1", "Scan fixture", features};
static uint32_t count(const Factory *f) { (void)f; return 1; }
static const Descriptor *get(const Factory *f, uint32_t i) { (void)f; return i == 0 ? &descriptor : 0; }
static const void *create(const Factory *f, const void *h, const char *id) { (void)f; (void)h; (void)id; return 0; }
static const Factory factory = {count, get, create};
static bool init(const char *path) { (void)path; return true; }
static void deinit(void) {}
static const void *get_factory(const char *id) { return strcmp(id, "clap.plugin-factory") == 0 ? &factory : 0; }
__attribute__((visibility("default"))) const Entry clap_entry = {{1, 2, 0}, init, deinit, get_factory};
