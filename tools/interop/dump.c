/* wayland-scanner'ın ürettiği tabloları dump_tables.rs ile aynı biçimde yazar. */
#include <stdio.h>
#include <wayland-util.h>
#define X(n) extern const struct wl_interface n##_interface;
#include "ifaces.h"
#undef X

static void dump(const struct wl_interface *i, const char *tag, const struct wl_message *m, int n) {
    for (; n--; m++) {
        printf("%s %s %s %s ", i->name, tag, m->name, m->signature);
        int k = 0;
        for (const char *s = m->signature; *s; s++) {
            if (*s < 'a') continue; /* sürüm rakamı ya da '?' */
            printf("%s%s", k ? "," : "", m->types[k] ? m->types[k]->name : "-");
            k++;
        }
        puts("");
    }
}

static void all(const struct wl_interface *i) {
    printf("%s v%d\n", i->name, i->version);
    dump(i, "req", i->methods, i->method_count);
    dump(i, "ev", i->events, i->event_count);
}

int main(void) {
#define X(n) all(&n##_interface);
#include "ifaces.h"
    return 0;
}
