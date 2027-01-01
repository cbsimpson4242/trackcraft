/* SPDX-License-Identifier: GPL-3.0-or-later */
/* A window on X11 that takes files, for the tests of dragging out. It prints
 * what happens to it, one line for each thing.
 *
 *   x11 MODE X Y            a window at X Y, 200 by 200
 *   x11 clipboard TYPE      print what is on the clipboard, as TYPE
 *
 * MODE: accept    takes the files and prints them
 *       refuse    says that it takes nothing
 *       vanish    goes away when it is let go over it
 *       mute      never answers
 *       lazy      agrees, and never asks for the files
 *       tall      like accept, with the marks on a window around it only */
#include <X11/Xatom.h>
#include <X11/Xlib.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static Display *d;
static Window w, tell;
static Atom atom(const char *name) { return XInternAtom(d, name, False); }
static void reply(Window to, const char *kind, long flags, long action) {
  XEvent e = {0};
  e.xclient.type = ClientMessage;
  e.xclient.window = to;
  e.xclient.message_type = atom(kind);
  e.xclient.format = 32;
  e.xclient.data.l[0] = tell;
  e.xclient.data.l[1] = flags;
  if (strcmp(kind, "XdndStatus"))
    e.xclient.data.l[2] = action;
  else
    e.xclient.data.l[4] = action;
  XSendEvent(d, to, False, 0, &e);
  XFlush(d);
}
/* Ask for a selection and print every line of it. */
static int fetch(const char *selection, const char *type, Time time) {
  Atom into = atom("RECEIVED");
  XConvertSelection(d, atom(selection), atom(type), into, w, time);
  for (;;) {
    XEvent e;
    XNextEvent(d, &e);
    if (e.type != SelectionNotify)
      continue;
    if (e.xselection.property == None)
      return 0;
    Atom kind;
    int format;
    unsigned long count, rest;
    unsigned char *data = NULL;
    XGetWindowProperty(d, w, into, 0, 1 << 20, True, AnyPropertyType, &kind, &format,
                       &count, &rest, &data);
    if (format == 32)
      for (unsigned long k = 0; k < count; k++)
        printf("TYPE %s\n", XGetAtomName(d, ((Atom *)data)[k]));
    else {
      char *line = strtok((char *)data, "\r\n");
      for (; line; line = strtok(NULL, "\r\n"))
        printf("LINE %s\n", line);
    }
    return 1;
  }
}
int main(int count, char **args) {
  setvbuf(stdout, NULL, _IOLBF, 0);
  d = XOpenDisplay(NULL);
  if (!d || count < 3)
    return 2;
  Window root = DefaultRootWindow(d);
  if (!strcmp(args[1], "clipboard")) {
    w = XCreateSimpleWindow(d, root, 0, 0, 1, 1, 0, 0, 0);
    puts(fetch("CLIPBOARD", args[2], CurrentTime) ? "DONE" : "NOTHING");
    return 0;
  }
  const char *mode = args[1];
  XSetWindowAttributes plain = {.override_redirect = True, .background_pixel = 0x405060};
  w = XCreateWindow(d, root, atoi(args[2]), atoi(args[3]), 200, 200, 0, CopyFromParent,
                    InputOutput, CopyFromParent, CWOverrideRedirect | CWBackPixel, &plain);
  tell = w;
  if (!strcmp(mode, "tall"))
    XMapWindow(d, XCreateSimpleWindow(d, w, 10, 10, 180, 180, 0, 0, 0x908070));
  long version = 5;
  XChangeProperty(d, w, atom("XdndAware"), XA_ATOM, 32, PropModeReplace,
                  (unsigned char *)&version, 1);
  XSelectInput(d, w, StructureNotifyMask);
  XMapRaised(d, w);
  Window from = 0;
  int moved = 0;
  for (;;) {
    XEvent e;
    XNextEvent(d, &e);
    if (e.type == MapNotify)
      puts("READY");
    if (e.type != ClientMessage)
      continue;
    Atom kind = e.xclient.message_type;
    long *l = e.xclient.data.l;
    from = l[0];
    if (kind == atom("XdndEnter")) {
      moved = 0;
      printf("ENTER %ld\n", l[1] >> 24);
      if (l[1] & 1) {
        Atom type;
        int format;
        unsigned long all, rest;
        Atom *list;
        XGetWindowProperty(d, from, atom("XdndTypeList"), 0, 64, False, XA_ATOM, &type,
                           &format, &all, &rest, (unsigned char **)&list);
        for (unsigned long k = 0; k < all; k++)
          printf("TYPE %s\n", XGetAtomName(d, list[k]));
      }
    } else if (kind == atom("XdndPosition")) {
      if (!moved++)
        printf("OVER %s\n", XGetAtomName(d, l[4]));
      if (!strcmp(mode, "mute"))
        continue;
      int takes = strcmp(mode, "refuse") != 0;
      reply(from, "XdndStatus", takes, takes ? atom("XdndActionCopy") : None);
      if (moved == 1)
        puts("SAID");
    } else if (kind == atom("XdndLeave")) {
      puts("LEAVE");
    } else if (kind == atom("XdndDrop")) {
      puts("DROP");
      if (!strcmp(mode, "vanish"))
        return 0;
      if (!strcmp(mode, "lazy"))
        continue;
      int done = fetch("XdndSelection", "text/uri-list", l[2]);
      reply(from, "XdndFinished", done, done ? atom("XdndActionCopy") : None);
      puts("DONE");
    }
  }
}
