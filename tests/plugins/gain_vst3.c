/* SPDX-License-Identifier: GPL-3.0-or-later
 * Synthetic stereo gain used by the native plugin host tests, written against
 * the binary VST3 interface. The processor and controller are separate objects
 * that exchange a host message, or one object with -DSINGLE. -DCRASH aborts and
 * -DHANG spins once the normalized gain is above 0.75. -DSYNTH=0 makes an
 * instrument without audio input: every held key adds its velocity times the
 * gain on the left, and that times key / 128 on the right. It keeps its keys
 * when it is deactivated. -DSYNTH=1 adds a mono audio input. With -DFEEL=1 its
 * keys follow note expressions: tuning moves the key, volume and pressure set
 * its level, pan turns down the other side, and brightness above a half adds as
 * much to both. With -DFEEL=2 bend, pressure and brightness are parameters of
 * each channel instead, found through the MIDI mapping. -DEDITOR adds an
 * editor, see editor.h. Between the points of a parameter queue the gain moves
 * in straight lines, as the format defines it. */
#include "vst3_abi.h"
static const uid effect_class = UID(0x54524143u, 0x4B435241u, 0x46540001u, 0x1u), edit_class = UID(0x54524143u, 0x4B435241u, 0x46540001u, 0x2u);
#ifdef SYNTH
#define INPUTS SYNTH
#else
#define INPUTS 2
#endif
#ifndef LAYOUT_ONLY
#define V(type, p) (*(const type *const *)(p))
#ifndef FEEL
#define FEEL 0
#endif
static const uid feel_id = UID(0xB7F8F859u, 0x41234872u, 0x91169581u, 0x4F3721A3u), map_id = UID(0xDF0FF9F7u, 0x49B74669u, 0xB63AB732u, 0x7ADBF5E5u);
typedef struct { uint32_t typeId; uint16_t title[128], shortTitle[128], units[128]; int32_t unitId; double normal, least, most; int32_t steps; uint32_t param; int32_t flags; } FeelInfo;
typedef struct { BASE
    int32_t (*getCount)(void *, int32_t, int16_t);
    int32_t (*getInfo)(void *, int32_t, int16_t, int32_t, FeelInfo *);
    int32_t (*toText)(void *, int32_t, int16_t, uint32_t, double, uint16_t *);
    int32_t (*fromText)(void *, int32_t, int16_t, uint32_t, const uint16_t *, double *);
} FeelV;
typedef struct { BASE int32_t (*getAssignment)(void *, int32_t, int16_t, int16_t, uint32_t *); } MapV;

/* The host contract is checked with a crash, which the tests would notice. */
static void need(int ok) { if (!ok) abort(); }

/* One object type serves both classes; `edit` tells them apart. */
struct object {
    const ComponentV *component; const ProcessorV *processor; const ControllerV *controller; const ConnectionV *connection; const FeelV *feeling; const MapV *map;
    int refs, edit, ready, active, greeted, listening; void *host, *peer, *handler; double gain, own, rate, held[128];
    struct { double volume, pan, tuning, brightness, pressure; } feel[128]; int channel[128];
};
#define FROM(field, p) ((struct object *)((char *)(p) - offsetof(struct object, field)))

static int32_t query(struct object *o, const uid id, void **out) {
    int both = 0;
#ifdef SINGLE
    both = 1;
#endif
    *out = NULL;
    if (!memcmp(id, unknown_id, 16) || !memcmp(id, base_id, 16)) *out = o->edit ? (void *)&o->controller : (void *)&o->component;
    if ((!o->edit || both) && !memcmp(id, component_id, 16)) *out = &o->component;
    if ((!o->edit || both) && !memcmp(id, processor_id, 16)) *out = &o->processor;
    if ((o->edit || both) && !memcmp(id, controller_id, 16)) *out = &o->controller;
    if (!both && !memcmp(id, connection_id, 16)) *out = &o->connection;
    if (FEEL == 1 && (o->edit || both) && !memcmp(id, feel_id, 16)) *out = &o->feeling;
    if (FEEL == 2 && (o->edit || both) && !memcmp(id, map_id, 16)) *out = &o->map;
    if (!*out) return -1;
    o->refs++;
    return 0;
}
static uint32_t release(struct object *o) {
    int left = --o->refs;
    if (!left) { need(!o->ready && !o->peer && !o->active); free(o); }
    return left;
}
#define REFS(field) \
    static int32_t field##_query(void *p, const uid id, void **out) { return query(FROM(field, p), id, out); } \
    static uint32_t field##_add(void *p) { return ++FROM(field, p)->refs; } \
    static uint32_t field##_release(void *p) { return release(FROM(field, p)); }
REFS(component) REFS(processor) REFS(controller) REFS(connection)

static int32_t initialize(struct object *o, void *host) {
    void *app;
    need(!o->ready && host);
    need(V(UnknownV, host)->queryInterface(host, app_id, &app) == 0);
    o->host = app;
    o->ready = 1;
    return 0;
}
static int32_t terminate(struct object *o) {
    need(o->ready);
    V(UnknownV, o->host)->release(o->host);
    o->ready = 0;
    return 0;
}
static int32_t put(void *s, double v) { int32_t n = 0; return V(StreamV, s)->write(s, &v, 8, &n) || n != 8; }
static int32_t take(void *s, double *v) { int32_t n = 0; return V(StreamV, s)->read(s, v, 8, &n) || n != 8; }

static int32_t c_initialize(void *p, void *h) { return initialize(FROM(component, p), h); }
static int32_t c_terminate(void *p) { return terminate(FROM(component, p)); }
static int32_t c_class(void *p, uid id) { (void)p; memcpy(id, edit_class, 16); return 0; }
static int32_t c_mode(void *p, int32_t m) { (void)p; (void)m; return 3; }
static int32_t c_count(void *p, int32_t media, int32_t dir) { (void)p; return media ? INPUTS < 2 && !dir : dir ? 1 : INPUTS; }
static int32_t c_bus(void *p, int32_t media, int32_t dir, int32_t i, BusInfo *o) {
    if (i >= c_count(p, media, dir)) return 2;
    memset(o, 0, sizeof *o);
    o->direction = dir;
    o->channelCount = i || (INPUTS < 2 && !dir) ? 1 : 2;
    o->busType = i;
    return 0;
}
static int32_t c_route(void *p, void *a, void *b) { (void)p; (void)a; (void)b; return 3; }
static int32_t c_bus_on(void *p, int32_t media, int32_t dir, int32_t i, uint8_t on) { (void)dir; need(on == !i); if (media) FROM(component, p)->listening = on; return 0; }
static int32_t c_active(void *p, uint8_t on) { FROM(component, p)->active = on; return 0; }
static int32_t c_set(void *p, void *s) { return take(s, &FROM(component, p)->gain); }
static int32_t c_get(void *p, void *s) { return put(s, FROM(component, p)->gain); }
static const ComponentV component_v = {component_query, component_add, component_release, c_initialize, c_terminate, c_class, c_mode, c_count, c_bus, c_route, c_bus_on, c_active, c_set, c_get};

static int32_t p_arrange(void *p, uint64_t *in, int32_t ins, uint64_t *out, int32_t outs) {
    (void)p;
    need(ins == INPUTS && outs == 1 && out[0] == 3);
    if (INPUTS == 2) need(in[0] == 3 && in[1] == 1u << 19);
    if (INPUTS == 1) need(in[0] == 1u << 19);
    return 1; /* Refused, although the fixed layout already fits. */
}
static int32_t p_arrangement(void *p, int32_t dir, int32_t i, uint64_t *o) { (void)p; *o = i || (INPUTS < 2 && !dir) ? 1u << 19 : 3; return 0; }
static int32_t p_can(void *p, int32_t size) { (void)p; return size; }
static uint32_t p_latency(void *p) { (void)p; return 17; }
static int32_t p_setup(void *p, Setup *s) { need(!FROM(processor, p)->active); FROM(processor, p)->rate = s->sampleRate; return !runs_at(s->sampleRate) || s->maxSamplesPerBlock != 256; }
static int32_t p_processing(void *p, uint8_t on) { (void)on; need(FROM(processor, p)->active); return 3; }
#ifdef SYNTH
static void rest(struct object *o, int i) { o->feel[i].volume = 1; o->feel[i].pan = o->feel[i].brightness = .5; o->feel[i].tuning = o->feel[i].pressure = 0; }
#endif
static int32_t p_process(void *p, Data *d) {
    struct object *o = FROM(processor, p);
#ifdef SYNTH
    static double moved[16][3][256];
    if (FEEL == 2) for (int c = 0; c < 16; c++) for (int k = 0; k < 3; k++) for (int i = 0; i < 256; i++) moved[c][k][i] = -1;
#endif
    need(o->active && d->numInputs == INPUTS && d->numOutputs == 1 && d->processContext->tempo > 0 && d->processContext->sampleRate == o->rate);
    puts("console output must not reach the protocol");
    double gains[256];
    need(d->numSamples > 0 && d->numSamples <= 256);
    for (int32_t i = 0; i < d->numSamples; i++) gains[i] = o->gain;
    void *changes = d->inputParameterChanges;
    for (int32_t i = 0; i < V(ChangesV, changes)->getParameterCount(changes); i++) {
        void *q = V(ChangesV, changes)->getParameterData(changes, i);
        int32_t offset = 0, from = -1, points = V(QueueV, q)->getPointCount(q);
#ifdef SYNTH
        uint32_t own = V(QueueV, q)->getParameterId(q) - 1000;
        if (FEEL == 2 && own < 64) {
            for (int32_t k = 0; k < points; k++) {
                double value = 0;
                need(own / 4 && own % 4 < 3 && !V(QueueV, q)->getPoint(q, k, &offset, &value) && value >= 0 && value <= 1);
                moved[own / 4][own % 4][offset] = value;
            }
            continue;
        }
#endif
        if (V(QueueV, q)->getParameterId(q) != 7) continue;
        double to = 0;
        need(points > 0 && V(QueueV, q)->getPoint(q, points, &offset, &to) != 0 && V(QueueV, q)->getPoint(q, -1, &offset, &to) != 0);
        for (int32_t k = 0; k < points; k++) {
            need(V(QueueV, q)->getPoint(q, k, &offset, &to) == 0 && offset > from && offset < d->numSamples && to >= 0 && to <= 1);
            for (int32_t n = from + 1; n <= offset; n++) gains[n] = o->gain + (to - o->gain) * (n - from) / (offset - from);
            o->gain = to;
            from = offset;
        }
        for (int32_t n = from + 1; n < d->numSamples; n++) gains[n] = o->gain;
    }
    for (int32_t i = 0; i < d->numSamples; i++) {
#ifdef CRASH
        if (gains[i] > .75) abort();
#endif
#ifdef HANG
        if (gains[i] > .75) for (volatile int k = 0;; k++) {}
#endif
    }
#ifdef SYNTH
    void *events = d->inputEvents, *same = NULL;
    need(o->listening && events && V(EventsV, events)->queryInterface(events, events_id, &same) == 0 && same == events);
    V(EventsV, events)->release(events);
    int32_t next = 0, count = V(EventsV, events)->getEventCount(events), last = 0;
    for (int32_t i = 0; i < d->numSamples; i++) {
        if (FEEL == 2) for (int c = 0; c < 16; c++) {
            if (moved[c][0][i] >= 0) o->feel[c].tuning = (moved[c][0][i] * 16383 - 8192) / 8192 * 48;
            if (moved[c][1][i] >= 0) o->feel[c].pressure = moved[c][1][i];
            if (moved[c][2][i] >= 0) o->feel[c].brightness = moved[c][2][i] * 127 == 64 ? .5 : moved[c][2][i];
        }
        for (; next < count; next++) {
            Event e;
            need(V(EventsV, events)->getEvent(events, next, &e) == 0);
            need(e.busIndex == 0 && e.sampleOffset >= last && e.sampleOffset < d->numSamples && e.ppqPosition >= d->processContext->projectTimeMusic);
            if (e.sampleOffset > i) break;
            last = e.sampleOffset;
            if (e.type == 3 && FEEL != 2) {
                int k = e.polyPressure.pitch;
                need(!e.polyPressure.channel && o->held[k] > 0 && e.polyPressure.noteId == (FEEL ? k : -1));
                o->feel[k].pressure = e.polyPressure.pressure;
                continue;
            }
            if (e.type == 4) {
                int k = e.expression.noteId;
                double v = e.expression.value;
                need(FEEL == 1 && k >= 0 && k < 128 && o->held[k] > 0 && v >= 0 && v <= 1);
                if (e.expression.typeId == 0) o->feel[k].volume = v * 4;
                else if (e.expression.typeId == 1) o->feel[k].pan = v;
                else if (e.expression.typeId == 2) o->feel[k].tuning = (v - .5) * 240;
                else { need(e.expression.typeId == 5); o->feel[k].brightness = v; }
                continue;
            }
            need(e.type <= 1 && (FEEL == 2 || e.noteOn.channel == 0) && e.noteOn.pitch >= 0 && e.noteOn.pitch < 128);
            if (e.type) need(e.noteOff.noteId == (FEEL == 1 ? e.noteOff.pitch : -1) && e.noteOff.velocity == 0);
            else need(e.noteOn.noteId == (FEEL == 1 ? e.noteOn.pitch : -1) && e.noteOn.velocity > 0 && e.noteOn.tuning == 0);
            o->held[e.noteOn.pitch] = e.type ? 0 : e.noteOn.velocity;
            o->channel[e.noteOn.pitch] = e.noteOn.channel;
            if (!e.type && FEEL != 2) rest(o, e.noteOn.pitch);
        }
        double left = 0, right = 0;
        for (int k = 0; k < 128; k++) {
            if (!o->held[k]) continue;
            int f = FEEL == 2 ? o->channel[k] : k;
            double level = o->held[k] * o->feel[f].volume * (1 + o->feel[f].pressure), pan = 2 * o->feel[f].pan - 1, bright = 2 * o->feel[f].brightness - 1;
            left += level * (pan > 0 ? 1 - pan : 1) + (bright > 0 ? bright : 0);
            right += level * (k + o->feel[f].tuning) / 128 * (pan < 0 ? 1 + pan : 1) + (bright > 0 ? bright : 0);
        }
        d->outputs[0].channelBuffers32[0][i] = (float)(left * gains[i] * 4);
        d->outputs[0].channelBuffers32[1][i] = (float)(right * gains[i] * 4);
    }
    Event none;
    need(next == count && V(EventsV, events)->getEvent(events, count, &none) != 0);
#else
    need(!d->inputEvents);
    (void)events_id;
    for (int c = 0; c < 2; c++)
        for (int32_t i = 0; i < d->numSamples; i++)
            d->outputs[0].channelBuffers32[c][i] = d->inputs[0].channelBuffers32[c][i] * (float)(gains[i] * 4) + d->inputs[1].channelBuffers32[0][i];
#endif
    return 0;
}
static uint32_t p_tail(void *p) { (void)p; return 0; }
static const ProcessorV processor_v = {processor_query, processor_add, processor_release, p_arrange, p_arrangement, p_can, p_latency, p_setup, p_processing, p_process, p_tail};

static int32_t e_initialize(void *p, void *h) { return initialize(FROM(controller, p), h); }
static int32_t e_terminate(void *p) { return terminate(FROM(controller, p)); }
static int32_t e_follow(void *p, void *s) { return take(s, &FROM(controller, p)->gain); }
static int32_t e_set_state(void *p, void *s) { return take(s, &FROM(controller, p)->own) || FROM(controller, p)->own != 42; }
static int32_t e_get_state(void *p, void *s) { (void)p; return put(s, 42); }
static int32_t e_count(void *p) {
    int ready = FROM(controller, p)->greeted;
#ifdef SINGLE
    ready = 1;
#endif
    return ready ? 1 : 0;
}
static int32_t e_info(void *p, int32_t i, ParameterInfo *o) {
    (void)p;
    if (i) return 2;
    memset(o, 0, sizeof *o);
    o->id = 7;
    for (int k = 0; "Gain"[k]; k++) o->title[k] = (uint16_t)"Gain"[k];
    o->defaultNormalizedValue = .25;
    o->flags = 1;
    return 0;
}
static int32_t e_text(void *p, uint32_t id, double v, uint16_t *o) { (void)p; (void)id; (void)v; *o = 0; return 3; }
static int32_t e_value(void *p, uint32_t id, uint16_t *s, double *o) { (void)p; (void)id; (void)s; (void)o; return 3; }
static double e_plain(void *p, uint32_t id, double v) { (void)p; (void)id; return v * 4; }
static double e_normal(void *p, uint32_t id, double v) { (void)p; (void)id; return v / 4; }
static double e_get(void *p, uint32_t id) { (void)id; return FROM(controller, p)->gain; }
static int32_t e_set(void *p, uint32_t id, double v) { if (id != 7) return 2; FROM(controller, p)->gain = v; return 0; }
static int32_t e_handler(void *p, void *h) { FROM(controller, p)->handler = h; return 0; }
#ifdef EDITOR
#include "editor.h"
static const uid view_id = UID(0x5BC32507u, 0xD06049EAu, 0xA6151B52u, 0x2B755B29u), frame_id = UID(0x367FAF01u, 0xAFA94693u, 0x8D4DA2A0u, 0xED0882A3u),
    loop_id = UID(0x18C35366u, 0x97764F1Au, 0x9C5B8385u, 0x7A871389u), fd_id = UID(0x561E65C9u, 0x13A0496Fu, 0x813A2C35u, 0x654D7983u),
    timer_id = UID(0x10BDD94Fu, 0x41424774u, 0x821FAD8Fu, 0xECA72CA9u);
struct view { const ViewV *view; const EventHandlerV *fd; const TimerHandlerV *timer, *idle; int refs; struct object *owner; void *frame, *loop; struct editor editor; };
#define VIEW(field, p) ((struct view *)((char *)(p) - offsetof(struct view, field)))
static uint32_t v_drop(struct view *v) {
    int left = --v->refs;
    if (!left) { need(!v->frame && !v->loop); struct object *o = v->owner; free(v); release(o); }
    return left;
}
#define VIEW_REFS(field, id_) \
    static int32_t field##_query(void *p, const uid id, void **out) { \
        int ok = !memcmp(id, unknown_id, 16) || !memcmp(id, id_, 16); \
        *out = ok ? p : NULL; VIEW(field, p)->refs += ok; return ok ? 0 : -1; } \
    static uint32_t field##_add(void *p) { return ++VIEW(field, p)->refs; } \
    static uint32_t field##_release(void *p) { return v_drop(VIEW(field, p)); }
VIEW_REFS(view, view_id) VIEW_REFS(fd, fd_id) VIEW_REFS(timer, timer_id) VIEW_REFS(idle, timer_id)

static int editor_resize(struct editor *e, unsigned width, unsigned height) {
    struct view *v = VIEW(editor, e);
    int before = e->resized;
    Rect r = {0, 0, (int32_t)width, (int32_t)height};
    if (V(FrameV, v->frame)->resizeView(v->frame, &v->view, &r)) return 0;
    /* The host answers before it returns. */
    need(e->resized == before + 1 && e->width == width && e->height == height);
    return 1;
}
static void editor_gain(struct editor *e) {
    struct object *o = VIEW(editor, e)->owner;
    need(o->handler != NULL);
    o->gain = .5;
    need(!V(HandlerV, o->handler)->beginEdit(o->handler, 7) && !V(HandlerV, o->handler)->performEdit(o->handler, 7, .5) && !V(HandlerV, o->handler)->endEdit(o->handler, 7));
}
static void fd_ready(void *p, int fd) { editor_ready(&VIEW(fd, p)->editor, fd); }
static const EventHandlerV fd_v = {fd_query, fd_add, fd_release, fd_ready};
static void timer_tick(void *p) { editor_tick(&VIEW(timer, p)->editor); }
static const TimerHandlerV timer_v = {timer_query, timer_add, timer_release, timer_tick};
/* Fires once: a removed timer stays silent. */
static void idle_tick(void *p) { struct view *v = VIEW(idle, p); need(!V(LoopV, v->loop)->unregisterTimer(v->loop, p) && V(LoopV, v->loop)->unregisterTimer(v->loop, p)); }
static const TimerHandlerV idle_v = {idle_query, idle_add, idle_release, idle_tick};

static int32_t v_supported(void *p, const char *type) { (void)p; return strcmp(type, "X11EmbedWindowID") != 0; }
static int32_t v_attached(void *p, void *window, const char *type) {
    struct view *v = VIEW(view, p);
    need(v->frame && !v->loop && !v_supported(p, type));
    if (!editor_attach(&v->editor, (XID)(uintptr_t)window)) return 1;
    void *same = NULL;
    need(!V(UnknownV, v->frame)->queryInterface(v->frame, frame_id, &same) && same == v->frame);
    V(UnknownV, same)->release(same);
    need(!V(UnknownV, v->frame)->queryInterface(v->frame, loop_id, &v->loop));
    const LoopV *l = V(LoopV, v->loop);
    need(l->registerEventHandler(v->loop, &v->fd, -1) && !l->registerEventHandler(v->loop, &v->fd, v->editor.pipe[0]));
    need(!l->registerTimer(v->loop, &v->timer, 10) && !l->registerTimer(v->loop, &v->idle, 1));
    need(v->refs == 4);
    return 0;
}
static int32_t v_removed(void *p) {
    struct view *v = VIEW(view, p);
    const LoopV *l = V(LoopV, v->loop);
    need(v->frame != NULL);
    /* The timer is left behind on purpose; the host has to release it. */
    need(!l->unregisterEventHandler(v->loop, &v->fd) && l->unregisterEventHandler(v->loop, &v->fd));
    V(UnknownV, v->loop)->release(v->loop);
    v->loop = NULL;
    editor_destroy(&v->editor);
    return 0;
}
static int32_t v_wheel(void *p, float d) { (void)p; (void)d; return 1; }
static int32_t v_key(void *p, uint16_t k, int16_t c, int16_t m) { (void)p; (void)k; (void)c; (void)m; return 1; }
static int32_t v_size(void *p, Rect *r) { struct editor *e = &VIEW(view, p)->editor; *r = (Rect){0, 0, (int32_t)e->width, (int32_t)e->height}; return 0; }
static int32_t v_on_size(void *p, Rect *r) { editor_on_size(&VIEW(view, p)->editor, (unsigned)(r->right - r->left), (unsigned)(r->bottom - r->top)); return 0; }
static int32_t v_focus(void *p, uint8_t on) { (void)p; (void)on; return 0; }
static int32_t v_frame(void *p, void *f) { VIEW(view, p)->frame = f; return 0; }
static int32_t v_can(void *p) { (void)p; return EDITOR == 7; }
static int32_t v_limit(void *p, Rect *r) { (void)p; (void)r; return 3; }
static const ViewV view_v = {view_query, view_add, view_release, v_supported, v_attached, v_removed, v_wheel, v_key, v_key, v_size, v_on_size, v_focus, v_frame, v_can, v_limit};
static void *e_view(void *p, const char *n) {
    need(!strcmp(n, "editor"));
    struct view *v = calloc(1, sizeof *v);
    v->view = &view_v; v->fd = &fd_v; v->timer = &timer_v; v->idle = &idle_v;
    v->refs = 1;
    v->owner = FROM(controller, p);
    v->owner->refs++;
    editor_prepare(&v->editor);
    return &v->view;
}
#else
static void *e_view(void *p, const char *n) { (void)p; (void)n; return NULL; }
#endif
static const ControllerV controller_v = {controller_query, controller_add, controller_release, e_initialize, e_terminate, e_follow, e_set_state, e_get_state, e_count, e_info, e_text, e_value, e_plain, e_normal, e_get, e_set, e_handler, e_view};

static int32_t n_connect(void *p, void *other) {
    struct object *o = FROM(connection, p);
    V(UnknownV, other)->addRef(other);
    o->peer = other;
    if (!o->edit) {
        void *m = NULL;
        need(V(AppV, o->host)->createInstance(o->host, message_id, message_id, &m) == 0 && m);
        V(MessageV, m)->setMessageID(m, "hello");
        void *a = V(MessageV, m)->getAttributes(m);
        const uint16_t text[] = {'o', 'k', 0};
        need(!V(AttributesV, a)->setInt(a, "answer", 42) && !V(AttributesV, a)->setFloat(a, "half", .5));
        need(!V(AttributesV, a)->setString(a, "text", text) && !V(AttributesV, a)->setBinary(a, "bytes", "abc", 3));
        need(V(ConnectionV, other)->notify(other, m) == 0);
        need(V(MessageV, m)->release(m) == 0);
    }
    return 0;
}
static int32_t n_disconnect(void *p, void *other) {
    struct object *o = FROM(connection, p);
    need(o->peer == other);
    o->peer = NULL;
    V(UnknownV, other)->release(other);
    return 0;
}
static int32_t n_notify(void *p, void *m) {
    void *a = V(MessageV, m)->getAttributes(m);
    int64_t n = 0; double f = 0; uint16_t s[4] = {0}; const void *b = NULL; uint32_t size = 0;
    if (strcmp(V(MessageV, m)->getMessageID(m), "hello")) return 1;
    need(!V(AttributesV, a)->getInt(a, "answer", &n) && n == 42 && V(AttributesV, a)->getInt(a, "none", &n));
    need(!V(AttributesV, a)->getFloat(a, "half", &f) && f == .5);
    need(!V(AttributesV, a)->getString(a, "text", s, sizeof s) && s[0] == 'o' && s[1] == 'k' && !s[2]);
    need(!V(AttributesV, a)->getBinary(a, "bytes", &b, &size) && size == 3 && !memcmp(b, "abc", 3));
    FROM(connection, p)->greeted = 1;
    return 0;
}
static const ConnectionV connection_v = {connection_query, connection_add, connection_release, n_connect, n_disconnect, n_notify};

REFS(feeling)
static int32_t x_count(void *p, int32_t bus, int16_t channel) { (void)p; need(!bus && !channel); return 4; }
static int32_t x_info(void *p, int32_t bus, int16_t channel, int32_t i, FeelInfo *o) {
    (void)p;
    need(!bus && !channel && i >= 0 && i < 4);
    o->typeId = i < 3 ? i : 5;
    return 0;
}
static int32_t x_text(void *p, int32_t b, int16_t c, uint32_t id, double v, uint16_t *o) { (void)p; (void)b; (void)c; (void)id; (void)v; *o = 0; return 3; }
static int32_t x_value(void *p, int32_t b, int16_t c, uint32_t id, const uint16_t *s, double *o) { (void)p; (void)b; (void)c; (void)id; (void)s; (void)o; return 3; }
static const FeelV feel_v = {feeling_query, feeling_add, feeling_release, x_count, x_info, x_text, x_value};
REFS(map)
static int32_t m_get(void *p, int32_t bus, int16_t channel, int16_t cc, uint32_t *id) {
    (void)p;
    need(!bus && channel >= 0 && channel < 16);
    int k = cc == 129 ? 0 : cc == 128 ? 1 : cc == 74 ? 2 : -1;
    if (k < 0 || !channel) return 1;
    *id = 1000 + channel * 4 + k;
    return 0;
}
static const MapV map_v = {map_query, map_add, map_release, m_get};

static int32_t f_query(void *p, const uid id, void **out) {
    int ok = !memcmp(id, unknown_id, 16) || !memcmp(id, factory_id, 16) || !memcmp(id, factory2_id, 16);
    *out = ok ? p : NULL;
    return ok ? 0 : -1;
}
static uint32_t f_refs(void *p) { (void)p; return 1; }
static int32_t f_info(void *p, FactoryInfo *o) { (void)p; memset(o, 0, sizeof *o); strcpy(o->vendor, "TrackCraft"); return 0; }
static int32_t f_count(void *p) { (void)p; return 2; }
static int32_t f_class(void *p, int32_t i, ClassInfo *o) {
    (void)p;
    memset(o, 0, sizeof *o);
    memcpy(o->cid, i ? effect_class : edit_class, 16);
    o->cardinality = 0x7FFFFFFF;
    strcpy(o->category, i ? "Audio Module Class" : "Component Controller Class");
    strcpy(o->name, "Test Gain");
    return 0;
}
static int32_t f_class2(void *p, int32_t i, ClassInfo2 *o) {
    memset(o, 0, sizeof *o);
    f_class(p, i, (ClassInfo *)o);
    strcpy(o->subCategories, INPUTS < 2 ? "Synth|Instrument" : "Fx");
    return 0;
}
static int32_t f_create(void *p, const char *cid, const char *id, void **out) {
    (void)p;
    int edit = !memcmp(cid, edit_class, 16);
    *out = NULL;
    if (!edit && memcmp(cid, effect_class, 16)) return -1;
    struct object *o = calloc(1, sizeof *o);
    o->component = &component_v; o->processor = &processor_v; o->controller = &controller_v; o->connection = &connection_v; o->feeling = &feel_v; o->map = &map_v;
    for (int i = 0; i < 128; i++) { o->feel[i].volume = 1; o->feel[i].pan = o->feel[i].brightness = .5; }
    o->refs = 1;
    o->edit = edit;
    o->gain = .25;
    int32_t code = query(o, (const uint8_t *)id, out);
    release(o);
    return code;
}
static const FactoryV factory_v = {f_query, f_refs, f_refs, f_info, f_count, f_class, f_create, f_class2};
static const FactoryV *factory = &factory_v;
static int entered;
EXPORT uint8_t ModuleEntry(void *handle) { entered = handle != NULL; return entered; }
EXPORT uint8_t ModuleExit(void) { need(entered); return 1; }
EXPORT void *GetPluginFactory(void) { need(entered); return &factory; }
#endif
