// SPDX-License-Identifier: GPL-3.0-or-later
// A sound card that is not there, as a plug-in of the system's sound library.
// It runs by the clock of the computer, tells its delay as real cards do, and
// gives an overrun or an underrun to a program that comes too late.
//
// In the folder that `dir` names it keeps
//   air      what goes out, at the place of its moment, for the input to hear
//   room     read if it is there: sound that the input hears besides, round
//            and round, as 32-bit floats in stereo
//   deaf     where this file is, the input does not hear the output
//   stumble  where this file is, the input overruns once, and the file goes
//   said     a line for each start, stop, overrun and underrun
//   out.f32  everything that was played, in the order it came
#define _GNU_SOURCE
#include <alsa/asoundlib.h>
#include <alsa/pcm_external.h>
#include <fcntl.h>
#include <math.h>
#include <sys/mman.h>
#include <sys/timerfd.h>
#include <time.h>
#include <unistd.h>

#define AIR (1u << 20)
#define AHEAD (1u << 17)

typedef struct {
    snd_pcm_ioplug_t io;
    char dir[3000];
    int timer, input, runs;
    double start;
    // Frames that the program has given or taken since the start.
    unsigned long long done;
    float *air, *room;
    size_t room_len;
    FILE *out;
    // What is played before the moment of its first frame is known.
    float ahead[2 * AHEAD];
} Card;

static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec + t.tv_nsec * 1e-9;
}
static const char *in_dir(Card *c, const char *name) {
    static __thread char path[3100];
    snprintf(path, sizeof path, "%s/%s", c->dir, name);
    return path;
}
static void say(Card *c, const char *what) {
    FILE *f = fopen(in_dir(c, "said"), "a");
    if (!f) return;
    fprintf(f, "%s %s %.4f %llu\n", c->input ? "in" : "out", what, now(), c->done);
    fclose(f);
}
static void ring(Card *c, long first, long every) {
    struct itimerspec t = {{0, every}, {0, first}};
    timerfd_settime(c->timer, 0, &t, 0);
}
static void hush(Card *c) {
    unsigned long long times;
    while (read(c->timer, &times, 8) == 8) {}
}
static unsigned long long begun(Card *c) {
    return (unsigned long long)llround(c->start * c->io.rate);
}
static void sound(Card *c, unsigned long long at, const float *frame) {
    for (int k = 0; k < 2; k++) {
        c->air[2 * (at % AIR) + k] = frame[k];
        // Nothing of an earlier round is heard again.
        c->air[2 * ((at + AIR / 2) % AIR) + k] = 0;
    }
}

static int card_start(snd_pcm_ioplug_t *io) {
    Card *c = io->private_data;
    c->start = now();
    c->runs = 1;
    say(c, "start");
    for (unsigned long long i = 0; !c->input && i < c->done && i < AHEAD; i++)
        sound(c, begun(c) + i, c->ahead + 2 * i);
    long half = 1e9 * io->period_size / io->rate / 2;
    ring(c, half, half);
    return 0;
}
static int card_stop(snd_pcm_ioplug_t *io) {
    Card *c = io->private_data;
    if (c->runs) say(c, "stop");
    c->runs = 0;
    return 0;
}
static unsigned long long passed(Card *c) {
    return c->runs ? (now() - c->start) * c->io.rate : 0;
}
static snd_pcm_sframes_t card_pointer(snd_pcm_ioplug_t *io) {
    Card *c = io->private_data;
    if (!c->runs) return 0;
    hush(c);
    unsigned long long at = passed(c);
    int late = c->input ? at > c->done + io->buffer_size : at > c->done;
    if (c->input && unlink(in_dir(c, "stumble")) == 0) late = 1;
    if (late) {
        say(c, c->input ? "over" : "under");
        return -EPIPE;
    }
    return at % io->buffer_size;
}
static snd_pcm_sframes_t card_transfer(snd_pcm_ioplug_t *io, const snd_pcm_channel_area_t *areas,
                                       snd_pcm_uframes_t offset, snd_pcm_uframes_t frames) {
    Card *c = io->private_data;
    float *data = (float *)((char *)areas[0].addr + (areas[0].first + offset * areas[0].step) / 8);
    unsigned long long from = begun(c) + c->done;
    int deaf = c->input && access(in_dir(c, "deaf"), F_OK) == 0;
    for (snd_pcm_uframes_t i = 0; i < frames; i++) {
        float *f = data + 2 * i;
        if (c->input) {
            for (int k = 0; k < 2; k++) {
                f[k] = deaf ? 0 : c->air[2 * ((from + i) % AIR) + k];
                if (c->room) f[k] += c->room[2 * ((from + i) % c->room_len) + k];
            }
        } else if (c->runs) {
            sound(c, from + i, f);
        } else if (c->done + i < AHEAD) {
            memcpy(c->ahead + 2 * (c->done + i), f, 2 * sizeof *f);
        }
    }
    if (c->out) fwrite(data, 2 * sizeof *data, frames, c->out);
    c->done += frames;
    return frames;
}
static int card_prepare(snd_pcm_ioplug_t *io) {
    Card *c = io->private_data;
    c->runs = 0;
    c->done = 0;
    ring(c, 1, 1000000);
    return 0;
}
static int card_revents(snd_pcm_ioplug_t *io, struct pollfd *fds, unsigned n, unsigned short *out) {
    Card *c = io->private_data;
    (void)n;
    *out = 0;
    if (!(fds[0].revents & POLLIN)) return 0;
    snd_pcm_sframes_t room = snd_pcm_avail_update(io->pcm);
    if (room < 0 || (snd_pcm_uframes_t)room >= io->period_size) *out = c->input ? POLLIN : POLLOUT;
    else hush(c);
    return 0;
}
static int card_delay(snd_pcm_ioplug_t *io, snd_pcm_sframes_t *delay) {
    Card *c = io->private_data;
    long long at = passed(c), done = c->done;
    *delay = c->input ? at - done : done - at;
    return 0;
}
static int card_close(snd_pcm_ioplug_t *io) {
    Card *c = io->private_data;
    if (c->out) fclose(c->out);
    munmap(c->air, AIR * 8);
    close(c->timer);
    free(c->room);
    free(c);
    return 0;
}
static const snd_pcm_ioplug_callback_t calls = {
    .start = card_start,
    .stop = card_stop,
    .pointer = card_pointer,
    .transfer = card_transfer,
    .prepare = card_prepare,
    .close = card_close,
    .poll_revents = card_revents,
    .delay = card_delay,
};

SND_PCM_PLUGIN_DEFINE_FUNC(card) {
    (void)root;
    const char *dir = NULL;
    snd_config_iterator_t i, next;
    snd_config_for_each(i, next, conf) {
        snd_config_t *n = snd_config_iterator_entry(i);
        const char *id;
        if (snd_config_get_id(n, &id) == 0 && !strcmp(id, "dir")) snd_config_get_string(n, &dir);
    }
    if (!dir) return -EINVAL;
    Card *c = calloc(1, sizeof *c);
    if (!c) return -ENOMEM;
    snprintf(c->dir, sizeof c->dir, "%s", dir);
    c->input = stream == SND_PCM_STREAM_CAPTURE;
    int f = open(in_dir(c, "air"), O_RDWR | O_CREAT, 0600);
    if (f < 0 || ftruncate(f, AIR * 8)) return -errno;
    c->air = mmap(0, AIR * 8, PROT_READ | PROT_WRITE, MAP_SHARED, f, 0);
    close(f);
    if (c->air == MAP_FAILED) return -errno;
    FILE *room = c->input ? fopen(in_dir(c, "room"), "rb") : NULL;
    if (room) {
        fseek(room, 0, SEEK_END);
        c->room_len = ftell(room) / 8;
        rewind(room);
        c->room = calloc(c->room_len + 1, 8);
        if (fread(c->room, 8, c->room_len, room) != c->room_len || !c->room_len) c->room = NULL;
        fclose(room);
    }
    if (!c->input) c->out = fopen(in_dir(c, "out.f32"), "ab");
    c->timer = timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK | TFD_CLOEXEC);
    c->io.version = SND_PCM_IOPLUG_VERSION;
    c->io.name = "A card that is not there";
    c->io.callback = &calls;
    c->io.private_data = c;
    c->io.poll_fd = c->timer;
    c->io.poll_events = POLLIN;
    int e = snd_pcm_ioplug_create(&c->io, name, stream, mode);
    if (e < 0) return e;
    const unsigned ways[] = {SND_PCM_ACCESS_RW_INTERLEAVED, SND_PCM_ACCESS_MMAP_INTERLEAVED};
    const unsigned formats[] = {SND_PCM_FORMAT_FLOAT_LE}, rates[] = {44100, 48000, 88200, 96000};
    snd_pcm_ioplug_set_param_list(&c->io, SND_PCM_IOPLUG_HW_ACCESS, 2, ways);
    snd_pcm_ioplug_set_param_list(&c->io, SND_PCM_IOPLUG_HW_FORMAT, 1, formats);
    snd_pcm_ioplug_set_param_list(&c->io, SND_PCM_IOPLUG_HW_RATE, 4, rates);
    snd_pcm_ioplug_set_param_minmax(&c->io, SND_PCM_IOPLUG_HW_CHANNELS, 2, 2);
    snd_pcm_ioplug_set_param_minmax(&c->io, SND_PCM_IOPLUG_HW_PERIOD_BYTES, 128, 1 << 18);
    snd_pcm_ioplug_set_param_minmax(&c->io, SND_PCM_IOPLUG_HW_BUFFER_BYTES, 512, 1 << 20);
    snd_pcm_ioplug_set_param_minmax(&c->io, SND_PCM_IOPLUG_HW_PERIODS, 2, 64);
    *pcmp = c->io.pcm;
    return 0;
}
SND_PCM_PLUGIN_SYMBOL(card);
