//! 触摸输入层：全局事件队列（iOS ObjC 胶水投递）+ 双端一致的虚拟操控
//! 状态机（左下虚拟摇杆 / 右侧滑动转视角 / 右下跳跃按钮）。
//!
//! 坐标口径：画布像素坐标，原点左上，y 向下（UIKit/Android 一致），
//! 引擎侧自行翻转语义（拖动向下 = 视角向下）。

use std::collections::VecDeque;
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Began,
    Moved,
    Ended,
    Cancelled,
}

impl Phase {
    /// ObjC 传入的 int 相位：0=Began 1=Moved 2=Ended 3=Cancelled。
    pub fn from_c(v: i32) -> Phase {
        match v {
            0 => Phase::Began,
            1 => Phase::Moved,
            2 => Phase::Ended,
            _ => Phase::Cancelled,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TouchEv {
    pub x: f32,
    pub y: f32,
    pub phase: Phase,
    pub id: u64,
}

/// 全局触摸队列（iOS 路径：ObjC → rustmc_ios_touch → 此处；引擎每帧
/// drain）。上限 256 防积压（正常一帧 ≤ 指针数 × 事件数，远小于上限）。
static QUEUE: Mutex<VecDeque<TouchEv>> = Mutex::new(VecDeque::new());

pub(crate) fn push_global(ev: TouchEv) {
    if let Ok(mut q) = QUEUE.lock() {
        if q.len() < 256 {
            q.push_back(ev);
        }
    }
}

/// 取走全部待处理事件（引擎每帧一次）。
pub fn drain_global() -> Vec<TouchEv> {
    QUEUE
        .lock()
        .map(|mut q| q.drain(..).collect())
        .unwrap_or_default()
}

/// 虚拟摇杆满程半径（像素）。
const JOY_RADIUS: f32 = 52.0;
/// 跳跃按钮：中心距右下角偏移与半径。
const JUMP_INSET: f32 = 70.0;
const JUMP_RADIUS: f32 = 58.0;
/// 退出按钮触区：HUD 右上角（像素，相对屏幕右上角宽×高）。与 engine.rs
/// build_hud 绘制的「退出」文字对齐：按钮在 (screen_w - 2*cell - 16, 10)，
/// cell = 24 × scale（scale 上限 2.2 → cell ≤ 53，宽 ≤ 106）——触区 180×110
/// 全分辨率覆盖按钮并有富余（手机上约 60pt 见方的手指热区）。iOS 画布全屏
/// 盖住 WebView，游戏内退出是唯一回启动器的通道（v0.2.61 根治「被困」）。
const QUIT_W: f32 = 180.0;
const QUIT_H: f32 = 110.0;

/// 单帧操控状态（双端共用；Android 由 android.rs 直接 feed，iOS 经全局队列）。
#[derive(Debug)]
pub struct InputState {
    screen: [f32; 2],
    joy_id: Option<u64>,
    joy_origin: [f32; 2],
    look_id: Option<u64>,
    look_last: [f32; 2],
    jump_id: Option<u64>,
    move_vec: [f32; 2],
    look_delta: [f32; 2],
    jump_held: bool,
    /// 退出意图：Began 命中右上角触区时置位，主循环 take 后自行停止。
    quit_requested: bool,
}

impl InputState {
    pub fn new() -> InputState {
        InputState {
            screen: [0.0; 2],
            joy_id: None,
            joy_origin: [0.0; 2],
            look_id: None,
            look_last: [0.0; 2],
            jump_id: None,
            move_vec: [0.0; 2],
            look_delta: [0.0; 2],
            jump_held: false,
            quit_requested: false,
        }
    }

    /// 屏幕像素尺寸（旋转/分屏时更新）。
    pub fn set_screen(&mut self, w: f32, h: f32) {
        self.screen = [w, h];
    }

    fn in_jump(&self, x: f32, y: f32) -> bool {
        let cx = self.screen[0] - JUMP_INSET;
        let cy = self.screen[1] - JUMP_INSET;
        ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() <= JUMP_RADIUS
    }

    fn in_left_zone(&self, x: f32, y: f32) -> bool {
        x < self.screen[0] * 0.45 && y > self.screen[1] * 0.40
    }

    /// 右上角退出触区（像素坐标）。screen 未初始化（首帧 drain 先于
    /// set_screen）时不判定，防 [0,0] 口径下任意 y≤110 触发误退。
    fn in_quit(&self, x: f32, y: f32) -> bool {
        if self.screen[0] <= 0.0 || self.screen[1] <= 0.0 {
            return false;
        }
        x >= self.screen[0] - QUIT_W && y <= QUIT_H
    }

    /// 投递一个触摸事件（Began 抢占分区：退出 > 摇杆 > 跳跃 > 视角）。
    pub fn feed(&mut self, ev: TouchEv) {
        match ev.phase {
            Phase::Began => {
                if self.in_quit(ev.x, ev.y) {
                    // 退出按钮：点按即触发，不占用其他分区指针。
                    self.quit_requested = true;
                    return;
                }
                if self.joy_id.is_none() && self.in_left_zone(ev.x, ev.y) {
                    self.joy_id = Some(ev.id);
                    self.joy_origin = [ev.x, ev.y];
                    self.move_vec = [0.0, 0.0];
                } else if self.jump_id.is_none() && self.in_jump(ev.x, ev.y) {
                    self.jump_id = Some(ev.id);
                    self.jump_held = true;
                } else if self.look_id.is_none() {
                    self.look_id = Some(ev.id);
                    self.look_last = [ev.x, ev.y];
                }
            }
            Phase::Moved => {
                if self.joy_id == Some(ev.id) {
                    let dx = ev.x - self.joy_origin[0];
                    let dy = ev.y - self.joy_origin[1];
                    let len = (dx * dx + dy * dy).sqrt();
                    let v = if len > JOY_RADIUS {
                        [dx / len, dy / len]
                    } else {
                        [dx / JOY_RADIUS, dy / JOY_RADIUS]
                    };
                    self.move_vec = v;
                } else if self.look_id == Some(ev.id) {
                    self.look_delta[0] += ev.x - self.look_last[0];
                    self.look_delta[1] += ev.y - self.look_last[1];
                    self.look_last = [ev.x, ev.y];
                }
            }
            Phase::Ended | Phase::Cancelled => {
                if self.joy_id == Some(ev.id) {
                    self.joy_id = None;
                    self.move_vec = [0.0, 0.0];
                }
                if self.jump_id == Some(ev.id) {
                    self.jump_id = None;
                    self.jump_held = false;
                }
                if self.look_id == Some(ev.id) {
                    self.look_id = None;
                }
            }
        }
    }

    /// 每帧开头清帧级量（look_delta 为帧累积，由相机消费后清零）。
    pub fn begin_frame(&mut self) {
        self.look_delta = [0.0, 0.0];
    }

    /// 移动向量（[-1,1]²，摇杆口径：上 = 前进）。
    pub fn move_vec(&self) -> [f32; 2] {
        self.move_vec
    }

    /// 取走本帧视角增量（像素）。
    pub fn take_look_delta(&mut self) -> [f32; 2] {
        std::mem::replace(&mut self.look_delta, [0.0; 2])
    }

    pub fn jump_held(&self) -> bool {
        self.jump_held
    }

    /// 取走退出意图（主循环每帧一次；取走后复位，单次触发单次退出）。
    pub fn take_quit_requested(&mut self) -> bool {
        std::mem::replace(&mut self.quit_requested, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(x: f32, y: f32, phase: Phase, id: u64) -> TouchEv {
        TouchEv { x, y, phase, id }
    }

    #[test]
    fn joystick_and_look_zones() {
        let mut s = InputState::new();
        s.set_screen(800.0, 600.0);
        // 左下摇杆
        s.feed(ev(120.0, 480.0, Phase::Began, 1));
        s.feed(ev(150.0, 480.0, Phase::Moved, 1));
        let mv = s.move_vec();
        assert!((mv[0] - 30.0 / JOY_RADIUS).abs() < 1e-4);
        assert!(mv[1].abs() < 1e-6);
        s.feed(ev(300.0, 480.0, Phase::Moved, 1)); // 超程钳制
        let mv = s.move_vec();
        assert!((mv[0].abs() - 1.0).abs() < 1e-4);
        s.feed(ev(150.0, 460.0, Phase::Ended, 1));
        assert_eq!(s.move_vec(), [0.0, 0.0]);
        // 右侧视角
        s.feed(ev(600.0, 300.0, Phase::Began, 2));
        s.feed(ev(640.0, 280.0, Phase::Moved, 2));
        assert_eq!(s.take_look_delta(), [40.0, -20.0]);
        s.feed(ev(660.0, 260.0, Phase::Moved, 2));
        assert_eq!(s.take_look_delta(), [20.0, -20.0]);
        s.feed(ev(660.0, 260.0, Phase::Ended, 2));
        s.feed(ev(700.0, 250.0, Phase::Moved, 2)); // 已释放：无效
        assert_eq!(s.take_look_delta(), [0.0, 0.0]);
    }

    #[test]
    fn jump_button_semantics() {
        let mut s = InputState::new();
        s.set_screen(800.0, 600.0);
        let jx = 800.0 - JUMP_INSET;
        let jy = 600.0 - JUMP_INSET;
        s.feed(ev(jx, jy, Phase::Began, 9));
        assert!(s.jump_held());
        s.feed(ev(jx + 5.0, jy, Phase::Moved, 9));
        assert!(s.jump_held());
        s.feed(ev(jx, jy, Phase::Ended, 9));
        assert!(!s.jump_held());
        // 跳跃按钮区内Began 不应被视角区吞掉
        s.feed(ev(jx, jy, Phase::Began, 10));
        assert!(s.jump_held());
        s.feed(ev(600.0, 300.0, Phase::Began, 11));
        s.feed(ev(650.0, 300.0, Phase::Moved, 11));
        assert_eq!(s.take_look_delta(), [50.0, 0.0]);
        s.feed(ev(jx, jy, Phase::Ended, 10));
        s.feed(ev(600.0, 300.0, Phase::Ended, 11));
    }

    #[test]
    fn multi_pointer_isolation() {
        let mut s = InputState::new();
        s.set_screen(800.0, 600.0);
        s.feed(ev(100.0, 500.0, Phase::Began, 1)); // 摇杆
        s.feed(ev(600.0, 300.0, Phase::Began, 2)); // 视角
        s.feed(ev(140.0, 520.0, Phase::Moved, 1));
        s.feed(ev(620.0, 310.0, Phase::Moved, 2));
        assert!((s.move_vec()[0] - 40.0 / JOY_RADIUS).abs() < 1e-4);
        assert_eq!(s.take_look_delta(), [20.0, 10.0]);
        // 取消语义
        s.feed(ev(140.0, 520.0, Phase::Cancelled, 1));
        assert_eq!(s.move_vec(), [0.0, 0.0]);
    }

    #[test]
    fn global_queue_drain() {
        push_global(ev(1.0, 2.0, Phase::Began, 7));
        push_global(ev(3.0, 4.0, Phase::Ended, 7));
        let v = drain_global();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].id, 7);
        assert_eq!(v[1].phase, Phase::Ended);
        assert!(drain_global().is_empty());
    }

    #[test]
    fn quit_button_requests_exit() {
        let mut s = InputState::new();
        // screen 未初始化：不判定退出（防首帧误退）
        s.feed(ev(10.0, 10.0, Phase::Began, 1));
        assert!(!s.take_quit_requested());
        s.feed(ev(10.0, 10.0, Phase::Ended, 1)); // 释放探针指针，隔离后续断言
                                                 // 屏幕就绪：右上角 Began 触发退出意图，take 后复位
        s.set_screen(1170.0, 2532.0);
        s.feed(ev(1170.0 - 60.0, 40.0, Phase::Began, 2));
        assert!(s.take_quit_requested());
        assert!(!s.take_quit_requested());
        // Moved 进入触区不触发（必须是点按）
        s.feed(ev(600.0, 300.0, Phase::Began, 3));
        s.feed(ev(1170.0 - 60.0, 40.0, Phase::Moved, 3));
        assert!(!s.take_quit_requested());
        s.feed(ev(600.0, 300.0, Phase::Ended, 3));
        let _ = s.take_look_delta(); // 丢弃指针 3 的视角增量，隔离后续断言
                                     // 退出触区 Began 不吞其他分区指针（后续同帧事件仍可用）
        s.feed(ev(1170.0 - 60.0, 40.0, Phase::Began, 4));
        assert!(s.take_quit_requested());
        s.feed(ev(600.0, 300.0, Phase::Began, 5));
        s.feed(ev(640.0, 300.0, Phase::Moved, 5));
        assert_eq!(s.take_look_delta(), [40.0, 0.0]);
    }

    #[test]
    fn quit_zone_covered_small_screens() {
        // 小屏（scale=1.0，cell=24）：按钮在 x∈[656,704]，触区 180 宽必须覆盖
        let mut s = InputState::new();
        s.set_screen(720.0, 1600.0);
        s.feed(ev(656.0, 30.0, Phase::Began, 1));
        assert!(s.take_quit_requested());
        // 平板（scale=2.2，cell≈53）：按钮右缘 ≈ screen_w - 16，触区覆盖
        let mut s2 = InputState::new();
        s2.set_screen(2732.0, 2048.0);
        s2.feed(ev(2732.0 - 120.0, 50.0, Phase::Began, 1));
        assert!(s2.take_quit_requested());
    }
}
