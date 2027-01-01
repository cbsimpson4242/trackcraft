/* SPDX-License-Identifier: GPL-3.0-or-later
 * Synthetic VST3 plugins for what a studio asks of a host besides a gain: an
 * effect with a side-chain, an instrument with further outputs, programs and
 * controllers that also sends notes, and an effect whose controller turns its
 * own knobs, gets dirty and changes its latency, and one with several side
 * inputs that change places or go. Component and controller are
 * one object. The host contract is checked with a crash. */
#include "vst3_abi.h"

enum kind { LISTEN, MULTI, HAND, SIDES, SPEAK, KINDS };
static const uid class_ids[KINDS] = {
    UID(0x54524143u, 0x4B535455u, 0x44494F00u, 1u), UID(0x54524143u, 0x4B535455u, 0x44494F00u, 2u), UID(0x54524143u, 0x4B535455u, 0x44494F00u, 3u), UID(0x54524143u, 0x4B535455u, 0x44494F00u, 4u), UID(0x54524143u, 0x4B535455u, 0x44494F00u, 5u)};
static const char *const class_names[KINDS] = {"Listen", "Multi", "Hand", "Sides", "Speak"};
static const uid units_id = UID(0x3D4BD6B5u, 0x913A4FD2u, 0xA886E768u, 0xA5EB92C1u), map_id = UID(0xDF0FF9F7u, 0x49B74669u, 0xB63AB732u, 0x7ADBF5E5u),
    handler2_id = UID(0xF040B4B3u, 0xA36045ECu, 0xABCDC045u, 0xB4D5A2CCu);
#define V(type, p) (*(const type *const *)(p))
static void need(int ok) { if (!ok) abort(); }
typedef struct { int32_t id, parent; uint16_t name[128]; int32_t programs; } UnitInfo;
typedef struct { int32_t id; uint16_t name[128]; int32_t count; } ListInfo;
typedef struct { BASE
    int32_t (*getUnitCount)(void *);
    int32_t (*getUnitInfo)(void *, int32_t, UnitInfo *);
    int32_t (*getProgramListCount)(void *);
    int32_t (*getProgramListInfo)(void *, int32_t, ListInfo *);
    int32_t (*getProgramName)(void *, int32_t, int32_t, uint16_t *);
    int32_t (*getProgramInfo)(void *, int32_t, int32_t, const char *, uint16_t *);
    int32_t (*hasProgramPitchNames)(void *, int32_t, int32_t);
    int32_t (*getProgramPitchName)(void *, int32_t, int32_t, int16_t, uint16_t *);
    int32_t (*getSelectedUnit)(void *);
    int32_t (*selectUnit)(void *, int32_t);
    int32_t (*getUnitByBus)(void *, int32_t, int32_t, int32_t, int32_t, int32_t *);
    int32_t (*setUnitProgramData)(void *, int32_t, int32_t, void *);
} UnitsV;
typedef struct { BASE int32_t (*getAssignment)(void *, int32_t, int16_t, int16_t, uint32_t *); } MapV;
typedef struct { BASE int32_t (*setDirty)(void *, uint8_t); } Handler2V;

struct param { uint32_t id; const char *name; int32_t steps, unit, flags; double normal; };
#define AUTOMATE 1
#define PROGRAM (1 << 15)
static const struct param params_of[KINDS][6] = {
    [LISTEN] = {{1, "Amount", 0, 0, AUTOMATE, 1}},
    [MULTI] = {{1, "Level", 0, 7, AUTOMATE, 1}, {10, "Wheel", 0, 0, AUTOMATE, 0}, {11, "Bend", 0, 0, AUTOMATE, .5}, {12, "Touch", 0, 0, AUTOMATE, 0}, {20, "Program", 2, 0, PROGRAM, 1}},
    [HAND] = {{1, "Turn", 1, 0, AUTOMATE, 0}, {2, "Knob", 0, 0, AUTOMATE, .5}, {3, "Delay", 0, 0, AUTOMATE, 0}, {4, "Off", 1, 0, AUTOMATE | 1 << 16, 0}},
    [SPEAK] = {{1, "Level", 0, 0, AUTOMATE, 1}},
    [SIDES] = {{1, "Amount", 0, 0, AUTOMATE, 1}, {2, "Order", 2, 0, AUTOMATE, 0}},
};
struct object {
    const ComponentV *component; const ProcessorV *processor; const ControllerV *controller; const UnitsV *units; const MapV *map;
    enum kind kind;
    int refs, ready, active, side, outs, order; /* `side` has a bit for each side input that is on. */
    void *host, *handler;
    double heard[32], shown[32], held[128];
    unsigned delay, at;
    float ring[2][1001];
};
#define FROM(field, p) ((struct object *)((char *)(p) - offsetof(struct object, field)))
static int32_t query(struct object *o, const uid id, void **out) {
    *out = NULL;
    if (!memcmp(id, unknown_id, 16) || !memcmp(id, base_id, 16) || !memcmp(id, component_id, 16)) *out = &o->component;
    if (!memcmp(id, processor_id, 16)) *out = &o->processor;
    if (!memcmp(id, controller_id, 16)) *out = &o->controller;
    if (o->kind == MULTI && !memcmp(id, units_id, 16)) *out = &o->units;
    if (o->kind == MULTI && !memcmp(id, map_id, 16)) *out = &o->map;
    if (!*out) return -1;
    o->refs++;
    return 0;
}
static uint32_t release(struct object *o) {
    int left = --o->refs;
    if (!left) { need(!o->ready && !o->active); free(o); }
    return (uint32_t)left;
}
#define REFS(field) \
    static int32_t field##_query(void *p, const uid id, void **out) { return query(FROM(field, p), id, out); } \
    static uint32_t field##_add(void *p) { return (uint32_t)++FROM(field, p)->refs; } \
    static uint32_t field##_release(void *p) { return release(FROM(field, p)); }
REFS(component) REFS(processor) REFS(controller) REFS(units) REFS(map)
static void widen(uint16_t *to, const char *from) { while ((*to++ = (unsigned char)*from++)) {} }
static const struct param *find(struct object *o, uint32_t id) {
    for (int i = 0; i < 6; i++) if (params_of[o->kind][i].name && params_of[o->kind][i].id == id) return &params_of[o->kind][i];
    return NULL;
}

/* ---- Component ---- */
static int32_t c_initialize(void *p, void *h) { struct object *o = FROM(component, p); need(!o->ready && h); o->host = h; o->ready = 1; return 0; }
static int32_t c_terminate(void *p) { struct object *o = FROM(component, p); need(o->ready); o->ready = 0; return 0; }
static int32_t c_class(void *p, uid id) { (void)p; (void)id; return 1; }
static int32_t c_mode(void *p, int32_t m) { (void)p; (void)m; return 3; }
/* Three side inputs, the same the other way round, or none for now. */
static const char *const side_names[] = {"Duck", "Voice", "Key"};
static int side_at(const struct object *o, int32_t i) { return o->order ? 3 - i : i - 1; }
static int32_t c_count(void *p, int32_t media, int32_t dir) {
    enum kind k = FROM(component, p)->kind;
    if (media) return k == MULTI || (k == SPEAK && !dir);
    if (k == SPEAK) return dir ? 1 : 2;
    if (k == SIDES) return dir || FROM(component, p)->order > 1 ? 1 : 4;
    return k == LISTEN ? (dir ? 1 : 2) : k == MULTI ? (dir ? 3 : 0) : 1;
}
static int32_t c_bus(void *p, int32_t media, int32_t dir, int32_t i, BusInfo *o) {
    if (i >= c_count(p, media, dir)) return 2;
    memset(o, 0, sizeof *o);
    o->direction = dir;
    o->channelCount = FROM(component, p)->kind == MULTI && i == 1 ? 1 : 2;
    o->busType = i > 0;
    /* An instrument without a main input. */
    if (FROM(component, p)->kind == SPEAK && !media && !dir) {
        o->busType = 1;
        o->channelCount = i ? 1 : 2;
        widen(o->name, i ? "Breath" : "Carrier");
        return 0;
    }
    if (FROM(component, p)->kind == SIDES && i) {
        o->channelCount = side_at(FROM(component, p), i) == 1 ? 1 : 2;
        widen(o->name, side_names[side_at(FROM(component, p), i)]);
        return 0;
    }
    widen(o->name, i ? dir ? i == 1 ? "Kick" : "Snare" : "Key" : "Main");
    return 0;
}
static int32_t c_route(void *p, void *a, void *b) { (void)p; (void)a; (void)b; return 3; }
static int32_t c_bus_on(void *p, int32_t media, int32_t dir, int32_t i, uint8_t on) {
    struct object *o = FROM(component, p);
    need(!o->active);
    if (!media && !dir && o->kind == SPEAK) i++;
    if (!media && !dir && i) o->side = on ? o->side | 1 << (i - 1) : o->side & ~(1 << (i - 1));
    if (!media && dir) { if (!i) o->outs = 0; if (on) o->outs++; }
    return 0;
}
static int32_t c_active(void *p, uint8_t on) {
    struct object *o = FROM(component, p);
    need(o->active != on);
    o->active = on;
    if (!on && o->kind == SIDES) o->order = (int)(o->shown[2] * 2 + .5);
    if (on) { o->delay = (unsigned)(o->shown[3] * 1000 + .5) * (o->kind == HAND); memset(o->ring, 0, sizeof o->ring); memset(o->held, 0, sizeof o->held); }
    return 0;
}
static int32_t c_set(void *p, void *s) { int32_t n; struct object *o = FROM(component, p); return V(StreamV, s)->read(s, o->heard, sizeof o->heard, &n) || n != sizeof o->heard; }
static int32_t c_get(void *p, void *s) { int32_t n; struct object *o = FROM(component, p); return V(StreamV, s)->write(s, o->heard, sizeof o->heard, &n) || n != sizeof o->heard; }
static const ComponentV component_v = {component_query, component_add, component_release, c_initialize, c_terminate, c_class, c_mode, c_count, c_bus, c_route, c_bus_on, c_active, c_set, c_get};

/* ---- Processor ---- */
static int32_t p_arrange(void *p, uint64_t *in, int32_t ins, uint64_t *out, int32_t outs) { (void)p; (void)in; (void)ins; (void)out; (void)outs; return 0; }
static int32_t p_arrangement(void *p, int32_t dir, int32_t i, uint64_t *o) { if (FROM(processor, p)->kind == SPEAK && !dir) { *o = i ? 1u << 19 : 3; return 0; } if (FROM(processor, p)->kind == SIDES && !dir && i) { *o = side_at(FROM(processor, p), i) == 1 ? 1u << 19 : 3; return 0; } *o = FROM(processor, p)->kind == MULTI && dir && i == 1 ? 1u << 19 : 3; return 0; }
static int32_t p_can(void *p, int32_t size) { (void)p; return size; }
static uint32_t p_latency(void *p) { return FROM(processor, p)->delay; }
static int32_t p_setup(void *p, Setup *s) { need(!FROM(processor, p)->active); return !runs_at(s->sampleRate) || s->maxSamplesPerBlock != 256; }
static int32_t p_processing(void *p, uint8_t on) { (void)p; (void)on; return 3; }
static int32_t p_process(void *p, Data *d) {
    struct object *o = FROM(processor, p);
    int32_t n = d->numSamples;
    need(o->active && n > 0 && n <= 256 && d->outputParameterChanges && d->outputEvents);
    /* Changes take effect on the frame of each point. */
    double at[32][256];
    for (int k = 0; k < 32; k++) for (int32_t i = 0; i < n; i++) at[k][i] = -1;
    void *c = d->inputParameterChanges;
    for (int32_t i = 0; c && i < V(ChangesV, c)->getParameterCount(c); i++) {
        void *q = V(ChangesV, c)->getParameterData(c, i);
        uint32_t id = V(QueueV, q)->getParameterId(q);
        need(find(o, id) != NULL);
        for (int32_t k = 0; k < V(QueueV, q)->getPointCount(q); k++) {
            int32_t offset; double value;
            need(!V(QueueV, q)->getPoint(q, k, &offset, &value) && offset >= 0 && offset < n && value >= 0 && value <= 1);
            at[id][offset] = value;
        }
    }
    void *e = d->inputEvents;
    int32_t next = 0, events = e ? V(EventsV, e)->getEventCount(e) : 0;
    for (int32_t i = 0; i < n; i++) {
        for (int k = 0; k < 32; k++) if (at[k][i] >= 0) {
            o->heard[k] = at[k][i];
            if (o->kind == MULTI && k == 20) o->heard[1] = .25 * (1 << (int)(at[k][i] * 2 + .5));
        }
        for (; next < events; next++) {
            Event x;
            need(!V(EventsV, e)->getEvent(e, next, &x));
            if (x.sampleOffset > i) break;
            if (x.type > 1) continue;
            int key = x.type ? x.noteOff.pitch : x.noteOn.pitch;
            o->held[key] = x.type ? 0 : x.noteOn.velocity;
            /* The same key an octave higher, and the wheel with it. */
            if (o->kind == SPEAK || key + 12 > 127) continue;
            if (x.type) x.noteOff.pitch += 12; else x.noteOn.pitch += 12;
            need(!V(EventsV, d->outputEvents)->addEvent(d->outputEvents, &x));
            if (x.type) continue;
            Event cc = {.sampleOffset = x.sampleOffset, .type = 65535};
            unsigned char bytes[4] = {1, 0, (unsigned char)(x.noteOn.velocity * 127 + .5f), 0};
            memcpy(&cc.noteOn, bytes, 4);
            need(!V(EventsV, d->outputEvents)->addEvent(d->outputEvents, &cc));
        }
        if (o->kind == LISTEN) {
            need(d->numInputs == 2);
            for (int k = 0; k < 2; k++) {
                float side = d->inputs[1].channelBuffers32[k][i];
                need(o->side || side == 0);
                d->outputs[0].channelBuffers32[k][i] = d->inputs[0].channelBuffers32[k][i] + side * (float)o->heard[1];
            }
        } else if (o->kind == SPEAK) {
            need(d->numInputs == 2);
            for (int c = 0; c < 2; c++) d->outputs[0].channelBuffers32[c][i] = (float)o->held[60] + (d->inputs[0].channelBuffers32[c][i] + 2 * d->inputs[1].channelBuffers32[0][i]) * (float)o->heard[1];
        } else if (o->kind == SIDES) {
            need(d->numInputs == (o->order > 1 ? 1 : 4));
            for (int c = 0; c < 2; c++) d->outputs[0].channelBuffers32[c][i] = d->inputs[0].channelBuffers32[c][i];
            for (int32_t k = 1; k < d->numInputs; k++) {
                const Buffers *b = &d->inputs[k];
                need(b->numChannels == (side_at(o, k) == 1 ? 1 : 2));
                for (int c = 0; c < 2; c++) {
                    float side = b->channelBuffers32[c % b->numChannels][i];
                    need(o->side >> (k - 1) & 1 || side == 0);
                    d->outputs[0].channelBuffers32[c][i] += side * (float)(1 << side_at(o, k)) * (float)o->heard[1];
                }
            }
        } else if (o->kind == MULTI) {
            need(d->numOutputs == 3 && !d->numInputs);
            float level = (float)o->heard[1];
            d->outputs[0].channelBuffers32[0][i] = (float)(o->held[60] * level + o->heard[10] + 2 * o->heard[12]);
            d->outputs[0].channelBuffers32[1][i] = (float)o->heard[11];
            d->outputs[1].channelBuffers32[0][i] = o->outs > 1 ? (float)o->held[61] * level : 0;
            for (int k = 0; k < 2; k++) d->outputs[2].channelBuffers32[k][i] = o->outs > 2 ? (float)o->held[62] * level / (float)(k + 1) : 0;
        } else {
            for (int k = 0; k < 2; k++) {
                float x = d->inputs[0].channelBuffers32[k][i] * (float)(o->heard[2] * 2);
                d->outputs[0].channelBuffers32[k][i] = o->delay ? o->ring[k][o->at % o->delay] : x;
                if (o->delay) o->ring[k][o->at % o->delay] = x;
            }
            o->at++;
        }
    }
    return 0;
}
static uint32_t p_tail(void *p) { return FROM(processor, p)->kind == HAND ? 0xFFFFFFFFu : 0; }
static const ProcessorV processor_v = {processor_query, processor_add, processor_release, p_arrange, p_arrangement, p_can, p_latency, p_setup, p_processing, p_process, p_tail};

/* ---- Controller ---- */
static int32_t e_initialize(void *p, void *h) { (void)p; (void)h; abort(); }
static int32_t e_terminate(void *p) { (void)p; abort(); }
static int32_t e_follow(void *p, void *s) {
    int32_t n;
    struct object *o = FROM(controller, p);
    if (V(StreamV, s)->read(s, o->shown, sizeof o->shown, &n) || n != sizeof o->shown) return 1;
    if (o->kind == SIDES && !o->active) o->order = (int)(o->shown[2] * 2 + .5);
    return 0;
}
static int32_t e_state(void *p, void *s) { (void)p; (void)s; return 3; }
static int32_t e_count(void *p) { int n = 0; while (n < 6 && params_of[FROM(controller, p)->kind][n].name) n++; return n; }
static int32_t e_info(void *p, int32_t i, ParameterInfo *o) {
    if (i < 0 || i >= e_count(p)) return 2;
    const struct param *q = &params_of[FROM(controller, p)->kind][i];
    memset(o, 0, sizeof *o);
    o->id = q->id;
    widen(o->title, q->name);
    if (!q->steps) widen(o->units, "%");
    o->stepCount = q->steps;
    o->unitId = q->unit;
    o->flags = q->flags;
    o->defaultNormalizedValue = q->normal;
    return 0;
}
static int32_t e_text(void *p, uint32_t id, double v, uint16_t *o) {
    char text[32];
    const struct param *q = find(FROM(controller, p), id);
    if (!q) return 2;
    if (q->steps) snprintf(text, sizeof text, "%s", v >= .5 ? "Yes" : "No"); else snprintf(text, sizeof text, "%d", (int)(v * 100 + .5));
    widen(o, text);
    return 0;
}
static int32_t e_value(void *p, uint32_t id, uint16_t *s, double *o) { (void)p; (void)id; if (*s < '0' || *s > '9') return 1; *o = 0; while (*s >= '0' && *s <= '9') *o = *o * 10 + *s++ - '0'; *o /= 100; return 0; }
static double e_same(void *p, uint32_t id, double v) { (void)p; (void)id; return v; }
static double e_get(void *p, uint32_t id) { need(id < 32); return FROM(controller, p)->shown[id]; }
static int32_t e_set(void *p, uint32_t id, double v) {
    struct object *o = FROM(controller, p);
    if (!find(o, id)) return 2;
    double old = o->shown[id];
    o->shown[id] = v;
    if (o->kind == HAND && o->handler && id == 1 && v > .5 && old <= .5) {
        const HandlerV *h = V(HandlerV, o->handler);
        void *second;
        need(!h->beginEdit(o->handler, 2) && !h->performEdit(o->handler, 2, .3) && !h->performEdit(o->handler, 2, .75) && !h->endEdit(o->handler, 2));
        o->shown[2] = .75;
        need(!V(UnknownV, o->handler)->queryInterface(o->handler, handler2_id, &second));
        need(!V(Handler2V, second)->setDirty(second, 1));
        V(UnknownV, second)->release(second);
    }
    if (o->kind == SIDES && id == 2 && !o->active) o->order = (int)(v * 2 + .5);
    if (o->kind == SIDES && o->handler && id == 2 && v != old) need(!V(HandlerV, o->handler)->restartComponent(o->handler, 1 << 1));
    if (o->kind == HAND && o->handler && id == 3 && v != old) need(!V(HandlerV, o->handler)->restartComponent(o->handler, 1 << 3));
    return 0;
}
static int32_t e_handler(void *p, void *h) { FROM(controller, p)->handler = h; return 0; }
static void *e_view(void *p, const char *n) { (void)p; (void)n; return NULL; }
static const ControllerV controller_v = {controller_query, controller_add, controller_release, e_initialize, e_terminate, e_follow, e_state, e_state, e_count, e_info, e_text, e_value, e_same, e_same, e_get, e_set, e_handler, e_view};

static int32_t u_count(void *p) { (void)p; return 2; }
static int32_t u_unit(void *p, int32_t i, UnitInfo *o) {
    (void)p;
    memset(o, 0, sizeof *o);
    o->id = i ? 7 : 0;
    o->parent = i ? 0 : -1;
    o->programs = i ? -1 : 5;
    widen(o->name, i ? "Voice" : "Root");
    return i > 1;
}
static int32_t u_lists(void *p) { (void)p; return 1; }
static int32_t u_list(void *p, int32_t i, ListInfo *o) { (void)p; memset(o, 0, sizeof *o); o->id = 5; o->count = 3; widen(o->name, "Factory"); return i; }
static int32_t u_program(void *p, int32_t list, int32_t i, uint16_t *o) { (void)p; static const char *const names[] = {"Soft", "Medium", "Full"}; if (list != 5 || i < 0 || i > 2) return 2; widen(o, names[i]); return 0; }
static int32_t u_about(void *p, int32_t list, int32_t i, const char *what, uint16_t *o) { (void)p; (void)list; (void)i; (void)what; (void)o; return 1; }
static int32_t u_has(void *p, int32_t list, int32_t i) { (void)p; (void)list; (void)i; return 1; }
static int32_t u_pitch(void *p, int32_t list, int32_t i, int16_t pitch, uint16_t *o) { (void)p; (void)list; (void)i; (void)pitch; (void)o; return 1; }
static int32_t u_selected(void *p) { (void)p; return 0; }
static int32_t u_select(void *p, int32_t unit) { (void)p; return unit != 0 && unit != 7; }
static int32_t u_by_bus(void *p, int32_t media, int32_t dir, int32_t bus, int32_t channel, int32_t *unit) { (void)p; (void)media; (void)dir; (void)bus; (void)channel; (void)unit; return 1; }
static int32_t u_data(void *p, int32_t list, int32_t i, void *data) { (void)p; (void)list; (void)i; (void)data; return 3; }
static const UnitsV units_v = {units_query, units_add, units_release, u_count, u_unit, u_lists, u_list, u_program, u_about, u_has, u_pitch, u_selected, u_select, u_by_bus, u_data};
static int32_t m_get(void *p, int32_t bus, int16_t channel, int16_t cc, uint32_t *id) {
    (void)p;
    need(!bus && channel >= 0 && channel < 16);
    *id = cc == 1 ? 10 : cc == 129 ? 11 : 12;
    return channel || (cc != 1 && cc != 128 && cc != 129);
}
static const MapV map_v = {map_query, map_add, map_release, m_get};

/* ---- Factory ---- */
static int32_t f_query(void *p, const uid id, void **out);
static uint32_t f_refs(void *p) { (void)p; return 1; }
static int32_t f_info(void *p, FactoryInfo *o) { (void)p; memset(o, 0, sizeof *o); strcpy(o->vendor, "TrackCraft"); return 0; }
static int32_t f_count(void *p) { (void)p; return KINDS; }
static int32_t f_class(void *p, int32_t i, ClassInfo *o) {
    (void)p;
    if (i < 0 || i >= KINDS) return 2;
    memset(o, 0, sizeof *o);
    memcpy(o->cid, class_ids[i], 16);
    strcpy(o->category, "Audio Module Class");
    strcpy(o->name, class_names[i]);
    return 0;
}
static int32_t f_class2(void *p, int32_t i, ClassInfo2 *o) {
    ClassInfo first;
    if (f_class(p, i, &first)) return 2;
    memset(o, 0, sizeof *o);
    memcpy(o, &first, sizeof first);
    strcpy(o->subCategories, i == MULTI || i == SPEAK ? "Instrument|Synth" : "Fx");
    return 0;
}
static int32_t f_create(void *p, const char *cid, const char *id, void **out) {
    (void)p;
    for (int i = 0; i < KINDS; i++) {
        if (memcmp(cid, class_ids[i], 16)) continue;
        struct object *o = calloc(1, sizeof *o);
        o->component = &component_v; o->processor = &processor_v; o->controller = &controller_v; o->units = &units_v; o->map = &map_v;
        o->kind = (enum kind)i;
        o->refs = 1;
        for (int k = 0; k < 6; k++) if (params_of[i][k].name) o->heard[params_of[i][k].id] = o->shown[params_of[i][k].id] = params_of[i][k].normal;
        int32_t code = query(o, (const uint8_t *)id, out);
        release(o);
        return code;
    }
    return -1;
}
static const FactoryV factory_v = {f_query, f_refs, f_refs, f_info, f_count, f_class, f_create, f_class2};
static const FactoryV *factory = &factory_v;
static int32_t f_query(void *p, const uid id, void **out) {
    (void)p;
    *out = NULL;
    if (memcmp(id, unknown_id, 16) && memcmp(id, factory_id, 16) && memcmp(id, factory2_id, 16)) return -1;
    *out = &factory;
    return 0;
}
EXPORT uint8_t ModuleEntry(void *library) { return library != NULL; }
EXPORT uint8_t ModuleExit(void) { return 1; }
EXPORT void *GetPluginFactory(void) { return &factory; }
