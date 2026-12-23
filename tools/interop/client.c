/* libwayland istemcisi: jw-wire'ın toplu fd, string, int ve new_id kodlamasını sınar.
 * 100 havuzu tek seferde yollar, 100 keymap olayını (hepsi fd'li) sırasıyla doğrular. */
#define _GNU_SOURCE
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>
#include <wayland-client.h>

static struct wl_shm *shm;
static struct wl_seat *seat;
static int keymaps, repeat_ok, name_ok;

#define CHECK(c) do { if (!(c)) { fprintf(stderr, "HATA satır %d: %s\n", __LINE__, #c); exit(1); } } while (0)

static void global(void *d, struct wl_registry *r, uint32_t id, const char *iface, uint32_t v) {
    (void)d; (void)v;
    if (!strcmp(iface, "wl_shm")) shm = wl_registry_bind(r, id, &wl_shm_interface, 1);
    if (!strcmp(iface, "wl_seat")) seat = wl_registry_bind(r, id, &wl_seat_interface, 7);
}
static void global_remove(void *d, struct wl_registry *r, uint32_t id) { (void)d; (void)r; (void)id; }
static const struct wl_registry_listener reg_l = { global, global_remove };

static void caps(void *d, struct wl_seat *s, uint32_t c) { (void)d; (void)s; CHECK(c == WL_SEAT_CAPABILITY_KEYBOARD); }
static void name(void *d, struct wl_seat *s, const char *n) { (void)d; (void)s; name_ok = !strcmp(n, "seat0"); }
static const struct wl_seat_listener seat_l = { caps, name };

static void keymap(void *d, struct wl_keyboard *k, uint32_t fmt, int32_t fd, uint32_t size) {
    (void)d; (void)k;
    char want[32], *p = mmap(NULL, size, PROT_READ, MAP_PRIVATE, fd, 0);
    CHECK(fmt == 1 && p != MAP_FAILED);
    int n = snprintf(want, sizeof want, "keymap %03d", keymaps++);
    CHECK((uint32_t)n == size && !memcmp(p, want, size));
    munmap(p, size);
    close(fd);
}
static void enter(void *d, struct wl_keyboard *k, uint32_t s, struct wl_surface *f, struct wl_array *a) { (void)d; (void)k; (void)s; (void)f; (void)a; }
static void leave(void *d, struct wl_keyboard *k, uint32_t s, struct wl_surface *f) { (void)d; (void)k; (void)s; (void)f; }
static void key(void *d, struct wl_keyboard *k, uint32_t s, uint32_t t, uint32_t c, uint32_t st) { (void)d; (void)k; (void)s; (void)t; (void)c; (void)st; }
static void mods(void *d, struct wl_keyboard *k, uint32_t s, uint32_t a, uint32_t b, uint32_t c, uint32_t g) { (void)d; (void)k; (void)s; (void)a; (void)b; (void)c; (void)g; }
static void repeat(void *d, struct wl_keyboard *k, int32_t rate, int32_t delay) { (void)d; (void)k; repeat_ok = rate == 25 && delay == -600; }
static const struct wl_keyboard_listener kb_l = { keymap, enter, leave, key, mods, repeat };

int main(void) {
    struct wl_display *dpy = wl_display_connect(NULL);
    CHECK(dpy);
    struct wl_registry *reg = wl_display_get_registry(dpy);
    wl_registry_add_listener(reg, &reg_l, NULL);
    CHECK(wl_display_roundtrip(dpy) >= 0 && shm && seat);
    wl_seat_add_listener(seat, &seat_l, NULL);
    for (int i = 0; i < 100; i++) {
        int fd = memfd_create("pool", MFD_CLOEXEC);
        CHECK(fd >= 0 && ftruncate(fd, 4096) == 0);
        struct wl_shm_pool *pool = wl_shm_create_pool(shm, fd, 4096);
        wl_buffer_destroy(wl_shm_pool_create_buffer(pool, 0, 4, 4, 16, WL_SHM_FORMAT_XRGB8888));
        wl_shm_pool_destroy(pool);
        close(fd);
    }
    wl_keyboard_add_listener(wl_seat_get_keyboard(seat), &kb_l, NULL);
    CHECK(wl_display_roundtrip(dpy) >= 0);
    CHECK(wl_display_roundtrip(dpy) >= 0);
    CHECK(keymaps == 100 && repeat_ok && name_ok);
    CHECK(wl_display_get_error(dpy) == 0);
    wl_display_disconnect(dpy);
    puts("client.c: tamam");
    return 0;
}
