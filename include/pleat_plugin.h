/*
 * pleat_plugin.h: what a Pleat plugin in C11 needs besides its own code, the
 * same for a WASM module and a native library. It is optional: the contract
 * is pleat_abi.h and docs/abi/v1.md.
 *
 * - The host functions have the names pleat_request, pleat_input_read and so
 *   on for both kinds. For WASM they are imports (v1.md 10), for a native
 *   library they call the table of the host (v1.md 9).
 * - PLEAT_PLUGIN, once in one source file, exports the plugin and embeds its
 *   manifest.
 *
 * SPDX-License-Identifier: Apache-2.0
 */
#ifndef PLEAT_PLUGIN_H
#define PLEAT_PLUGIN_H

#ifdef __cplusplus
#error "pleat_plugin.h is C11: a plugin in C++ uses pleat_abi.h alone"
#endif

#include "pleat_abi.h"

/* The first argument is expanded before it becomes a string. */
#define PLEAT_STRING(...) PLEAT_STRING_OF(__VA_ARGS__)
#define PLEAT_STRING_OF(...) #__VA_ARGS__

/*
 * PLEAT_PLUGIN(activate, deactivate, invoke, manifest): the three functions
 * of the plugin (v1.md 8.4), then the manifest as plain JSON (v1.md 11.2):
 *
 *   PLEAT_PLUGIN(activate, deactivate, invoke, {
 *     "id": "example.hello",
 *     "kind": PLEAT_PLUGIN_KIND,
 *     ...
 *   })
 *
 * PLEAT_PLUGIN_KIND is "wasm" or "native", as the plugin is built. Macros
 * work in the manifest, so do not include <stdbool.h> before it if it says
 * true or false: C11 makes them 1 and 0.
 */
#if defined(__wasm32__)

#define PLEAT_PLUGIN_KIND "wasm"

/* The custom section holds the blob: its header, the place of the JSON and
 * the JSON (v1.md 7.12, 12). C has no other way to write such a section. */
#define PLEAT_PLUGIN(activate, deactivate, invoke, ...)                       \
  __asm__(".section .custom_section.pleat.manifest.v1,\"\",@\n"               \
          ".ascii \"PLMD\"\n"                                                 \
          ".int16 1\n"                                                        \
          ".int16 0\n"                                                        \
          ".int32 24 + (.Lpleat_manifest_end - .Lpleat_manifest)\n"           \
          ".int32 0\n"                                                        \
          ".int32 24\n"                                                       \
          ".int32 .Lpleat_manifest_end - .Lpleat_manifest\n"                  \
          ".Lpleat_manifest:\n"                                               \
          ".ascii " PLEAT_STRING(PLEAT_STRING(__VA_ARGS__)) "\n"              \
          ".Lpleat_manifest_end:\n"                                           \
          ".text\n");                                                         \
  __attribute__((export_name("pleat_activate"))) pleat_status pleat_activate( \
      pleat_handle call) {                                                    \
    return activate(call);                                                    \
  }                                                                           \
  __attribute__((export_name("pleat_deactivate"))) pleat_status               \
  pleat_deactivate(pleat_handle call) {                                       \
    return deactivate(call);                                                  \
  }                                                                           \
  __attribute__((export_name("pleat_invoke"))) pleat_status pleat_invoke(     \
      pleat_handle call, uint32_t kind, uint32_t input_length) {              \
    return invoke(call, kind, input_length);                                  \
  }                                                                           \
  _Static_assert(1, "a semicolon may follow")

#else

#define PLEAT_PLUGIN_KIND "native"

#if defined(_MSC_VER)
#pragma section(".pleatmd", read)
#define PLEAT_MANIFEST_SECTION __declspec(allocate(".pleatmd"))
#define PLEAT_EXPORT __declspec(dllexport)
#define PLEAT_HIDDEN
#else
#define PLEAT_MANIFEST_SECTION __attribute__((section(".pleatmd"), used))
#define PLEAT_EXPORT __attribute__((visibility("default")))
#define PLEAT_HIDDEN __attribute__((visibility("hidden")))
#endif

/* The table of the host. PLEAT_PLUGIN defines it. */
extern PLEAT_HIDDEN const pleat_host_v1 *pleat_host;

static inline pleat_status pleat_input_read(pleat_handle call, uint32_t offset,
                                            uint8_t *buffer, uint32_t capacity,
                                            uint32_t *out_length) {
  return pleat_host->input_read(call, offset, buffer, capacity, out_length);
}
static inline pleat_status pleat_output_write(pleat_handle call,
                                              const uint8_t *data,
                                              uint32_t length) {
  return pleat_host->output_write(call, data, length);
}
static inline pleat_status pleat_error_set(pleat_handle call,
                                           const uint8_t *message,
                                           uint32_t length) {
  return pleat_host->error_set(call, message, length);
}
static inline pleat_status pleat_error_get(pleat_handle call, uint8_t *buffer,
                                           uint32_t capacity,
                                           uint32_t *out_length) {
  return pleat_host->error_get(call, buffer, capacity, out_length);
}
static inline pleat_status pleat_is_cancelled(pleat_handle call) {
  return pleat_host->is_cancelled(call);
}
static inline pleat_status pleat_log(pleat_handle call, uint32_t level,
                                     const uint8_t *message, uint32_t length) {
  return pleat_host->log(call, level, message, length);
}
static inline pleat_status pleat_request(pleat_handle call, uint32_t kind,
                                         const uint8_t *input,
                                         uint32_t input_length,
                                         uint32_t *out_result_length) {
  return pleat_host->request(call, kind, input, input_length,
                             out_result_length);
}
static inline pleat_status pleat_result_read(pleat_handle call, uint32_t offset,
                                             uint8_t *buffer, uint32_t capacity,
                                             uint32_t *out_length) {
  return pleat_host->result_read(call, offset, buffer, capacity, out_length);
}

/* Checks the table of the host before the plugin uses it (v1.md 9). A larger
 * one has functions of a later API version at its end. */
static inline pleat_status pleat_check_host(const pleat_host_v1 *host) {
  if (host == NULL) {
    return PLEAT_ERR_INVALID_ARGUMENT;
  }
  if (host->header.magic != PLEAT_MAGIC_HOST_TABLE) {
    return PLEAT_ERR_BAD_MAGIC;
  }
  if (host->header.version != PLEAT_ABI_VERSION) {
    return PLEAT_ERR_BAD_VERSION;
  }
  if (host->header.flags != 0 || host->header.reserved != 0) {
    return PLEAT_ERR_INVALID_ARGUMENT;
  }
  if (host->header.size < sizeof(pleat_host_v1)) {
    return PLEAT_ERR_BAD_SIZE;
  }
  if (!host->input_read || !host->output_write || !host->error_set ||
      !host->error_get || !host->is_cancelled || !host->log ||
      !host->request || !host->result_read) {
    return PLEAT_ERR_INVALID_ARGUMENT;
  }
  return PLEAT_OK;
}

/* The blob does not count the final NUL of the string: the section may end
 * in zeros (v1.md 12). */
#define PLEAT_PLUGIN(activate, deactivate, invoke, ...)                       \
  PLEAT_MANIFEST_SECTION const struct {                                       \
    pleat_manifest_blob blob;                                                 \
    char json[sizeof(PLEAT_STRING(__VA_ARGS__))];                             \
  } pleat_manifest = {                                                        \
      {{PLEAT_MAGIC_MANIFEST, PLEAT_ABI_VERSION, 0,                           \
        sizeof(pleat_manifest_blob) + sizeof(PLEAT_STRING(__VA_ARGS__)) - 1,  \
        0},                                                                   \
       {sizeof(pleat_manifest_blob),                                          \
        sizeof(PLEAT_STRING(__VA_ARGS__)) - 1}},                              \
      PLEAT_STRING(__VA_ARGS__)};                                             \
  const pleat_host_v1 *pleat_host;                                            \
  PLEAT_EXPORT pleat_status pleat_plugin_v1_entry(                            \
      const pleat_host_v1 *host, const pleat_plugin_v1 **out_plugin);         \
  PLEAT_EXPORT pleat_status pleat_plugin_v1_entry(                            \
      const pleat_host_v1 *host, const pleat_plugin_v1 **out_plugin) {        \
    static const pleat_plugin_v1 plugin = {                                   \
        {PLEAT_MAGIC_PLUGIN_TABLE, PLEAT_ABI_VERSION, 0, sizeof(plugin), 0},  \
        activate,                                                             \
        deactivate,                                                           \
        invoke};                                                              \
    pleat_status status = pleat_check_host(host);                             \
    if (status != PLEAT_OK) {                                                 \
      return status;                                                          \
    }                                                                         \
    if (out_plugin == NULL) {                                                 \
      return PLEAT_ERR_INVALID_ARGUMENT;                                      \
    }                                                                         \
    pleat_host = host;                                                        \
    *out_plugin = &plugin;                                                    \
    return PLEAT_OK;                                                          \
  }                                                                           \
  _Static_assert(1, "a semicolon may follow")

#endif

#endif /* PLEAT_PLUGIN_H */
