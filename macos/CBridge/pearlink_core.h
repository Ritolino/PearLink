#ifndef PEARLINK_CORE_H
#define PEARLINK_CORE_H

#include <stdbool.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct PearLinkCoreHandle PearLinkCoreHandle;

typedef void (*PearLinkEventCallback)(void *ctx, const char *event_json);

const char *pearlink_core_version(void);
PearLinkCoreHandle *pearlink_core_new(PearLinkEventCallback cb, void *ctx);
void pearlink_core_free(PearLinkCoreHandle *handle);
void pearlink_string_free(char *s);

char *pearlink_core_get_config_json(PearLinkCoreHandle *handle);
bool pearlink_core_save_config_json(PearLinkCoreHandle *handle, const char *json);

void pearlink_core_start_offer(PearLinkCoreHandle *handle);
void pearlink_core_connect_sender(PearLinkCoreHandle *handle, const char *file_path, const char *answer_code);
void pearlink_core_start_receive(PearLinkCoreHandle *handle, const char *offer_code);
void pearlink_core_respond_incoming(PearLinkCoreHandle *handle, bool accept);

void pearlink_core_pause(PearLinkCoreHandle *handle);
void pearlink_core_resume(PearLinkCoreHandle *handle);
void pearlink_core_cancel(PearLinkCoreHandle *handle);
void pearlink_core_reset(PearLinkCoreHandle *handle);

char *pearlink_core_export_diagnostics(PearLinkCoreHandle *handle);

#ifdef __cplusplus
}
#endif

#endif /* PEARLINK_CORE_H */
