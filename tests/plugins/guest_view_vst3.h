/* SPDX-License-Identifier: GPL-3.0-or-later
 * The view of "Place", built with -DVIEW. Every key that it is offered moves its
 * parameter, for a test to see, and it has a use for the letter A alone. */
static const uid view_id = UID(0x5BC32507u, 0xD06049EAu, 0xA6151B52u, 0x2B755B29u);
struct frame { const ViewV *view; int refs, attached; struct view inner; struct object *owner; };
static int32_t k_query(void *p, const uid id, void **out) {
    *out = NULL;
    if (memcmp(id, unknown_id, 16) && memcmp(id, view_id, 16)) return -1;
    ((struct frame *)p)->refs++;
    *out = p;
    return 0;
}
static uint32_t k_add(void *p) { return (uint32_t)++((struct frame *)p)->refs; }
static uint32_t k_release(void *p) {
    struct frame *f = p;
    int left = --f->refs;
    if (!left) { need(!f->attached); release(f->owner); free(f); }
    return (uint32_t)left;
}
static int32_t k_supported(void *p, const char *type) { (void)p; return strcmp(type, "X11EmbedWindowID") != 0; }
static int32_t k_attached(void *p, void *window, const char *type) { struct frame *f = p; need(!f->attached && !k_supported(p, type)); f->attached = 1; view_open(&f->inner, (XID)(uintptr_t)window); return 0; }
static int32_t k_removed(void *p) { struct frame *f = p; need(f->attached); f->attached = 0; view_close(&f->inner); return 0; }
static int32_t k_wheel(void *p, float d) { (void)p; (void)d; return 1; }
static int32_t k_down(void *p, uint16_t k, int16_t c, int16_t m) {
    struct frame *f = p;
    void *h = f->owner->handler;
    need(f->attached && h);
    /* The character, the number of the key and what is held with it. */
    need(!V(HandlerV, h)->beginEdit(h, 1) && !V(HandlerV, h)->performEdit(h, 1, (k + c * 256. + m * 16384.) / 131072) && !V(HandlerV, h)->endEdit(h, 1));
    return !(k == 'a' || k == 'A');
}
static int32_t k_up(void *p, uint16_t k, int16_t c, int16_t m) { (void)p; (void)k; (void)c; (void)m; return 1; }
static int32_t k_size(void *p, Rect *r) { struct frame *f = p; *r = (Rect){0, 0, (int32_t)f->inner.width, (int32_t)f->inner.height}; return 0; }
static int32_t k_on_size(void *p, Rect *r) { struct frame *f = p; need(f->attached); view_size(&f->inner, (unsigned)(r->right - r->left), (unsigned)(r->bottom - r->top)); return 0; }
static int32_t k_focus(void *p, uint8_t on) { (void)p; (void)on; return 0; }
static int32_t k_frame(void *p, void *f) { (void)p; (void)f; return 0; }
static int32_t k_can(void *p) { (void)p; return 0; }
static int32_t k_limit(void *p, Rect *r) { (void)p; r->right -= r->right % 10; r->bottom -= r->bottom % 10; return 0; }
static const ViewV k_view = {k_query, k_add, k_release, k_supported, k_attached, k_removed, k_wheel, k_down, k_up, k_size, k_on_size, k_focus, k_frame, k_can, k_limit};
static void *e_view(void *p, const char *n) {
    struct object *o = FROM(controller, p);
    if (o->kind != PLACE || strcmp(n, "editor")) return NULL;
    struct frame *f = calloc(1, sizeof *f);
    f->view = &k_view;
    f->refs = 1;
    f->inner.width = 400;
    f->inner.height = 300;
    f->owner = o;
    o->refs++;
    return f;
}
