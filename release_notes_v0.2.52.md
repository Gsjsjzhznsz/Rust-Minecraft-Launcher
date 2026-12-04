# Quartz v0.2.52 —— 皮肤 3D 预览全功能 + iOS M-i2 能力层

## 一、皮肤 3D 预览功能扩充（用户反馈「功能有点少」）

v0.2.51 换 skinview3d 后仅挂了 Idle + 自转；本版把 vendor bundle 里
**已打包但未接线**的能力全部接通：

### 3D 预览工具条（账号页 + 皮肤管理弹窗共用组件）

- **7 种动画**：站立 / 行走 / 奔跑 / 飞行 / 游泳 / 潜行 / 挥手（均为
  vendor 实际导出的动画类，逐类核实后接通）；切换即换绑（setter 内部
  resetJoints，无姿态残留）；
- **动画暂停/继续**、**放大/缩小**（zoom clamp 0.5~2.0，前端自行夹取
  保证按钮手感一致）、**正面/背面视角**（相机归位 + 拨
  playerWrapper.rotation.y，与 autoRotate 同坐标系不与 OrbitControls
  打架）、**重置视角**（resetCameraPose）、**自转开关**；
- **PNG 截图导出**：preserveDrawingBuffer 已开 → canvas.toDataURL 经
  临时 `<a download>` 下载，WebView 同样支持。

### 披风全链路（上传 → 3D 预览 → 游戏内生效）

- 皮肤管理弹窗新增「上传披风 PNG / 清除披风」，与皮肤互不依赖
  （可只有披风没有自定义皮肤）；
- 落盘 `<game_root>/skins/<uuid>-cape.png`（PNG 魔数校验），账号存储
  增 cape_path（serde default，旧 accounts.json 完全兼容）；
- **游戏内注入**：本机 Yggdrasil 皮肤服务 profile textures 增 CAPE 条目
  （url 指回本机 /cape.png），按需拼装（缺哪个键用哪个默认值，与正版
  解析兼容）；披风可单独配置 → 服务启动判定同步放宽；服务运行期间
  披风增删即时生效（请求时实时检查）；
- 3D 预览经 viewer.loadCape 渲染（null = 摘除）；装载失败仅记日志不崩。

## 二、iOS M-i2「可玩」能力层（docs/IOS-ADAPTATION-PLAN.md §5 状态已更新）

### 显示桥 iOS 版（quartz-bridge ios_bridge.rs，新增 ~1500 行）

- pojavexec 契约 iOS 版：pojavInit / CreateContext（渲染器 dylib EGL
  三档阶梯 + eglGetConfigs 扫描兜底）/ MakeCurrent / SwapBuffers /
  PumpEvents / SwapInterval 等同名同签名导出；
- 输入注入 C ABI 与 Android 完全一致（send_cursor_pos/send_mouse_button/
  send_key/send_char/send_scroll/send_screen_size，编码逐位一致单测钉死）；
- 渲染器 dylib 装载：候选表 + LOAD_DIAG 逐候选诊断（缺失 / dlerror 原文 /
  符号缺失分开记录，v0.2.50 同款），只缓存成功装载。

### ObjC 渲染链（QuartzIosBridge.m +350 行）

- GameSurfaceView（CAMetalLayer + asynchronous）全屏铺 key window，
  quartz_ios_surface_create/dispose/resize 闭环（resize 走 NEW_WINDOW
  渲染线程安全换绑，同 Android surfaceChanged 语义）；
- UIKit 触摸 → 桥：点 × screen.scale = 像素（§2.3 Prisma 错位坑一次
  到位），主指 identity 区分按下/抬起，Cancelled 同语义防悬挂；
- CADisplayLink 呈现循环随 app 前后台自动 pause/resume。

### iOS 渲染器规格（规格先行，诚实口径）

- catalog_ios() 三条：ios-mobilegl-moltenvk（主推）/ ios-zink /
  ios-gl4es，与 Android 同构 RendererSpec；
- **二进制待收编**：source=None 即「待收编」既有语义（UI specAvailable /
  download 报「下载源待接入」），绝不伪造 SHA256/URL；runtime-assets
  收编制品后翻转断言即可自动接入下载校验链。

### 边界（诚实声明）

- `Java_*` JNI 导出族（CallbackBridge/GLFW 回调直调链）待 iOS jar
  natives 实机对齐（gladiolus 直调 / Prisma javastub 蹦床两候选判别法
  已写入注释）；事件先入队防堆积（4096 上限丢旧）；
- 本版为 M-i2 能力层：启动流程接线（surface_create / renderer_load 调用
  时机）、虚拟控件/键盘 IME/MFi 手柄属后续版本；SDL3（26.3+）维持门控；
- FSR 1.0 / 帧率解锁三层 / Forge headless exit 抑制为 M-i3。

## 三、其它

- Pages 演示（dist-demo）随皮肤预览功能同步重建。

## 验证

- cargo test -p quartz-bridge --lib：7 passed（ios_bridge 纯逻辑：事件
  编码/候选表/诊断串/EGL 真值/pack 映射/GLFW 常量）；
- cargo test -p quartz-core --lib：131 passed（含 4 个新 iOS 渲染器
  规格 + 披风存储/路径单测）；
- cargo check --target aarch64-apple-ios -p quartz-bridge：零警告；
- 前端 vite build 成功；CI ios.yml 将编译 QuartzIosBridge.m（aarch64-
  apple-ios）+ libapp.a 资产嵌入键门禁。
