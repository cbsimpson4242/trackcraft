/* SPDX-License-Identifier: GPL-3.0-or-later
 * Synthetic stereo gain used by the native plugin host tests. Optional modes:
 * -DCRASH aborts and -DHANG spins once the gain is above 3. -DSYNTH=0 makes an
 * instrument without audio input: every held key adds its velocity times the
 * gain on the left, and that times key / 128 on the right. -DSYNTH=1 adds a mono
 * audio input and accepts notes only as MIDI bytes. Keys follow what their note
 * does: tuning moves the key, volume and pressure set its level, pan turns down
 * the other side, and brightness above a half adds as much to both. Once MIDI
 * says that channel 1 leads a zone, each member channel does this for its key. -DEDITOR adds an editor, see
 * editor.h. A gain changes on exactly the frame of its event. */
#ifdef OFFICIAL
#include <clap/clap.h>
#else
#include <stdbool.h>
#include <stdint.h>
typedef struct { uint32_t major, minor, revision; } clap_version_t;
typedef struct clap_host {
    clap_version_t clap_version; void *host_data;
    const char *name, *vendor, *url, *version;
    const void *(*get_extension)(const struct clap_host *, const char *);
    void (*request_restart)(const struct clap_host *);
    void (*request_process)(const struct clap_host *);
    void (*request_callback)(const struct clap_host *);
} clap_host_t;
typedef struct {
    clap_version_t clap_version;
    const char *id, *name, *vendor, *url, *manual_url, *support_url, *version, *description;
    const char *const *features;
} clap_plugin_descriptor_t;
typedef struct { float **data32; double **data64; uint32_t channel_count, latency; uint64_t constant_mask; } clap_audio_buffer_t;
typedef struct { uint32_t size, time; uint16_t space_id, type; uint32_t flags; } clap_event_header_t;
typedef struct {
    clap_event_header_t header; uint32_t param_id; void *cookie;
    int32_t note_id; int16_t port_index, channel, key; double value;
} clap_event_param_value_t;
typedef struct { clap_event_header_t header; int32_t note_id; int16_t port_index, channel, key; double velocity; } clap_event_note_t;
typedef struct { clap_event_header_t header; uint16_t port_index; uint8_t data[3]; } clap_event_midi_t;
typedef struct {
    clap_event_header_t header; uint32_t flags; int64_t song_pos_beats, song_pos_seconds;
    double tempo, tempo_inc;
    int64_t loop_start_beats, loop_end_beats, loop_start_seconds, loop_end_seconds, bar_start;
    int32_t bar_number; uint16_t tsig_num, tsig_denom;
} clap_event_transport_t;
typedef struct clap_input_events {
    void *ctx; uint32_t (*size)(const struct clap_input_events *);
    const clap_event_header_t *(*get)(const struct clap_input_events *, uint32_t);
} clap_input_events_t;
typedef struct clap_output_events {
    void *ctx; bool (*try_push)(const struct clap_output_events *, const clap_event_header_t *);
} clap_output_events_t;
typedef struct {
    int64_t steady_time; uint32_t frames_count; const clap_event_transport_t *transport;
    const clap_audio_buffer_t *audio_inputs; clap_audio_buffer_t *audio_outputs;
    uint32_t audio_inputs_count, audio_outputs_count;
    const clap_input_events_t *in_events; const clap_output_events_t *out_events;
} clap_process_t;
typedef struct clap_plugin {
    const clap_plugin_descriptor_t *desc; void *plugin_data;
    bool (*init)(const struct clap_plugin *);
    void (*destroy)(const struct clap_plugin *);
    bool (*activate)(const struct clap_plugin *, double, uint32_t, uint32_t);
    void (*deactivate)(const struct clap_plugin *);
    bool (*start_processing)(const struct clap_plugin *);
    void (*stop_processing)(const struct clap_plugin *);
    void (*reset)(const struct clap_plugin *);
    int32_t (*process)(const struct clap_plugin *, const clap_process_t *);
    const void *(*get_extension)(const struct clap_plugin *, const char *);
    void (*on_main_thread)(const struct clap_plugin *);
} clap_plugin_t;
typedef struct clap_plugin_factory {
    uint32_t (*get_plugin_count)(const struct clap_plugin_factory *);
    const clap_plugin_descriptor_t *(*get_plugin_descriptor)(const struct clap_plugin_factory *, uint32_t);
    const clap_plugin_t *(*create_plugin)(const struct clap_plugin_factory *, const clap_host_t *, const char *);
} clap_plugin_factory_t;
typedef struct {
    clap_version_t clap_version; bool (*init)(const char *); void (*deinit)(void);
    const void *(*get_factory)(const char *);
} clap_plugin_entry_t;
typedef struct { uint32_t id; char name[256]; uint32_t flags, channel_count; const char *port_type; uint32_t in_place_pair; } clap_audio_port_info_t;
typedef struct {
    uint32_t (*count)(const clap_plugin_t *, bool);
    bool (*get)(const clap_plugin_t *, uint32_t, bool, clap_audio_port_info_t *);
} clap_plugin_audio_ports_t;
typedef struct { uint32_t id, supported_dialects, preferred_dialect; char name[256]; } clap_note_port_info_t;
typedef struct {
    uint32_t (*count)(const clap_plugin_t *, bool);
    bool (*get)(const clap_plugin_t *, uint32_t, bool, clap_note_port_info_t *);
} clap_plugin_note_ports_t;
typedef struct { uint32_t (*supported_dialects)(const clap_host_t *); void (*rescan)(const clap_host_t *, uint32_t); } clap_host_note_ports_t;
typedef struct {
    uint32_t id, flags; void *cookie; char name[256], module[1024];
    double min_value, max_value, default_value;
} clap_param_info_t;
typedef struct {
    uint32_t (*count)(const clap_plugin_t *);
    bool (*get_info)(const clap_plugin_t *, uint32_t, clap_param_info_t *);
    bool (*get_value)(const clap_plugin_t *, uint32_t, double *);
    bool (*value_to_text)(const clap_plugin_t *, uint32_t, double, char *, uint32_t);
    bool (*text_to_value)(const clap_plugin_t *, uint32_t, const char *, double *);
    void (*flush)(const clap_plugin_t *, const clap_input_events_t *, const clap_output_events_t *);
} clap_plugin_params_t;
typedef struct clap_istream { void *ctx; int64_t (*read)(const struct clap_istream *, void *, uint64_t); } clap_istream_t;
typedef struct clap_ostream { void *ctx; int64_t (*write)(const struct clap_ostream *, const void *, uint64_t); } clap_ostream_t;
typedef struct {
    bool (*save)(const clap_plugin_t *, const clap_ostream_t *);
    bool (*load)(const clap_plugin_t *, const clap_istream_t *);
} clap_plugin_state_t;
typedef struct { uint32_t (*get)(const clap_plugin_t *); } clap_plugin_latency_t;
typedef struct {
    bool (*is_main_thread)(const clap_host_t *); bool (*is_audio_thread)(const clap_host_t *);
} clap_host_thread_check_t;
typedef struct { const char *api; union { unsigned long x11; void *ptr; }; } clap_window_t;
typedef struct { bool can_resize_horizontally, can_resize_vertically, preserve_aspect_ratio; uint32_t aspect_ratio_width, aspect_ratio_height; } clap_gui_resize_hints_t;
typedef struct {
    bool (*is_api_supported)(const clap_plugin_t *, const char *, bool);
    bool (*get_preferred_api)(const clap_plugin_t *, const char **, bool *);
    bool (*create)(const clap_plugin_t *, const char *, bool);
    void (*destroy)(const clap_plugin_t *);
    bool (*set_scale)(const clap_plugin_t *, double);
    bool (*get_size)(const clap_plugin_t *, uint32_t *, uint32_t *);
    bool (*can_resize)(const clap_plugin_t *);
    bool (*get_resize_hints)(const clap_plugin_t *, clap_gui_resize_hints_t *);
    bool (*adjust_size)(const clap_plugin_t *, uint32_t *, uint32_t *);
    bool (*set_size)(const clap_plugin_t *, uint32_t, uint32_t);
    bool (*set_parent)(const clap_plugin_t *, const clap_window_t *);
    bool (*set_transient)(const clap_plugin_t *, const clap_window_t *);
    void (*suggest_title)(const clap_plugin_t *, const char *);
    bool (*show)(const clap_plugin_t *);
    bool (*hide)(const clap_plugin_t *);
} clap_plugin_gui_t;
typedef struct {
    void (*resize_hints_changed)(const clap_host_t *);
    bool (*request_resize)(const clap_host_t *, uint32_t, uint32_t);
    bool (*request_show)(const clap_host_t *);
    bool (*request_hide)(const clap_host_t *);
    void (*closed)(const clap_host_t *, bool);
} clap_host_gui_t;
typedef struct { void (*on_timer)(const clap_plugin_t *, uint32_t); } clap_plugin_timer_support_t;
typedef struct { bool (*register_timer)(const clap_host_t *, uint32_t, uint32_t *); bool (*unregister_timer)(const clap_host_t *, uint32_t); } clap_host_timer_support_t;
typedef struct { void (*on_fd)(const clap_plugin_t *, int, uint32_t); } clap_plugin_posix_fd_support_t;
typedef struct {
    bool (*register_fd)(const clap_host_t *, int, uint32_t); bool (*modify_fd)(const clap_host_t *, int, uint32_t);
    bool (*unregister_fd)(const clap_host_t *, int);
} clap_host_posix_fd_support_t;
#define CLAP_EXPORT __attribute__((visibility("default")))
#endif
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#ifdef EDITOR
#include "editor.h"
#endif

/* The mono class proves that the host skips such effects. Mono instruments work. */
#ifdef SYNTH
#define INPUTS SYNTH
static const char *const features[] = {"synthesizer", "instrument", NULL};
#else
#define INPUTS 2
static const char *const features[] = {"audio-effect", "stereo", NULL};
#endif
static const clap_plugin_descriptor_t classes[] = {
    {{1, 2, 0}, "org.trackcraft.test.mono", "Test Mono", "TrackCraft", "", "", "", "1", "", features},
    {{1, 2, 0}, "org.trackcraft.test.gain", "Test Gain", "TrackCraft", "", "", "", "1", "", features},
};
struct gain { clap_plugin_t plugin; const clap_host_t *host; double gain; bool mono, active, running, called; float ring[2][17]; unsigned pos[2]; double held[128];
    struct { double volume, pan, tuning, brightness, pressure; } feel[128]; int channel[128]; uint8_t rpn[16][2]; bool zone;
#ifdef EDITOR
    struct editor editor; bool created; double edited; uint32_t timer, idle;
#endif
};
static struct gain *self(const clap_plugin_t *p) { return p->plugin_data; }
/* The host contract is checked with a crash, which the tests would notice. */
static void need(bool ok) { if (!ok) abort(); }
static void on_audio(const clap_plugin_t *p, bool audio) {
    const clap_host_thread_check_t *t = self(p)->host->get_extension(self(p)->host, "clap.thread-check");
    need(t && t->is_audio_thread(self(p)->host) == audio && t->is_main_thread(self(p)->host) != audio);
}

static uint32_t port_count(const clap_plugin_t *p, bool input) { (void)p; return input ? INPUTS : 1; }
static bool port_get(const clap_plugin_t *p, uint32_t i, bool input, clap_audio_port_info_t *o) {
    if (i >= port_count(p, input)) return false;
    memset(o, 0, sizeof *o);
    o->id = i;
    o->channel_count = i || self(p)->mono ? 1 : 2;
#ifdef SYNTH
    if (input) o->channel_count = 1;
#endif
    o->flags = !i;
    o->in_place_pair = UINT32_MAX;
    return true;
}
static const clap_plugin_audio_ports_t ports = {port_count, port_get};

#ifdef SYNTH
static uint32_t note_count(const clap_plugin_t *p, bool input) { (void)p; return input ? 2 : 0; }
static bool note_get(const clap_plugin_t *p, uint32_t i, bool input, clap_note_port_info_t *o) {
    if (i >= note_count(p, input)) return false;
    memset(o, 0, sizeof *o);
    o->id = i;
    /* The first port speaks only MIDI 2, so the host has to choose the second. */
    o->supported_dialects = !i ? 8 : SYNTH ? 2 : 3;
    o->preferred_dialect = !i ? 8 : 2;
    return true;
}
static const clap_plugin_note_ports_t note_ports = {note_count, note_get};
static void rest(struct gain *g, int i) { g->feel[i].volume = 1; g->feel[i].pan = g->feel[i].brightness = .5; g->feel[i].tuning = g->feel[i].pressure = 0; }
/* Channels of a zone. Their state is kept behind the keys' own, by channel. */
static bool zone(struct gain *g, const uint8_t *m) {
    int c = m[0] & 15;
    if (m[0] >> 4 == 0xB && (m[1] == 100 || m[1] == 101)) { g->rpn[c][m[1] - 100] = m[2]; return true; }
    if (m[0] >> 4 == 0xB && m[1] == 6) {
        if (!g->rpn[c][1] && g->rpn[c][0] == 6) { need(!c && m[2] == 15); g->zone = true; for (int i = 0; i < 16; i++) rest(g, i); }
        else need(!g->rpn[c][1] && !g->rpn[c][0] && m[2] == (c ? 48 : 2));
        return true;
    }
    if (m[0] >> 4 == 0xB && m[1] == 38) return true;
    if (!g->zone) return false;
    if (m[0] >> 4 == 0xE) { g->feel[c].tuning = ((m[2] << 7 | m[1]) - 8192) / 8192. * 48; return true; }
    if (m[0] >> 4 == 0xD) { g->feel[c].pressure = m[1] / 127.; return true; }
    if (m[0] >> 4 == 0xB) { need(m[1] == 74); g->feel[c].brightness = m[2] == 64 ? .5 : m[2] / 127.; return true; }
    /* A key from before the zone comes up on the first channel. */
    need(c || m[0] >> 4 == 8);
    if (m[0] >> 4 == 9) g->channel[m[1]] = c;
    return false;
}
static void play(struct gain *g, const clap_event_header_t *h) {
    int key;
    double velocity;
    need(h->space_id == 0);
    if (h->type == 5) return;
    if (h->type == 4) {
        const struct { clap_event_header_t header; int32_t what, note_id; int16_t port, channel, key; double value; } *e = (const void *)h;
        need(!SYNTH && h->size == sizeof *e && e->note_id == -1 && e->port == 1 && e->channel == 0);
        need(e->key >= 0 && e->key < 128 && g->held[e->key] > 0);
        if (e->what == 0) { need(e->value > 0 && e->value <= 4); g->feel[e->key].volume = e->value; }
        if (e->what == 1) { need(e->value >= 0 && e->value <= 1); g->feel[e->key].pan = e->value; }
        if (e->what == 2) { need(e->value >= -120 && e->value <= 120); g->feel[e->key].tuning = e->value; }
        if (e->what == 5) { need(e->value >= 0 && e->value <= 1); g->feel[e->key].brightness = e->value; }
        if (e->what == 6) { need(e->value >= 0 && e->value <= 1); g->feel[e->key].pressure = e->value; }
        return;
    }
    if (SYNTH) {
        const clap_event_midi_t *e = (const void *)h;
        need(h->type == 10 && h->size == sizeof *e && e->port_index == 1);
        if (zone(g, e->data)) return;
        need(g->zone || e->data[0] == 0x90 || (e->data[0] == 0x80 && !e->data[2]));
        need((e->data[0] >> 4 == 9 && e->data[2]) || (e->data[0] >> 4 == 8 && !e->data[2]));
        key = e->data[1];
        velocity = e->data[2] / 127.;
    } else {
        const clap_event_note_t *e = (const void *)h;
        need(h->type <= 1 && h->size == sizeof *e && e->port_index == 1 && e->channel == 0 && e->note_id == -1);
        need((h->type == 0) == (e->velocity > 0));
        key = e->key;
        velocity = e->velocity;
    }
    need(key >= 0 && key < 128);
    g->held[key] = velocity;
    if (!SYNTH && velocity) rest(g, key);
}
#endif

static uint32_t param_count(const clap_plugin_t *p) { (void)p; return 1; }
static bool param_info(const clap_plugin_t *p, uint32_t i, clap_param_info_t *o) {
    (void)p;
    if (i) return false;
    memset(o, 0, sizeof *o);
    o->id = 7;
    o->flags = 1 << 5;
    strcpy(o->name, "Gain");
    o->max_value = 4;
    o->default_value = 1;
    return true;
}
static bool param_value(const clap_plugin_t *p, uint32_t id, double *v) { *v = self(p)->gain; return id == 7; }
static bool to_text(const clap_plugin_t *p, uint32_t id, double v, char *o, uint32_t n) { (void)p; (void)id; snprintf(o, n, "%g", v); return true; }
static bool from_text(const clap_plugin_t *p, uint32_t id, const char *s, double *v) { (void)p; (void)id; *v = atof(s); return true; }
static void flush(const clap_plugin_t *p, const clap_input_events_t *in, const clap_output_events_t *out) {
    (void)out;
    for (uint32_t i = 0; i < in->size(in); i++) {
        const clap_event_param_value_t *e = (const void *)in->get(in, i);
        if (e->header.type == 5 && e->param_id == 7) self(p)->gain = e->value;
    }
}
static const clap_plugin_params_t params = {param_count, param_info, param_value, to_text, from_text, flush};

static bool save(const clap_plugin_t *p, const clap_ostream_t *s) {
    on_audio(p, false);
    return s->write(s, &self(p)->gain, 8) == 8;
}
static bool load(const clap_plugin_t *p, const clap_istream_t *s) {
    on_audio(p, false);
    char extra;
    return s->read(s, &self(p)->gain, 8) == 8 && s->read(s, &extra, 1) == 0;
}
static const clap_plugin_state_t state = {save, load};
static uint32_t latency_get(const clap_plugin_t *p) { (void)p; return 17; }
static const clap_plugin_latency_t latency = {latency_get};

static bool init(const clap_plugin_t *p) {
    on_audio(p, false);
    self(p)->host->request_callback(self(p)->host);
    const clap_host_note_ports_t *n = self(p)->host->get_extension(self(p)->host, "clap.note-ports");
    need(n && n->supported_dialects(self(p)->host) == 3);
    return true;
}
static void destroy(const clap_plugin_t *p) { need(!self(p)->active); free(self(p)); }
static bool activate(const clap_plugin_t *p, double rate, uint32_t lo, uint32_t hi) {
    need(!self(p)->active && lo == 1);
    return self(p)->active = rate == 48000 && hi == 256;
}
static void deactivate(const clap_plugin_t *p) { need(self(p)->active && !self(p)->running); self(p)->active = false; }
static bool start(const clap_plugin_t *p) { on_audio(p, true); return self(p)->running = self(p)->active; }
static void stop(const clap_plugin_t *p) { on_audio(p, true); self(p)->running = false; }
static void reset(const clap_plugin_t *p) { on_audio(p, true); need(self(p)->active); memset(self(p)->ring, 0, sizeof self(p)->ring); memset(self(p)->held, 0, sizeof self(p)->held); }
static int32_t process(const clap_plugin_t *p, const clap_process_t *d) {
    struct gain *g = self(p);
    on_audio(p, true);
    need(g->running && g->called && d->audio_inputs_count == INPUTS && d->audio_outputs_count == 1);
    need(d->transport && d->transport->tempo > 0 && d->transport->tsig_num == 4);
    puts("console output must not reach the protocol");
#ifdef EDITOR
    /* Like many plugins, takes edits over only while processing. */
    if (g->edited) g->gain = g->edited;
#endif
    /* The gain on every frame. Events must be in time order. */
    double gains[256];
    uint32_t event = 0, events = d->in_events->size(d->in_events), before = 0;
    need(d->frames_count <= 256);
    for (uint32_t i = 0; i < d->frames_count; i++) {
        for (; event < events; event++) {
            const clap_event_param_value_t *e = (const void *)d->in_events->get(d->in_events, event);
            need(e && e->header.time >= before && e->header.time < d->frames_count);
            if (e->header.time > i) break;
            before = e->header.time;
            if (e->header.type != 5) continue;
            need(e->header.size == sizeof *e && e->note_id == -1 && e->value >= 0 && e->value <= 4);
            if (e->param_id == 7) g->gain = e->value;
        }
        gains[i] = g->gain;
#ifdef CRASH
        if (g->gain > 3) abort();
#endif
#ifdef HANG
        if (g->gain > 3) for (volatile int k = 0;; k++) {}
#endif
    }
    need(event == events);
#ifdef SYNTH
    uint32_t next = 0, count = d->in_events->size(d->in_events), last = 0;
    for (uint32_t i = 0; i < d->frames_count; i++) {
        for (; next < count; next++) {
            const clap_event_header_t *h = d->in_events->get(d->in_events, next);
            need(h->time >= last && h->time < d->frames_count);
            if (h->time > i) break;
            last = h->time;
            play(g, h);
        }
        double left = 0, right = 0;
        for (int k = 0; k < 128; k++) {
            if (!g->held[k]) continue;
            int f = SYNTH ? g->channel[k] : k;
            if (SYNTH && !g->zone) { left += g->held[k]; right += g->held[k] * k / 128; continue; }
            double level = g->held[k] * g->feel[f].volume * (1 + g->feel[f].pressure), pan = 2 * g->feel[f].pan - 1, bright = 2 * g->feel[f].brightness - 1;
            left += level * (pan > 0 ? 1 - pan : 1) + (bright > 0 ? bright : 0);
            right += level * (k + g->feel[f].tuning) / 128 * (pan < 0 ? 1 + pan : 1) + (bright > 0 ? bright : 0);
        }
        d->audio_outputs[0].data32[0][i] = (float)(left * gains[i]);
        if (!g->mono) d->audio_outputs[0].data32[1][i] = (float)(right * gains[i]);
    }
    need(next == count && !d->in_events->get(d->in_events, count));
    if (SYNTH) for (uint32_t i = 0; i < d->frames_count; i++) need(d->audio_inputs[0].data32[0][i] == 0);
#else
    for (uint32_t c = 0; c < 2; c++)
        for (uint32_t i = 0; i < d->frames_count; i++) {
            float sample = d->audio_inputs[0].data32[c][i] * (float)gains[i] + d->audio_inputs[1].data32[0][i];
#ifdef ACTUAL_DELAY
            unsigned at = g->pos[c]++ % 17;
            d->audio_outputs[0].data32[c][i] = g->ring[c][at];
            g->ring[c][at] = sample;
#else
            d->audio_outputs[0].data32[c][i] = sample;
#endif
        }
#endif
    return 1;
}
#ifdef EDITOR
static const void *service(const clap_plugin_t *p, const char *id) { return self(p)->host->get_extension(self(p)->host, id); }
#define GAIN(e) ((struct gain *)((char *)(e) - offsetof(struct gain, editor)))
static int editor_resize(struct editor *e, unsigned width, unsigned height) {
    const clap_plugin_t *p = &GAIN(e)->plugin;
    const clap_host_gui_t *g = service(p, "clap.gui");
    return g->request_resize(self(p)->host, width, height);
}
static void editor_gain(struct editor *e) { GAIN(e)->edited = 2; }
static bool gui_supported(const clap_plugin_t *p, const char *api, bool floating) { on_audio(p, false); return !strcmp(api, "x11") && !floating; }
static bool gui_preferred(const clap_plugin_t *p, const char **api, bool *floating) { (void)p; *api = "x11"; *floating = false; return true; }
static bool gui_create(const clap_plugin_t *p, const char *api, bool floating) {
    need(!self(p)->created && gui_supported(p, api, floating));
    editor_prepare(&self(p)->editor);
    return self(p)->created = true;
}
static void gui_destroy(const clap_plugin_t *p) {
    struct gain *g = self(p);
    on_audio(p, false);
    need(g->created && g->active);
    if (g->editor.display) {
        const clap_host_timer_support_t *t = service(p, "clap.timer-support");
        const clap_host_posix_fd_support_t *f = service(p, "clap.posix-fd-support");
        need(t->unregister_timer(g->host, g->timer) && !t->unregister_timer(g->host, g->timer));
        need(f->unregister_fd(g->host, g->editor.pipe[0]) && !f->unregister_fd(g->host, g->editor.pipe[0]));
    }
    editor_destroy(&g->editor);
    g->created = false;
}
static bool gui_scale(const clap_plugin_t *p, double s) { (void)p; (void)s; return false; }
static bool gui_size(const clap_plugin_t *p, uint32_t *w, uint32_t *h) { need(self(p)->created); *w = self(p)->editor.width; *h = self(p)->editor.height; return true; }
static bool gui_can_resize(const clap_plugin_t *p) { (void)p; return EDITOR != 7; }
static bool gui_hints(const clap_plugin_t *p, clap_gui_resize_hints_t *h) { (void)p; (void)h; return false; }
static bool gui_adjust(const clap_plugin_t *p, uint32_t *w, uint32_t *h) { (void)w; (void)h; return gui_can_resize(p); }
static bool gui_set_size(const clap_plugin_t *p, uint32_t w, uint32_t h) { need(gui_can_resize(p)); editor_on_size(&self(p)->editor, w, h); return true; }
static bool gui_parent(const clap_plugin_t *p, const clap_window_t *w) {
    struct gain *g = self(p);
    need(g->created && !strcmp(w->api, "x11"));
    if (!editor_attach(&g->editor, w->x11)) return false;
    const clap_host_timer_support_t *t = service(p, "clap.timer-support");
    const clap_host_posix_fd_support_t *f = service(p, "clap.posix-fd-support");
    need(t && f && t->register_timer(g->host, 10, &g->timer) && t->register_timer(g->host, 1, &g->idle) && g->idle != g->timer);
    /* Waiting to write to it would wake the plugin up at once. */
    need(!f->register_fd(g->host, -1, 1) && f->register_fd(g->host, g->editor.pipe[0], 0) && f->modify_fd(g->host, g->editor.pipe[0], 1));
    return true;
}
static bool gui_transient(const clap_plugin_t *p, const clap_window_t *w) { (void)p; (void)w; return false; }
static void gui_title(const clap_plugin_t *p, const char *t) { (void)p; (void)t; }
static bool gui_show(const clap_plugin_t *p) { need(self(p)->editor.display != NULL); return true; }
static bool gui_hide(const clap_plugin_t *p) { (void)p; return true; }
static const clap_plugin_gui_t gui = {gui_supported, gui_preferred, gui_create, gui_destroy, gui_scale, gui_size, gui_can_resize, gui_hints,
    gui_adjust, gui_set_size, gui_parent, gui_transient, gui_title, gui_show, gui_hide};
static void on_timer(const clap_plugin_t *p, uint32_t id) {
    struct gain *g = self(p);
    on_audio(p, false);
    if (id == g->timer) { editor_tick(&g->editor); return; }
    /* Fires once: a removed timer stays silent. */
    need(id == g->idle);
    g->idle = UINT32_MAX;
    need(((const clap_host_timer_support_t *)service(p, "clap.timer-support"))->unregister_timer(g->host, id));
}
static const clap_plugin_timer_support_t timer_support = {on_timer};
static void on_fd(const clap_plugin_t *p, int fd, uint32_t flags) { on_audio(p, false); need(flags == 1); editor_ready(&self(p)->editor, fd); }
static const clap_plugin_posix_fd_support_t fd_support = {on_fd};
#endif
static const void *extension(const clap_plugin_t *p, const char *id) {
    (void)p;
    if (!strcmp(id, "clap.audio-ports")) return &ports;
#ifdef SYNTH
    if (!strcmp(id, "clap.note-ports")) return &note_ports;
#endif
    if (!strcmp(id, "clap.params")) return &params;
    if (!strcmp(id, "clap.state")) return &state;
    if (!strcmp(id, "clap.latency")) return &latency;
#ifdef EDITOR
    if (!strcmp(id, "clap.gui")) return &gui;
    if (!strcmp(id, "clap.timer-support")) return &timer_support;
    if (!strcmp(id, "clap.posix-fd-support")) return &fd_support;
#endif
    return NULL;
}
static void on_main_thread(const clap_plugin_t *p) { on_audio(p, false); self(p)->called = true; }

static uint32_t count(const clap_plugin_factory_t *f) { (void)f; return 2; }
static const clap_plugin_descriptor_t *descriptor(const clap_plugin_factory_t *f, uint32_t i) { (void)f; return i < 2 ? &classes[i] : NULL; }
static const clap_plugin_t *create(const clap_plugin_factory_t *f, const clap_host_t *host, const char *id) {
    (void)f;
    for (int i = 0; i < 2; i++)
        if (!strcmp(id, classes[i].id)) {
            struct gain *g = calloc(1, sizeof *g);
            g->plugin = (clap_plugin_t){&classes[i], g, init, destroy, activate, deactivate, start, stop, reset, process, extension, on_main_thread};
            g->host = host;
            g->gain = 1;
            g->mono = !i;
            return &g->plugin;
        }
    return NULL;
}
static const clap_plugin_factory_t factory = {count, descriptor, create};
static bool entry_init(const char *path) { return path && *path; }
static void entry_deinit(void) {}
static const void *get_factory(const char *id) { return strcmp(id, "clap.plugin-factory") ? NULL : &factory; }
CLAP_EXPORT const clap_plugin_entry_t clap_entry = {{1, 2, 0}, entry_init, entry_deinit, get_factory};
