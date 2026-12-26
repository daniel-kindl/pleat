/*
 * A Pleat plugin in C11. Its command inserts a text at the caret. Replace
 * the identifiers `example.hello` and `example.hello.run`, the names and the
 * code with your own.
 */
#include "pleat_plugin.h"

#define TEXT "Hello"
#define TEXT_LENGTH (sizeof(TEXT) - 1)

/* An edit with one entry. A record is one block of bytes: the fixed part, the
 * entries, the text. */
typedef struct insertion {
  pleat_edit edit;
  pleat_edit_entry entry;
  char text[TEXT_LENGTH + 1];
} insertion;

/* Runs a request. If it fails, the message of Pleat becomes the plugin's. */
static pleat_status ask(pleat_handle call, uint32_t kind, const void *input,
                        uint32_t input_length) {
  uint32_t length = 0;
  pleat_status status = pleat_request(call, kind, input, input_length, &length);
  if (status != PLEAT_OK) {
    static uint8_t message[PLEAT_MAX_ERROR_LENGTH];
    if (pleat_error_get(call, message, sizeof(message), &length) == PLEAT_OK) {
      pleat_error_set(call, message, length);
    }
  }
  return status;
}

/* Runs once, before everything else: registers what the plugin has. */
static pleat_status activate(pleat_handle call) {
  static const char command[] = "{\"point\":\"command\","
                                "\"id\":\"example.hello.run\","
                                "\"title\":\"Insert a greeting\"}";
  return ask(call, PLEAT_REQUEST_REGISTER, command, sizeof(command) - 1);
}

/* Runs once, last. */
static pleat_status deactivate(pleat_handle call) {
  (void)call;
  return PLEAT_OK;
}

/* Runs the command, the only thing that this plugin registers. */
static pleat_status invoke(pleat_handle call, uint32_t kind,
                           uint32_t input_length) {
  if (kind != PLEAT_INVOKE_COMMAND) {
    return PLEAT_ERR_UNSUPPORTED;
  }
  (void)input_length;
  pleat_command command;
  uint32_t length = 0;
  pleat_status status = pleat_input_read(call, 0, (uint8_t *)&command,
                                         sizeof(command), &length);
  if (status != PLEAT_OK) {
    return status;
  }
  insertion insert = {
      {{PLEAT_MAGIC_EDIT, PLEAT_ABI_VERSION, 0,
        offsetof(insertion, text) + TEXT_LENGTH, 0},
       command.document, command.revision, 1, 0},
      {command.head, command.head,
       {offsetof(insertion, text), TEXT_LENGTH}},
      TEXT};
  return ask(call, PLEAT_REQUEST_EDIT, &insert, insert.edit.header.size);
}

PLEAT_PLUGIN(activate, deactivate, invoke, {
  "id": "example.hello",
  "name": "Hello",
  "version": "0.1.0",
  "api": "0.1",
  "abi": 1,
  "kind": PLEAT_PLUGIN_KIND,
  "capabilities": ["document.edit", "commands.register"],
  "activation": ["on_command:example.hello.run"],
  "contributes": {
    "commands": [{ "id": "example.hello.run", "title": "Insert a greeting" }]
  }
});
