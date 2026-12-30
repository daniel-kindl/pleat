/*
 * A native plugin that ends Pleat with a fault, for the report of one (plan
 * increment 14h): scripts/smoke-faults.sh. The first letter of the selection
 * says which one. The secrets that the report must not have are on the stack.
 *
 * SPDX-License-Identifier: Apache-2.0
 */
#include "pleat_plugin.h"

#include <stdlib.h>

#ifdef _WIN32
#include <windows.h>
#else
#include <pthread.h>
#endif

/* Nothing is ever there. Not a constant, so that the compiler does not know. */
static volatile uintptr_t wrong = 0x10;
static volatile uintptr_t seen;

/* Reads a wrong address. */
static uint8_t read_wrong(void) { return *(volatile const uint8_t *)wrong; }

/* Calls itself until the stack is full. */
static uint32_t fill(uint32_t depth) {
  volatile uint32_t frame[128];
  frame[depth % 128] = depth;
  if (wrong == 0) {
    return depth;
  }
  return fill(depth + 1) + frame[depth % 128];
}

#ifdef _WIN32
static DWORD WINAPI in_thread(LPVOID depth) { return fill(*(uint32_t *)depth); }

static void fill_thread(void) {
  uint32_t depth = 0;
  HANDLE thread = CreateThread(NULL, 0, in_thread, &depth, 0, NULL);
  if (thread != NULL) {
    WaitForSingleObject(thread, INFINITE);
  }
}
#else
static void *in_thread(void *depth) {
  seen = fill(*(uint32_t *)depth);
  return NULL;
}

static void fill_thread(void) {
  uint32_t depth = 0;
  pthread_t thread;
  if (pthread_create(&thread, NULL, in_thread, &depth) == 0) {
    pthread_join(thread, NULL);
  }
}
#endif

static pleat_status activate(pleat_handle call) {
  static const char command[] =
      "{\"point\":\"command\",\"id\":\"example.fault.run\","
      "\"title\":\"End with a fault\"}";
  uint32_t length = 0;
  return pleat_request(call, PLEAT_REQUEST_REGISTER,
                       (const uint8_t *)command,
                       sizeof(command) - 1, &length);
}

static pleat_status deactivate(pleat_handle call) {
  (void)call;
  return PLEAT_OK;
}

static pleat_status invoke(pleat_handle call, uint32_t kind,
                           uint32_t input_length) {
  /* The text of the document is on the stack too. */
  union {
    pleat_text_chunk chunk;
    uint8_t bytes[256];
  } text;
  volatile char secret[] = "s3cr3t-stack";
  pleat_command command;
  uint32_t length = 0;
  (void)kind;
  (void)input_length;
  seen = (uintptr_t)secret;
  pleat_status status =
      pleat_input_read(call, 0, (uint8_t *)&command, sizeof(command), &length);
  if (status != PLEAT_OK) {
    return status;
  }
  pleat_range range = {
      {PLEAT_MAGIC_RANGE, PLEAT_ABI_VERSION, 0, sizeof(range), 0},
      command.document,
      0,
      command.anchor < command.head ? command.anchor : command.head,
      command.anchor < command.head ? command.head : command.anchor};
  status = pleat_request(call, PLEAT_REQUEST_TEXT_READ,
                         (const uint8_t *)&range, sizeof(range),
                         &length);
  if (status != PLEAT_OK) {
    return status;
  }
  status = pleat_result_read(call, 0, text.bytes, sizeof(text), &length);
  if (status != PLEAT_OK) {
    return status;
  }
  if (text.chunk.text.length == 0 ||
      text.chunk.text.offset >= sizeof(text.bytes)) {
    return PLEAT_ERR_INVALID_ARGUMENT;
  }
  switch (text.bytes[text.chunk.text.offset]) {
  case 'r':
    seen = read_wrong();
    break;
  case 's':
    seen = fill(0);
    break;
  case 't':
    fill_thread();
    break;
  case 'a':
    abort();
  default:
    return PLEAT_ERR_INVALID_ARGUMENT;
  }
  return secret[0] == 's' ? PLEAT_OK : PLEAT_ERR_INVALID_ARGUMENT;
}

PLEAT_PLUGIN(activate, deactivate, invoke, {
  "id": "example.fault",
  "name": "Fault",
  "version": "0.1.0",
  "api": "0.4",
  "abi": 1,
  "kind": PLEAT_PLUGIN_KIND,
  "capabilities": ["document.read", "commands.register"],
  "activation": ["on_command:example.fault.run"],
  "contributes": {
    "commands": [{ "id": "example.fault.run", "title": "End with a fault" }]
  }
});
