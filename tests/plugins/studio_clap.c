/* SPDX-License-Identifier: GPL-3.0-or-later
 * Synthetic plugins for what a studio asks of a host besides a gain: latency
 * that changes, side-chains, further outputs, notes in and out, thousands of
 * parameters, large states, knobs that move by themselves, tails, presets,
 * parameters that move for single notes, and accidents. Each class does one thing in a way that a test can read from its
 * output. The host contract is checked with a crash. */
#include "clap_abi.h"
#include <math.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

enum kind { LATE, LISTEN, MULTI, OCTAVE, MANY, BIG, HAND, BREAK, RING, PLACE, MONO, WIDE, MIDI, PRESETS, FLOAT, CHOIR, KEYED, SIDES, SPEAK, KINDS };
static const char *const effect[] = {"audio-effect", NULL}, *const synth[] = {"instrument", NULL}, *const notes[] = {"note-effect", NULL};
#ifndef MAKER
#define MAKER "TrackCraft"
#endif
#define CLASS(id, name, features) {{1, 2, 0}, "org.trackcraft.studio." id, name, MAKER, "", "", "", "1", "", features}
static const clap_plugin_descriptor_t classes[KINDS] = {
    CLASS("late", "Late", effect), CLASS("listen", "Listen", effect), CLASS("multi", "Multi", synth), CLASS("octave", "Octave", notes),
    CLASS("many", "Many", effect), CLASS("big", "Big", effect), CLASS("hand", "Hand", effect), CLASS("break", "Break", effect),
    CLASS("ring", "Ring", effect), CLASS("place", "Place", effect), CLASS("mono", "Mono", effect), CLASS("wide", "Wide", effect),
    CLASS("midi", "Midi", synth), CLASS("presets", "Presets", effect), CLASS("float", "Float", effect),
    CLASS("choir", "Choir", synth), CLASS("keyed", "Keyed", synth),
    CLASS("sides", "Sides", effect), CLASS("speak", "Speak", synth),
};
/* What the parameters of each class are, but for the one with thousands. */
struct param { const char *name; double max, normal; uint32_t flags; };
#define STEPPED 1u
#define BYPASS (1u << 4)
#define READONLY (1u << 3)
#define MOVES (1u << 10)
#define BY_NOTE (1u << 11)
#define BY_KEY (1u << 12)
static const struct param params_of[KINDS][3] = {
    [LATE] = {{"Delay", 4096, 100, STEPPED}},
    [LISTEN] = {{"Amount", 4, 1, 0}},
    [MULTI] = {{"Level", 1, 1, 0}},
    [OCTAVE] = {{"Shift", 24, 12, STEPPED}},
    [BIG] = {{"Seed", 200, 1, STEPPED}},
    [HAND] = {{"Turn", 1, 0, STEPPED}, {"Knob", 10, 1, 0}, {"Meter", 1, 0, READONLY}},
    [BREAK] = {{"How", 4, 0, STEPPED}},
    [RING] = {{"Length", 480000, 24000, 0}},
    [PLACE] = {{"What", 9, 0, STEPPED}},
    [MONO] = {{"Level", 4, 2, 0}},
    [WIDE] = {{"Level", 4, 1, 0}},
    [MIDI] = {{"Level", 1, 1, 0}},
    [PRESETS] = {{"Level", 4, 1, 0}},
    [FLOAT] = {{"Level", 4, 1, 0}},
    [CHOIR] = {{"Level", 4, 1, MOVES | BY_NOTE}, {"Step", 4, 0, STEPPED | MOVES | BY_NOTE | BY_KEY}, {"Gain", 4, 1, 0}},
    [KEYED] = {{"Level", 4, 1, MOVES | BY_KEY}, {"Step", 4, 0, STEPPED}, {"Gain", 4, 1, MOVES}},
    [SPEAK] = {{"Level", 4, 1, 0}},
    [SIDES] = {{"Amount", 4, 1, 0}, {"Order", 2, 0, STEPPED}},
};
#define THOUSANDS 2000
/* One note of the two that move parameters for each of them. */
#define VOICES 32
#define FADE 480
struct voice { bool on, held; int32_t id; int16_t channel, key; double velocity, moved[2]; uint32_t left, age; };
struct studio {
    struct voice voices[VOICES];
    clap_plugin_t plugin;
    const clap_host_t *host;
    enum kind kind;
    double values[THOUSANDS + 1];
    uint32_t count, delay, tail_left, turned, at, order;
    bool active, running, side, created, shown;
    float ring[2][4097], held[128];
    double cc, bend, pressure, program;
    unsigned char *state;
    size_t size;
    uint32_t timer;
};
static struct studio *self(const clap_plugin_t *p) { return p->plugin_data; }
static void need(bool ok) { if (!ok) abort(); }
static const void *of_host(struct studio *s, const char *id) { return s->host->get_extension(s->host, id); }
static void on_audio(struct studio *s, bool audio) {
    const clap_host_thread_check_t *t = of_host(s, "clap.thread-check");
    need(t && t->is_audio_thread(s->host) == audio && t->is_main_thread(s->host) != audio);
}

/* ---- Ports ---- */
/* Three side inputs, the same the other way round, or none for now. */
static const char *const side_names[] = {"Duck", "Voice", "Key"};
static uint32_t side_at(const struct studio *s, uint32_t i) { return s->order ? 3 - i : i - 1; }
static uint32_t port_count(const clap_plugin_t *p, bool input) {
    switch (self(p)->kind) {
        case LISTEN: return input ? 2 : 1;
        case SPEAK: return input ? 2 : 1;
        case SIDES: return input && self(p)->order < 2 ? 4 : 1;
        case MULTI: return input ? 0 : 4;
        case OCTAVE: return 0;
        case MIDI: case CHOIR: case KEYED: return input ? 0 : 1;
        default: return 1;
    }
}
static bool port_get(const clap_plugin_t *p, uint32_t i, bool input, clap_audio_port_info_t *o) {
    if (i >= port_count(p, input)) return false;
    memset(o, 0, sizeof *o);
    o->id = i;
    o->flags = !i;
    o->in_place_pair = UINT32_MAX;
    o->channel_count = 2;
    static const char *const names[] = {"Main", "Bass", "", "Surround"};
    static const uint32_t widths[] = {2, 1, 2, 6};
    if (self(p)->kind == MULTI) { strcpy(o->name, names[i]); o->channel_count = widths[i]; }
    /* An instrument without a main input. */
    if (self(p)->kind == SPEAK && input) { strcpy(o->name, i ? "Breath" : "Carrier"); o->channel_count = i ? 1 : 2; o->flags = 0; }
    if (self(p)->kind == SIDES && i) { strcpy(o->name, side_names[side_at(self(p), i)]); o->channel_count = side_at(self(p), i) == 1 ? 1 : 2; }
    if (self(p)->kind == MONO || (self(p)->kind == WIDE && input)) o->channel_count = 1;
    return true;
}
static const clap_plugin_audio_ports_t ports = {port_count, port_get};
static uint32_t note_count(const clap_plugin_t *p, bool input) { return input || self(p)->kind == OCTAVE; }
static bool note_get(const clap_plugin_t *p, uint32_t i, bool input, clap_note_port_info_t *o) {
    if (i >= note_count(p, input)) return false;
    memset(o, 0, sizeof *o);
    /* Notes of the format's own kind, and for one of them MIDI beside them. */
    o->supported_dialects = self(p)->kind == MIDI ? 3 : 1;
    o->preferred_dialect = 1;
    return true;
}
static const clap_plugin_note_ports_t note_ports = {note_count, note_get};

/* ---- Parameters ---- */
static uint32_t own_count(enum kind k) { uint32_t n = 0; while (n < 3 && params_of[k][n].name) n++; return n; }
static uint32_t param_count(const clap_plugin_t *p) { return self(p)->kind == MANY ? self(p)->count : own_count(self(p)->kind); }
static bool param_info(const clap_plugin_t *p, uint32_t i, clap_param_info_t *o) {
    on_audio(self(p), false);
    if (i >= param_count(p)) return false;
    memset(o, 0, sizeof *o);
    o->id = 1000 + i;
    if (self(p)->kind == MANY) {
        /* The first switches the plugin off, and every tenth has a few steps. */
        snprintf(o->name, sizeof o->name, i ? "Knob %u" : "Off", i);
        snprintf(o->module, sizeof o->module, "Bank %u", i / 100);
        o->max_value = i && i % 10 == 0 ? 4 : 1;
        o->flags = 1u << 5 | (i == 0 ? BYPASS | STEPPED : i % 10 == 0 ? STEPPED : 0);
        return true;
    }
    const struct param *q = &params_of[self(p)->kind][i];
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
    on_audio(self(p), false);
    if (self(p)->kind == MANY && (id - 1000) % 10 == 0 && id != 1000) {
        static const char *const names[] = {"Sine", "Triangle", "Saw", "Square", "Noise"};
        snprintf(o, n, "%s", names[(int)v]);
    } else snprintf(o, n, "%.2f units", v);
    return true;
}
static bool from_text(const clap_plugin_t *p, uint32_t id, const char *s, double *v) {
    (void)p; (void)id;
    char *end;
    *v = strtod(s, &end);
    return end != s;
}
static void put(struct studio *s, const clap_event_param_value_t *e) {
    need(e->header.size == sizeof *e && e->param_id >= 1000 && e->param_id - 1000 < param_count(&s->plugin) && isfinite(e->value));
    uint32_t i = e->param_id - 1000;
    s->values[i] = e->value;
    if (s->kind == LATE && (uint32_t)e->value != s->delay) s->host->request_restart(s->host);
    if (s->kind == SIDES && i == 1 && (uint32_t)e->value != s->order) {
        if (!s->active) s->order = (uint32_t)e->value;
        s->host->request_restart(s->host);
    }
    if (s->kind == MANY && i == 5 && e->value > .5 && s->count == THOUSANDS) s->host->request_callback(s->host);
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
#ifndef BIG_STATE
#define BIG_STATE (3u << 20)
#endif
static unsigned char stamp(uint32_t seed, size_t i) { return (unsigned char)((i * 2654435761u + seed) >> 13); }
static bool put_all(const clap_ostream_t *s, const void *data, size_t size) {
    for (size_t at = 0; at < size;) {
        int64_t n = s->write(s, (const char *)data + at, size - at);
        if (n <= 0) return false;
        at += (size_t)n;
    }
    return true;
}
static bool take_all(const clap_istream_t *s, void *data, size_t size) {
    for (size_t at = 0; at < size;) {
        /* Small bites, as plugins like to take them. */
        int64_t n = s->read(s, (char *)data + at, size - at < 65536 ? size - at : 65536);
        if (n <= 0) return false;
        at += (size_t)n;
    }
    return true;
}
static bool save(const clap_plugin_t *p, const clap_ostream_t *s) {
    struct studio *k = self(p);
    on_audio(k, false);
    if (!put_all(s, k->values, sizeof(double) * param_count(p))) return false;
    if (k->kind != BIG) return true;
    unsigned char *data = malloc(BIG_STATE);
    for (size_t i = 0; i < BIG_STATE; i++) data[i] = stamp((uint32_t)k->values[0], i);
    bool ok = put_all(s, data, BIG_STATE);
    free(data);
    return ok;
}
static bool load(const clap_plugin_t *p, const clap_istream_t *s) {
    struct studio *k = self(p);
    on_audio(k, false);
    uint32_t n = k->kind == MANY ? THOUSANDS : param_count(p);
    if (!take_all(s, k->values, sizeof(double) * n)) return false;
    if (k->kind == LATE) k->host->request_restart(k->host);
    if (k->kind == SIDES) {
        if (!k->active) k->order = (uint32_t)k->values[1];
        k->host->request_restart(k->host);
    }
    if (k->kind != BIG) return true;
    unsigned char *data = malloc(BIG_STATE);
    bool ok = take_all(s, data, BIG_STATE);
    for (size_t i = 0; ok && i < BIG_STATE; i++) ok = data[i] == stamp((uint32_t)k->values[0], i);
    free(data);
    return ok;
}
static const clap_plugin_state_t state = {save, load};
static uint32_t latency_get(const clap_plugin_t *p) { on_audio(self(p), false); return self(p)->kind == LATE ? self(p)->delay : 0; }
static const clap_plugin_latency_t latency = {latency_get};
static uint32_t tail_get(const clap_plugin_t *p) { return self(p)->kind == RING ? (uint32_t)self(p)->values[0] : 0; }
static const clap_plugin_tail_t tail = {tail_get};

/* ---- Life ---- */
static bool init(const clap_plugin_t *p) {
    struct studio *s = self(p);
    on_audio(s, false);
    for (int i = 0; i < 3; i++) s->values[i] = params_of[s->kind][i].normal;
    if (s->kind == MANY) for (int i = 0; i <= THOUSANDS; i++) s->values[i] = 0;
    s->count = THOUSANDS;
    return true;
}
static void destroy(const clap_plugin_t *p) { need(!self(p)->active && !self(p)->created); free(self(p)); }
static bool activate(const clap_plugin_t *p, double rate, uint32_t lo, uint32_t hi) {
    struct studio *s = self(p);
    on_audio(s, false);
    need(!s->active && lo == 1 && hi == 256);
    s->delay = (uint32_t)(s->kind == LATE ? s->values[0] : 0);
    memset(s->ring, 0, sizeof s->ring);
    /* One of them is for one rate alone. */
    return s->active = s->kind == PLACE ? rate == 48000 : runs_at(rate);
}
static void deactivate(const clap_plugin_t *p) { need(self(p)->active && !self(p)->running); self(p)->active = false; if (self(p)->kind == SIDES) self(p)->order = (uint32_t)self(p)->values[1]; }
static bool start(const clap_plugin_t *p) { on_audio(self(p), true); return self(p)->running = self(p)->active; }
static void stop(const clap_plugin_t *p) { on_audio(self(p), true); self(p)->running = false; }
static void reset(const clap_plugin_t *p) { on_audio(self(p), true); memset(self(p)->ring, 0, sizeof self(p)->ring); memset(self(p)->held, 0, sizeof self(p)->held); memset(self(p)->voices, 0, sizeof self(p)->voices); self(p)->tail_left = 0; }

static void give(const clap_process_t *d, uint32_t at, uint16_t type, const void *event, uint32_t size) {
    clap_event_header_t *h = (void *)event;
    *h = (clap_event_header_t){size, at, 0, type, 0};
    need(d->out_events->try_push(d->out_events, h));
}
/* The knob goes up and down like one in the plugin's own window. */
static void turn(struct studio *s, const clap_process_t *d) {
    if (s->values[0] < .5) { s->turned = 0; return; }
    clap_event_param_gesture_t g = {.param_id = 1001};
    if (!s->turned) give(d, 0, 7, &g, sizeof g);
    if (s->turned < 40) {
        s->values[1] = 2 + s->turned / 10.;
        clap_event_param_value_t v = {.param_id = 1001, .note_id = -1, .port_index = -1, .channel = -1, .key = -1, .value = s->values[1]};
        give(d, 0, 5, &v, sizeof v);
        v.param_id = 1002;
        v.value = .5;
        give(d, 0, 5, &v, sizeof v);
    }
    if (s->turned == 40) give(d, 0, 8, &g, sizeof g);
    s->turned++;
}
/* A voice has fallen silent, and the host may forget its number. */
static void end(const clap_process_t *d, struct voice *v, uint32_t at) {
    clap_event_note_t e = {.note_id = v->id, .port_index = 0, .channel = v->channel, .key = v->key};
    v->on = false;
    give(d, at, 3, &e, sizeof e);
}
/* Whether an event is about a voice. Anything below zero stands for all. */
static bool about(const struct voice *v, int32_t id, int16_t channel, int16_t key) {
    return v->on && (id < 0 || id == v->id) && (channel < 0 || channel == v->channel) && (key < 0 || key == v->key);
}
static void sing(struct studio *s, const clap_process_t *d, const clap_event_header_t *h) {
    if (h->type == 0) {
        const clap_event_note_t *e = (const void *)h;
        need(h->size == sizeof *e && e->key >= 0 && e->key < 128 && e->channel >= 0 && e->port_index == 0);
        struct voice *to = NULL;
        for (int i = 0; i < VOICES; i++) {
            struct voice *v = &s->voices[i];
            /* No two that sound share a number. */
            need(!v->on || e->note_id < 0 || v->id != e->note_id);
            if (!v->on) { if (!to || to->on) to = v; }
            else if (!to || (to->on && v->age > to->age)) to = v;
        }
        if (to->on) end(d, to, h->time);
        *to = (struct voice){.on = true, .held = true, .id = e->note_id, .channel = e->channel, .key = e->key, .velocity = e->velocity};
        return;
    }
    if (h->type == 1) {
        const clap_event_note_t *e = (const void *)h;
        for (int i = 0; i < VOICES; i++) {
            struct voice *v = &s->voices[i];
            if (about(v, e->note_id, e->channel, e->key) && v->held) { v->held = false; v->left = FADE; }
        }
        return;
    }
    if (h->type == 6) {
        const clap_event_param_mod_t *e = (const void *)h;
        need(h->size == sizeof *e && e->param_id >= 1000 && e->param_id < 1002 && isfinite(e->amount));
        uint32_t i = e->param_id - 1000, flags = params_of[s->kind][i].flags;
        /* Only what was offered, and only in the way it was offered. */
        need(flags & MOVES && (e->note_id >= 0 ? flags & BY_NOTE : e->key >= 0 && flags & BY_KEY));
        for (int k = 0; k < VOICES; k++)
            if (about(&s->voices[k], e->note_id, e->channel, e->key)) s->voices[k].moved[i] = e->amount;
    }
}
/* The left side adds the levels of all voices, the right side their squares. */
static void voices_out(struct studio *s, const clap_process_t *d, uint32_t at, float **out) {
    double sum = 0, squares = 0;
    for (int i = 0; i < VOICES; i++) {
        struct voice *v = &s->voices[i];
        if (!v->on) continue;
        if (!v->held && !v->left--) { end(d, v, at); continue; }
        double level = s->values[0] + v->moved[0], step = s->values[1] + v->moved[1];
        need(level > -1e-9 && level < 4 + 1e-9 && step == floor(step) && step >= 0 && step <= 4);
        double x = level + 8 * step;
        sum += v->velocity * x;
        squares += v->velocity * x * x;
        v->age++;
    }
    out[0][at] = (float)(sum * s->values[2] / 256);
    out[1][at] = (float)(squares * s->values[2] / 256);
}
static void hear(struct studio *s, const clap_process_t *d, const clap_event_header_t *h) {
    if (h->type == 5) { put(s, (const void *)h); return; }
    if (s->kind == CHOIR || s->kind == KEYED) { sing(s, d, h); return; }
    /* The others never said that they could do this. */
    need(h->type != 6);
    if (h->type <= 1) {
        clap_event_note_t e = *(const clap_event_note_t *)h;
        need(h->size == sizeof e && e.key >= 0 && e.key < 128);
        s->held[e.key] = h->type ? 0 : (float)e.velocity;
        if (s->kind != OCTAVE) return;
        clap_event_midi_t cc = {.data = {0xB0, 1, (uint8_t)(e.velocity * 127)}};
        if (!h->type) give(d, h->time, 10, &cc, sizeof cc);
        e.key = (int16_t)(e.key + (int)s->values[0]);
        if (e.key < 128) give(d, h->time, h->type, &e, sizeof e);
        return;
    }
    if (h->type == 10) {
        const clap_event_midi_t *e = (const void *)h;
        need(s->kind == MIDI && e->data[0] >= 0x80);
        switch (e->data[0] >> 4) {
            case 0xB: if (e->data[1] == 1) s->cc = e->data[2] / 127.; break;
            case 0xC: s->program = e->data[1]; break;
            case 0xD: s->pressure = e->data[1] / 127.; break;
            case 0xE: s->bend = ((e->data[2] << 7 | e->data[1]) - 8192) / 8192.; break;
        }
    }
}
static double place(const clap_event_transport_t *t, int what) {
    const double fixed = 2147483648.;
    switch (what) {
        case 0: return t->tempo;
        case 1: return t->tsig_num;
        case 2: return t->song_pos_beats / fixed;
        case 3: return t->bar_start / fixed;
        case 4: return t->bar_number;
        case 5: return !!(t->flags & 1 << 4);
        case 6: return !!(t->flags & 1 << 6);
        case 7: return t->loop_start_beats / fixed;
        case 8: return t->loop_end_beats / fixed;
        default: return t->song_pos_seconds / fixed;
    }
}
static int32_t process(const clap_plugin_t *p, const clap_process_t *d) {
    struct studio *s = self(p);
    on_audio(s, true);
    uint32_t n = d->frames_count, next = 0, events = d->in_events->size(d->in_events), last = 0;
    need(s->running && n && n <= 256 && d->audio_inputs_count == port_count(p, true) && d->audio_outputs_count == port_count(p, false));
    if (s->kind == HAND) turn(s, d);
    float **in = d->audio_inputs_count ? d->audio_inputs[0].data32 : NULL, **out = d->audio_outputs_count ? d->audio_outputs[0].data32 : NULL;
    for (uint32_t i = 0; i < n; i++) {
        for (; next < events; next++) {
            const clap_event_header_t *h = d->in_events->get(d->in_events, next);
            need(h && h->time >= last && h->time < n);
            if (h->time > i) break;
            last = h->time;
            hear(s, d, h);
        }
        double v = s->values[0];
        switch (s->kind) {
            case LATE:
                for (int c = 0; c < 2; c++) {
                    float x = in[c][i];
                    out[c][i] = s->delay ? s->ring[c][s->at % s->delay] : x;
                    if (s->delay) s->ring[c][s->at % s->delay] = x;
                }
                s->at++;
                break;
            case LISTEN:
                for (int c = 0; c < 2; c++) out[c][i] = in[c][i] + d->audio_inputs[1].data32[c][i] * (float)v;
                break;
            case SPEAK: for (int c = 0; c < 2; c++) out[c][i] = s->held[60] + (d->audio_inputs[0].data32[c][i] + 2 * d->audio_inputs[1].data32[0][i]) * (float)v; break;
            case SIDES: {
                static const float weights[] = {1, 2, 4};
                for (int c = 0; c < 2; c++) out[c][i] = in[c][i];
                for (uint32_t k = 1; k < d->audio_inputs_count; k++) {
                    const clap_audio_buffer_t *b = &d->audio_inputs[k];
                    need(b->channel_count == (side_at(s, k) == 1 ? 1 : 2));
                    for (uint32_t c = 0; c < 2; c++) out[c][i] += b->data32[c % b->channel_count][i] * weights[side_at(s, k)] * (float)v;
                }
                break;
            }
            case MULTI:
                /* One key for each output, and each channel at its own level. */
                for (uint32_t o = 0; o < 4; o++)
                    for (uint32_t c = 0; c < d->audio_outputs[o].channel_count; c++)
                        d->audio_outputs[o].data32[c][i] = s->held[60 + o] * (float)v / (float)(c + 1);
                break;
            case OCTAVE: break;
            case CHOIR: case KEYED: voices_out(s, d, i, out); break;
            case MANY: {
                float gain = s->values[0] > .5 ? 1 : 1 + (float)s->values[1999] + (float)s->values[THOUSANDS];
                for (int c = 0; c < 2; c++) out[c][i] = in[c][i] * gain;
                break;
            }
            case HAND: for (int c = 0; c < 2; c++) out[c][i] = in[c][i] * (float)s->values[1]; break;
            case BREAK:
                if (v == 1) abort();
                if (v == 2) for (volatile int k = 0;; k++) {}
                if (v == 3) { struct { long a, b; } t = {0, 300000000}; extern int nanosleep(const void *, void *); nanosleep(&t, NULL); s->values[0] = v = 0; }
                for (int c = 0; c < 2; c++) out[c][i] = v == 4 ? NAN : in[c][i] * .5f;
                break;
            case RING:
                if (in[0][i] != 0) s->tail_left = (uint32_t)v;
                for (int c = 0; c < 2; c++) out[c][i] = in[c][i] != 0 ? in[c][i] : s->tail_left ? .25f : 0;
                if (in[0][i] == 0 && s->tail_left) s->tail_left--;
                break;
            case PLACE: for (int c = 0; c < 2; c++) out[c][i] = (float)(place(d->transport, (int)v) / 1000); break;
            case MONO: out[0][i] = in[0][i] * (float)v; break;
            case WIDE: out[0][i] = in[0][i] * (float)v; out[1][i] = -in[0][i] * (float)v; break;
            case MIDI: {
                float key = 0;
                for (int k = 0; k < 128; k++) if (s->held[k] > 0) key = (float)k / 128;
                out[0][i] = (float)(s->cc + 2 * s->pressure + 4 * s->program / 128);
                out[1][i] = (float)s->bend + 4 * key;
                break;
            }
            default: for (int c = 0; c < 2; c++) out[c][i] = in[c][i] * (float)v;
        }
    }
    for (; next < events; next++) hear(s, d, d->in_events->get(d->in_events, next));
    return 1;
}
static void on_main_thread(const clap_plugin_t *p) {
    struct studio *s = self(p);
    on_audio(s, false);
    if (s->kind != MANY) return;
    s->count = THOUSANDS + 1;
    const clap_host_params_t *h = of_host(s, "clap.params");
    need(h != NULL);
    h->rescan(s->host, 1u << 3);
}

/* ---- Presets ---- */
static bool preset_load(const clap_plugin_t *p, uint32_t kind, const char *place_, const char *key) {
    struct studio *s = self(p);
    on_audio(s, false);
    if (kind == 1 && !place_ && key) s->values[0] = atof(key);
    else if (kind == 0 && place_) {
        FILE *f = fopen(place_, "r");
        if (!f || fscanf(f, "level %lf", &s->values[0]) != 1) { if (f) fclose(f); return false; }
        fclose(f);
    } else return false;
    const clap_host_preset_load_t *h = of_host(s, "clap.preset-load/2");
    need(h != NULL);
    h->loaded(s->host, kind, place_, key);
    return true;
}
static const clap_plugin_preset_load_t loader = {preset_load};
static const clap_preset_discovery_provider_descriptor_t provider_info = {{1, 2, 0}, "org.trackcraft.studio.finder", "Finder", "TrackCraft"};
struct finder { clap_preset_discovery_provider_t provider; const clap_preset_discovery_indexer_t *to; };
static bool finder_init(const clap_preset_discovery_provider_t *p) {
    const clap_preset_discovery_indexer_t *to = ((struct finder *)p->provider_data)->to;
    clap_preset_discovery_filetype_t type = {"Level", "", "level"};
    clap_preset_discovery_location_t inside = {1, "Inside", 1, NULL}, folder = {1, "Files", 0, getenv("TRACKCRAFT_TEST_PRESETS")};
    return to->declare_filetype(to, &type) && to->declare_location(to, &inside) && (!folder.location || to->declare_location(to, &folder));
}
static void finder_destroy(const clap_preset_discovery_provider_t *p) { free(p->provider_data); }
static bool finder_read(const clap_preset_discovery_provider_t *p, uint32_t kind, const char *where, const clap_preset_discovery_metadata_receiver_t *to) {
    (void)p;
    clap_universal_plugin_id_t mine = {"clap", "org.trackcraft.studio.presets"}, other = {"clap", "org.trackcraft.studio.late"};
    if (kind == 0) { need(where != NULL); if (to->begin_preset(to, NULL, NULL)) to->add_plugin_id(to, &mine); return true; }
    need(kind == 1 && !where);
    static const char *const names[] = {"Soft", "Loud", "Not for this one"}, *const keys[] = {"0.5", "3", "9"};
    for (int i = 0; i < 3; i++) if (to->begin_preset(to, names[i], keys[i])) { to->add_plugin_id(to, i < 2 ? &mine : &other); to->add_creator(to, "TrackCraft"); }
    return true;
}
static const void *finder_extension(const clap_preset_discovery_provider_t *p, const char *id) { (void)p; (void)id; return NULL; }
static uint32_t finder_count(const clap_preset_discovery_factory_t *f) { (void)f; return 1; }
static const clap_preset_discovery_provider_descriptor_t *finder_info(const clap_preset_discovery_factory_t *f, uint32_t i) { (void)f; return i ? NULL : &provider_info; }
static const clap_preset_discovery_provider_t *finder_create(const clap_preset_discovery_factory_t *f, const clap_preset_discovery_indexer_t *to, const char *id) {
    (void)f;
    if (strcmp(id, provider_info.id)) return NULL;
    struct finder *x = calloc(1, sizeof *x);
    x->to = to;
    x->provider = (clap_preset_discovery_provider_t){&provider_info, x, finder_init, finder_destroy, finder_read, finder_extension};
    return &x->provider;
}
static const clap_preset_discovery_factory_t finder = {finder_count, finder_info, finder_create};

/* ---- An editor with a window of its own, which it closes after a while ---- */
#ifndef EDITOR_API
#define EDITOR_API "x11"
#endif
static bool gui_supported(const clap_plugin_t *p, const char *api, bool floating) { on_audio(self(p), false); return !strcmp(api, EDITOR_API) && floating; }
static bool gui_preferred(const clap_plugin_t *p, const char **api, bool *floating) { (void)p; *api = EDITOR_API; return *floating = true; }
static bool gui_create(const clap_plugin_t *p, const char *api, bool floating) { need(!self(p)->created && gui_supported(p, api, floating)); return self(p)->created = true; }
static void gui_destroy(const clap_plugin_t *p) {
    struct studio *s = self(p);
    need(s->created && s->active);
    const clap_host_timer_support_t *t = of_host(s, "clap.timer-support");
    if (s->shown) need(t->unregister_timer(s->host, s->timer));
    s->created = s->shown = false;
}
static bool gui_scale(const clap_plugin_t *p, double x) { self(p)->values[0] = x; return true; }
static bool gui_size(const clap_plugin_t *p, uint32_t *w, uint32_t *h) { (void)p; (void)w; (void)h; abort(); }
static bool gui_no(const clap_plugin_t *p) { (void)p; return false; }
static bool gui_hints(const clap_plugin_t *p, clap_gui_resize_hints_t *h) { (void)p; (void)h; return false; }
static bool gui_adjust(const clap_plugin_t *p, uint32_t *w, uint32_t *h) { (void)p; (void)w; (void)h; return false; }
static bool gui_set_size(const clap_plugin_t *p, uint32_t w, uint32_t h) { (void)p; (void)w; (void)h; return false; }
static bool gui_window(const clap_plugin_t *p, const clap_window_t *w) { (void)p; (void)w; return false; }
static void gui_title(const clap_plugin_t *p, const char *t) { (void)p; need(strstr(t, "TrackCraft") != NULL); }
static bool gui_show(const clap_plugin_t *p) {
    struct studio *s = self(p);
    const clap_host_timer_support_t *t = of_host(s, "clap.timer-support");
    need(s->created && !s->shown && t && t->register_timer(s->host, 150, &s->timer));
    return s->shown = true;
}
static const clap_plugin_gui_t gui = {gui_supported, gui_preferred, gui_create, gui_destroy, gui_scale, gui_size, gui_no, gui_hints,
    gui_adjust, gui_set_size, gui_window, gui_window, gui_title, gui_show, gui_no};
static void on_timer(const clap_plugin_t *p, uint32_t id) {
    struct studio *s = self(p);
    on_audio(s, false);
    need(id == s->timer);
    const clap_host_gui_t *h = of_host(s, "clap.gui");
    h->closed(s->host, false);
}
static const clap_plugin_timer_support_t timers = {on_timer};

static bool voice_info(const clap_plugin_t *p, clap_voice_info_t *o) {
    on_audio(self(p), false);
    *o = (clap_voice_info_t){VOICES, VOICES, 1};
    return true;
}
static const clap_plugin_voice_info_t voicing = {voice_info};

static const void *extension(const clap_plugin_t *p, const char *id) {
    enum kind k = self(p)->kind;
    if (!strcmp(id, "clap.audio-ports")) return k == OCTAVE ? NULL : &ports;
    if (!strcmp(id, "clap.note-ports")) return k == MULTI || k == OCTAVE || k == MIDI || k == CHOIR || k == KEYED || k == SPEAK ? &note_ports : NULL;
    if (!strcmp(id, "clap.voice-info")) return k == CHOIR ? &voicing : NULL;
    if (!strcmp(id, "clap.params")) return &params;
    if (!strcmp(id, "clap.state")) return &state;
    if (!strcmp(id, "clap.latency")) return &latency;
    if (!strcmp(id, "clap.tail")) return &tail;
    if (!strcmp(id, "clap.preset-load/2")) return k == PRESETS ? &loader : NULL;
    if (!strcmp(id, "clap.gui")) return k == FLOAT ? &gui : NULL;
    if (!strcmp(id, "clap.timer-support")) return k == FLOAT ? &timers : NULL;
    return NULL;
}
static uint32_t count(const clap_plugin_factory_t *f) { (void)f; return KINDS; }
static const clap_plugin_descriptor_t *descriptor(const clap_plugin_factory_t *f, uint32_t i) { (void)f; return i < KINDS ? &classes[i] : NULL; }
static const clap_plugin_t *create(const clap_plugin_factory_t *f, const clap_host_t *host, const char *id) {
    (void)f;
    for (int i = 0; i < KINDS; i++)
        if (!strcmp(id, classes[i].id)) {
            struct studio *s = calloc(1, sizeof *s);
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
static const void *get_factory(const char *id) {
    if (!strcmp(id, "clap.plugin-factory")) return &factory;
    return strcmp(id, "clap.preset-discovery-factory/2") ? NULL : &finder;
}
CLAP_EXPORT const clap_plugin_entry_t clap_entry = {{1, 2, 0}, entry_init, entry_deinit, get_factory};
