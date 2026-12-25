/* SPDX-License-Identifier: GPL-3.0-or-later
 * Editor shared by the synthetic plugins, built with -DEDITOR=mode. It plays the
 * user: a timer walks it through the host's duties and then closes the window.
 * Modes: 1 the full walk, 2 abort while editing, 3 hang while opening, 4 hang
 * while closing, 5 stay open, 6 close only after six seconds, 7 fixed size,
 * 8 refuse to open. libX11 is loaded at run time, so that no headers are needed. */
#include <dlfcn.h>
#include <time.h>
#include <unistd.h>

typedef void *Dpy;
typedef unsigned long XID;
typedef union {
    int type;
    struct { int type; unsigned long serial; int sent; Dpy display; XID window, message; int format; long data[5]; } client;
    long full[24];
} XEvent;
#define X(result, name, ...) ((result (*)(__VA_ARGS__))x_symbol(#name))
static void *x_symbol(const char *name) {
    static void *library;
    if (!library) library = dlopen("libX11.so.6", RTLD_NOW);
    void *p = library ? dlsym(library, name) : NULL;
    if (!p) abort();
    return p;
}
static XID x_atom(Dpy d, const char *name) { return X(XID, XInternAtom, Dpy, const char *, int)(d, name, 0); }

/* What each plugin format provides. */
struct editor;
static int editor_resize(struct editor *e, unsigned width, unsigned height);
static void editor_gain(struct editor *e);

struct editor {
    Dpy display;
    XID parent, child;
    unsigned width, height;
    int step, ticks, resized, greeted, mapped, woken, pipe[2];
    time_t start;
};
static void editor_check(int ok) { if (!ok) abort(); }
static void editor_hang(void) { for (volatile int i = 0;; i++) {} }

static void editor_prepare(struct editor *e) {
    if (EDITOR == 3) editor_hang();
    memset(e, 0, sizeof *e);
    e->width = 400;
    e->height = 300;
    editor_check(pipe(e->pipe) == 0);
}
static int editor_attach(struct editor *e, XID parent) {
    if (EDITOR == 8) return 0;
    Dpy d = X(Dpy, XOpenDisplay, const char *)(NULL);
    editor_check(d && parent);
    e->display = d;
    e->parent = parent;
    e->start = time(NULL);
    e->child = X(XID, XCreateSimpleWindow, Dpy, XID, int, int, unsigned, unsigned, unsigned, XID, XID)(d, parent, 0, 0, e->width, e->height, 0, 0, 0xFFFFFF);
    X(int, XSelectInput, Dpy, XID, long)(d, e->child, 1L << 17);
    /* Asks the host to show the window. */
    long info[2] = {0, 1};
    XID kind = x_atom(d, "_XEMBED_INFO");
    X(int, XChangeProperty, Dpy, XID, XID, XID, int, int, const void *, int)(d, e->child, kind, kind, 32, 0, info, 2);
    X(int, XSync, Dpy, int)(d, 0);
    return 1;
}
static void editor_ready(struct editor *e, int fd) {
    char c = 0;
    editor_check(fd == e->pipe[0] && read(fd, &c, 1) == 1 && c == 'x');
    e->woken = 1;
}
static void editor_on_size(struct editor *e, unsigned width, unsigned height) {
    e->width = width;
    e->height = height;
    e->resized++;
    if (e->display) X(int, XResizeWindow, Dpy, XID, unsigned, unsigned)(e->display, e->child, width, height);
}
static void editor_close(struct editor *e) {
    XEvent event;
    memset(&event, 0, sizeof event);
    event.client.type = 33;
    event.client.window = e->parent;
    event.client.message = x_atom(e->display, "WM_PROTOCOLS");
    event.client.format = 32;
    event.client.data[0] = (long)x_atom(e->display, "WM_DELETE_WINDOW");
    X(int, XSendEvent, Dpy, XID, int, long, XEvent *)(e->display, e->parent, 0, 0, &event);
}
static int editor_parent_is(struct editor *e, unsigned width, unsigned height) {
    XID root; int x, y; unsigned w, h, border, depth;
    editor_check(X(int, XGetGeometry, Dpy, XID, XID *, int *, int *, unsigned *, unsigned *, unsigned *, unsigned *)(e->display, e->parent, &root, &x, &y, &w, &h, &border, &depth));
    return w == width && h == height;
}
static void editor_tick(struct editor *e) {
    Dpy d = e->display;
    /* A host that never does its part must not keep the test waiting. */
    e->ticks++;
    editor_check(d && (EDITOR == 5 || EDITOR == 6 || e->ticks < 1000));
    if (EDITOR == 2) abort();
    while (X(int, XPending, Dpy)(d) > 0) {
        XEvent event;
        X(int, XNextEvent, Dpy, XEvent *)(d, &event);
        if (event.type == 19) e->mapped = 1;
        if (event.type == 33 && event.client.message == x_atom(d, "_XEMBED") && event.client.data[1] == 0) {
            editor_check((XID)event.client.data[3] == e->parent);
            e->greeted = 1;
        }
    }
    switch (e->step) {
    case 0:
        if (!e->greeted || !e->mapped) break;
        if (EDITOR == 5) break;
        if (EDITOR == 6 && time(NULL) < e->start + 7) break;
        editor_gain(e);
        if (EDITOR == 4 || EDITOR == 6) { editor_close(e); e->step = 9; break; }
        editor_check(!editor_resize(e, 0, 300) && !editor_resize(e, 400, 1u << 30));
        editor_check(editor_resize(e, 500, 400));
        e->step++;
        break;
    case 1:
        if (!editor_parent_is(e, 500, 400)) break;
        /* As a window manager does while the user drags an edge. */
        e->resized = 0;
        X(int, XResizeWindow, Dpy, XID, unsigned, unsigned)(d, e->parent, 640, 480);
        e->ticks = 0;
        e->step++;
        break;
    case 2:
        if (EDITOR == 7) {
            editor_check(!e->resized);
            if (!editor_parent_is(e, 640, 480) || e->ticks < 20) break;
        } else if (e->width != 640 || e->height != 480) break;
        editor_check(write(e->pipe[1], "x", 1) == 1);
        e->step++;
        break;
    case 3:
        if (!e->woken) break;
        editor_close(e);
        e->step++;
        break;
    }
    X(int, XFlush, Dpy)(d);
}
static void editor_destroy(struct editor *e) {
    if (EDITOR == 4) editor_hang();
    if (e->display) {
        /* The host still has the window. */
        if (EDITOR != 5) editor_check(editor_parent_is(e, e->step == 9 ? 400 : 640, e->step == 9 ? 300 : 480));
        X(int, XDestroyWindow, Dpy, XID)(e->display, e->child);
        X(int, XCloseDisplay, Dpy)(e->display);
    }
    close(e->pipe[0]);
    close(e->pipe[1]);
    e->display = NULL;
}
