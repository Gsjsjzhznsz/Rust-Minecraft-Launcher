#pragma once
#include <stdint.h>
enum { QKey=4, QText, QScroll, QFocus, QMouse, QHover, QTap, QCompose, QEventCapacity=128 };
typedef struct { int kind; double a,b; } QuartzEvent;
void quartzKey(int hid,int down,int mods,uint32_t scalar);
void qcMove(unsigned oldMask,unsigned mask);
void quartzMouse(int index,int down);
void quartzCompose(const uint16_t *text,unsigned length);
void quartzCommitText(const uint16_t *text, unsigned length);
void quartzScroll(double x,double y);
void quartzFocus(int active);
int quartzDrain(QuartzEvent *out,double timeout);

static inline int quartzHID(int h) {
    if(h>=4 && h<=29) return 'A'+h-4;
    if(h>=30 && h<=39) return '0'+(h-29)%10;
    if(h>=58 && h<=69) return 290+h-58;
    if(h>=89 && h<=97) return 321+h-89;
    if(h>=104 && h<=115) return 302+h-104;
    static const int special[]={
        257,256,259,258,32,45,61,91,93,92,35,59,39,96,44,46,47,280
    };
    static const int nav[]={283,281,284,260,268,266,261,269,267,262,263,264,265,282,331,332,333,334,335};
    static const int mod[]={341,340,342,343,345,344,346,347};
    if(h>=40 && h<=57) return special[h-40];
    if(h>=70 && h<=88) return nav[h-70];
    if(h>=224 && h<=231) return mod[h-224];
    return h==98?320:h==99?330:h==100?92:h==101?348:h==103?336:-1;
}
static inline int quartzKeyLabel(int key,int scan) {
    if(key==-1) key=quartzHID(scan);
    if(key>=65 && key<=90) return key+32;
    if(key>=320 && key<=329) return key-320+'0';
    if(key>=330 && key<=336 && key!=335) return "./*-+\r="[key-330];
    return (key==32 || key==39 || (key>=44 && key<=57) || key==59 ||
            key==61 || (key>=91 && key<=93) || key==96) ? key : 0;
}
