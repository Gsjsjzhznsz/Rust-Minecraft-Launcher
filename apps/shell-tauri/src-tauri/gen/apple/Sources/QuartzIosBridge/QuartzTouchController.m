// QuartzTouchController.m — iOS TouchController Mod UDP 代理协议实现

#import "QuartzTouchController.h"

#include <arpa/inet.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

static const uint32_t kQzTcMsgAddPointer = 1;
static const uint32_t kQzTcMsgRemovePointer = 2;
static const uint32_t kQzTcMsgClearPointer = 3;

#define QZ_TC_MAX_POINTERS 16

typedef struct {
    void *touchKey;      // 非持有 UITouch 指针身份标识
    uint32_t pointerId;  // 单调递增 TouchController 指针 ID
    BOOL active;
} QzTcPointerSlot;

static int quartz_tc_read_port_from_env(void) {
    const char *raw = getenv("TOUCH_CONTROLLER_PROXY_PORT");
    if (!raw || !raw[0]) return 0;
    long port = strtol(raw, NULL, 10);
    if (port <= 0 || port > 65535) return 0;
    return (int)port;
}

static inline void quartz_tc_write_u32_be(uint8_t *dst, uint32_t v) {
    dst[0] = (uint8_t)((v >> 24) & 0xFF);
    dst[1] = (uint8_t)((v >> 16) & 0xFF);
    dst[2] = (uint8_t)((v >> 8) & 0xFF);
    dst[3] = (uint8_t)(v & 0xFF);
}

static inline void quartz_tc_write_f32_be(uint8_t *dst, float f) {
    uint32_t bits = 0;
    memcpy(&bits, &f, sizeof(bits));
    quartz_tc_write_u32_be(dst, bits);
}

@interface QuartzTouchController () {
    int _sockFd;
    int _port;
    struct sockaddr_in _destAddr;
    uint32_t _nextPointerId;
    QzTcPointerSlot _slots[QZ_TC_MAX_POINTERS];
}
@end

@implementation QuartzTouchController

+ (instancetype)sharedController {
    static QuartzTouchController *sInstance = nil;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        sInstance = [[QuartzTouchController alloc] init];
    });
    return sInstance;
}

- (instancetype)init {
    self = [super init];
    if (self) {
        _sockFd = -1;
        _port = 0;
        _nextPointerId = 1;
        memset(&_destAddr, 0, sizeof(_destAddr));
        memset(_slots, 0, sizeof(_slots));
    }
    return self;
}

- (void)dealloc {
    if (_sockFd >= 0) {
        close(_sockFd);
        _sockFd = -1;
    }
}

- (BOOL)ensureSocketReady {
    int envPort = quartz_tc_read_port_from_env();
    if (envPort <= 0) {
        return NO;
    }
    if (_sockFd >= 0 && _port == envPort) {
        return YES;
    }
    if (_sockFd >= 0) {
        close(_sockFd);
        _sockFd = -1;
    }
    int fd = socket(AF_INET, SOCK_DGRAM, 0);
    if (fd < 0) {
        return NO;
    }
    int flags = fcntl(fd, F_GETFL, 0);
    if (flags >= 0) {
        (void)fcntl(fd, F_SETFL, flags | O_NONBLOCK);
    }
    memset(&_destAddr, 0, sizeof(_destAddr));
    _destAddr.sin_family = AF_INET;
    _destAddr.sin_port = htons((uint16_t)envPort);
    _destAddr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    _sockFd = fd;
    _port = envPort;
    return YES;
}

- (void)sendDatagram:(const uint8_t *)bytes length:(size_t)len {
    if (![self ensureSocketReady]) return;
    (void)sendto(_sockFd, bytes, len, 0, (const struct sockaddr *)&_destAddr, sizeof(_destAddr));
}

- (void)sendAddPointer:(uint32_t)pointerId normX:(float)nx normY:(float)ny {
    uint8_t buf[16];
    quartz_tc_write_u32_be(buf + 0, kQzTcMsgAddPointer);
    quartz_tc_write_u32_be(buf + 4, pointerId);
    quartz_tc_write_f32_be(buf + 8, nx);
    quartz_tc_write_f32_be(buf + 12, ny);
    [self sendDatagram:buf length:sizeof(buf)];
}

- (void)sendRemovePointer:(uint32_t)pointerId {
    uint8_t buf[8];
    quartz_tc_write_u32_be(buf + 0, kQzTcMsgRemovePointer);
    quartz_tc_write_u32_be(buf + 4, pointerId);
    [self sendDatagram:buf length:sizeof(buf)];
}

- (void)sendClearPointer {
    uint8_t buf[4];
    quartz_tc_write_u32_be(buf + 0, kQzTcMsgClearPointer);
    [self sendDatagram:buf length:sizeof(buf)];
}

- (uint32_t)pointerIdForTouch:(UITouch *)touch createIfMissing:(BOOL)create {
    void *key = (__bridge void *)touch;
    int freeIdx = -1;
    for (int i = 0; i < QZ_TC_MAX_POINTERS; i++) {
        if (_slots[i].active && _slots[i].touchKey == key) {
            return _slots[i].pointerId;
        }
        if (!_slots[i].active && freeIdx < 0) {
            freeIdx = i;
        }
    }
    if (!create || freeIdx < 0) {
        return 0;
    }
    uint32_t pid = _nextPointerId++;
    if (pid == 0) {
        pid = _nextPointerId++;
    }
    _slots[freeIdx].active = YES;
    _slots[freeIdx].touchKey = key;
    _slots[freeIdx].pointerId = pid;
    return pid;
}

- (uint32_t)removeSlotForTouch:(UITouch *)touch {
    void *key = (__bridge void *)touch;
    for (int i = 0; i < QZ_TC_MAX_POINTERS; i++) {
        if (_slots[i].active && _slots[i].touchKey == key) {
            uint32_t pid = _slots[i].pointerId;
            _slots[i].active = NO;
            _slots[i].touchKey = NULL;
            _slots[i].pointerId = 0;
            return pid;
        }
    }
    return 0;
}

- (void)forwardTouch:(UITouch *)touch inView:(UIView *)view createIfMissing:(BOOL)create {
    CGSize sz = view.bounds.size;
    if (sz.width < 1.0 || sz.height < 1.0) return;
    uint32_t pid = [self pointerIdForTouch:touch createIfMissing:create];
    if (pid == 0) return;
    CGPoint loc = [touch locationInView:view];
    float nx = (float)MIN(MAX(loc.x / sz.width, 0.0), 1.0);
    float ny = (float)MIN(MAX(loc.y / sz.height, 0.0), 1.0);
    [self sendAddPointer:pid normX:nx normY:ny];
}

- (void)handleTouchesBegan:(NSSet<UITouch *> *)touches inView:(UIView *)view {
    if (!quartz_touch_controller_is_enabled()) return;
    for (UITouch *t in touches) {
        [self forwardTouch:t inView:view createIfMissing:YES];
    }
}

- (void)handleTouchesMoved:(NSSet<UITouch *> *)touches inView:(UIView *)view {
    if (!quartz_touch_controller_is_enabled()) return;
    for (UITouch *t in touches) {
        [self forwardTouch:t inView:view createIfMissing:NO];
    }
}

- (void)handleTouchesEnded:(NSSet<UITouch *> *)touches inView:(UIView *)view {
    (void)view;
    if (!quartz_touch_controller_is_enabled()) return;
    for (UITouch *t in touches) {
        uint32_t pid = [self removeSlotForTouch:t];
        if (pid != 0) {
            [self sendRemovePointer:pid];
        }
    }
}

- (void)handleTouchesCancelled:(NSSet<UITouch *> *)touches inView:(UIView *)view {
    [self handleTouchesEnded:touches inView:view];
}

- (void)clearAllPointers {
    memset(_slots, 0, sizeof(_slots));
    if (quartz_touch_controller_is_enabled()) {
        [self sendClearPointer];
    }
}

@end

BOOL quartz_touch_controller_is_enabled(void) {
    return quartz_tc_read_port_from_env() > 0;
}

void quartz_touch_controller_reset(void) {
    [[QuartzTouchController sharedController] clearAllPointers];
}
