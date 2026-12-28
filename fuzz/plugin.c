/*
 * The plugin of the fuzz targets `host_wasm` and `host_native` (AC-021). It
 * calls the host as its setting `steps` says, which holds the input of the
 * fuzzer in hexadecimal digits. docs/abi/v1.md, section 11.4, has the message
 * that brings it.
 *
 * SPDX-License-Identifier: Apache-2.0
 */
#include "pleat_plugin.h"

/* The most bytes of an input. */
#define MOST 8192u
/* A step: the function, flags, the kind of a request, two numbers. */
#define STEP 12u
/* The flags. */
#define WITH_DOCUMENT 1u
#define WITH_HEADER 2u
#define ANY_PLACE 4u
#define OTHER_CALL 8u

/* The answer to `settings_get`, and then the steps that were in it. */
static uint8_t input[2 * MOST + 256];
static uint32_t input_size;
/* What the host writes, in a WASM module. */
static uint8_t output[MOST];
/* The document of the command and its revision. */
static uint64_t document[2];
/* The last handle in an answer of the host in JSON, of a root for example. */
static uint64_t last;

#if !defined(__wasm32__)
/* The memory for each call comes from the fuzz target, which AddressSanitizer
 * watches. The setting `memory` has the places of these two functions. */
typedef uint8_t *(*take_fn)(uint32_t size);
typedef void (*give_fn)(uint8_t *place, uint32_t size);
static take_fn take;
static give_fn give;
#endif

static uint32_t digit(uint8_t byte) {
  return byte >= 'a' ? byte - 'a' + 10u : byte - '0';
}

static uint32_t word(const uint8_t *bytes) {
  return bytes[0] | (uint32_t)bytes[1] << 8 | (uint32_t)bytes[2] << 16 |
         (uint32_t)bytes[3] << 24;
}

static void put(uint8_t *bytes, uint64_t value, uint32_t size) {
  for (uint32_t i = 0; i < size; i++) {
    bytes[i] = (uint8_t)(value >> (8 * i));
  }
}

/* Reads the settings. Returns 0 if there are none. */
static int read_input(pleat_handle call) {
  static const char keys[] = "{\"keys\":[\"memory\",\"steps\"]}";
  uint32_t length = 0;
  if (pleat_request(call, PLEAT_REQUEST_SETTINGS_GET, (const uint8_t *)keys,
                    sizeof(keys) - 1, &length) != PLEAT_OK ||
      length > sizeof(input) ||
      pleat_result_read(call, 0, input, sizeof(input), &length) != PLEAT_OK) {
    return 0;
  }
  /* {"values":{"memory":"<32 digits>","steps":"<digits>"}} */
  const uint32_t memory = 21, steps = 64;
  if (length < steps + 3) {
    return 0;
  }
#if !defined(__wasm32__)
  uint64_t places[2] = {0, 0};
  for (uint32_t i = 0; i < 32; i++) {
    places[i / 16] = places[i / 16] << 4 | digit(input[memory + i]);
  }
  take = (take_fn)(uintptr_t)places[0];
  give = (give_fn)(uintptr_t)places[1];
#else
  (void)memory;
#endif
  input_size = (length - steps - 3) / 2;
  for (uint32_t i = 0; i < input_size; i++) {
    input[i] = (uint8_t)(digit(input[steps + 2 * i]) << 4 |
                         digit(input[steps + 2 * i + 1]));
  }
  return 1;
}

static int is_digit(uint8_t byte) {
  return (byte >= '0' && byte <= '9') || (byte >= 'a' && byte <= 'f');
}

/* Finds a handle in the answer to a request. */
static void read_answer(pleat_handle call) {
  static uint8_t answer[256];
  uint32_t length = 0, digits = 0;
  if (pleat_result_read(call, 0, answer, sizeof(answer), &length) != PLEAT_OK) {
    return;
  }
  for (uint32_t i = 0; i < length; i++) {
    if (answer[i] == '"' && digits == 16) {
      last = 0;
      for (uint32_t j = i - 16; j < i; j++) {
        last = last << 4 | digit(answer[j]);
      }
      return;
    }
    digits = is_digit(answer[i]) ? digits + 1 : 0;
  }
}

/* Puts a handle where a text has 16 times the letter `mark`. */
static void fill_in(uint8_t *text, uint32_t size, uint8_t mark,
                    uint64_t handle) {
  uint32_t marks = 0;
  for (uint32_t i = 0; i < size; i++) {
    marks = text[i] == mark ? marks + 1 : 0;
    if (marks == 16) {
      for (uint32_t j = 0; j < 16; j++) {
        text[i - j] = (uint8_t)"0123456789abcdef"[handle >> (4 * j) & 15];
      }
      marks = 0;
    }
  }
}

static uint32_t kind_of(const uint8_t *step) {
  static const uint16_t kinds[] = {
      PLEAT_REQUEST_TEXT_READ,        PLEAT_REQUEST_EDIT,
      PLEAT_REQUEST_SURFACE_UPDATE,   PLEAT_REQUEST_REGISTER,
      PLEAT_REQUEST_SETTINGS_GET,     PLEAT_REQUEST_SERVICE_FIND,
      PLEAT_REQUEST_SERVICE_CALL,     PLEAT_REQUEST_EVENT_SUBSCRIBE,
      PLEAT_REQUEST_EVENT_PUBLISH,    PLEAT_REQUEST_JOB_SPAWN,
      PLEAT_REQUEST_JOB_CANCEL,       PLEAT_REQUEST_STORAGE_GET,
      PLEAT_REQUEST_STORAGE_SET,      PLEAT_REQUEST_WORKSPACE_ROOTS,
      PLEAT_REQUEST_FOLDER_READ,      PLEAT_REQUEST_FILE_READ,
      PLEAT_REQUEST_DOCUMENT_OPEN,    PLEAT_REQUEST_DOCUMENT_SELECT,
      PLEAT_REQUEST_HIGHLIGHT_RESUME, PLEAT_REQUEST_HIGHLIGHT_KEEP,
  };
  const uint32_t count = sizeof(kinds) / sizeof(kinds[0]);
  uint32_t index = step[2] % (count + 1);
  return index < count ? kinds[index] : step[2] | (uint32_t)step[3] << 8;
}

/* Calls the host with `size` bytes at `place`, which it reads or writes. */
static void call_host(pleat_handle call, uint32_t function, const uint8_t *step,
                      uint8_t *place, uint32_t size) {
  uint32_t length = 0;
  switch (function) {
  case 0:
    pleat_input_read(call, word(step + 4), place, size, &length);
    break;
  case 1:
    pleat_output_write(call, place, size);
    break;
  case 2:
    pleat_error_set(call, place, size);
    break;
  case 3:
    pleat_error_get(call, place, size, &length);
    break;
  case 4:
    pleat_is_cancelled(call);
    break;
  case 5:
    pleat_log(call, step[2], place, size);
    break;
  case 6:
    if (pleat_request(call, kind_of(step), place, size, &length) == PLEAT_OK) {
      read_answer(call);
    }
    break;
  default:
    pleat_result_read(call, word(step + 4), place, size, &length);
    break;
  }
}

/* The first byte is the function that the run is about. The bits of the second
 * one: the steps run in `activate`, the call fails, they run in jobs too. */
static void run(pleat_handle call, int activates) {
  if (input_size < 2 || (input[1] & 1) != activates) {
    return;
  }
  uint32_t at = 2;
  while (at + STEP <= input_size) {
    uint8_t *step = &input[at];
    at += STEP;
    uint32_t function = (step[0] & 0x80) != 0 ? input[0] % 8u : step[0] % 8u;
    uint32_t flags = step[1];
    uint32_t size = word(step + 8);
    pleat_handle handle = (flags & OTHER_CALL) != 0 ? call ^ step[3] : call;
#if defined(__wasm32__)
    if ((flags & ANY_PLACE) != 0) {
      call_host(handle, function, step, (uint8_t *)word(step + 4), size);
      continue;
    }
#endif
    int writes = function == 0 || function == 3 || function == 7;
    uint8_t *place = output;
    if (writes) {
      size %= sizeof(output) + 1;
    } else {
      size %= input_size - at + 1;
      place = &input[at];
      at += size;
      if ((flags & WITH_HEADER) != 0 && size >= 16) {
        put(place + 4, PLEAT_ABI_VERSION, 4);
        put(place + 8, size, 8);
      }
      if ((flags & WITH_DOCUMENT) != 0 && size >= 32) {
        put(place + 16, document[0], 8);
        put(place + 24, document[1], 8);
      }
      fill_in(place, size, 'D', document[0]);
      fill_in(place, size, 'H', last);
    }
#if !defined(__wasm32__)
    /* Exactly as large as the host was told. */
    uint8_t *copy = take(size);
    for (uint32_t i = 0; i < size; i++) {
      copy[i] = place[i];
    }
    call_host(handle, function, step, copy, size);
    give(copy, size);
#else
    call_host(handle, function, step, place, size);
#endif
  }
}

static pleat_status activate(pleat_handle call) {
  static const char command[] =
      "{\"point\":\"command\",\"id\":\"own.fuzz.run\",\"title\":\"Run\"}";
  uint32_t length = 0;
  pleat_status status =
      pleat_request(call, PLEAT_REQUEST_REGISTER, (const uint8_t *)command,
                    sizeof(command) - 1, &length);
  if (read_input(call)) {
    run(call, 1);
  }
  return status;
}

static pleat_status deactivate(pleat_handle call) {
  (void)call;
  return PLEAT_OK;
}

static pleat_status invoke(pleat_handle call, uint32_t kind,
                           uint32_t input_length) {
  pleat_command command;
  uint32_t length = 0;
  (void)input_length;
  if (kind != PLEAT_INVOKE_COMMAND && kind != PLEAT_INVOKE_JOB) {
    return PLEAT_OK;
  }
  if (kind == PLEAT_INVOKE_COMMAND) {
    if (pleat_input_read(call, 0, (uint8_t *)&command, sizeof(command),
                         &length) != PLEAT_OK) {
      return PLEAT_ERR_UNSUPPORTED;
    }
    document[0] = command.document;
    document[1] = command.revision;
  }
  /* The fuzz target takes this status for a fault of the host. */
  if (!read_input(call)) {
    return PLEAT_ERR_UNSUPPORTED;
  }
  if (kind == PLEAT_INVOKE_COMMAND || (input_size >= 2 && (input[1] & 4) != 0)) {
    run(call, 0);
  }
  /* The edits hold or not. */
  return input_size >= 2 && (input[1] & 2) != 0 ? PLEAT_ERR_INTERNAL : PLEAT_OK;
}

PLEAT_PLUGIN(activate, deactivate, invoke, {
  "id": "own.fuzz",
  "name": "Fuzz",
  "version": "0.1.0",
  "api": "0.3",
  "abi": 1,
  "kind": PLEAT_PLUGIN_KIND,
  "capabilities": [
    "document.read", "document.edit", "workspace.read", "workspace.write",
    "ui.render", "commands.register", "events.subscribe", "events.publish",
    "services.provide", "services.call", "jobs.spawn", "storage.private"
  ],
  "activation": ["on_command:own.fuzz.run"],
  "contributes": {
    "commands": [{ "id": "own.fuzz.run", "title": "Run" }]
  }
});
