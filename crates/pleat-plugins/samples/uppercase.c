/*
 * The sample plugin as a native library in C11 (plan increment 9d): the same
 * command as uppercase.wat. `example.upper.run` turns the ASCII letters a-z
 * of the selection into A-Z.
 *
 * SPDX-License-Identifier: Apache-2.0
 */
#include "pleat_abi.h"

#if defined(_MSC_VER)
#pragma section(".pleatmd", read)
#define IN_MANIFEST_SECTION __declspec(allocate(".pleatmd"))
#define EXPORT __declspec(dllexport)
#else
#define IN_MANIFEST_SECTION __attribute__((section(".pleatmd"), used))
#define EXPORT __attribute__((visibility("default")))
#endif

#define MANIFEST                                                              \
  "{\n"                                                                       \
  "  \"id\": \"example.upper\",\n"                                            \
  "  \"name\": \"Upper case\",\n"                                             \
  "  \"version\": \"0.1.0\",\n"                                               \
  "  \"api\": \"0.1\",\n"                                                     \
  "  \"abi\": 1,\n"                                                           \
  "  \"kind\": \"native\",\n"                                                 \
  "  \"capabilities\": [\"document.read\", \"document.edit\", "               \
  "\"commands.register\"],\n"                                                 \
  "  \"activation\": [\"on_command:example.upper.run\"],\n"                   \
  "  \"contributes\": {\n"                                                    \
  "    \"commands\": [{ \"id\": \"example.upper.run\", \"title\": "           \
  "\"Upper case selection\" }]\n"                                             \
  "  }\n"                                                                     \
  "}\n"
#define MANIFEST_LENGTH (sizeof(MANIFEST) - 1)

/* The final NUL of the string is not part of the blob: the section may end
 * in zeros. */
IN_MANIFEST_SECTION const struct {
  pleat_manifest_blob blob;
  char json[sizeof(MANIFEST)];
} manifest = {
    {{PLEAT_MAGIC_MANIFEST, PLEAT_ABI_VERSION, 0,
      sizeof(pleat_manifest_blob) + MANIFEST_LENGTH, 0},
     {sizeof(pleat_manifest_blob), MANIFEST_LENGTH}},
    MANIFEST};

static const pleat_host_v1 *host;

/* A text chunk, which becomes an edit in place, or an error message. The
 * records are read and written through their C types. */
static union {
  pleat_text_chunk chunk;
  struct {
    pleat_edit edit;
    pleat_edit_entry entry;
  } edit;
  uint8_t bytes[PLEAT_DEFAULT_MESSAGE_LIMIT];
} buffer;

/* Runs a request. On an error, passes the host's message on. */
static pleat_status ask(pleat_handle call, uint32_t kind, const void *input,
                        uint32_t input_length) {
  uint32_t length = 0;
  pleat_status status = host->request(call, kind, input, input_length, &length);
  if (status != PLEAT_OK) {
    if (host->error_get(call, buffer.bytes, PLEAT_MAX_ERROR_LENGTH, &length) ==
        PLEAT_OK) {
      host->error_set(call, buffer.bytes, length);
    }
  }
  return status;
}

static pleat_status activate(pleat_handle call) {
  static const char command[] =
      "{\"point\":\"command\",\"id\":\"example.upper.run\","
      "\"title\":\"Upper case selection\"}";
  return ask(call, PLEAT_REQUEST_REGISTER, command, sizeof(command) - 1);
}

static pleat_status deactivate(pleat_handle call) {
  (void)call;
  return PLEAT_OK;
}

/* Uppercases one text chunk of the range, and moves its start past it. */
static pleat_status uppercase_chunk(pleat_handle call, pleat_range *range) {
  uint32_t length = 0;
  pleat_status status =
      ask(call, PLEAT_REQUEST_TEXT_READ, range, sizeof(*range));
  if (status != PLEAT_OK) {
    return status;
  }
  status = host->result_read(call, 0, buffer.bytes, sizeof(buffer), &length);
  if (status != PLEAT_OK) {
    return status;
  }
  pleat_text_chunk chunk = buffer.chunk;
  for (uint32_t i = 0; i < chunk.text.length; i++) {
    uint8_t *byte = &buffer.bytes[chunk.text.offset + i];
    if (*byte >= 'a' && *byte <= 'z') {
      *byte = (uint8_t)(*byte - ('a' - 'A'));
    }
  }
  /* An edit of one entry is as large as a chunk, so the text stays. */
  buffer.edit.edit = (pleat_edit){chunk.header, chunk.document, chunk.revision,
                                  1, 0};
  buffer.edit.edit.header.magic = PLEAT_MAGIC_EDIT;
  buffer.edit.entry = (pleat_edit_entry){chunk.start, chunk.end, chunk.text};
  range->start = chunk.end;
  return ask(call, PLEAT_REQUEST_EDIT, buffer.bytes, chunk.header.size);
}

static pleat_status invoke(pleat_handle call, uint32_t kind,
                           uint32_t input_length) {
  pleat_command command;
  uint32_t length = 0;
  (void)kind;
  (void)input_length;
  pleat_status status =
      host->input_read(call, 0, (uint8_t *)&command, sizeof(command), &length);
  if (status != PLEAT_OK) {
    return status;
  }
  /* The selection's anchor and head come in either order. */
  uint64_t start = command.anchor < command.head ? command.anchor : command.head;
  uint64_t end = command.anchor < command.head ? command.head : command.anchor;
  /* Revision 0 is the current one. */
  pleat_range range = {
      {PLEAT_MAGIC_RANGE, PLEAT_ABI_VERSION, 0, sizeof(range), 0},
      command.document,
      0,
      start,
      end};
  while (range.start < range.end) {
    status = uppercase_chunk(call, &range);
    if (status != PLEAT_OK) {
      return status;
    }
  }
  return PLEAT_OK;
}

static const pleat_plugin_v1 plugin = {
    {PLEAT_MAGIC_PLUGIN_TABLE, PLEAT_ABI_VERSION, 0, sizeof(plugin), 0},
    activate,
    deactivate,
    invoke};

EXPORT pleat_status pleat_plugin_v1_entry(const pleat_host_v1 *host_table,
                                          const pleat_plugin_v1 **out_plugin);
EXPORT pleat_status pleat_plugin_v1_entry(const pleat_host_v1 *host_table,
                                          const pleat_plugin_v1 **out_plugin) {
  host = host_table;
  *out_plugin = &plugin;
  return PLEAT_OK;
}
