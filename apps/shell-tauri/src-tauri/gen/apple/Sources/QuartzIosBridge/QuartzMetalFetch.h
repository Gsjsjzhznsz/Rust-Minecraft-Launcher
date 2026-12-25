#pragma once
#include <string.h>
// ANGLE emits the texture_buffer binding but omits its two-argument overload.
// Only extend the generated environment when the overload is missing.
static inline const char *qFetchInsertion(const char *s) {
    if (!s || !strstr(s,"ANGLE_texelFetch(") || !strstr(s,"metal::texture_buffer<")) return NULL;
    const char *env=strstr(s,"struct ANGLE_TextureEnv");
    const char *end=env?strstr(env,"};"):NULL;
    if (!end) return NULL;
    for (const char *p=s;(p=strstr(p,"ANGLE_texelFetch("));) {
        p+=sizeof("ANGLE_texelFetch(")-1;
        p+=strspn(p," \t\r\n");
        if (!strncmp(p,"thread",6) || !strncmp(p,"ANGLE_TextureEnv",16)) return NULL;
    }
    return end+2;
}
#define Q_FETCH_MSL "\ntemplate <typename T>\n" \
"inline auto ANGLE_texelFetch(thread ANGLE_TextureEnv<metal::texture_buffer<T>> &env, int i) {\n" \
"    return env.texture->read(uint32_t(i));\n}\n"
