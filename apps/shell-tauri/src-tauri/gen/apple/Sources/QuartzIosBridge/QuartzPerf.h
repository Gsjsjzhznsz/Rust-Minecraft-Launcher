#pragma once
#include <stdint.h>
#include <stdio.h>
#include <string.h>

// Fixed 0.25 ms buckets through 1024 ms. Overflow percentiles are lower bounds.
typedef struct {
    uint32_t histogram[4097],count,overBudget,over50,over100;
    uint64_t ns,worst;
} QuartzDistribution;

static inline unsigned qPhase(int mode,const unsigned char *hid) {
    if(mode!=0x34003) return 0;
    return (hid[26] || hid[4] || hid[22] || hid[7]) ? 2 : 1;
}
static inline void qCollect(QuartzDistribution *s,uint64_t ns,int hz) {
    unsigned bin=ns>1024000000ULL?4096u:(unsigned)((ns+249999)/250000);
    s->histogram[bin]++;
    s->count++;
    s->ns+=ns;
    if(ns>s->worst) s->worst=ns;
    if(hz>0 && ns>1000000000ULL/(unsigned)hz) s->overBudget++;
    if(ns>50000000) s->over50++;
    if(ns>100000000) s->over100++;
}
static inline double qPercentile(const QuartzDistribution *s,unsigned percentile) {
    uint64_t rank=((uint64_t)s->count*percentile+99)/100;
    for(unsigned i=0;i<4097;i++) {
        if(rank<=s->histogram[i]) return i*0.25;
        rank-=s->histogram[i];
    }
    return 0;
}
static inline void qDistributionLine(FILE *out,const char *label,const QuartzDistribution *s) {
    if(!s->count || !s->ns) return;
    fprintf(out,"%s n=%u seconds=%.3f fps=%.2f p50_ms=%.2f p95_ms=%.2f p99_ms=%.2f worst_ms=%.2f over_budget=%u over50=%u over100=%u\n",
        label,s->count,s->ns/1e9,s->count*1e9/s->ns,qPercentile(s,50),
        qPercentile(s,95),qPercentile(s,99),s->worst/1e6,s->overBudget,s->over50,s->over100);
}
