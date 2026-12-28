/* SPDX-License-Identifier: GPL-3.0-or-later
 * Editors of the CLAP guests, built with -DVIEW: "Purpose" lies in a window of
 * the host, "Clock" has a window of its own on X11 or Wayland. Each call is
 * said, so that a test can read it. */
static struct view views[2];
static struct view *view_of(const clap_plugin_t *p) { return &views[self(p)->kind == CLOCK]; }
#define SAY(p, ...) do { char text[128]; snprintf(text, sizeof text, __VA_ARGS__); say(self(p), text); } while (0)
static bool w_supported(const clap_plugin_t *p, const char *api, bool floating) {
    on_audio(self(p), false);
    if (self(p)->kind == CLOCK) return floating && (!strcmp(api, "x11") || !strcmp(api, "wayland"));
    return !floating && !strcmp(api, "x11");
}
static bool w_preferred(const clap_plugin_t *p, const char **api, bool *floating) { *api = "x11"; *floating = self(p)->kind == CLOCK; return true; }
static bool w_create(const clap_plugin_t *p, const char *api, bool floating) {
    need(w_supported(p, api, floating));
    *view_of(p) = (struct view){.width = 400, .height = 300, .scale = 1};
    SAY(p, "%s window on %s", floating ? "own" : "inner", api);
    return true;
}
static void w_destroy(const clap_plugin_t *p) { on_audio(self(p), false); view_close(view_of(p)); say(self(p), "destroyed"); }
static bool w_scale(const clap_plugin_t *p, double x) { struct view *v = view_of(p); v->scale = x; v->width = (unsigned)(400 * x); v->height = (unsigned)(300 * x); return true; }
static bool w_get_size(const clap_plugin_t *p, uint32_t *w, uint32_t *h) { *w = view_of(p)->width; *h = view_of(p)->height; return true; }
static bool w_can(const clap_plugin_t *p) { return self(p)->kind == PURPOSE; }
static bool w_hints(const clap_plugin_t *p, clap_gui_resize_hints_t *h) {
    /* Four to three at first, and only sideways once it has been resized. */
    *h = (clap_gui_resize_hints_t){true, !view_of(p)->sideways, true, 4, 3};
    return true;
}
static bool w_adjust(const clap_plugin_t *p, uint32_t *w, uint32_t *h) { (void)p; *w -= *w % 10; *h -= *h % 10; return true; }
static bool w_set_size(const clap_plugin_t *p, uint32_t w, uint32_t h) {
    need(w_can(p) && w % 10 == 0 && h % 10 == 0);
    if (view_of(p)->display && !view_of(p)->sideways) {
        const clap_host_gui_t *host = of_host(self(p), "clap.gui");
        view_of(p)->sideways = 1;
        host->resize_hints_changed(self(p)->host);
    }
    view_size(view_of(p), w, h);
    SAY(p, "size %u %u", w, h);
    return true;
}
static bool w_parent(const clap_plugin_t *p, const clap_window_t *w) { need(!strcmp(w->api, "x11")); view_open(view_of(p), w->x11); return true; }
static bool w_transient(const clap_plugin_t *p, const clap_window_t *w) { need(self(p)->kind == CLOCK && !strcmp(w->api, "x11")); SAY(p, "above %lu", (unsigned long)w->x11); return true; }
static void w_title(const clap_plugin_t *p, const char *t) { need(self(p)->kind == CLOCK); SAY(p, "called %s", t); }
static bool w_show(const clap_plugin_t *p) { say(self(p), "shown"); return true; }
static bool w_hide(const clap_plugin_t *p) { (void)p; return true; }
static const clap_plugin_gui_t view_table = {w_supported, w_preferred, w_create, w_destroy, w_scale, w_get_size, w_can, w_hints,
    w_adjust, w_set_size, w_parent, w_transient, w_title, w_show, w_hide};
