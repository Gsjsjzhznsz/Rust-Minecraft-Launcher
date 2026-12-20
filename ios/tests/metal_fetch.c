#include "QuartzMetalFetch.h"
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
int main(int argc,char **argv) {
    static char input[1048576],out[1049600];
    strcpy(input,"struct ANGLE_TextureEnv {thread T *texture;};\n"
        "ANGLE_TextureEnv<metal::texture_buffer<uint32_t>> env;\n"
        "auto v=ANGLE_texelFetch(env,offset);");
    if(argc==2 && strstr(argv[1],".metal")) {
        FILE *f=fopen(argv[1],"rb");
        assert(f);
        size_t n=fread(input,1,sizeof(input)-1,f);
        input[n]=0;
        fclose(f);
    }
    const char *p=qFetchInsertion(input);
    assert(p && p[-1]==';');
    snprintf(out,sizeof out,"%.*s%s%s",(int)(p-input),input,Q_FETCH_MSL,p);
    assert(!qFetchInsertion(out));
    assert(!qFetchInsertion("struct ANGLE_TextureEnv {}; ANGLE_texelFetch(t,i,0)"));
    assert(!qFetchInsertion("metal::texture_buffer<int> t;"));
    puts("Metal buffer fetch insertion OK");
    return 0;
}
