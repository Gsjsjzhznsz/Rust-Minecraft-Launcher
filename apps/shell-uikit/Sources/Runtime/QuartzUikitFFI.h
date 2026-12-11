#pragma once
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef void (*qz_progress_cb)(const char *json, void *ctx);

char *qz_uikit_init(void);
void  qz_uikit_free(char *p);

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
