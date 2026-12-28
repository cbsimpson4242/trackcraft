/* SPDX-License-Identifier: GPL-3.0-or-later
 * The window of a guest, for tests that work it from outside like a desktop
 * and a user do. It only makes a child window and notes down what it is told.
 * libX11 is loaded at run time, so that no headers are needed. */
#include <dlfcn.h>

typedef void *Dpy;
typedef unsigned long XID;
#define X(result, name, ...) ((result (*)(__VA_ARGS__))x_symbol(#name))
static void *x_symbol(const char *name) {
    static void *library;
    if (!library) library = dlopen("libX11.so.6", RTLD_NOW);
    void *p = library ? dlsym(library, name) : NULL;
    if (!p) abort();
    return p;
}
struct view {
    Dpy display;
    XID child;
    unsigned width, height;
    double scale;
    int sideways;
};
static void view_open(struct view *v, XID parent) {
    v->display = X(Dpy, XOpenDisplay, const char *)(NULL);
    if (!v->display || !parent) abort();
    v->child = X(XID, XCreateSimpleWindow, Dpy, XID, int, int, unsigned, unsigned, unsigned, XID, XID)(v->display, parent, 0, 0, v->width, v->height, 0, 0, 0xFFFFFF);
    /* It takes keys, as one with a field for text does. */
    X(int, XSelectInput, Dpy, XID, long)(v->display, v->child, 1);
    X(int, XMapWindow, Dpy, XID)(v->display, v->child);
    X(int, XSync, Dpy, int)(v->display, 0);
}
static void view_size(struct view *v, unsigned width, unsigned height) {
    v->width = width;
    v->height = height;
    if (!v->display) return;
    X(int, XResizeWindow, Dpy, XID, unsigned, unsigned)(v->display, v->child, width, height);
    X(int, XSync, Dpy, int)(v->display, 0);
}
static void view_close(struct view *v) {
    if (v->display) {
        X(int, XDestroyWindow, Dpy, XID)(v->display, v->child);
        X(int, XCloseDisplay, Dpy)(v->display);
    }
    v->display = NULL;
}
