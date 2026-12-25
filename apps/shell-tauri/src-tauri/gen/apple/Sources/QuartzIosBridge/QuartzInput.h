#pragma once
#include <stdint.h>
void quartzCursor(double x,double y,double width,double height,int tap);
void quartzPointer(double x,double y,double width,double height,int transition);
void quartzSurfaceActive(int active);
int quartzSurfaceReady(void);
int quartzOverflow(void);
int quartz_input_snapshot(const uint64_t **events);
void pojavRewindEvents(void);
