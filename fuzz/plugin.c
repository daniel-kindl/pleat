/*
 * The plugin of the fuzz targets `host_wasm` and `host_native` (AC-021). It
 * calls the host as its setting `steps` says, which holds the input of the
 * fuzzer in hexadecimal digits. docs/abi/v1.md, section 11.4, has the message
 * that brings it.
 *
 * SPDX-License-Identifier: Apache-2.0
 */
#include "pleat_plugin.h"

#if defined(__linux__)
/* From the process, so AddressSanitizer watches it. */
#include <stdlib.h>
#endif

/* The most bytes of an input. */
#define MOST 8192u
/* A step: the function, flags, the kind of a request, a zero, two numbers. */
#define STEP 12u
/* The flags. */
#define WITH_DOCUMENT 1u
#define WITH_HEADER 2u
#define ANY_PLACE 4u
#define OTHER_CALL 8u
#define WITH_SURFACE 16u
#define NO_LENGTH 32u
#define NO_BUFFER 64u
/* The second byte of the input: where the steps run, and whether the call then
 * fails. The three bits before the last choose the call, for the fuzz target. */
#define IN_ACTIVATE 1u
#define FAILS 2u
#define IN_JOBS 4u
#define IN_DEACTIVATE 8u
#define IN_EVENTS 128u

/* The answer to `settings_get`, and then the steps that were in it. */
static uint8_t input[2 * MOST + 256];
static uint32_t input_size;
/* What the host writes, where no memory is taken for it. */
static uint8_t output[MOST];
/* The document of the call and its revision. */
static uint64_t document[2];
/* The panel or view of the call. */
static uint64_t surface;
/* The last handle in an answer of the host in JSON, of a root for example. */
static uint64_t last;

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
  static const char keys[] = "{\"keys\":[\"steps\"]}";
  uint32_t length = 0;
  if (pleat_request(call, PLEAT_REQUEST_SETTINGS_GET, (const uint8_t *)keys,
                    sizeof(keys) - 1, &length) != PLEAT_OK ||
      length > sizeof(input) ||
      pleat_result_read(call, 0, input, sizeof(input), &length) != PLEAT_OK) {
    return 0;
  }
  /* {"values":{"steps":"<digits>"}} */
  const uint32_t steps = 20;
  if (length < steps + 3) {
    return 0;
  }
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

/* The handle that is the text number `index` of its kind in `text`, or 0. */
static uint64_t handle_in(const uint8_t *text, uint32_t size, uint32_t index) {
  uint32_t digits = 0;
  for (uint32_t i = 0; i < size; i++) {
    if (text[i] == '"' && digits == 16 && index-- == 0) {
      uint64_t handle = 0;
      for (uint32_t j = i - 16; j < i; j++) {
        handle = handle << 4 | digit(text[j]);
      }
      return handle;
    }
    digits = is_digit(text[i]) ? digits + 1 : 0;
  }
  return 0;
}

/* Keeps what the answer to a request names: a handle in JSON, or the revision
 * after an edit. */
static void read_answer(pleat_handle call) {
  static uint8_t answer[256];
  uint32_t length = 0;
  if (pleat_result_read(call, 0, answer, sizeof(answer), &length) == PLEAT_OK) {
    if (length >= 32 && answer[0] == 'P' && answer[3] == 'R') {
      document[1] = (uint64_t)word(answer + 28) << 32 | word(answer + 24);
      return;
    }
    uint64_t handle = handle_in(answer, length, 0);
    last = handle != 0 ? handle : last;
  }
}

/* Reads which document and which panel or view a call is about. */
static void read_call(pleat_handle call) {
  static uint8_t about[256];
  uint32_t length = 0;
  document[0] = 0;
  document[1] = 0;
  surface = 0;
  if (pleat_input_read(call, 0, about, sizeof(about), &length) != PLEAT_OK) {
    return;
  }
  if (length >= 32 && about[0] == 'P') {
    document[0] = (uint64_t)word(about + 20) << 32 | word(about + 16);
    document[1] = (uint64_t)word(about + 28) << 32 | word(about + 24);
  } else {
    surface = handle_in(about, length, 0);
    document[0] = handle_in(about, length, 1);
    /* The document of the fuzz target is new. */
    document[1] = 1;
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
  uint32_t size_of_result = 0;
#if defined(__wasm32__)
  /* Address 0 is a place in the memory of a module, and this one is not. */
  uint32_t *no_length = (uint32_t *)0xfffffffcu;
#else
  uint32_t *no_length = 0;
#endif
  uint32_t *length = (step[1] & NO_LENGTH) != 0 ? no_length : &size_of_result;
  switch (function) {
  case 0:
    pleat_input_read(call, word(step + 4), place, size, length);
    break;
  case 1:
    pleat_output_write(call, place, size);
    break;
  case 2:
    pleat_error_set(call, place, size);
    break;
  case 3:
    pleat_error_get(call, place, size, length);
    break;
  case 4:
    pleat_is_cancelled(call);
    break;
  case 5:
    pleat_log(call, step[2], place, size);
    break;
  case 6:
    if (pleat_request(call, kind_of(step), place, size, length) == PLEAT_OK) {
      read_answer(call);
    }
    break;
  default:
    pleat_result_read(call, word(step + 4), place, size, length);
    break;
  }
}

/* Runs the steps. The first byte of the input is the function that the run is
 * about. */
static void run(pleat_handle call) {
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
#else
    if ((flags & NO_BUFFER) != 0) {
      call_host(handle, function, step, 0, size);
      continue;
    }
#endif
    uint8_t *place = output;
    if (function == 0 || function == 3 || function == 7) {
      size %= sizeof(output) + 1;
    } else {
      size %= input_size - at + 1;
      place = &input[at];
      at += size;
      if ((flags & WITH_HEADER) != 0 && size >= 16) {
        put(place + 4, PLEAT_ABI_VERSION, 4);
        put(place + 8, size, 8);
      }
      if ((flags & WITH_SURFACE) != 0 && size >= 40) {
        put(place + 16, surface, 8);
        put(place + 24, document[0], 8);
        put(place + 32, document[1], 8);
      } else if ((flags & WITH_DOCUMENT) != 0 && size >= 32) {
        put(place + 16, document[0], 8);
        put(place + 24, document[1], 8);
      }
      fill_in(place, size, 'D', document[0]);
      fill_in(place, size, 'H', last);
    }
#if defined(__linux__)
    /* Exactly as large as the host is told. A byte at the end of a buffer
     * without any is a fault. */
    uint8_t *taken = malloc(size != 0 ? size : 1);
    if (taken == 0) {
      return;
    }
    uint8_t *copy = size != 0 ? taken : taken + 1;
    for (uint32_t i = 0; i < size; i++) {
      copy[i] = place[i];
    }
    call_host(handle, function, step, copy, size);
    free(taken);
#else
    call_host(handle, function, step, place, size);
#endif
  }
}

/* One of each point that the host asks for something. */
static const char *const points[] = {
    "{\"point\":\"command\",\"id\":\"own.fuzz.run\",\"title\":\"Run\"}",
    "{\"point\":\"transform\",\"id\":\"own.fuzz.transform\",\"title\":\"T\"}",
    "{\"point\":\"highlighter\",\"id\":\"own.fuzz.highlighter\","
    "\"languages\":[\"fuzz\"],\"styles\":[\"text\",\"keyword\"]}",
    "{\"point\":\"renderer\",\"id\":\"own.fuzz.renderer\",\"title\":\"T\","
    "\"languages\":[\"fuzz\"],\"modes\":[\"preview\"],"
    "\"styles\":[\"text\",\"keyword\"]}",
    "{\"point\":\"renderer\",\"id\":\"own.fuzz.parts\",\"title\":\"T\","
    "\"languages\":[\"parts\"],\"modes\":[\"preview\"],\"parts\":true,"
    "\"styles\":[\"text\",\"keyword\"]}",
    "{\"point\":\"panel\",\"id\":\"own.fuzz.panel\",\"title\":\"T\","
    "\"document_bound\":true,\"styles\":[\"text\",\"keyword\"]}",
    "{\"point\":\"workspace_provider\",\"id\":\"own.fuzz.workspaces\","
    "\"title\":\"T\"}",
};

static uint32_t mode(void) {
  uint32_t mode = input_size >= 2 ? input[1] : 0;
#if !defined(__wasm32__)
  /* A native plugin starts once for all inputs, so its steps run in the call. */
  mode &= ~(IN_ACTIVATE | IN_DEACTIVATE);
#endif
  return mode;
}

static pleat_status activate(pleat_handle call) {
  for (uint32_t i = 0; i < sizeof(points) / sizeof(points[0]); i++) {
    uint32_t size = 0, length = 0;
    while (points[i][size] != 0) {
      size++;
    }
    pleat_status status =
        pleat_request(call, PLEAT_REQUEST_REGISTER, (const uint8_t *)points[i],
                      size, &length);
    if (status != PLEAT_OK) {
      return status;
    }
  }
  if (!read_input(call)) {
    return PLEAT_ERR_UNSUPPORTED;
  }
  if ((mode() & IN_ACTIVATE) != 0) {
    run(call);
  }
  return PLEAT_OK;
}

static pleat_status deactivate(pleat_handle call) {
  if (read_input(call) && (mode() & IN_DEACTIVATE) != 0) {
    run(call);
  }
  return PLEAT_OK;
}

static pleat_status invoke(pleat_handle call, uint32_t kind,
                           uint32_t input_length) {
  (void)input_length;
  if (kind == PLEAT_INVOKE_SERVICE) {
    return PLEAT_OK;
  }
  /* The fuzz target takes this status for a fault of the host. */
  if (!read_input(call)) {
    return PLEAT_ERR_UNSUPPORTED;
  }
  uint32_t others = IN_ACTIVATE | IN_DEACTIVATE;
  int runs = (mode() & others) == 0;
  if (kind == PLEAT_INVOKE_JOB || kind == PLEAT_INVOKE_EVENT) {
    runs = (mode() & (kind == PLEAT_INVOKE_JOB ? IN_JOBS : IN_EVENTS)) != 0;
    if (!runs) {
      return PLEAT_OK;
    }
  }
  if (kind != PLEAT_INVOKE_JOB) {
    read_call(call);
  }
  if (runs) {
    run(call);
  }
  /* What the call did holds or not. */
  return (mode() & FAILS) != 0 ? PLEAT_ERR_INTERNAL : PLEAT_OK;
}

PLEAT_PLUGIN(activate, deactivate, invoke, {
  "id": "own.fuzz",
  "name": "Fuzz",
  "version": "0.1.0",
  "api": "0.4",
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
