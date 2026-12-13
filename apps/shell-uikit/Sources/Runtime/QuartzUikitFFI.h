#pragma once
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef void (*qz_progress_cb)(const char *json, void *ctx);

char *qz_uikit_init(void);
void  qz_uikit_free(char *p);

// 跨平台统一后端分发入口（由 crates/quartz-app 驱动，与 Android/Desktop 完全同源）：
// - qz_uikit_dispatch：同步调用任意命令（如 "app.capabilities"、"modrinth.search"、
//   "instances.rename"、"content.list"、"crash.list"、"controls.list" 等），
//   返回 {"ok":true,"data":...} 或 {"ok":false,"error":...}，须用 qz_uikit_free 释放。
// - qz_uikit_dispatch_async：异步调用长耗时命令，cb 实时收到
//   {"event":"...","payload":...} 进度事件，结束时收到
//   {"done":true,"ok":true,"data":...} 或 {"done":true,"ok":false,"error":...}。
char   *qz_uikit_dispatch(const char *cmd, const char *args_json);
int32_t qz_uikit_dispatch_async(const char *cmd, const char *args_json, qz_progress_cb cb, void *ctx);

char *qz_uikit_versions(void);
char *qz_uikit_accounts(void);
char *qz_uikit_offline_login(const char *name);
char *qz_uikit_select_account(const char *uuid);

char *qz_uikit_instances(void);
char *qz_uikit_create_instance(const char *name, const char *mc_version);

char *qz_uikit_settings(void);
char *qz_uikit_update_settings(const char *json);
char *qz_uikit_probe(void);

char *qz_uikit_logs(void);
char *qz_uikit_read_log(const char *name);

int32_t qz_uikit_install(const char *version, qz_progress_cb cb, void *ctx);
int32_t qz_uikit_prepare_surface(int32_t width, int32_t height);
char   *qz_uikit_launch(const char *version, const char *instance);
char   *qz_uikit_stop(void);

#ifdef __cplusplus
}
#endif
