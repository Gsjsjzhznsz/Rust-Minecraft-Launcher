# 新架构工作流耗时排查

先查运行摘要中的 Host input digest 与 Host library，再查 Cargo 和 Xcode 实际耗时。行数包含测试、说明与已禁用模块的删除，无法推算编译工作量。

| 构建 | 增删行数 | 运行总时间 | Rust 宿主步骤 | Cargo 编译记录 | Xcode |
|---|---:|---:|---:|---:|---:|
| [Q7F](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/runs/49611435496) | 478 | 2:19 | 跳过 | 0 | 1:02 |
| [Q7G](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/runs/49615436715) | 257 | 3:55 | 跳过 | 0 | 1:36 |
| [Q7H](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/runs/50000759537) | 400 | 12:39 | 8:13 | 280 | 1:10 |
| [Q8A](https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/actions/runs/50004586277) | 2890 | 4:13 | 1:41 | 2 | 0:37 |

总时间取 GitHub Actions 运行 API 的 created_at 至 updated_at，包含排队及收尾。步骤时间取 jobs API，Cargo 编译记录按日志中的 Compiling 行计数。

- 宿主库精确命中会跳过 Cargo 和 UI 构建。仅调整 ios、.github、gen/apple/Sources 内容时保持宿主输入指纹稳定。变更编译参数或构建语义时须同步调整指纹。
- 宿主库未命中时，Cargo 仍可复用 target。Q8A 以回退键恢复 Q7H 保存的 target，重编 quartz-core 与 quartz-shell-tauri。Q7H 未找到可用 target。日志无法确认旧缓存缺失的原因。
- Cargo target 精确命中、回退命中、缺失分别记录为 exact、partial、miss。它们只表明缓存恢复情况，实际复用效果看编译数量和耗时。不可跨指纹直接链接旧宿主库。
- 宿主库命中后，优先查看 Xcode、打包、上传和排队时间。Q7E 从创建到作业启动已等待 305 秒。
