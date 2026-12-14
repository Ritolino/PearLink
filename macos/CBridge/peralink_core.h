#ifndef PERALINK_CORE_H
#define PERALINK_CORE_H

#include <stdbool.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct PeralinkCoreHandle PeralinkCoreHandle;

typedef void (*PeralinkEventCallback)(void *ctx, const char *event_json);

const char *peralink_core_version(void);
PeralinkCoreHandle *peralink_core_new(PeralinkEventCallback cb, void *ctx);
void peralink_core_free(PeralinkCoreHandle *handle);
void peralink_string_free(char *s);

char *peralink_core_get_config_json(PeralinkCoreHandle *handle);
bool peralink_core_save_config_json(PeralinkCoreHandle *handle, const char *json);

void peralink_core_start_offer(PeralinkCoreHandle *handle);
void peralink_core_connect_sender(PeralinkCoreHandle *handle, const char *file_path, const char *answer_code);
void peralink_core_start_receive(PeralinkCoreHandle *handle, const char *offer_code);
void peralink_core_respond_incoming(PeralinkCoreHandle *handle, bool accept);

void peralink_core_pause(PeralinkCoreHandle *handle);
void peralink_core_resume(PeralinkCoreHandle *handle);
void peralink_core_cancel(PeralinkCoreHandle *handle);
void peralink_core_reset(PeralinkCoreHandle *handle);

char *peralink_core_export_diagnostics(PeralinkCoreHandle *handle);

#ifdef __cplusplus
}
#endif

#endif /* PERALINK_CORE_H */
