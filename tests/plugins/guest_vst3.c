/* SPDX-License-Identifier: GPL-3.0-or-later
 * Synthetic VST3 plugins for the rest of what a host may offer: an instrument
 * of two parts with programs, names of keys, exclusive messages and notes that
 * move in ways of its own, an effect that only works in 64 bits, one that asks
 * for things, and one that tells where the song is. What a controller is told
 * is written down in its state, for a test to read. Component and controller
 * are one object. The host contract is checked with a crash. */
#include "vst3_abi.h"

enum kind { PARTS, DOUBLES, ASKS, PLACE, KINDS };
#define ID(n) UID(0x54524143u, 0x4B475545u, 0x53540000u, n)
static const uid class_ids[KINDS] = {ID(1u), ID(2u), ID(3u), ID(4u)};
static const char *const class_names[KINDS] = {"Parts", "Doubles", "Asks", "Place"};
static const uid units_id = UID(0x3D4BD6B5u, 0x913A4FD2u, 0xA886E768u, 0xA5EB92C1u), listener_id = UID(0x0F194781u, 0x8D984ADAu, 0xBBA0C1EFu, 0xC011D8D0u),
    automation_id = UID(0xB4E8287Fu, 0x1BB346AAu, 0x83A46667u, 0x68937BABu), feel_id = UID(0xB7F8F859u, 0x41234872u, 0x91169581u, 0x4F3721A3u),
    physical_id = UID(0xB03078FFu, 0x94D24AC8u, 0x90CCD303u, 0xD4133324u), about_id = UID(0xD6CE2FFCu, 0xEFAF4B8Cu, 0x9E74F1BBu, 0x12DA44B4u),
    handler3_id = UID(0x69F11617u, 0xD26B400Du, 0xA4B6B964u, 0x7B6EBBABu), target_id = UID(0x3CDF2E75u, 0x85D34144u, 0xBF86D36Bu, 0xD7C4894Du),
    unit_handler_id = UID(0x4B5147F8u, 0x4654486Bu, 0x8DAB30BAu, 0x163A3C56u), unit_handler2_id = UID(0xF89F8CDFu, 0x699E4BA5u, 0x96AAC9A4u, 0x81452B01u),
    support_id = UID(0x4FB58B9Eu, 0x9EAA4E0Fu, 0xAB361C1Cu, 0xCCB56FEAu), menu_id = UID(0x2E93C863u, 0x0C9C4588u, 0x97DBECF5u, 0xAD17817Du);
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
typedef struct { BASE int32_t (*setChannelContextInfos)(void *, void *); } ListenerV;
typedef struct { BASE int32_t (*setAutomationState)(void *, int32_t); } AutomationV;
typedef struct { uint32_t typeId; uint16_t title[128], shortTitle[128], units[128]; int32_t unitId; double normal, least, most; int32_t steps; uint32_t param; int32_t flags; } FeelInfo;
typedef struct { BASE
    int32_t (*getNoteExpressionCount)(void *, int32_t, int16_t);
    int32_t (*getNoteExpressionInfo)(void *, int32_t, int16_t, int32_t, FeelInfo *);
    int32_t (*getNoteExpressionStringByValue)(void *, int32_t, int16_t, uint32_t, double, uint16_t *);
    int32_t (*getNoteExpressionValueByString)(void *, int32_t, int16_t, uint32_t, const uint16_t *, double *);
} FeelV;
typedef struct { uint32_t count; struct { uint32_t physical, expression; } *map; } PhysicalList;
typedef struct { BASE int32_t (*getPhysicalUIMapping)(void *, int32_t, int16_t, PhysicalList *); } PhysicalV;
typedef struct { BASE int32_t (*getFileName)(void *, uint16_t *); void *(*getAttributes)(void *); } AboutV;
typedef struct { uint16_t name[128]; int32_t tag, flags; } Item;
typedef struct { BASE void *(*createContextMenu)(void *, void *, const uint32_t *); } Handler3V;
typedef struct { BASE int32_t (*executeMenuItem)(void *, int32_t); } TargetV;
typedef struct { BASE
    int32_t (*getItemCount)(void *);
    int32_t (*getItem)(void *, int32_t, Item *, void **);
    int32_t (*addItem)(void *, const Item *, void *);
    int32_t (*removeItem)(void *, const Item *, void *);
    int32_t (*popup)(void *, int32_t, int32_t);
} MenuV;
typedef struct { BASE int32_t (*notifyUnitSelection)(void *, int32_t); int32_t (*notifyProgramListChange)(void *, int32_t, int32_t); } UnitHandlerV;
typedef struct { BASE int32_t (*notifyUnitByBusChange)(void *); } UnitHandler2V;
typedef struct { BASE int32_t (*isPlugInterfaceSupported)(void *, const uid); } SupportV;

struct param { uint32_t id; const char *name; int32_t steps, unit, flags; double normal; };
#define AUTOMATE 1
#define PROGRAM (1 << 15)
#define MOST 5
static const struct param params_of[KINDS][MOST] = {
    [PARTS] = {{1, "Low program", 2, 1, AUTOMATE | PROGRAM, 0}, {2, "High program", 3, 2, AUTOMATE | PROGRAM, 1}, {3, "Send", 10, 0, AUTOMATE, 0}},
    [DOUBLES] = {{1, "Level", 0, 0, AUTOMATE, .5}, {2, "Length", 0, 0, AUTOMATE, 0}},
    [ASKS] = {{1, "Ask", 20, 0, AUTOMATE, 0}, {2, "Level", 0, 0, AUTOMATE, .5}, {3, "Off", 1, 0, AUTOMATE | 1 << 16, 0}, {4, "Delay", 0, 0, AUTOMATE, 0}},
    [PLACE] = {{1, "What", 20, 0, AUTOMATE, 0}},
};
struct saved { double values[8]; char text[4096]; };
struct object {
    const ComponentV *component; const ProcessorV *processor; const ControllerV *controller; const UnitsV *units;
    const ListenerV *listener; const AutomationV *automation; const FeelV *feel; const PhysicalV *physical; const TargetV *target;
    enum kind kind;
    int refs, ready, active, unit, extra, outs;
    void *handler;
    struct saved heard, shown;
    double rate;
    float held[128], slide[128], press[128], tune[128];
    unsigned delay, at;
    float ring[2][1001];
    uint8_t echo[1 << 16];
};
#define FROM(field, p) ((struct object *)((char *)(p) - offsetof(struct object, field)))
static int32_t query(struct object *o, const uid id, void **out) {
    *out = NULL;
#define IS(x) !memcmp(id, x, 16)
    if (IS(unknown_id) || IS(base_id) || IS(component_id)) *out = &o->component;
    if (IS(processor_id)) *out = &o->processor;
    if (IS(controller_id)) *out = &o->controller;
    if (o->kind == PARTS && IS(units_id)) *out = &o->units;
    if (o->kind == PARTS && IS(feel_id)) *out = &o->feel;
    if (o->kind == PARTS && IS(physical_id)) *out = &o->physical;
    if (o->kind == ASKS && IS(listener_id)) *out = &o->listener;
    if (o->kind == ASKS && IS(automation_id)) *out = &o->automation;
    if (o->kind == ASKS && IS(target_id)) *out = &o->target;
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
REFS(component) REFS(processor) REFS(controller) REFS(units) REFS(listener) REFS(automation) REFS(feel) REFS(physical) REFS(target)
static void widen(uint16_t *to, const char *from) { while ((*to++ = (unsigned char)*from++)) {} }
static void narrow(char *to, const uint16_t *from) { while ((*to++ = (char)*from++)) {} }
static void note_down(struct object *o, const char *text) {
    size_t have = strlen(o->shown.text);
    snprintf(o->shown.text + have, sizeof o->shown.text - have, "%s;", text);
}
static const struct param *find(struct object *o, uint32_t id) {
    for (int i = 0; i < MOST; i++) if (params_of[o->kind][i].name && params_of[o->kind][i].id == id) return &params_of[o->kind][i];
    return NULL;
}

/* ---- Component ---- */
static int32_t c_initialize(void *p, void *h) {
    struct object *o = FROM(component, p);
    void *s;
    need(!o->ready && h);
    /* The host knows which parts of a plugin it has a use for. */
    need(!V(UnknownV, h)->queryInterface(h, support_id, &s));
    need(!V(SupportV, s)->isPlugInterfaceSupported(s, units_id) && !V(SupportV, s)->isPlugInterfaceSupported(s, physical_id));
    need(V(SupportV, s)->isPlugInterfaceSupported(s, menu_id) == 1);
    V(UnknownV, s)->release(s);
    o->ready = 1;
    return 0;
}
static int32_t c_terminate(void *p) { struct object *o = FROM(component, p); need(o->ready); o->ready = 0; return 0; }
static int32_t c_class(void *p, uid id) { (void)p; (void)id; return 1; }
static int32_t c_mode(void *p, int32_t m) { (void)p; (void)m; return 3; }
static int32_t c_count(void *p, int32_t media, int32_t dir) {
    struct object *o = FROM(component, p);
    if (media) return o->kind == PARTS;
    return o->kind == PARTS && !dir ? 0 : dir ? 1 + o->extra : 1;
}
static int32_t c_bus(void *p, int32_t media, int32_t dir, int32_t i, BusInfo *o) {
    if (i >= c_count(p, media, dir)) return 2;
    memset(o, 0, sizeof *o);
    o->mediaType = media;
    o->direction = dir;
    o->channelCount = media ? 16 : 2;
    o->busType = i > 0;
    widen(o->name, i ? "Extra" : "Main");
    return 0;
}
static int32_t c_route(void *p, void *a, void *b) { (void)p; (void)a; (void)b; return 3; }
static int32_t c_bus_on(void *p, int32_t media, int32_t dir, int32_t i, uint8_t on) { (void)media; (void)dir; (void)i; (void)on; need(!FROM(component, p)->active); return 0; }
static int32_t c_active(void *p, uint8_t on) {
    struct object *o = FROM(component, p);
    need(o->active != on);
    o->active = on;
    if (on) {
        o->delay = o->kind == ASKS ? (unsigned)(o->shown.values[4] * 1000 + .5) : 0;
        o->at = 0;
        o->outs = 1 + o->extra;
        memset(o->ring, 0, sizeof o->ring);
        memset(o->held, 0, sizeof o->held);
    }
    return 0;
}
/* What a stream says about itself is written down as well. */
static void about(struct object *o, void *s, const char *what) {
    void *a;
    uint16_t name[128];
    char text[256], word[128] = "nothing";
    if (o->kind != ASKS) return;
    need(!V(UnknownV, s)->queryInterface(s, about_id, &a));
    void *list = V(AboutV, a)->getAttributes(a);
    need(list != NULL);
    if (!V(AttributesV, list)->getString(list, "StateType", name, sizeof name)) narrow(word, name);
    V(UnknownV, a)->release(a);
    snprintf(text, sizeof text, "%s for %s", what, word);
    note_down(o, text);
}
static int32_t c_set(void *p, void *s) {
    int32_t n;
    struct object *o = FROM(component, p);
    int32_t code = V(StreamV, s)->read(s, &o->heard, sizeof o->heard, &n) || n != sizeof o->heard;
    if (!code) o->shown = o->heard;
    about(o, s, "loaded");
    return code;
}
static int32_t c_get(void *p, void *s) {
    int32_t n;
    struct object *o = FROM(component, p);
    about(o, s, "saved");
    memcpy(o->heard.text, o->shown.text, sizeof o->heard.text);
    return V(StreamV, s)->write(s, &o->heard, sizeof o->heard, &n) || n != sizeof o->heard;
}
static const ComponentV component_v = {component_query, component_add, component_release, c_initialize, c_terminate, c_class, c_mode, c_count, c_bus, c_route, c_bus_on, c_active, c_set, c_get};

/* ---- Processor ---- */
static int32_t p_arrange(void *p, uint64_t *in, int32_t ins, uint64_t *out, int32_t outs) { (void)p; (void)in; (void)ins; (void)out; (void)outs; return 0; }
static int32_t p_arrangement(void *p, int32_t dir, int32_t i, uint64_t *o) { (void)p; (void)dir; (void)i; *o = 3; return 0; }
static int32_t p_can(void *p, int32_t size) { return FROM(processor, p)->kind == DOUBLES ? !size : size; }
static uint32_t p_latency(void *p) { return FROM(processor, p)->delay; }
static int32_t p_setup(void *p, Setup *s) { struct object *o = FROM(processor, p); need(!o->active && s->symbolicSampleSize == (o->kind == DOUBLES)); o->rate = s->sampleRate; return !runs_at(s->sampleRate); }
static int32_t p_processing(void *p, uint8_t on) { (void)p; (void)on; return 3; }
static double place(const Context *c, int what) {
    switch (what) {
        case 0: return c->tempo;
        case 1: return c->timeSigNumerator;
        case 2: return c->timeSigDenominator;
        case 3: return c->projectTimeMusic;
        case 4: return c->barPositionMusic;
        case 5: return c->cycleStartMusic;
        case 6: return c->cycleEndMusic;
        case 7: return (double)c->projectTimeSamples / 1000;
        case 8: return c->state >> 1 & 1;
        case 9: return c->state >> 2 & 1;
        /* Everything that is filled in says so. */
        default: return (c->state & (1 << 9 | 1 << 10 | 1 << 11 | 1 << 13)) == (1 << 9 | 1 << 10 | 1 << 11 | 1 << 13);
    }
}
static void message(struct object *o, Data *d, const Event *from) {
    uint32_t n = from->data.size;
    need(from->data.type == 0 && n >= 2 && n <= sizeof o->echo && from->data.bytes[0] == 0xf0 && from->data.bytes[n - 1] == 0xf7);
    memcpy(o->echo, from->data.bytes, n);
    for (uint32_t i = 1; i + 1 < n; i++) o->echo[i] = (o->echo[i] + 1) & 127;
    Event back = *from;
    back.data.bytes = o->echo;
    V(EventsV, d->outputEvents)->addEvent(d->outputEvents, &back);
    memset(o->echo, 0, n);
}
static int32_t p_process(void *p, Data *d) {
    struct object *o = FROM(processor, p);
    int32_t n = d->numSamples;
    need(o->active && n > 0 && n <= 256 && d->outputParameterChanges && d->outputEvents);
    need(d->symbolicSampleSize == (o->kind == DOUBLES) && d->numOutputs == o->outs);
    double at[8][256];
    for (int k = 0; k < 8; k++) for (int32_t i = 0; i < n; i++) at[k][i] = -1;
    void *c = d->inputParameterChanges;
    for (int32_t i = 0; c && i < V(ChangesV, c)->getParameterCount(c); i++) {
        void *q = V(ChangesV, c)->getParameterData(c, i);
        uint32_t id = V(QueueV, q)->getParameterId(q);
        need(find(o, id) != NULL);
        for (int32_t k = 0; k < V(QueueV, q)->getPointCount(q); k++) {
            int32_t offset; double value;
            need(!V(QueueV, q)->getPoint(q, k, &offset, &value) && offset >= 0 && offset < n);
            at[id][offset] = value;
        }
    }
    void *e = d->inputEvents;
    int32_t next = 0, events = e ? V(EventsV, e)->getEventCount(e) : 0;
    /* Channels that are silent say so, and only those. */
    for (int k = 0; d->numInputs && k < 2; k++) {
        int silent = 1;
        for (int32_t i = 0; i < n; i++)
            silent &= o->kind == DOUBLES ? ((double **)d->inputs[0].channelBuffers32)[k][i] == 0 : d->inputs[0].channelBuffers32[k][i] == 0;
        need((d->inputs[0].silenceFlags >> k & 1) == (unsigned)silent);
    }
    for (int32_t i = 0; i < n; i++) {
        for (int k = 0; k < 8; k++) if (at[k][i] >= 0) o->heard.values[k] = at[k][i];
        for (; next < events; next++) {
            Event x;
            need(!V(EventsV, e)->getEvent(e, next, &x));
            if (x.sampleOffset > i) break;
            if (x.type == 2) message(o, d, &x);
            if (x.type == 0) { int k = x.noteOn.pitch; need(x.noteOn.noteId == k); o->held[k] = x.noteOn.velocity; o->slide[k] = o->press[k] = 0; o->tune[k] = .5f; }
            if (x.type == 1) o->held[x.noteOff.pitch] = 0;
            /* Pressure has a kind of its own, so it does not come as such. */
            need(x.type != 3);
            if (x.type == 4) {
                need(x.expression.noteId >= 0 && x.expression.noteId < 128);
                float *to = x.expression.typeId == 100001 ? o->press : x.expression.typeId == 100002 ? o->slide : x.expression.typeId == 2 ? o->tune : NULL;
                need(to != NULL);
                to[x.expression.noteId] = (float)x.expression.value;
            }
        }
        if (o->kind == PARTS) {
            float **out = d->outputs[0].channelBuffers32;
            out[0][i] = o->held[60] * (1 + o->press[60]);
            out[1][i] = o->held[60] * (1 + o->slide[60]) + (o->held[60] > 0 ? o->tune[60] - .5f : 0);
        } else if (o->kind == DOUBLES) {
            double **in = (double **)d->inputs[0].channelBuffers32, **out = (double **)d->outputs[0].channelBuffers32;
            for (int k = 0; k < 2; k++) out[k][i] = in[k][i] * o->heard.values[1] * 2;
        } else if (o->kind == PLACE) {
            for (int k = 0; k < 2; k++) d->outputs[0].channelBuffers32[k][i] = (float)(place(d->processContext, (int)(o->heard.values[1] * 20 + .5)) / 1000);
        } else {
            for (int k = 0; k < 2; k++) {
                float x = d->inputs[0].channelBuffers32[k][i];
                if (o->delay) { float y = o->ring[k][o->at % o->delay]; o->ring[k][o->at % o->delay] = x; x = y; }
                /* Switched off it is as late as ever. */
                d->outputs[0].channelBuffers32[k][i] = o->heard.values[3] > .5 ? x : x * (float)(o->heard.values[2] * 2);
                if (o->outs > 1) d->outputs[1].channelBuffers32[k][i] = x;
            }
            o->at++;
        }
    }
    for (; next < events; next++) { Event x; need(!V(EventsV, e)->getEvent(e, next, &x)); if (x.type == 2) message(o, d, &x); }
    if (o->kind == PARTS && o->heard.values[3] > 0) {
        Event x = {.sampleOffset = 7 < n ? 7 : 0, .type = 2};
        uint32_t size = o->heard.values[3] > .9 ? 1 << 16 | 1 : 5;
        uint8_t *big = calloc(1, size);
        big[0] = 0xf0; big[1] = 9; big[size - 1] = 0xf7;
        x.data.size = size; x.data.bytes = big;
        need(V(EventsV, d->outputEvents)->addEvent(d->outputEvents, &x) == (size > 1 << 16));
        free(big);
        o->heard.values[3] = 0;
    }
    if (o->kind == DOUBLES && d->inputs[0].silenceFlags == 3) {
        /* A channel that is called silent is, whatever is left in it. */
        for (int32_t i = 0; i < n; i++) ((double **)d->outputs[0].channelBuffers32)[0][i] = 9;
        d->outputs[0].silenceFlags = 3;
    }
    return 0;
}
static uint32_t p_tail(void *p) { struct object *o = FROM(processor, p); return o->kind == DOUBLES ? (uint32_t)(o->heard.values[2] * o->rate + .5) : 0; }
static const ProcessorV processor_v = {processor_query, processor_add, processor_release, p_arrange, p_arrangement, p_can, p_latency, p_setup, p_processing, p_process, p_tail};

/* ---- Controller ---- */
static int32_t e_initialize(void *p, void *h) { (void)p; (void)h; abort(); }
static int32_t e_terminate(void *p) { (void)p; abort(); }
static int32_t e_follow(void *p, void *s) { (void)p; (void)s; return 0; }
static int32_t e_state(void *p, void *s) { (void)p; (void)s; return 3; }
static int32_t e_count(void *p) { int n = 0; while (n < MOST && params_of[FROM(controller, p)->kind][n].name) n++; return n; }
static int32_t e_info(void *p, int32_t i, ParameterInfo *o) {
    struct object *s = FROM(controller, p);
    if (i < 0 || i >= e_count(p)) return 2;
    const struct param *q = &params_of[s->kind][i];
    memset(o, 0, sizeof *o);
    o->id = q->id;
    widen(o->title, s->kind == ASKS && q->id == 2 && s->unit ? "Loudness" : q->name);
    o->stepCount = q->steps;
    o->unitId = q->unit;
    o->flags = q->flags;
    o->defaultNormalizedValue = q->normal;
    return 0;
}
static int32_t e_text(void *p, uint32_t id, double v, uint16_t *o) { char text[32]; (void)p; (void)id; snprintf(text, sizeof text, "%d", (int)(v * 100 + .5)); widen(o, text); return 0; }
static int32_t e_value(void *p, uint32_t id, uint16_t *s, double *o) { (void)p; (void)id; (void)s; (void)o; return 1; }
static double e_same(void *p, uint32_t id, double v) { (void)p; (void)id; return v; }
static double e_get(void *p, uint32_t id) { need(id < 8); return FROM(controller, p)->shown.values[id]; }
static void menu(struct object *o) {
    void *h, *m, *target;
    uint32_t id = 2;
    Item item;
    need(!V(UnknownV, o->handler)->queryInterface(o->handler, handler3_id, &h));
    m = V(Handler3V, h)->createContextMenu(h, NULL, &id);
    need(m != NULL);
    const MenuV *v = V(MenuV, m);
    /* The program's own entries come first. The third one is done at once. */
    need(v->getItemCount(m) == 5 && !v->getItem(m, 2, &item, &target) && target);
    need(!V(TargetV, target)->executeMenuItem(target, item.tag));
    static const struct { const char *name; int32_t tag, flags; } mine[] = {{"Reset it", 5, 0}, {"", 0, 1}, {"Deeper", 0, 10}, {"Ticked", 6, 4}, {"Not now", 7, 2}, {"", 0, 17}, {"Gone", 8, 0}};
    for (int i = 0; i < 7; i++) {
        memset(&item, 0, sizeof item);
        widen(item.name, mine[i].name);
        item.tag = mine[i].tag;
        item.flags = mine[i].flags;
        need(!v->addItem(m, &item, &o->target));
    }
    need(!v->removeItem(m, &item, &o->target) && v->removeItem(m, &item, &o->target) == 1);
    need(v->getItemCount(m) == 11 && !v->popup(m, 3, 4));
    v->release(m);
    V(UnknownV, h)->release(h);
}
static void ask(struct object *o, int what) {
    const HandlerV *h = V(HandlerV, o->handler);
    void *u;
    switch (what) {
        /* Values, titles, names of ports, another port, programs, a menu. */
        case 1: o->shown.values[2] = .25; need(!h->restartComponent(o->handler, 1 << 2)); break;
        case 2: o->unit = 1; need(!h->restartComponent(o->handler, 1 << 4)); break;
        case 3: o->extra = 1; need(!h->restartComponent(o->handler, 1 << 1)); break;
        case 4: menu(o); break;
        case 5:
            need(!V(UnknownV, o->handler)->queryInterface(o->handler, unit_handler_id, &u));
            need(!V(UnitHandlerV, u)->notifyUnitSelection(u, 0) && !V(UnitHandlerV, u)->notifyProgramListChange(u, 1, -1));
            V(UnknownV, u)->release(u);
            need(!V(UnknownV, o->handler)->queryInterface(o->handler, unit_handler2_id, &u));
            need(!V(UnitHandler2V, u)->notifyUnitByBusChange(u));
            V(UnknownV, u)->release(u);
            break;
        case 6: need(!h->beginEdit(o->handler, 2) && !h->performEdit(o->handler, 2, .75) && !h->endEdit(o->handler, 2)); o->shown.values[2] = .75; break;
        default: break;
    }
}
static int32_t e_set(void *p, uint32_t id, double v) {
    struct object *o = FROM(controller, p);
    if (!find(o, id)) return 2;
    double old = o->shown.values[id];
    o->shown.values[id] = v;
    if (o->kind != ASKS || v == old || !o->handler) return 0;
    if (id == 1) ask(o, (int)(v * 20 + .5));
    if (id == 4) need(!V(HandlerV, o->handler)->restartComponent(o->handler, 1 << 3));
    return 0;
}
static int32_t e_handler(void *p, void *h) { FROM(controller, p)->handler = h; return 0; }
#ifdef VIEW
#include "guest_view.h"
#include "guest_view_vst3.h"
#else
static void *e_view(void *p, const char *n) { (void)p; (void)n; return NULL; }
#endif
static const ControllerV controller_v = {controller_query, controller_add, controller_release, e_initialize, e_terminate, e_follow, e_state, e_state, e_count, e_info, e_text, e_value, e_same, e_same, e_get, e_set, e_handler, e_view};

/* ---- What the controller is told ---- */
static int32_t l_set(void *p, void *list) {
    const AttributesV *a = V(AttributesV, list);
    uint16_t name[128] = {0};
    char text[512], word[128];
    int64_t length = -1, color = -1, spot = -1;
    a->getInt(list, "channel name length", &length);
    a->getString(list, "channel name", name, sizeof name);
    a->getInt(list, "channel color", &color);
    a->getInt(list, "channel plugin location", &spot);
    narrow(word, name);
    snprintf(text, sizeof text, "track %s, %d, %llx, %d", word, (int)length, (unsigned long long)color, (int)spot);
    note_down(FROM(listener, p), text);
    return 0;
}
static const ListenerV listener_v = {listener_query, listener_add, listener_release, l_set};
static int32_t a_set(void *p, int32_t how) { char text[32]; snprintf(text, sizeof text, "automation %d", how); note_down(FROM(automation, p), text); return 0; }
static const AutomationV automation_v = {automation_query, automation_add, automation_release, a_set};
static int32_t t_do(void *p, int32_t tag) { char text[32]; snprintf(text, sizeof text, "chosen %d", tag); note_down(FROM(target, p), text); return tag == 7; }
static const TargetV target_v = {target_query, target_add, target_release, t_do};

/* ---- Notes that move ---- */
static int32_t x_count(void *p, int32_t bus, int16_t channel) { (void)p; (void)bus; (void)channel; return 3; }
static int32_t x_info(void *p, int32_t bus, int16_t channel, int32_t i, FeelInfo *o) {
    (void)p; (void)bus; (void)channel;
    if (i < 0 || i > 2) return 2;
    memset(o, 0, sizeof *o);
    o->typeId = i == 2 ? 2 : 100001u + (uint32_t)i;
    o->most = 1;
    return 0;
}
static int32_t x_text(void *p, int32_t bus, int16_t channel, uint32_t id, double v, uint16_t *o) { (void)p; (void)bus; (void)channel; (void)id; (void)v; (void)o; return 3; }
static int32_t x_value(void *p, int32_t bus, int16_t channel, uint32_t id, const uint16_t *s, double *o) { (void)p; (void)bus; (void)channel; (void)id; (void)s; (void)o; return 3; }
static const FeelV feel_v = {feel_query, feel_add, feel_release, x_count, x_info, x_text, x_value};
static int32_t y_map(void *p, int32_t bus, int16_t channel, PhysicalList *o) {
    (void)p;
    need(!bus && !channel);
    for (uint32_t i = 0; i < o->count; i++) o->map[i].expression = o->map[i].physical == 2 ? 100001 : o->map[i].physical == 1 ? 100002 : UINT32_MAX;
    return 0;
}
static const PhysicalV physical_v = {physical_query, physical_add, physical_release, y_map};

/* ---- Units: a root and two parts, each with programs of its own ---- */
static int32_t u_count(void *p) { (void)p; return 3; }
static int32_t u_unit(void *p, int32_t i, UnitInfo *o) {
    static const char *const names[] = {"Root", "Low", "High"};
    (void)p;
    if (i < 0 || i > 2) return 2;
    memset(o, 0, sizeof *o);
    o->id = i;
    o->parent = i ? 0 : -1;
    o->programs = i ? 50 + i : -1;
    widen(o->name, names[i]);
    return 0;
}
static int32_t u_lists(void *p) { (void)p; return 2; }
static int32_t u_list(void *p, int32_t i, ListInfo *o) { (void)p; if (i < 0 || i > 1) return 2; memset(o, 0, sizeof *o); o->id = 51 + i; o->count = 3 + i; widen(o->name, i ? "Leads" : "Basses"); return 0; }
static int32_t u_program(void *p, int32_t list, int32_t i, uint16_t *o) { char text[32]; (void)p; if (list < 51 || list > 52 || i < 0 || i > list - 49) return 2; snprintf(text, sizeof text, "%s %d", list == 51 ? "Bass" : "Lead", i + 1); widen(o, text); return 0; }
static int32_t u_about(void *p, int32_t list, int32_t i, const char *what, uint16_t *o) { (void)p; (void)list; (void)i; (void)what; (void)o; return 1; }
static int32_t u_has(void *p, int32_t list, int32_t i) { (void)p; (void)i; return list != 51; }
static int32_t u_pitch(void *p, int32_t list, int32_t i, int16_t pitch, uint16_t *o) { (void)p; need(list == 51); if (pitch != 36) return 1; char text[32]; snprintf(text, sizeof text, "Thump %d", i + 1); widen(o, text); return 0; }
static int32_t u_selected(void *p) { return FROM(units, p)->unit; }
static int32_t u_select(void *p, int32_t unit) { FROM(units, p)->unit = unit; return 0; }
static int32_t u_by_bus(void *p, int32_t media, int32_t dir, int32_t bus, int32_t channel, int32_t *unit) { (void)p; need(media == 1 && !dir && !bus); *unit = channel < 8 ? 1 : 2; return 0; }
static int32_t u_data(void *p, int32_t list, int32_t i, void *data) { (void)p; (void)list; (void)i; (void)data; return 3; }
static const UnitsV units_v = {units_query, units_add, units_release, u_count, u_unit, u_lists, u_list, u_program, u_about, u_has, u_pitch, u_selected, u_select, u_by_bus, u_data};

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
    strcpy(o->subCategories, i == PARTS ? "Instrument|Synth" : "Fx");
    return 0;
}
static int32_t f_create(void *p, const char *cid, const char *id, void **out) {
    (void)p;
    for (int i = 0; i < KINDS; i++) {
        if (memcmp(cid, class_ids[i], 16)) continue;
        struct object *o = calloc(1, sizeof *o);
        o->component = &component_v; o->processor = &processor_v; o->controller = &controller_v; o->units = &units_v; o->listener = &listener_v;
        o->automation = &automation_v; o->feel = &feel_v; o->physical = &physical_v; o->target = &target_v;
        o->kind = (enum kind)i;
        o->refs = 1;
        for (int k = 0; k < MOST; k++) if (params_of[i][k].name) o->heard.values[params_of[i][k].id] = o->shown.values[params_of[i][k].id] = params_of[i][k].normal;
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
