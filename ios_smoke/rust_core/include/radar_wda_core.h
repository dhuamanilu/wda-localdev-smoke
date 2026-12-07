#ifndef RADAR_WDA_CORE_H
#define RADAR_WDA_CORE_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/// Starts WebDriverAgent on-device using LocalDevVPN + pairing file.
/// Returns 0 if launch started asynchronously, non-zero on invalid args or already running.
int32_t radar_wda_start(
    const char *pairing_path,
    const char *runner_bundle_id,
    uint32_t timeout_secs
);

/// Signals the running WDA session to stop/abort.
int32_t radar_wda_stop(void);

/// Returns a newly allocated UTF-8 JSON snapshot of current state and logs.
/// Caller MUST free with radar_wda_free_string().
char *radar_wda_snapshot_json(void);

/// Frees a string returned by radar_wda_snapshot_json().
void radar_wda_free_string(char *ptr);

#ifdef __cplusplus
}
#endif

#endif
