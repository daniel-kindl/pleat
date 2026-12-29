/*
 * A native plugin for the tests of plan increment 9d: the sample plugin,
 * which breaks one rule of the ABI or tries one edge case. The tests write
 * which one, and a file for the load-time code to create, over the markers
 * below in the compiled library.
 *
 * SPDX-License-Identifier: Apache-2.0
 */
#define pleat_plugin_v1_entry sample_entry
#include "../../../../examples/c-plugin/uppercase.c"
#undef pleat_plugin_v1_entry

#if defined(_WIN32)
#include <windows.h>
#else
#include <fcntl.h>
#include <pthread.h>
#include <unistd.h>
#endif

/* The table of the host: the tests call it directly. */
static const pleat_host_v1 *host;

/* Volatile, so the compiler does not read them before the tests write. */
static const volatile char mode_marker[] = "PLEAT-TEST-MODE=00";
static const volatile char file_marker[17 + 512] = "PLEAT-TEST-FILE=";

static int mode(void) {
  return (mode_marker[16] - '0') * 10 + (mode_marker[17] - '0');
}

/* The load-time code (AC-015): creates the file, if there is one. */
static void create_file(void) {
  char path[513];
  for (int i = 0; i < 512; i++) {
    path[i] = file_marker[16 + i];
  }
  path[512] = 0;
  if (path[0] == 0) {
    return;
  }
#if defined(_WIN32)
  CloseHandle(CreateFileA(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL));
#else
  int file = open(path, O_CREAT | O_WRONLY, 0600);
  if (file >= 0) {
    close(file);
  }
#endif
}

#if defined(_WIN32)
BOOL WINAPI DllMain(HINSTANCE library, DWORD reason, LPVOID reserved) {
  (void)library;
  (void)reserved;
  if (reason == DLL_PROCESS_ATTACH) {
    create_file();
  }
  return TRUE;
}
#else
__attribute__((constructor)) static void at_load(void) { create_file(); }
#endif

static pleat_handle kept;
static pleat_status thread_status;

#if defined(_WIN32)
static DWORD WINAPI in_thread(LPVOID call) {
  thread_status = host->is_cancelled(*(pleat_handle *)call);
  return 0;
}
static pleat_status from_thread(pleat_handle call) {
  HANDLE thread = CreateThread(NULL, 0, in_thread, &call, 0, NULL);
  if (thread == NULL) {
    return 1;
  }
  WaitForSingleObject(thread, INFINITE);
  CloseHandle(thread);
  return thread_status;
}
#else
static void *in_thread(void *call) {
  thread_status = host->is_cancelled(*(pleat_handle *)call);
  return NULL;
}
static pleat_status from_thread(pleat_handle call) {
  pthread_t thread;
  if (pthread_create(&thread, NULL, in_thread, &call) != 0) {
    return 1;
  }
  pthread_join(thread, NULL);
  return thread_status;
}
#endif

/* Asks to put `x` for the first byte of the document. */
static pleat_status edit(pleat_handle call, uint32_t *out_length) {
  struct {
    pleat_edit edit;
    pleat_edit_entry entry;
    char text[8];
  } record = {{{PLEAT_MAGIC_EDIT, PLEAT_ABI_VERSION, 0, 65, 0}, 0, 0, 1, 0},
              {0, 1, {64, 1}},
              "x"};
  pleat_command command;
  uint32_t length = 0;
  pleat_status status =
      host->input_read(call, 0, (uint8_t *)&command, sizeof(command), &length);
  if (status != PLEAT_OK) {
    return status;
  }
  record.edit.document = command.document;
  record.edit.base_revision = command.revision;
  return host->request(call, PLEAT_REQUEST_EDIT, (const uint8_t *)&record, 65,
                       out_length);
}

/* Modes 42 and 43 are two ends of a chain with a WASM plugin between. */
static pleat_status subscribe(pleat_handle call) {
  static const uint8_t input[] = "{\"event\":\"example.aaaaa.said\"}";
  uint32_t length;
  return host->request(call, PLEAT_REQUEST_EVENT_SUBSCRIBE, input,
                       sizeof(input) - 1, &length);
}

static pleat_status publish(pleat_handle call) {
  static const uint8_t input[] =
      "{\"event\":\"example.upper.said\",\"payload\":{\"n\":1.50}}";
  uint32_t length;
  return host->request(call, PLEAT_REQUEST_EVENT_PUBLISH, input,
                       sizeof(input) - 1, &length);
}

/* Modes 44 and 45 are the ends of a chain of service calls. */
static pleat_status provide(pleat_handle call) {
  static const uint8_t input[] =
      "{\"point\":\"service\",\"id\":\"example.upper.echo\","
      "\"version\":\"1.0.0\"}";
  uint32_t length;
  return host->request(call, PLEAT_REQUEST_REGISTER, input, sizeof(input) - 1,
                       &length);
}

/* Answers with the input of the call. */
static pleat_status reflect(pleat_handle call) {
  uint8_t input[256];
  uint32_t length = 0;
  host->input_read(call, 0, input, sizeof(input), &length);
  return host->output_write(call, input, length);
}

/* Finds and calls a service, and returns the result as an error message. */
static pleat_status ask_service(pleat_handle call) {
  static const uint8_t find[] =
      "{\"service\":\"example.aaaaa.echo\",\"version\":\"^1\"}";
  uint8_t ask[] = "{\"handle\":\"0000000000000000\","
                  "\"method\":\"ask\",\"params\":{\"n\":1.50}}";
  uint8_t result[256];
  uint32_t length = 0;
  pleat_status status = host->request(call, PLEAT_REQUEST_SERVICE_FIND, find,
                                      sizeof(find) - 1, &length);
  if (status != PLEAT_OK) {
    return status;
  }
  host->result_read(call, 0, result, sizeof(result), &length);
  for (int i = 11; i < 27; i++) {
    ask[i] = result[i];
  }
  status = host->request(call, PLEAT_REQUEST_SERVICE_CALL, ask,
                         sizeof(ask) - 1, &length);
  if (status != PLEAT_OK) {
    return status;
  }
  host->result_read(call, 0, result, sizeof(result), &length);
  host->error_set(call, result, length);
  return 1;
}

/* Returns the input of the call as its error message. */
static pleat_status echo(pleat_handle call) {
  uint8_t input[256];
  uint32_t length = 0;
  host->input_read(call, 0, input, sizeof(input), &length);
  host->error_set(call, input, length);
  return 1;
}

static pleat_status fixture_activate(pleat_handle call) {
  static const uint8_t message[] = "not today";
  kept = call;
  if (mode() == 10) {
    host->error_set(call, message, sizeof(message) - 1);
    return PLEAT_ERR_NOT_FOUND;
  }
  if (mode() == 43) {
    pleat_status status = subscribe(call);
    if (status != PLEAT_OK) {
      return status;
    }
  }
  if (mode() == 44) {
    pleat_status status = provide(call);
    if (status != PLEAT_OK) {
      return status;
    }
  }
  return activate(call);
}

static pleat_status fixture_deactivate(pleat_handle call) {
  (void)call;
  return mode() == 11 ? PLEAT_ERR_INTERNAL : PLEAT_OK;
}

/* The tests compare the status with the one they expect; 1 says that
 * something else than the status was wrong. */
static pleat_status fixture_invoke(pleat_handle call, uint32_t kind,
                                   uint32_t input_length) {
  static uint8_t large[PLEAT_DEFAULT_MESSAGE_LIMIT + 1];
  uint8_t bytes[4] = {7, 7, 7, 7};
  uint32_t length = 99;
  pleat_status status;
  switch (mode()) {
  case 20:
    return host->input_read(call, 0, bytes, 4, NULL);
  case 21:
    return host->input_read(call, 0, NULL, 4, &length);
  case 22:
    status = host->input_read(call, 0, NULL, 0, &length);
    return length == 0 ? status : 1;
  case 23:
    return host->result_read(call, 0, bytes, 4, &length);
  case 24:
    return host->error_set(call, NULL, 4);
  case 25:
    return host->error_set(call, NULL, 0);
  case 26:
    return host->output_write(call, bytes, 4);
  case 27:
    return host->is_cancelled(call + 1000);
  case 28:
    return host->is_cancelled(kept);
  case 29:
    return from_thread(call);
  case 30:
    return edit(call, NULL);
  case 31:
    edit(call, NULL);
    return PLEAT_OK;
  case 32:
    status = edit(call, &length);
    return status == PLEAT_OK ? PLEAT_ERR_INTERNAL : 1;
  case 33:
    status = host->request(call, PLEAT_REQUEST_TEXT_READ, large, sizeof(large),
                           &length);
    return status == PLEAT_ERR_LIMIT_EXCEEDED ? PLEAT_OK : 1;
  case 34:
    host->request(call, 1, bytes, 4, &length);
    status = host->error_get(call, bytes, 4, &length);
    return length > 4 && bytes[0] == 7 ? status : 1;
  case 35:
    status = host->input_read(call, input_length, bytes, 4, &length);
    return length == 0 ? status : 1;
  case 36:
    return host->input_read(call, input_length + 1, bytes, 4, &length);
  case 37: /* Any capacity: the host copies only what there is. */
    status = host->input_read(call, 0, large, UINT32_MAX, &length);
    return length == input_length ? status : 1;
  case 38:
    return host->log(call, 9, bytes, 0);
  case 39:
    status = host->request(call, PLEAT_REQUEST_TEXT_READ, NULL, 4, &length);
    host->error_get(call, large, 4096, &length);
    return length > 0 ? status : 1;
  case 40:
    return host->is_cancelled(call);
  case 41:
    return edit(call, &length);
  case 42:
    return publish(call);
  case 43:
    return kind == PLEAT_INVOKE_EVENT ? echo(call) : 1;
  case 44:
    return kind == PLEAT_INVOKE_SERVICE ? reflect(call) : 1;
  case 45:
    return ask_service(call);
  case 46: /* A buffer as long as the message gets all of it. */
    host->request(call, 1, bytes, 4, &length);
    host->error_get(call, NULL, 0, &length);
    status = host->error_get(call, large, length, &length);
    return length > 0 && status == PLEAT_OK ? PLEAT_OK : 1;
  default:
    return invoke(call, kind, input_length);
  }
}

PLEAT_EXPORT pleat_status pleat_plugin_v1_entry(
    const pleat_host_v1 *host_table, const pleat_plugin_v1 **out_plugin);
PLEAT_EXPORT pleat_status pleat_plugin_v1_entry(
    const pleat_host_v1 *host_table, const pleat_plugin_v1 **out_plugin) {
  /* One slot more than version 1 has, for a table of a later API. */
  static struct {
    pleat_plugin_v1 table;
    void *later;
  } entry = {{{PLEAT_MAGIC_PLUGIN_TABLE, PLEAT_ABI_VERSION, 0,
               sizeof(pleat_plugin_v1), 0},
              fixture_activate,
              fixture_deactivate,
              fixture_invoke},
             NULL};
  host = host_table;
  pleat_host = host_table; /* for the functions of the sample */
  *out_plugin = &entry.table;
  switch (mode()) {
  case 1:
    return PLEAT_ERR_INTERNAL;
  case 2:
    *out_plugin = NULL;
    break;
  case 3:
    entry.table.header.magic = PLEAT_MAGIC_HOST_TABLE;
    break;
  case 4:
    entry.table.header.version = 2;
    break;
  case 5:
    entry.table.header.size -= 1;
    break;
  case 6:
    entry.table.invoke = NULL;
    break;
  case 7: /* No call runs, so no handle is valid. */
    return host->is_cancelled(1);
  case 8:
    entry.table.header.size = sizeof(entry);
    break;
  case 9:
    entry.table.header.flags = 1;
    break;
  default:
    break;
  }
  return PLEAT_OK;
}
