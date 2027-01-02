/* SPDX-License-Identifier: GPL-3.0-or-later */
/* A window on Wayland that takes files, for the tests of dragging out, and a
 * hand that moves the pointer. It prints what happens, one line for each thing.
 *
 *   wayland MODE            a window; MODE as in x11.c (accept, refuse, vanish,
 *                           lazy)
 *   wayland clipboard TYPE  a window that prints the clipboard once it has the
 *                           keys
 *   wayland hand W H        read "move X Y", "down", "up", "key CODE",
 *                           "press CODE", "release CODE" and "mods MASK" from
 *                           the input, on a screen of W by H */
#define _GNU_SOURCE
#include "xdg-shell.h"
#include <fcntl.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>
#include <wayland-client.h>

static struct wl_display *d;
static struct wl_compositor *compositor;
static struct wl_shm *shm;
static struct wl_seat *seat;
static struct xdg_wm_base *shell;
static struct wl_data_device_manager *manager;
static struct wl_proxy *hands, *keys;
static struct wl_surface *surface;
static struct wl_data_offer *offer, *fresh;
static const char *mode, *wanted = "text/uri-list";
static int width = 200, height = 200, moved, ready;

/* Two small protocols of the test compositor for made-up devices, as far as
 * they are used. */
static const struct wl_interface pointer_face, board_face;
static const struct wl_interface *types[] = {
    &wl_seat_interface, &pointer_face, &wl_seat_interface, &board_face,
    NULL, NULL, NULL, NULL, NULL};
static const struct wl_message pointer_does[] = {
    {"motion", "uff", types + 4},   {"motion_absolute", "uuuuu", types + 4},
    {"button", "uuu", types + 4},   {"axis", "uuf", types + 4},
    {"frame", "", types + 4},       {"axis_source", "u", types + 4},
    {"axis_stop", "uu", types + 4}, {"axis_discrete", "uufi", types + 4},
    {"destroy", "", types + 4}};
static const struct wl_interface pointer_face = {"zwlr_virtual_pointer_v1", 1, 9,
                                                 pointer_does, 0, NULL};
static const struct wl_message pointers_do[] = {
    {"create_virtual_pointer", "?on", types}, {"destroy", "", types + 4}};
static const struct wl_interface pointers_face = {"zwlr_virtual_pointer_manager_v1", 1,
                                                  2, pointers_do, 0, NULL};
static const struct wl_message board_does[] = {{"keymap", "uhu", types + 4},
                                               {"key", "uuu", types + 4},
                                               {"modifiers", "uuuu", types + 4},
                                               {"destroy", "", types + 4}};
static const struct wl_interface board_face = {"zwp_virtual_keyboard_v1", 1, 4, board_does,
                                               0, NULL};
static const struct wl_message boards_do[] = {{"create_virtual_keyboard", "on", types + 2}};
static const struct wl_interface boards_face = {"zwp_virtual_keyboard_manager_v1", 1, 1,
                                                boards_do, 0, NULL};

static void global(void *_, struct wl_registry *r, uint32_t name, const char *kind,
                   uint32_t version) {
#define ONE(what, face, v)                                                                 \
  if (!strcmp(kind, (face).name))                                                          \
  what = (void *)wl_registry_bind(r, name, &(face), v)
  ONE(compositor, wl_compositor_interface, 4);
  ONE(shm, wl_shm_interface, 1);
  ONE(seat, wl_seat_interface, 1);
  ONE(shell, xdg_wm_base_interface, 1);
  ONE(manager, wl_data_device_manager_interface, 3);
  ONE(hands, pointers_face, 1);
  ONE(keys, boards_face, 1);
}
static void gone(void *_, struct wl_registry *r, uint32_t name) {}
static const struct wl_registry_listener globals = {global, gone};

static void ping(void *_, struct xdg_wm_base *b, uint32_t serial) {
  xdg_wm_base_pong(b, serial);
}
static const struct xdg_wm_base_listener pings = {ping};
static void paint(void) {
  int size = width * height * 4, fd = memfd_create("window", MFD_CLOEXEC);
  if (ftruncate(fd, size))
    exit(2);
  unsigned *p = mmap(NULL, size, PROT_WRITE, MAP_SHARED, fd, 0);
  for (int k = 0; k < width * height; k++)
    p[k] = 0xff405060;
  munmap(p, size);
  struct wl_shm_pool *pool = wl_shm_create_pool(shm, fd, size);
  wl_surface_attach(surface,
                    wl_shm_pool_create_buffer(pool, 0, width, height, width * 4,
                                              WL_SHM_FORMAT_XRGB8888),
                    0, 0);
  wl_surface_damage(surface, 0, 0, width, height);
  wl_surface_commit(surface);
  wl_shm_pool_destroy(pool);
  close(fd);
}
static void sized(void *_, struct xdg_toplevel *t, int w, int h, struct wl_array *states) {
  if (w > 0 && h > 0)
    width = w, height = h;
}
static void closed(void *_, struct xdg_toplevel *t) { exit(0); }
static const struct xdg_toplevel_listener tops = {.configure = sized, .close = closed};
static void configured(void *_, struct xdg_surface *s, uint32_t serial) {
  xdg_surface_ack_configure(s, serial);
  paint();
  if (!ready++)
    puts("READY");
}
static const struct xdg_surface_listener surfaces = {configured};

static void offered(void *_, struct wl_data_offer *o, const char *type) {
  if (!strcmp(mode, "accept"))
    printf("TYPE %s\n", type);
}
static void actions(void *_, struct wl_data_offer *o, uint32_t all) {}
static void action(void *_, struct wl_data_offer *o, uint32_t one) {}
static const struct wl_data_offer_listener offers = {offered, actions, action};
/* Print every line of what is offered. */
static int fetch(struct wl_data_offer *o) {
  int ends[2];
  if (pipe(ends))
    exit(2);
  wl_data_offer_receive(o, wanted, ends[1]);
  close(ends[1]);
  wl_display_flush(d);
  char all[1 << 16];
  int len = 0, got;
  while ((got = read(ends[0], all + len, sizeof all - 1 - len)) > 0)
    len += got;
  close(ends[0]);
  all[len] = 0;
  for (char *l = strtok(all, "\r\n"); l; l = strtok(NULL, "\r\n"))
    printf("LINE %s\n", l);
  return len > 0;
}
static void new_offer(void *_, struct wl_data_device *v, struct wl_data_offer *o) {
  fresh = o;
  wl_data_offer_add_listener(o, &offers, NULL);
}
static void enter(void *_, struct wl_data_device *v, uint32_t serial, struct wl_surface *s,
                  wl_fixed_t x, wl_fixed_t y, struct wl_data_offer *o) {
  offer = o;
  puts("ENTER");
  int takes = strcmp(mode, "refuse") != 0;
  wl_data_offer_accept(o, serial, takes ? wanted : NULL);
  int copy = WL_DATA_DEVICE_MANAGER_DND_ACTION_COPY;
  wl_data_offer_set_actions(o, takes ? copy : 0, takes ? copy : 0);
}
static void leave(void *_, struct wl_data_device *v) { puts("LEAVE"); }
static void motion(void *_, struct wl_data_device *v, uint32_t t, wl_fixed_t x,
                   wl_fixed_t y) {
  if (!moved++) {
    puts("OVER");
    /* What was said to the offer is out. */
    wl_display_flush(d);
    puts("SAID");
  }
}
static void drop(void *_, struct wl_data_device *v) {
  puts("DROP");
  if (!strcmp(mode, "vanish"))
    exit(0);
  if (!strcmp(mode, "lazy"))
    return;
  fetch(offer);
  wl_data_offer_finish(offer);
  wl_data_offer_destroy(offer);
  wl_display_flush(d);
  puts("DONE");
}
static void selection(void *_, struct wl_data_device *v, struct wl_data_offer *o) {
  /* The first word may come before the window has the keys. */
  if (o && !strcmp(mode, "clipboard")) {
    puts(fetch(o) ? "DONE" : "NOTHING");
    exit(0);
  }
}
static const struct wl_data_device_listener devices = {new_offer, enter, leave,
                                                       motion,    drop,  selection};

static uint32_t now(void) {
  struct timespec t;
  clock_gettime(CLOCK_MONOTONIC, &t);
  return t.tv_sec * 1000 + t.tv_nsec / 1000000;
}
static int hand(int w, int h) {
  if (!hands || !keys || !seat)
    return 3;
  struct wl_proxy *p =
      wl_proxy_marshal_constructor(hands, 0, &pointer_face, seat, NULL);
  struct wl_proxy *k = wl_proxy_marshal_constructor(keys, 0, &board_face, seat, NULL);
  static const char map[] =
      "xkb_keymap { xkb_keycodes { include \"evdev+aliases(qwerty)\" };\n"
      "xkb_types { include \"complete\" }; xkb_compat { include \"complete\" };\n"
      "xkb_symbols { include \"pc+us+inet(evdev)\" }; };\n";
  int fd = memfd_create("keys", MFD_CLOEXEC);
  if (write(fd, map, sizeof map) != sizeof map)
    return 2;
  wl_proxy_marshal(k, 0, 1, fd, (int)sizeof map);
  wl_display_roundtrip(d);
  puts("READY");
  char line[100];
  int x, y, code;
  while (fgets(line, sizeof line, stdin)) {
    if (sscanf(line, "move %d %d", &x, &y) == 2)
      wl_proxy_marshal(p, 1, now(), x, y, w, h);
    else if (!strncmp(line, "down", 4))
      wl_proxy_marshal(p, 2, now(), 0x110, 1);
    else if (!strncmp(line, "up", 2))
      wl_proxy_marshal(p, 2, now(), 0x110, 0);
    else if (sscanf(line, "key %d", &code) == 1) {
      wl_proxy_marshal(k, 1, now(), code, 1);
      wl_proxy_marshal(k, 1, now(), code, 0);
    } else if (sscanf(line, "press %d", &code) == 1)
      wl_proxy_marshal(k, 1, now(), code, 1);
    else if (sscanf(line, "release %d", &code) == 1)
      wl_proxy_marshal(k, 1, now(), code, 0);
    else if (sscanf(line, "mods %d", &code) == 1)
      wl_proxy_marshal(k, 2, code, 0, 0, 0);
    wl_proxy_marshal(p, 4);
    if (wl_display_roundtrip(d) < 0)
      return 4;
    puts("OK");
  }
  return 0;
}
int main(int count, char **args) {
  setvbuf(stdout, NULL, _IOLBF, 0);
  d = wl_display_connect(NULL);
  if (!d || count < 2)
    return 2;
  mode = args[1];
  wl_registry_add_listener(wl_display_get_registry(d), &globals, NULL);
  wl_display_roundtrip(d);
  if (!strcmp(mode, "hand"))
    return count < 4 ? 2 : hand(atoi(args[2]), atoi(args[3]));
  if (!strcmp(mode, "clipboard") && count > 2)
    wanted = args[2];
  if (!compositor || !shm || !seat || !shell || !manager)
    return 3;
  xdg_wm_base_add_listener(shell, &pings, NULL);
  struct wl_data_device *device = wl_data_device_manager_get_data_device(manager, seat);
  wl_data_device_add_listener(device, &devices, NULL);
  surface = wl_compositor_create_surface(compositor);
  struct xdg_surface *x = xdg_wm_base_get_xdg_surface(shell, surface);
  xdg_surface_add_listener(x, &surfaces, NULL);
  struct xdg_toplevel *top = xdg_surface_get_toplevel(x);
  xdg_toplevel_add_listener(top, &tops, NULL);
  xdg_toplevel_set_app_id(top, "receiver");
  wl_surface_commit(surface);
  while (wl_display_dispatch(d) >= 0) {
  }
  return 0;
}
