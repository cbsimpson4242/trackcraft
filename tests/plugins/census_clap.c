/* SPDX-License-Identifier: GPL-3.0-or-later
 * Synthetic plugins that make a search for plugins hard. The first class is an
 * ordinary effect. The others end their process, never answer, or refuse, each
 * as soon as it is opened. With -DDEAD the file itself ends the process, and
 * with -DSTUCK it never answers, both before it has said what is in it. If there
 * is a file with ".log" behind the name of this one, each opening is written
 * down in it. */
#include "clap_abi.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static const char *const effect[] = {"audio-effect", "stereo", NULL};
static const clap_plugin_descriptor_t classes[] = {
    {{1, 2, 0}, "org.trackcraft.census.good", "Good", " Honest works ", "", "", "", "1", "", effect},
    {{1, 2, 0}, "org.trackcraft.census.dead", "Dead", "Bad works", "", "", "", "1", "", effect},
    {{1, 2, 0}, "org.trackcraft.census.stuck", "Stuck", "Bad works", "", "", "", "1", "", effect},
    {{1, 2, 0}, "org.trackcraft.census.shy", "Shy", "", "", "", "", "1", "", effect},
};
enum { GOOD, DEAD_ONE, STUCK_ONE, SHY, CLASSES };
static void hang(void) { for (;;) sleep(1); }
static char log_path[4096];
static void note(const char *what) {
    FILE *f = access(log_path, W_OK) ? NULL : fopen(log_path, "a");
    if (!f) return;
    fprintf(f, "%s\n", what);
    fclose(f);
}
static uint32_t port_count(const clap_plugin_t *p, bool input) { (void)p; (void)input; return 1; }
static bool port_get(const clap_plugin_t *p, uint32_t i, bool input, clap_audio_port_info_t *o) {
    (void)p; (void)input;
    if (i) return false;
    memset(o, 0, sizeof *o);
    o->channel_count = 2;
    o->flags = 1;
    o->in_place_pair = UINT32_MAX;
    return true;
}
static const clap_plugin_audio_ports_t ports = {port_count, port_get};
static bool init(const clap_plugin_t *p) {
    int kind = (int)(p->desc - classes);
    note(p->desc->name);
    if (kind == DEAD_ONE) abort();
    if (kind == STUCK_ONE) hang();
    return kind != SHY;
}
static void destroy(const clap_plugin_t *p) { free((void *)p); }
static bool activate(const clap_plugin_t *p, double rate, uint32_t least, uint32_t most) { (void)p; (void)rate; (void)least; (void)most; return true; }
static bool start(const clap_plugin_t *p) { (void)p; return true; }
static void quiet(const clap_plugin_t *p) { (void)p; }
static int32_t process(const clap_plugin_t *p, const clap_process_t *b) {
    (void)p;
    for (int c = 0; c < 2; c++)
        memmove(b->audio_outputs[0].data32[c], b->audio_inputs[0].data32[c], b->frames_count * sizeof(float));
    return 1;
}
static const void *extension(const clap_plugin_t *p, const char *id) { (void)p; return strcmp(id, "clap.audio-ports") ? NULL : &ports; }
static uint32_t count(const clap_plugin_factory_t *f) { (void)f; return CLASSES; }
static const clap_plugin_descriptor_t *descriptor(const clap_plugin_factory_t *f, uint32_t i) { (void)f; return i < CLASSES ? &classes[i] : NULL; }
static const clap_plugin_t *create(const clap_plugin_factory_t *f, const clap_host_t *host, const char *id) {
    (void)f; (void)host;
    for (int i = 0; i < CLASSES; i++)
        if (!strcmp(id, classes[i].id)) {
            clap_plugin_t *p = calloc(1, sizeof *p);
            *p = (clap_plugin_t){&classes[i], NULL, init, destroy, activate, quiet, start, quiet, quiet, process, extension, quiet};
            return p;
        }
    return NULL;
}
static const clap_plugin_factory_t factory = {count, descriptor, create};
static bool entry_init(const char *path) {
    snprintf(log_path, sizeof log_path, "%s.log", path);
    note("file");
#ifdef DEAD
    abort();
#endif
#ifdef STUCK
    hang();
#endif
    return true;
}
static void entry_deinit(void) {}
static const void *get_factory(const char *id) { return strcmp(id, "clap.plugin-factory") ? NULL : &factory; }
CLAP_EXPORT const clap_plugin_entry_t clap_entry = {{1, 2, 0}, entry_init, entry_deinit, get_factory};
