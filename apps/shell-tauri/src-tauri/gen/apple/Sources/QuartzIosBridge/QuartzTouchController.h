// QuartzTouchController.h — iOS TouchController Mod UDP 代理协议桥（::1 / 127.0.0.1:12450）
//
// 实现 TouchController 模组标准 Proxy Client 协议：
//   - AddPointer    (type=1): [u32 type][u32 index][f32 x][f32 y]（归一化 0.0..1.0，大端序）
//   - RemovePointer (type=2): [u32 type][u32 index]
//   - ClearPointer  (type=3): [u32 type]
// 仅在环境变量 TOUCH_CONTROLLER_PROXY_PORT 有效（>0）时启用，全非阻塞 UDP 发送。

#import <UIKit/UIKit.h>

NS_ASSUME_NONNULL_BEGIN

#ifdef __cplusplus
extern "C" {
#endif

/// 当前会话是否启用了 TouchController UDP 代理通道（由 TOUCH_CONTROLLER_PROXY_PORT 控制）。
BOOL quartz_touch_controller_is_enabled(void);

/// 通知 TouchController 模组清空全部活跃触点并重置本地指针表（切后台/退出游戏时调用）。
void quartz_touch_controller_reset(void);

#ifdef __cplusplus
}
#endif

@interface QuartzTouchController : NSObject

+ (instancetype)sharedController;

/// 在触摸开始/移动/结束/取消时转发标准化多指坐标到 TouchController 模组。
- (void)handleTouchesBegan:(NSSet<UITouch *> *)touches inView:(UIView *)view;
- (void)handleTouchesMoved:(NSSet<UITouch *> *)touches inView:(UIView *)view;
- (void)handleTouchesEnded:(NSSet<UITouch *> *)touches inView:(UIView *)view;
- (void)handleTouchesCancelled:(NSSet<UITouch *> *)touches inView:(UIView *)view;

/// 发送 ClearPointer 并释放所有指针槽位。
- (void)clearAllPointers;

@end

NS_ASSUME_NONNULL_END
