// Link the original Quartz command table without building or embedding Sunrise.
#include <stdint.h>
#include <stdio.h>
int sunrise_embed_start(const char *resources, const char *home, const char *game,
                        int kind, void *surface, uint32_t width, uint32_t height,
                        char *error, int capacity) {
    if (error && capacity > 0) snprintf(error, capacity, "Sunrise disabled in this IPA");
    return -1;
}
int sunrise_embed_status(char *out, int capacity) {
    if (out && capacity > 0) out[0] = 0;
    return -1;
}
int sunrise_embed_stop(void) { return -1; }
void sunrise_embed_key(const char *name, int pressed) {}
void sunrise_embed_turn(float x, float y) {}
void sunrise_embed_scroll(float x, float y, float steps) {}
void sunrise_embed_resize(uint32_t w, uint32_t h) {}
void sunrise_embed_focus(int focused) {}
void sunrise_embed_touch(float x, float y, int phase, long pointer) {}
