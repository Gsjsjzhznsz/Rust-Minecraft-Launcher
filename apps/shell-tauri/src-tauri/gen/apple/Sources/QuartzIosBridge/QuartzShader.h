#pragma once
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

// Scan generated GLSL tokens. Ignore comments and never match identifier prefixes.
static int qIdent(char c) {
    return c=='_' || (c>='0' && c<='9') || (c>='a' && c<='z') || (c>='A' && c<='Z');
}
static const char *qSpace(const char *p) {
    for(;;) {
        p+=strspn(p," \t\r\n");
        if(!strncmp(p,"//",2)) p+=strcspn(p,"\n");
        else if(!strncmp(p,"/*",2)) {
            const char *end=strstr(p+2,"*/");
            if(!end) return p+strlen(p);
            p=end+2;
        } else return p;
    }
}
static const char *qWord(const char *p,const char *word) {
    size_t n=strlen(word);
    return !strncmp(p,word,n) && !qIdent(p[n]) ? qSpace(p+n) : NULL;
}
static const char *qFindWord(const char *p,const char *word) {
    for(p=qSpace(p);*p;p=qSpace(p)) {
        if(qWord(p,word)) return p;
        if(qIdent(*p)) while(qIdent(*p)) ++p;
        else ++p;
    }
    return NULL;
}
static const char *qName(const char *p,char name[128]) {
    size_t n=0;
    while(qIdent(p[n])) ++n;
    if(!n || n>=128 || (*p>='0' && *p<='9')) return NULL;
    memcpy(name,p,n); name[n]=0;
    return qSpace(p+n);
}

static int qDynamicIndex(const char *p,const char *name) {
    size_t n=strlen(name);
    while((p=qFindWord(p,name))) {
        p=qSpace(p+n);
        if(*p!='[') continue;
        const char *index=qSpace(p+1);
        size_t digits=strspn(index,"0123456789");
        if(!digits || *qSpace(index+digits)!=']') return 1;
    }
    return 0;
}

// Keep the public name/location. ANGLE requires constant indices on fragment
// outputs, but permits dynamic indexing of a private array. Wrap main so early
// returns also flush the result. discard still terminates the whole fragment.
static char *qFragmentArray(const char *src) {
    if(!strstr(src,"out") || !strchr(src,'[') || strstr(src,"quartzStageOut") ||
       strstr(src,"quartzShade")) return NULL;
    const char *p=src;
    while((p=qFindWord(p,"out"))) {
        p=qSpace(p+3);
        const char *type=qWord(p,"highp");
        if(!type) type=qWord(p,"mediump");
        if(!type) type=qWord(p,"lowp");
        const char *var=qWord(type?type:p,"vec4");
        if(!var) continue;
        char name[128];
        const char *b=qName(var,name);
        if(!b || *b!='[') continue;
        b=qSpace(b+1);
        if(*b<'1'||*b>'9') continue;
        char *end;
        long count=strtol(b,&end,10);
        if(count>8) continue;
        const char *close=qSpace(end);
        if(*close!=']') continue;
        const char *semi=qSpace(close+1);
        if(*semi!=';') continue;
        const char *rest=semi+1;
        const char *main=qFindWord(rest,"main");
        if(!main || *qSpace(main+4)!='(' || !qDynamicIndex(rest,name)) continue;
        size_t cap=strlen(src)+2048;
        char *result=malloc(cap);
        if(!result) return NULL;
        int n=snprintf(result,cap,"%.*s\nvec4 quartzStageOut[%ld];\n#define %s quartzStageOut\n"
            "%.*squartzShade%s\n#undef %s\nvoid main(){quartzShade();\n",
            (int)(rest-src),src,count,name,(int)(main-rest),rest,main+4,name);
        if(n<0 || (size_t)n>=cap) {free(result);return NULL;}
        for(int i=0;i<count;i++) {
            int used=snprintf(result+n,cap-n,"%s[%d]=quartzStageOut[%d];\n",name,i,i);
            if(used<0 || (size_t)used>=cap-n) {free(result);return NULL;}
            n+=used;
        }
        if(cap-(size_t)n<3) {free(result);return NULL;}
        memcpy(result+n,"}\n",3);
        return result;
    }
    return NULL;
}
