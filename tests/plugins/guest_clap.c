/* SPDX-License-Identifier: GPL-3.0-or-later
 * Synthetic plugins for the rest of what a CLAP host may offer. Each class
 * does one thing that a test can read from its sound, its settings or what it
 * asks of the host. The host contract is checked with a crash. */
#include "clap_abi.h"
#include "guest_abi.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

enum kind { MEMORY, KIT, KNOBS, CREW, SHAPES, RINGS, PURPOSE, CLOCK, WISHES, COUNT, KINDS };
static const char *const effect[] = {"audio-effect", NULL};
static const char *const instrument[] = {"instrument", NULL};
#define CLASS(id, name, features) {{1, 2, 0}, "org.trackcraft.guest." id, name, "TrackCraft", "", "", "", "1", "", features}
static const clap_plugin_descriptor_t classes[KINDS] = {
    CLASS("memory", "Memory", effect),
    CLASS("kit", "Kit", instrument),
    CLASS("knobs", "Knobs", effect),
    CLASS("crew", "Crew", effect),
    CLASS("shapes", "Shapes", effect),
    CLASS("rings", "Rings", effect),
    CLASS("purpose", "Purpose", effect),
    CLASS("clock", "Clock", effect),
    CLASS("wishes", "Wishes", effect),
    CLASS("count", "Count", effect),
};
struct param { const char *name; double max, normal; uint32_t flags; };
#define STEPPED 1u
#define MOST 9
static const struct param params_of[KINDS][MOST] = {
    [MEMORY] = {{"Write", 4, 0, 0}, {"Crash", 1, 0, STEPPED}},
    [KIT] = {{"Send", 70000, 0, STEPPED}, {"Voices", 64, 8, STEPPED}, {"Rename", 1, 0, STEPPED}},
    [KNOBS] = {{"One", 1, 0, 0}, {"Two", 1, 0, 0}, {"Three", 1, 0, 0}, {"Four", 1, 0, 0}, {"Five", 1, 0, 0}, {"Six", 1, 0, 0}, {"Seven", 1, 0, 0}, {"Eight", 1, 0, 0}, {"Nine", 1, 0, 0}},
    [CREW] = {{"Tasks", 64, 8, STEPPED}},
    [SHAPES] = {{"Swap", 1, 0, STEPPED}},
    [RINGS] = {{"Length", 96000, 4800, STEPPED}},
    [PURPOSE] = {{"Level", 4, 1, 0}},
    [CLOCK] = {{"Ticks", 1000000, 0, STEPPED}, {"Reads", 1000000, 0, STEPPED}},
    [WISHES] = {{"Ask", 8, 0, STEPPED}, {"Level", 4, 1, 0}},
    [COUNT] = {{"Step", 1, 0, 0}},
};
struct guest {
    clap_plugin_t plugin;
    const clap_host_t *host;
    enum kind kind;
    double values[MOST];
    /* What no parameter tells. */
    double hidden;
    bool active, running;
    /* The main ports have two channels or one, and whether those beside them
     * are switched on. */
    bool narrow, side, more;
    /* A message to send, of so many bytes. */
    uint32_t send;
    uint8_t *echo;
    /* What rings on, as frames that are left of the last sound. */
    uint32_t left;
    float level;
    /* The block that the crew works on. */
    const clap_process_t *block;
    _Atomic uint32_t done;
    uint32_t timer;
    int pipe[2];
    uint32_t ask;
    bool bold, changed;
};
static struct guest *self(const clap_plugin_t *p) { return p->plugin_data; }
static void need(bool ok) { if (!ok) abort(); }
static const void *of_host(struct guest *s, const char *id) { return s->host->get_extension(s->host, id); }
static void on_audio(struct guest *s, bool audio) {
    const clap_host_thread_check_t *t = of_host(s, "clap.thread-check");
    need(t && t->is_audio_thread(s->host) == audio && t->is_main_thread(s->host) != audio);
}

static void say(struct guest *s, const char *words) {
    const clap_host_log_t *h = of_host(s, "clap.log");
    need(h != NULL);
    h->log(s->host, 1, words);
}

/* ---- Ports ---- */
static uint32_t port_count(const clap_plugin_t *p, bool input) { return self(p)->kind == SHAPES ? 2 : self(p)->kind == KIT && input ? 0 : 1; }
static uint32_t channels(struct guest *s, uint32_t port) { return s->narrow && !port ? 1 : 2; }
static bool port_get(const clap_plugin_t *p, uint32_t i, bool input, clap_audio_port_info_t *o) {
    if (i >= port_count(p, input)) return false;
    memset(o, 0, sizeof *o);
    o->id = i;
    o->flags = !i;
    o->in_place_pair = UINT32_MAX;
    o->channel_count = channels(self(p), i);
    o->port_type = o->channel_count == 1 ? "mono" : "stereo";
    strcpy(o->name, !i ? "Main" : input ? "Key" : "Low");
    return true;
}
static const clap_plugin_audio_ports_t ports = {port_count, port_get};
static uint32_t config_count(const clap_plugin_t *p) { (void)p; return 2; }
static bool config_get(const clap_plugin_t *p, uint32_t i, clap_audio_ports_config_t *o) {
    on_audio(self(p), false);
    if (i > 1) return false;
    memset(o, 0, sizeof *o);
    o->id = 70 + i;
    strcpy(o->name, i ? "One channel" : "Two channels");
    o->input_port_count = o->output_port_count = 2;
    o->has_main_input = o->has_main_output = true;
    o->main_input_channel_count = o->main_output_channel_count = i ? 1 : 2;
    o->main_input_port_type = o->main_output_port_type = i ? "mono" : "stereo";
    return true;
}
static bool config_select(const clap_plugin_t *p, uint32_t id) {
    on_audio(self(p), false);
    need(!self(p)->active);
    if (id != 70 && id != 71) return false;
    self(p)->narrow = id == 71;
    return true;
}
static const clap_plugin_audio_ports_config_t configs = {config_count, config_get, config_select};
static uint32_t config_now(const clap_plugin_t *p) { return self(p)->narrow ? 71 : 70; }
static bool config_info(const clap_plugin_t *p, uint32_t id, uint32_t i, bool input, clap_audio_port_info_t *o) {
    if ((id != 70 && id != 71) || !port_get(p, i, input, o)) return false;
    if (!i) o->channel_count = id == 71 ? 1 : 2;
    return true;
}
static const clap_plugin_audio_ports_config_info_t config_infos = {config_now, config_info};
static bool while_running(const clap_plugin_t *p) { (void)p; return false; }
static bool set_active(const clap_plugin_t *p, bool input, uint32_t i, bool on, uint32_t bits) {
    struct guest *s = self(p);
    on_audio(s, false);
    need(!s->active && i < 2 && (bits == 0 || bits == 32));
    if (i) *(input ? &s->side : &s->more) = on;
    return true;
}
static const clap_plugin_audio_ports_activation_t activation = {while_running, set_active};
/* The other way to choose: the program names the channels itself. */
static bool can_apply(const clap_plugin_t *p, const clap_audio_port_configuration_request_t *all, uint32_t n) {
    need(!self(p)->active && n > 0);
    uint32_t want = all[0].channel_count;
    for (uint32_t i = 0; i < n; i++) {
        need(all[i].port_index == 0 && all[i].port_type != NULL);
        need(!strcmp(all[i].port_type, all[i].channel_count == 1 ? "mono" : "stereo"));
        if (all[i].channel_count != want) return false;
    }
    return want == 1 || want == 2;
}
static bool apply(const clap_plugin_t *p, const clap_audio_port_configuration_request_t *all, uint32_t n) {
    if (!can_apply(p, all, n)) return false;
    self(p)->narrow = all[0].channel_count == 1;
    return true;
}
static const clap_plugin_configurable_audio_ports_t configurable = {can_apply, apply};

/* ---- Notes ---- */
static uint32_t note_count(const clap_plugin_t *p, bool input) { (void)p; (void)input; return 1; }
static bool note_get(const clap_plugin_t *p, uint32_t i, bool input, clap_note_port_info_t *o) {
    (void)p; (void)input;
    if (i) return false;
    memset(o, 0, sizeof *o);
    const clap_host_note_ports_t *h = of_host(self(p), "clap.note-ports");
    need(h && (h->supported_dialects(self(p)->host) & 7) == 7);
    o->supported_dialects = 1 | 2 | 4;
    o->preferred_dialect = 1;
    strcpy(o->name, "Notes");
    return true;
}
static const clap_plugin_note_ports_t note_ports = {note_count, note_get};
static uint32_t name_count(const clap_plugin_t *p) { (void)p; return 4; }
static bool name_get(const clap_plugin_t *p, uint32_t i, clap_note_name_t *o) {
    on_audio(self(p), false);
    memset(o, 0, sizeof *o);
    o->port = -1;
    o->channel = -1;
    switch (i) {
        case 0: o->key = -1; o->channel = 3; strcpy(o->name, "Anything"); break;
        case 1: o->key = 36; strcpy(o->name, self(p)->bold ? "Big drum" : "Drum"); break;
        case 2: o->key = 38; o->port = 0; o->channel = 0; strcpy(o->name, "Snare"); break;
        /* Belongs to a port that is not there. */
        case 3: o->key = 40; o->port = 7; strcpy(o->name, "Nobody"); break;
        default: return false;
    }
    return true;
}
static const clap_plugin_note_name_t note_names = {name_count, name_get};
static bool voices(const clap_plugin_t *p, clap_voice_info_t *o) {
    on_audio(self(p), false);
    *o = (clap_voice_info_t){(uint32_t)self(p)->values[1], 64, 1};
    return true;
}
static const clap_plugin_voice_info_t voice_info = {voices};

/* ---- Around its settings ---- */
static uint32_t page_count(const clap_plugin_t *p) { (void)p; return 2; }
static bool page_get(const clap_plugin_t *p, uint32_t i, clap_remote_controls_page_t *o) {
    on_audio(self(p), false);
    if (i > 1) return false;
    memset(o, 0, sizeof *o);
    o->page_id = 500 + i;
    strcpy(o->section_name, "Sound");
    strcpy(o->page_name, i ? "Rest" : "Main");
    for (uint32_t n = 0; n < 8; n++) o->param_ids[n] = i ? UINT32_MAX : 1008 - n;
    if (i) o->param_ids[2] = 1000;
    o->is_for_preset = i;
    return true;
}
static const clap_plugin_remote_controls_t remotes = {page_count, page_get};
static void color_text(char *o, const clap_color_t *c) { if (c) sprintf(o, "%u %u %u %u", c->alpha, c->red, c->green, c->blue); else strcpy(o, "none"); }
static void mapping(const clap_plugin_t *p, uint32_t id, bool on, const clap_color_t *c, const char *label, const char *words) {
    char text[512], color[64];
    on_audio(self(p), false);
    color_text(color, c);
    snprintf(text, sizeof text, "mapping %u %d %s %s %s", id, on, color, label ? label : "-", words ? words : "-");
    say(self(p), text);
}
static void automation(const clap_plugin_t *p, uint32_t id, uint32_t how, const clap_color_t *c) {
    char text[512], color[64];
    on_audio(self(p), false);
    color_text(color, c);
    snprintf(text, sizeof text, "automation %u %u %s", id, how, color);
    say(self(p), text);
}
static const clap_plugin_param_indication_t indication = {mapping, automation};
static void track_changed(const clap_plugin_t *p) {
    char text[512], color[64];
    clap_track_info_t t;
    memset(&t, 0, sizeof t);
    on_audio(self(p), false);
    const clap_host_track_info_t *h = of_host(self(p), "clap.track-info/1");
    need(h && h->get(self(p)->host, &t));
    color_text(color, t.flags & 2 ? &t.color : NULL);
    snprintf(text, sizeof text, "track %s, %s, %llu, %d %s", t.name, color, (unsigned long long)t.flags, t.audio_channel_count, t.audio_port_type);
    say(self(p), text);
}
static const clap_plugin_track_info_t track_info = {track_changed};
static bool fill(const clap_plugin_t *p, const clap_context_menu_target_t *t, const clap_context_menu_builder_t *b) {
    on_audio(self(p), false);
    for (uint32_t k = 0; k < 6; k++) need(b->supports(b, k));
    if (t->kind == 0) {
        clap_context_menu_entry_t about = {"About", true, 9};
        return b->add_item(b, 0, &about);
    }
    if (t->kind != 1 || t->id < 1000 || t->id > 1008) return false;
    clap_context_menu_item_title_t title = {"Knob", true};
    clap_context_menu_entry_t top = {"To the top", true, 1}, off = {"Not now", false, 2};
    clap_context_menu_check_entry_t tick = {"Fine steps", true, self(p)->bold, 3};
    clap_context_menu_submenu_t deeper = {"More", true};
    return b->add_item(b, 5, &title) && b->add_item(b, 0, &top) && b->add_item(b, 0, &off) && b->add_item(b, 2, NULL)
        && b->add_item(b, 3, &deeper) && b->add_item(b, 1, &tick) && b->add_item(b, 4, NULL);
}
static bool chosen(const clap_plugin_t *p, const clap_context_menu_target_t *t, uint32_t action) {
    struct guest *s = self(p);
    char text[64];
    on_audio(s, false);
    snprintf(text, sizeof text, "chosen %u %u %u", t->kind, t->id, action);
    say(s, text);
    if (action == 1 && t->kind == 1) {
        const clap_host_params_t *h = of_host(s, "clap.params");
        s->values[t->id - 1000] = 1;
        h->rescan(s->host, 1);
    }
    if (action == 3) s->bold = !s->bold;
    return action != 2;
}
static const clap_plugin_context_menu_t menus = {fill, chosen};

/* ---- Time and work ---- */
static uint32_t tail_get(const clap_plugin_t *p) { return (uint32_t)self(p)->values[0]; }
static const clap_plugin_tail_t tail = {tail_get};
static void exec(const clap_plugin_t *p, uint32_t i) {
    struct guest *s = self(p);
    on_audio(s, true);
    uint32_t all = (uint32_t)s->values[0], n = s->block->frames_count;
    need(i < all);
    /* Each task has its own frames, so they add up to a whole block. */
    for (uint32_t at = i; at < n; at += all)
        for (int c = 0; c < 2; c++) s->block->audio_outputs[0].data32[c][at] = s->block->audio_inputs[0].data32[c][at] * .5f;
    s->done++;
}
static const clap_plugin_thread_pool_t thread_pool = {exec};
static void on_timer(const clap_plugin_t *p, uint32_t id) {
    struct guest *s = self(p);
    on_audio(s, false);
    need(id == s->timer);
    s->values[0]++;
    /* The other end wakes the main thread again. */
    need(write(s->pipe[1], "x", 1) == 1);
}
static const clap_plugin_timer_support_t timers = {on_timer};
static void on_fd(const clap_plugin_t *p, int fd, uint32_t flags) {
    struct guest *s = self(p);
    char c;
    on_audio(s, false);
    need(fd == s->pipe[0] && flags == 1 && read(fd, &c, 1) == 1);
    s->values[1]++;
}
static const clap_plugin_posix_fd_support_t fds = {on_fd};

/* ---- Parameters ---- */
static uint32_t param_count(const clap_plugin_t *p) { uint32_t n = 0; while (n < MOST && params_of[self(p)->kind][n].name) n++; return n; }
static bool param_info(const clap_plugin_t *p, uint32_t i, clap_param_info_t *o) {
    on_audio(self(p), false);
    if (i >= param_count(p)) return false;
    const struct param *q = &params_of[self(p)->kind][i];
    memset(o, 0, sizeof *o);
    o->id = 1000 + i;
    strcpy(o->name, q->name);
    o->flags = 1u << 5 | q->flags;
    o->max_value = q->max;
    o->default_value = q->normal;
    return true;
}
static bool param_value(const clap_plugin_t *p, uint32_t id, double *v) {
    on_audio(self(p), false);
    if (id < 1000 || id - 1000 >= param_count(p)) return false;
    *v = self(p)->values[id - 1000];
    return true;
}
static bool to_text(const clap_plugin_t *p, uint32_t id, double v, char *o, uint32_t n) {
    (void)id;
    on_audio(self(p), false);
    snprintf(o, n, self(p)->bold ? "<%.2f>" : "%.2f", v);
    return true;
}
static bool from_text(const clap_plugin_t *p, uint32_t id, const char *s, double *v) {
    (void)p; (void)id;
    char *end;
    *v = strtod(s, &end);
    return end != s;
}
static void put(struct guest *s, const clap_event_param_value_t *e) {
    need(e->header.size == sizeof *e && e->param_id >= 1000 && e->param_id - 1000 < param_count(&s->plugin) && isfinite(e->value));
    uint32_t i = e->param_id - 1000;
    s->values[i] = e->value;
    /* The knob springs back, and what it did shows in the state alone. */
    if (s->kind == MEMORY && i == 0 && e->value > 0) { s->hidden = e->value; s->values[0] = 0; s->host->request_callback(s->host); }
    if (s->kind == KIT && i == 0) s->send = (uint32_t)e->value;
    if (s->kind == KIT && i > 0) { s->bold = s->values[2] > .5; s->host->request_callback(s->host); }
    if (s->kind == RINGS) s->changed = true;
    if (s->kind == WISHES && i == 0 && e->value > 0) { s->ask = (uint32_t)e->value; s->values[0] = 0; s->host->request_callback(s->host); }
}
static void flush(const clap_plugin_t *p, const clap_input_events_t *in, const clap_output_events_t *out) {
    (void)out;
    for (uint32_t i = 0; i < in->size(in); i++) {
        const clap_event_header_t *h = in->get(in, i);
        if (h->type == 5) put(self(p), (const void *)h);
    }
}
static const clap_plugin_params_t params = {param_count, param_info, param_value, to_text, from_text, flush};

/* ---- State ---- */
static bool save(const clap_plugin_t *p, const clap_ostream_t *s) {
    on_audio(self(p), false);
    double all[MOST + 1];
    memcpy(all, self(p)->values, sizeof self(p)->values);
    all[MOST] = self(p)->hidden;
    return s->write(s, all, sizeof all) == sizeof all;
}
static bool load(const clap_plugin_t *p, const clap_istream_t *s) {
    on_audio(self(p), false);
    double all[MOST + 1];
    if (s->read(s, all, sizeof all) != sizeof all) return false;
    memcpy(self(p)->values, all, sizeof self(p)->values);
    self(p)->hidden = all[MOST];
    return true;
}
static const clap_plugin_state_t state = {save, load};
/* A state says ahead of all else what it was made for. */
static bool save_for(const clap_plugin_t *p, const clap_ostream_t *s, uint32_t what) {
    double head = what;
    need(what >= 1 && what <= 3);
    return s->write(s, &head, sizeof head) == sizeof head && save(p, s);
}
static bool load_for(const clap_plugin_t *p, const clap_istream_t *s, uint32_t what) {
    double head;
    char text[64];
    if (s->read(s, &head, sizeof head) != sizeof head || !load(p, s)) return false;
    snprintf(text, sizeof text, "made for %d, loaded for %u", (int)head, what);
    say(self(p), text);
    return true;
}
static const clap_plugin_state_context_t state_for = {save_for, load_for};

/* ---- Life ---- */
static bool init(const clap_plugin_t *p) {
    struct guest *s = self(p);
    on_audio(s, false);
    for (int i = 0; i < MOST; i++) s->values[i] = params_of[s->kind][i].normal;
    s->hidden = 1;
    s->side = s->more = true;
    if (s->kind == KIT) s->echo = malloc(1 << 17);
    if (s->kind == CLOCK) {
        const clap_host_timer_support_t *t = of_host(s, "clap.timer-support");
        const clap_host_posix_fd_support_t *f = of_host(s, "clap.posix-fd-support");
        need(t && f && pipe(s->pipe) == 0);
        need(t->register_timer(s->host, 20, &s->timer) && f->register_fd(s->host, s->pipe[0], 1));
    }
    return true;
}
static void destroy(const clap_plugin_t *p) {
    struct guest *s = self(p);
    need(!s->active);
    if (s->kind == CLOCK) {
        const clap_host_timer_support_t *t = of_host(s, "clap.timer-support");
        const clap_host_posix_fd_support_t *f = of_host(s, "clap.posix-fd-support");
        need(t->unregister_timer(s->host, s->timer) && f->unregister_fd(s->host, s->pipe[0]));
        close(s->pipe[0]);
        close(s->pipe[1]);
    }
    free(s->echo);
    free(s);
}
static bool activate(const clap_plugin_t *p, double rate, uint32_t lo, uint32_t hi) {
    on_audio(self(p), false);
    need(!self(p)->active && lo == 1 && hi == 256);
    return self(p)->active = runs_at(rate);
}
static void deactivate(const clap_plugin_t *p) { need(self(p)->active && !self(p)->running); self(p)->active = false; }
static bool start(const clap_plugin_t *p) { on_audio(self(p), true); return self(p)->running = self(p)->active; }
static void stop(const clap_plugin_t *p) { on_audio(self(p), true); self(p)->running = false; }
static void reset(const clap_plugin_t *p) { on_audio(self(p), true); }
static void hear(struct guest *s, const clap_process_t *d, const clap_event_header_t *h) {
    if (h->type == 5) put(s, (const void *)h);
    if (h->type != 11 || s->kind != KIT) return;
    /* Every message comes back with each byte between its ends one higher. */
    const clap_event_midi_sysex_t *e = (const void *)h;
    need(e->header.size == sizeof *e && e->size >= 2 && e->size <= 1 << 16 && e->buffer[0] == 0xf0 && e->buffer[e->size - 1] == 0xf7);
    memcpy(s->echo, e->buffer, e->size);
    for (uint32_t i = 1; i + 1 < e->size; i++) s->echo[i] = (s->echo[i] + 1) & 127;
    clap_event_midi_sysex_t back = *e;
    back.buffer = s->echo;
    d->out_events->try_push(d->out_events, &back.header);
    memset(s->echo, 0, e->size);
}
static int32_t process(const clap_plugin_t *p, const clap_process_t *d) {
    struct guest *s = self(p);
    on_audio(s, true);
    uint32_t n = d->frames_count, next = 0, events = d->in_events->size(d->in_events), last = 0;
    need(s->running && n && n <= 256 && d->audio_inputs_count == port_count(p, true) && d->audio_outputs_count == port_count(p, false));
    float **in = d->audio_inputs_count ? d->audio_inputs[0].data32 : NULL, **out = d->audio_outputs_count ? d->audio_outputs[0].data32 : NULL;
    if (s->kind == SHAPES)
        for (int side = 0; side < 2; side++) {
            const clap_audio_buffer_t *b = side ? d->audio_outputs : d->audio_inputs;
            need(b[0].channel_count == channels(s, 0) && b[1].channel_count == 2);
        }
    for (uint32_t i = 0; i < n; i++) {
        for (; next < events; next++) {
            const clap_event_header_t *h = d->in_events->get(d->in_events, next);
            need(h && h->time >= last && h->time < n);
            if (h->time > i) break;
            last = h->time;
            hear(s, d, h);
        }
        switch (s->kind) {
            case MEMORY:
                if (s->values[1] > .5) abort();
                for (uint32_t c = 0; c < channels(s, 0); c++) out[c][i] = in[c][i] * (float)s->hidden;
                break;
            case KIT: case CREW: case CLOCK: case KNOBS:
                for (int c = 0; c < 2; c++) out[c][i] = in && s->kind != KIT ? in[c][i] : 0;
                break;
            case PURPOSE: case WISHES:
                for (int c = 0; c < 2; c++) out[c][i] = in[c][i] * (float)s->values[s->kind == WISHES];
                break;
            case SHAPES: {
                float **key = d->audio_inputs[1].data32, **low = d->audio_outputs[1].data32;
                /* With one channel the sound comes out at half its level, so a
                 * test can tell. */
                for (uint32_t c = 0; c < channels(s, 0); c++) out[c][i] = in[c][i] * (s->narrow ? .5f : 1) + (s->side ? key[c][i] : 0);
                for (int c = 0; c < 2; c++) low[c][i] = s->more ? in[s->narrow ? 0 : c][i] * .25f : 9;
                break;
            }
            case RINGS: {
                /* The last loud sample is held for as long as the tail is. */
                float x = in[0][i];
                if (x != 0) { s->level = x; s->left = (uint32_t)s->values[0]; }
                else if (s->left) x = --s->left ? s->level * .25f : 0;
                out[0][i] = out[1][i] = x;
                break;
            }
            case COUNT:
                /* Every frame that it was ever given adds one step. */
                s->hidden += s->values[0];
                for (int c = 0; c < 2; c++) out[c][i] = in[c][i] + (float)s->hidden;
                break;
            default: break;
        }
    }
    if (s->kind == CREW) {
        const clap_host_thread_pool_t *h = of_host(s, "clap.thread-pool");
        uint32_t all = (uint32_t)s->values[0];
        s->block = d;
        s->done = 0;
        need(h != NULL);
        if (!h->request_exec(s->host, all)) for (uint32_t i = 0; i < all; i++) exec(p, i);
        need(s->done == all);
    }
    if (s->changed) {
        const clap_host_tail_t *t = of_host(s, "clap.tail");
        s->changed = false;
        t->changed(s->host);
    }
    if (s->send) {
        uint32_t size = s->send;
        s->send = 0;
        memset(s->echo, 1, size);
        s->echo[0] = 0xf0;
        s->echo[size - 1] = 0xf7;
        clap_event_midi_sysex_t e = {{sizeof e, 5 < n ? 5 : 0, 0, 11, 0}, 0, s->echo, size};
        need(d->out_events->try_push(d->out_events, &e.header) == (size <= 1 << 16));
    }
    for (; next < events; next++) hear(s, d, d->in_events->get(d->in_events, next));
    return 1;
}
/* One wish after the other, each by its number. */
static void wish(struct guest *s) {
    const clap_host_params_t *h = of_host(s, "clap.params");
    const clap_host_context_menu_t *m = of_host(s, "clap.context-menu/1");
    const clap_host_remote_controls_t *r = of_host(s, "clap.remote-controls/2");
    clap_context_menu_target_t level = {1, 1001};
    need(h && m && r);
    switch (s->ask) {
        /* Values, then their words alone, then no curve any more. */
        case 1: s->values[1] = .5; h->rescan(s->host, 1); break;
        case 2: s->bold = true; h->rescan(s->host, 2); break;
        case 3: h->clear(s->host, 1001, 2); break;
        case 4: r->suggest_page(s->host, 501); break;
        case 5: need(m->can_popup(s->host) && m->popup(s->host, &level, 0, 1, 2)); break;
        case 6: need(m->perform(s->host, &level, 2)); break;
        case 7: say(s, "Hello"); break;
        default: break;
    }
}
static void on_main_thread(const clap_plugin_t *p) {
    struct guest *s = self(p);
    on_audio(s, false);
    if (s->kind == MEMORY) {
        const clap_host_state_t *h = of_host(s, "clap.state");
        need(h != NULL);
        h->mark_dirty(s->host);
    }
    if (s->kind == KIT) {
        const clap_host_voice_info_t *v = of_host(s, "clap.voice-info");
        const clap_host_note_name_t *n = of_host(s, "clap.note-name");
        need(v && n);
        v->changed(s->host);
        n->changed(s->host);
    }
    if (s->kind == WISHES) wish(s);
}
#ifdef VIEW
#include "guest_view.h"
#include "guest_view_clap.h"
#endif
static const void *extension(const clap_plugin_t *p, const char *id) {
    enum kind k = self(p)->kind;
    if (!strcmp(id, "clap.audio-ports")) return &ports;
    if (k == KIT && !strcmp(id, "clap.note-ports")) return &note_ports;
    if (k == KIT && !strcmp(id, "clap.note-name")) return &note_names;
    if (k == KIT && !strcmp(id, "clap.voice-info")) return &voice_info;
    if (k == KNOBS && !strcmp(id, "clap.remote-controls/2")) return &remotes;
    if (k == KNOBS && !strcmp(id, "clap.param-indication/4")) return &indication;
    if (k == KNOBS && !strcmp(id, "clap.track-info/1")) return &track_info;
    if ((k == KNOBS || k == WISHES) && !strcmp(id, "clap.context-menu/1")) return &menus;
    if (k == CREW && !strcmp(id, "clap.thread-pool")) return &thread_pool;
    if (k == SHAPES && !strcmp(id, "clap.audio-ports-config")) return &configs;
    if (k == SHAPES && !strcmp(id, "clap.audio-ports-config-info/1")) return &config_infos;
    if (k == SHAPES && !strcmp(id, "clap.audio-ports-activation/2")) return &activation;
    if (k == MEMORY && !strcmp(id, "clap.configurable-audio-ports/1")) return &configurable;
    if (k == RINGS && !strcmp(id, "clap.tail")) return &tail;
    if (k == PURPOSE && !strcmp(id, "clap.state-context/2")) return &state_for;
    if (k == CLOCK && !strcmp(id, "clap.timer-support")) return &timers;
    if (k == CLOCK && !strcmp(id, "clap.posix-fd-support")) return &fds;
#ifdef VIEW
    if ((k == PURPOSE || k == CLOCK) && !strcmp(id, "clap.gui")) return &view_table;
#endif
    if (!strcmp(id, "clap.params")) return &params;
    if (!strcmp(id, "clap.state")) return &state;
    return NULL;
}
static uint32_t count(const clap_plugin_factory_t *f) { (void)f; return KINDS; }
static const clap_plugin_descriptor_t *descriptor(const clap_plugin_factory_t *f, uint32_t i) { (void)f; return i < KINDS ? &classes[i] : NULL; }
static const clap_plugin_t *create(const clap_plugin_factory_t *f, const clap_host_t *host, const char *id) {
    (void)f;
    for (int i = 0; i < KINDS; i++)
        if (!strcmp(id, classes[i].id)) {
            struct guest *s = calloc(1, sizeof *s);
            s->plugin = (clap_plugin_t){&classes[i], s, init, destroy, activate, deactivate, start, stop, reset, process, extension, on_main_thread};
            s->host = host;
            s->kind = (enum kind)i;
            return &s->plugin;
        }
    return NULL;
}
static const clap_plugin_factory_t factory = {count, descriptor, create};
static bool entry_init(const char *path) { return path && *path; }
static void entry_deinit(void) {}
static const void *get_factory(const char *id) { return strcmp(id, "clap.plugin-factory") ? NULL : &factory; }
CLAP_EXPORT const clap_plugin_entry_t clap_entry = {{1, 2, 0}, entry_init, entry_deinit, get_factory};
