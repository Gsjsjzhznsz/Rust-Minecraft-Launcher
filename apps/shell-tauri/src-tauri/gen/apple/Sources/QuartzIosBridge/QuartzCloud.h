#pragma once
// Vanilla 1.21.11 uses one signed byte per texel. ANGLE Metal lacks
// texelFetch(isamplerBuffer, int). A single array layer avoids disturbing
// the game's cached GL_TEXTURE_2D bindings. No CPU copy or readback.
enum { QBufferTexture=0x8C2A, QArrayTexture=0x8C1A, QUnpack=0x88EC, QR8I=0x8231 };
static _Thread_local struct {
    void (*bind)(unsigned,unsigned), (*buffer)(unsigned,unsigned), (*sampler)(unsigned,unsigned);
    void (*integer)(unsigned,int *), (*store)(unsigned,int), (*param)(unsigned,unsigned,int);
    void (*image)(unsigned,int,int,int,int,int,int,unsigned,unsigned,const void *);
    void (*upload)(unsigned,int,int,int,int,int,int,int,unsigned,unsigned,const void *);
    void (*native)(unsigned,unsigned,unsigned);
    unsigned enabled, uploads;
} cloud;
#include "QuartzTerrain.h"

static void qCloudPrepare(void *lib) {
    memset(&cloud,0,sizeof cloud);
    cloud.bind=dlsym(lib,"glBindTexture");
    cloud.buffer=dlsym(lib,"glBindBuffer");
    cloud.sampler=dlsym(lib,"glBindSampler");
    cloud.integer=dlsym(lib,"glGetIntegerv");
    cloud.store=dlsym(lib,"glPixelStorei");
    cloud.param=dlsym(lib,"glTexParameteri");
    cloud.image=dlsym(lib,"glTexImage3D");
    cloud.upload=dlsym(lib,"glTexSubImage3D");
    cloud.native=dlsym(lib,"glTexBuffer");
}

static void qCloudBind(unsigned target,unsigned texture) {
    if((!cloud.enabled && !terrain.enabled) || target!=QBufferTexture) {
        cloud.bind(target,texture);
        return;
    }
    cloud.bind(QArrayTexture,texture);
    if(texture) {
        int unit=0;
        cloud.integer(0x84E0,&unit);
        if(unit>=0x84C0) cloud.sampler((unsigned)(unit-0x84C0),0);
    }
}

static void qCloudBuffer(unsigned target,unsigned format,unsigned buffer) {
    if((!cloud.enabled && !terrain.enabled) || target!=QBufferTexture) {
        if(cloud.native) cloud.native(target,format,buffer);
        return;
    }
    if(!buffer) return;
    if(terrain.enabled && format==QRgba32ui) { qTerrainBuffer(buffer); return; }
    if(format!=QR8I) { LOG("Q13K CLOUD unsupported format=%x",format); return; }
    int previous=0,size=0;
    cloud.integer(0x88EF,&previous);
    cloud.buffer(QUnpack,buffer);
    qgl.parameter(QUnpack,0x8764,&size);
    int rows=size/1024,tail=size%1024;
    if(size<=0 || rows+(tail!=0)>qgl.maximum) {
        cloud.buffer(QUnpack,previous);
        LOG("Q13K CLOUD invalid bytes=%d",size);
        return;
    }
    const unsigned keys[]={0x0CF5,0x0CF2,0x0CF3,0x0CF4,0x806D,0x806E};
    int saved[6];
    for(int i=0;i<6;i++) {
        cloud.integer(keys[i],&saved[i]);
        cloud.store(keys[i],i==0?1:0);
    }
    cloud.param(QArrayTexture,0x2801,0x2600);
    cloud.param(QArrayTexture,0x2800,0x2600);
    cloud.param(QArrayTexture,0x813D,0);
    cloud.buffer(QUnpack,0);
    cloud.image(QArrayTexture,0,QR8I,1024,rows+(tail!=0),1,0,0x8D94,0x1400,NULL);
    cloud.buffer(QUnpack,buffer);
    if(rows) cloud.upload(QArrayTexture,0,0,0,0,1024,rows,1,0x8D94,0x1400,NULL);
    if(tail) cloud.upload(QArrayTexture,0,0,rows,0,tail,1,1,0x8D94,0x1400,(void *)(size_t)(rows*1024));
    for(int i=0;i<6;i++) cloud.store(keys[i],saved[i]);
    cloud.buffer(QUnpack,previous);
    if(++cloud.uploads<=3) LOG("Q13K CLOUD upload=%u bytes=%d",cloud.uploads,size);
}

// RenderPearl assigns generated uniform names. Match the signed buffer type
// and its own fetches, leaving the uniform name and other samplers intact.
static int qCloudSource(unsigned id,char *src) {
    const char *type=qFindWord(src,"isamplerBuffer");
    if(!type || qFindWord(type+14,"isamplerBuffer") || strstr(src,"quartzFace")) return 0;
    char name[128];
    const char *var=qSpace(type+14);
    const char *semi=qName(var,name);
    if(!semi || *semi!=';') return 0;
    if(!cloud.bind || !cloud.buffer || !cloud.sampler || !cloud.integer || !cloud.store ||
       !cloud.param || !cloud.image || !cloud.upload || qgl.maximum<1024) {
        LOG("Q13K CLOUD missing array texture support");
        return 0;
    }
    unsigned count=0;
    const char *rest=semi+1;
    for(const char *f=rest;(f=qFindWord(f,"texelFetch"));f+=10) {
        const char *open=qSpace(f+10);
        if(*open!='(') continue;
        const char *comma=qWord(qSpace(open+1),name);
        if(!comma || *comma!=',') continue;
        memcpy(src+(f-src),"quartzFace",10);
        count++;
    }
    if(!count) return 0;
    const char *parts[]={src,"isampler2DArray ",var,
        "\nivec4 quartzFace(isampler2DArray t,int i){return texelFetch(t,ivec3(i%1024,i/1024,0),0);}\n",rest};
    int lengths[]={(int)(type-src),-1,(int)(rest-var),-1,-1};
    qgl.source(id,5,parts,lengths);
    cloud.enabled=1;
    LOG("Q13K CLOUD shader=%u fetches=%u",id,count);
    return 1;
}
