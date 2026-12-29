/*
 * pleat_abi.h: the Pleat plugin binary interface, ABI version 1.
 *
 * The normative text is docs/abi/v1.md. This header implements it for C11
 * on native targets (64-bit) and on wasm32. Section numbers in comments
 * refer to that document.
 *
 * SPDX-License-Identifier: Apache-2.0
 */
#ifndef PLEAT_ABI_H
#define PLEAT_ABI_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* ---- 2. Versions -------------------------------------------------------- */

/* The binary layout version, carried by every record and table header. */
#define PLEAT_ABI_VERSION 1u

/* The plugin API version (R-020) that this header describes. A plugin
 * declares the API version it needs in its manifest ("api"). */
#define PLEAT_API_VERSION_MAJOR 0u
#define PLEAT_API_VERSION_MINOR 4u

/* ---- 3. Magic numbers --------------------------------------------------- */

/* Four ASCII bytes, read as a little-endian uint32_t: the bytes appear in
 * memory in the order a, b, c, d. */
#define PLEAT_FOURCC(a, b, c, d)                                              \
  ((uint32_t)(uint8_t)(a) | ((uint32_t)(uint8_t)(b) << 8) |                   \
   ((uint32_t)(uint8_t)(c) << 16) | ((uint32_t)(uint8_t)(d) << 24))

#define PLEAT_MAGIC_BATCH PLEAT_FOURCC('P', 'B', 'A', 'T')
#define PLEAT_MAGIC_RANGE PLEAT_FOURCC('P', 'R', 'N', 'G')
#define PLEAT_MAGIC_TEXT_CHUNK PLEAT_FOURCC('P', 'T', 'X', 'T')
#define PLEAT_MAGIC_EDIT PLEAT_FOURCC('P', 'E', 'D', 'T')
#define PLEAT_MAGIC_EDIT_RESULT PLEAT_FOURCC('P', 'E', 'D', 'R')
#define PLEAT_MAGIC_HIGHLIGHT PLEAT_FOURCC('P', 'H', 'L', 'T')
#define PLEAT_MAGIC_RENDER_TREE PLEAT_FOURCC('P', 'R', 'N', 'D')
#define PLEAT_MAGIC_COMMAND PLEAT_FOURCC('P', 'C', 'M', 'D')
#define PLEAT_MAGIC_HIGHLIGHT_REQUEST PLEAT_FOURCC('P', 'H', 'R', 'Q')
#define PLEAT_MAGIC_TRANSFORM PLEAT_FOURCC('P', 'T', 'R', 'F')
#define PLEAT_MAGIC_MANIFEST PLEAT_FOURCC('P', 'L', 'M', 'D')
#define PLEAT_MAGIC_HOST_TABLE PLEAT_FOURCC('P', 'H', 'S', 'T')
#define PLEAT_MAGIC_PLUGIN_TABLE PLEAT_FOURCC('P', 'P', 'L', 'G')

/* ---- 4. Status codes ---------------------------------------------------- */

typedef int32_t pleat_status;

#define PLEAT_OK 0
#define PLEAT_ERR_INVALID_ARGUMENT (-1)
#define PLEAT_ERR_BAD_MAGIC (-2)
#define PLEAT_ERR_BAD_VERSION (-3)
#define PLEAT_ERR_BAD_SIZE (-4)
#define PLEAT_ERR_BAD_LENGTH (-5)
#define PLEAT_ERR_INVALID_UTF8 (-6)
#define PLEAT_ERR_STALE_HANDLE (-7)
#define PLEAT_ERR_DENIED (-8)
#define PLEAT_ERR_NOT_FOUND (-9)
#define PLEAT_ERR_INCOMPATIBLE (-10)
#define PLEAT_ERR_BUFFER_TOO_SMALL (-11)
#define PLEAT_ERR_CANCELLED (-12)
#define PLEAT_ERR_STALE_REVISION (-13)
#define PLEAT_ERR_LIMIT_EXCEEDED (-14)
#define PLEAT_ERR_REENTRANT (-15)
#define PLEAT_ERR_UNSUPPORTED (-16)
#define PLEAT_ERR_BAD_JSON (-17)
#define PLEAT_ERR_PLUGIN_FAILED (-18)
#define PLEAT_ERR_INTERNAL (-19)

/* ---- 5. Handles --------------------------------------------------------- */

/* An opaque handle minted by the host. Its encoding is the host's choice.
 * 0 is never valid. */
typedef uint64_t pleat_handle;

#define PLEAT_HANDLE_NONE ((pleat_handle)0)

/* ---- 6. Limits ---------------------------------------------------------- */

/* R-014 defaults, in the spec's units: 1 MB = 1,000,000 bytes. */
#define PLEAT_DEFAULT_MESSAGE_LIMIT 1000000u /* bytes */
#define PLEAT_DEFAULT_MEMORY_PAGES 976u      /* 64 KiB pages, <= 64 MB */
#define PLEAT_MAX_ID_LENGTH 128u
#define PLEAT_MAX_ERROR_LENGTH 4096u
#define PLEAT_MAX_LOG_LENGTH 4096u
#define PLEAT_MAX_MANIFEST_LENGTH 65536u
#define PLEAT_MAX_BATCH_COUNT 4096u
#define PLEAT_MAX_RENDER_NODES 65536u
#define PLEAT_MAX_EDIT_ENTRIES 4096u
#define PLEAT_MAX_STYLES 256u
#define PLEAT_MAX_THEME_TOKENS 1024u
#define PLEAT_MAX_RENDERER_LANGUAGES 256u
#define PLEAT_MAX_WORKSPACES 4096u
#define PLEAT_MAX_WORKSPACE_ROOTS 256u
#define PLEAT_MAX_MARKS 1024u
#define PLEAT_MAX_MARK_STATE 256u
#define PLEAT_MAX_PARTS 1024u
#define PLEAT_MAX_PART_LENGTH 65536u
#define PLEAT_MAX_PART_STATE 256u
#define PLEAT_MAX_PART_NAMES 256u
#define PLEAT_MAX_PART_NAME_LENGTH 4096u
#define PLEAT_MAX_RENDER_NAMES 262144u
#define PLEAT_MAX_STORAGE 900000u
#define PLEAT_MAX_STORAGE_KEY 128u
#define PLEAT_MAX_FOLDER_ENTRIES 4096u
#define PLEAT_MAX_INPUT_LINES 16u
#define PLEAT_MAX_INPUT_TEXT 4096u
#define PLEAT_MAX_FILE_PATTERNS 256u
#define PLEAT_MAX_FILE_PATTERN_LENGTH 128u

/* ---- 7. Wire records ---------------------------------------------------- */
/*
 * Every record is little-endian, starts with pleat_header, and contains no
 * pointer. Variable data (strings) follows the fixed part; a pleat_span
 * locates it by an offset from the first byte of the record. Each layout
 * below has explicit, zeroed padding, so sizeof equals the sum of the fields
 * on every target.
 */

typedef struct pleat_header {
  uint32_t magic;    /* PLEAT_MAGIC_* of the record or table */
  uint16_t version;  /* PLEAT_ABI_VERSION */
  uint16_t flags;    /* 0 in ABI version 1 */
  uint32_t size;     /* total bytes, header and variable data included */
  uint32_t reserved; /* 0 */
} pleat_header;

/* UTF-8 bytes at [offset, offset + length) from the start of the record. */
typedef struct pleat_span {
  uint32_t offset;
  uint32_t length;
} pleat_span;

/* A batch: count records, each starting at an 8-byte aligned offset from
 * the start of the batch, the first one right after this fixed part. */
typedef struct pleat_batch {
  pleat_header header; /* PLEAT_MAGIC_BATCH */
  uint32_t item_magic; /* every item has this magic */
  uint32_t count;
} pleat_batch;

/* A byte range of one document revision. */
typedef struct pleat_range {
  pleat_header header; /* PLEAT_MAGIC_RANGE */
  pleat_handle document;
  uint64_t revision; /* 0: the current revision (requests only) */
  uint64_t start;
  uint64_t end;
} pleat_range;

/* The text of a byte range of one document revision. */
typedef struct pleat_text_chunk {
  pleat_header header; /* PLEAT_MAGIC_TEXT_CHUNK */
  pleat_handle document;
  uint64_t revision;
  uint64_t start;
  uint64_t end;
  uint64_t length; /* the document's length at revision */
  pleat_span text;
} pleat_text_chunk;

/* One replacement: the bytes [start, end) of the base revision become
 * text. */
typedef struct pleat_edit_entry {
  uint64_t start;
  uint64_t end;
  pleat_span text; /* relative to the start of the pleat_edit record */
} pleat_edit_entry;

/* A set of replacements applied atomically to base_revision, as one undo
 * step. Entries are sorted by start and do not overlap. */
typedef struct pleat_edit {
  pleat_header header; /* PLEAT_MAGIC_EDIT */
  pleat_handle document;
  uint64_t base_revision;
  uint32_t count;
  uint32_t reserved; /* 0 */
  /* followed by count pleat_edit_entry, then the text bytes */
} pleat_edit;

typedef struct pleat_edit_result {
  pleat_header header; /* PLEAT_MAGIC_EDIT_RESULT */
  pleat_handle document;
  uint64_t revision; /* the revision the edit created */
} pleat_edit_result;

typedef struct pleat_highlight_span {
  uint64_t start;
  uint64_t end;
  uint32_t style; /* index into the plugin's registered style names */
  uint32_t reserved; /* 0 */
} pleat_highlight_span;

/* Highlight spans for one document revision, sorted by start, not
 * overlapping. */
typedef struct pleat_highlight {
  pleat_header header; /* PLEAT_MAGIC_HIGHLIGHT */
  pleat_handle document;
  uint64_t revision;
  uint32_t count;
  uint32_t reserved; /* 0 */
  /* followed by count pleat_highlight_span */
} pleat_highlight;

/* Render node kinds (R-017). */
#define PLEAT_NODE_COLUMN 1u
#define PLEAT_NODE_ROW 2u
#define PLEAT_NODE_TEXT 3u
#define PLEAT_NODE_BORDER 4u
#define PLEAT_NODE_TABLE 5u
#define PLEAT_NODE_TABLE_ROW 6u
#define PLEAT_NODE_TABLE_CELL 7u
#define PLEAT_NODE_IMAGE 8u
#define PLEAT_NODE_BUTTON 9u
#define PLEAT_NODE_INPUT 10u
#define PLEAT_NODE_PARAGRAPH 11u

/* The flags of a TEXT node. */
#define PLEAT_TEXT_BOLD 0x0001u
#define PLEAT_TEXT_ITALIC 0x0002u
#define PLEAT_TEXT_STRUCK 0x0004u
#define PLEAT_TEXT_UNDERLINED 0x0008u
#define PLEAT_TEXT_MONOSPACED 0x0010u
/* The size of a heading of this level, 1 to 6. */
#define PLEAT_TEXT_HEADING(level) ((uint16_t)((level) << 8))

/* The flag of a BORDER node that has only its left edge. */
#define PLEAT_BORDER_LEFT 0x0001u

#define PLEAT_NODE_NO_PARENT UINT32_MAX

typedef struct pleat_render_node {
  uint16_t kind;   /* PLEAT_NODE_* */
  uint16_t flags;  /* TEXT: PLEAT_TEXT_*; BORDER: PLEAT_BORDER_LEFT; or 0 */
  uint32_t parent; /* index of an earlier node, or PLEAT_NODE_NO_PARENT */
  uint32_t style;  /* index into the plugin's registered style names */
  uint32_t value;  /* kind-specific, see v1.md 7.8 (IMAGE: PLEAT_IMAGE_*) */
  pleat_span text; /* TEXT: the text; IMAGE: the image path; otherwise 0, 0 */
} pleat_render_node;

/* A complete retained tree for one surface, nodes in pre-order. A tree
 * built from a document names it and its revision; otherwise both are 0. */
typedef struct pleat_render_tree {
  pleat_header header; /* PLEAT_MAGIC_RENDER_TREE */
  pleat_handle surface;
  pleat_handle document;
  uint64_t revision;
  uint32_t count;
  uint32_t reserved; /* 0 */
  /* followed by count pleat_render_node, then the text bytes */
} pleat_render_tree;

/* The input of a highlight invocation: which highlighter, for which
 * language, over which range of which revision. */
typedef struct pleat_highlight_request {
  pleat_header header; /* PLEAT_MAGIC_HIGHLIGHT_REQUEST */
  pleat_handle document;
  uint64_t revision;
  uint64_t start;
  uint64_t end;
  pleat_span highlighter; /* the registered highlighter id */
  pleat_span language;    /* the document's language id */
} pleat_highlight_request;

/* The input of a transform invocation: which transform, and the selected
 * text of one revision. */
typedef struct pleat_transform {
  pleat_header header; /* PLEAT_MAGIC_TRANSFORM */
  pleat_handle document;
  uint64_t revision;
  uint64_t start;
  uint64_t end;
  pleat_span transform; /* the registered transform id */
  pleat_span text;      /* the bytes [start, end) */
} pleat_transform;

/* Where an image node's path is resolved (pleat_render_node.value). */
#define PLEAT_IMAGE_FROM_PLUGIN 0u
#define PLEAT_IMAGE_FROM_DOCUMENT 1u

/* The input of a command invocation. */
typedef struct pleat_command {
  pleat_header header; /* PLEAT_MAGIC_COMMAND */
  pleat_handle document; /* PLEAT_HANDLE_NONE without an active document */
  uint64_t revision;
  uint64_t anchor;
  uint64_t head;
  pleat_span command;   /* the command id */
  pleat_span arguments; /* a JSON object, or an empty span */
} pleat_command;

/* The plugin metadata blob in the WASM custom section pleat.manifest.v1
 * and in the native section .pleatmd. */
typedef struct pleat_manifest_blob {
  pleat_header header; /* PLEAT_MAGIC_MANIFEST */
  pleat_span json;     /* the manifest, a UTF-8 JSON object */
} pleat_manifest_blob;

/* ---- 8. Request and invocation kinds ------------------------------------ */

/* Host requests (request). 0x01xx: binary records. 0x02xx:
 * JSON messages. */
#define PLEAT_REQUEST_TEXT_READ 0x0101u
#define PLEAT_REQUEST_EDIT 0x0102u
#define PLEAT_REQUEST_SURFACE_UPDATE 0x0103u
#define PLEAT_REQUEST_REGISTER 0x0201u
#define PLEAT_REQUEST_SETTINGS_GET 0x0202u
#define PLEAT_REQUEST_SERVICE_FIND 0x0203u
#define PLEAT_REQUEST_SERVICE_CALL 0x0204u
#define PLEAT_REQUEST_EVENT_SUBSCRIBE 0x0205u
#define PLEAT_REQUEST_EVENT_PUBLISH 0x0206u
#define PLEAT_REQUEST_JOB_SPAWN 0x0207u
#define PLEAT_REQUEST_JOB_CANCEL 0x0208u
#define PLEAT_REQUEST_STORAGE_GET 0x0209u
#define PLEAT_REQUEST_STORAGE_SET 0x020au
#define PLEAT_REQUEST_WORKSPACE_ROOTS 0x020bu
#define PLEAT_REQUEST_FOLDER_READ 0x020cu
#define PLEAT_REQUEST_FILE_READ 0x020du
#define PLEAT_REQUEST_DOCUMENT_OPEN 0x020eu
#define PLEAT_REQUEST_DOCUMENT_SELECT 0x020fu
#define PLEAT_REQUEST_HIGHLIGHT_RESUME 0x0210u
#define PLEAT_REQUEST_HIGHLIGHT_KEEP 0x0211u

/* Plugin invocations (invoke). */
#define PLEAT_INVOKE_COMMAND 1u
#define PLEAT_INVOKE_EVENT 2u
#define PLEAT_INVOKE_SERVICE 3u
#define PLEAT_INVOKE_HIGHLIGHT 4u
#define PLEAT_INVOKE_TRANSFORM 5u
#define PLEAT_INVOKE_RENDER 6u
#define PLEAT_INVOKE_JOB 7u
#define PLEAT_INVOKE_WORKSPACE 8u
#define PLEAT_INVOKE_ACTION 9u
#define PLEAT_INVOKE_OUTLINE 10u

/* Log levels. */
#define PLEAT_LOG_ERROR 1u
#define PLEAT_LOG_WARN 2u
#define PLEAT_LOG_INFO 3u
#define PLEAT_LOG_DEBUG 4u

/* ---- 9. Native interface ------------------------------------------------ */
/*
 * The host and plugin tables hold C function pointers, so their size
 * depends on the target's pointer width. All functions use the platform's C
 * calling convention and must not unwind.
 */

typedef struct pleat_host_v1 {
  pleat_header header; /* PLEAT_MAGIC_HOST_TABLE */
  pleat_status (*input_read)(pleat_handle call, uint32_t offset,
                             uint8_t *buffer, uint32_t capacity,
                             uint32_t *out_length);
  pleat_status (*output_write)(pleat_handle call, const uint8_t *data,
                               uint32_t length);
  pleat_status (*error_set)(pleat_handle call, const uint8_t *message,
                            uint32_t length);
  pleat_status (*error_get)(pleat_handle call, uint8_t *buffer,
                            uint32_t capacity, uint32_t *out_length);
  pleat_status (*is_cancelled)(pleat_handle call);
  pleat_status (*log)(pleat_handle call, uint32_t level,
                      const uint8_t *message, uint32_t length);
  pleat_status (*request)(pleat_handle call, uint32_t kind,
                          const uint8_t *input, uint32_t input_length,
                          uint32_t *out_result_length);
  pleat_status (*result_read)(pleat_handle call, uint32_t offset,
                              uint8_t *buffer, uint32_t capacity,
                              uint32_t *out_length);
} pleat_host_v1;

typedef struct pleat_plugin_v1 {
  pleat_header header; /* PLEAT_MAGIC_PLUGIN_TABLE */
  pleat_status (*activate)(pleat_handle call);
  pleat_status (*deactivate)(pleat_handle call);
  pleat_status (*invoke)(pleat_handle call, uint32_t kind,
                         uint32_t input_length);
} pleat_plugin_v1;

/* The one symbol a native plugin exports. The host passes its table; the
 * plugin stores the pointer, which stays valid until the library is
 * unloaded, and returns its own table, which must stay valid as long. */
#define PLEAT_NATIVE_ENTRY_SYMBOL "pleat_plugin_v1_entry"
typedef pleat_status (*pleat_plugin_v1_entry_fn)(
    const pleat_host_v1 *host, const pleat_plugin_v1 **out_plugin);

/* ---- 10. WASM interface ------------------------------------------------- */
/*
 * A WASM plugin imports these functions from the module "pleat_v1" and
 * nothing else. Pointers are offsets in the plugin's linear memory.
 */
#if defined(__wasm32__)
#define PLEAT_WASM_IMPORT(name)                                               \
  __attribute__((import_module("pleat_v1"), import_name(name)))

PLEAT_WASM_IMPORT("input_read")
pleat_status pleat_input_read(pleat_handle call, uint32_t offset,
                              uint8_t *buffer, uint32_t capacity,
                              uint32_t *out_length);
PLEAT_WASM_IMPORT("output_write")
pleat_status pleat_output_write(pleat_handle call, const uint8_t *data,
                                uint32_t length);
PLEAT_WASM_IMPORT("error_set")
pleat_status pleat_error_set(pleat_handle call, const uint8_t *message,
                             uint32_t length);
PLEAT_WASM_IMPORT("error_get")
pleat_status pleat_error_get(pleat_handle call, uint8_t *buffer,
                             uint32_t capacity, uint32_t *out_length);
PLEAT_WASM_IMPORT("is_cancelled")
pleat_status pleat_is_cancelled(pleat_handle call);
PLEAT_WASM_IMPORT("log")
pleat_status pleat_log(pleat_handle call, uint32_t level,
                       const uint8_t *message, uint32_t length);
PLEAT_WASM_IMPORT("request")
pleat_status pleat_request(pleat_handle call, uint32_t kind,
                           const uint8_t *input, uint32_t input_length,
                           uint32_t *out_result_length);
PLEAT_WASM_IMPORT("result_read")
pleat_status pleat_result_read(pleat_handle call, uint32_t offset,
                               uint8_t *buffer, uint32_t capacity,
                               uint32_t *out_length);

/* A WASM plugin exports pleat_activate, pleat_deactivate and pleat_invoke
 * with these signatures, and its memory as "memory". */
pleat_status pleat_activate(pleat_handle call);
pleat_status pleat_deactivate(pleat_handle call);
pleat_status pleat_invoke(pleat_handle call, uint32_t kind,
                          uint32_t input_length);
#endif

/* ---- 11. Layout checks -------------------------------------------------- */

#if defined(__cplusplus)
#define PLEAT_STATIC_ASSERT static_assert
#else
#define PLEAT_STATIC_ASSERT _Static_assert
#endif
#define PLEAT_ASSERT_LAYOUT(type, field, offset)                              \
  PLEAT_STATIC_ASSERT(offsetof(type, field) == (offset),                      \
                      #type "." #field " is at offset " #offset)
#define PLEAT_ASSERT_SIZE(type, bytes)                                        \
  PLEAT_STATIC_ASSERT(sizeof(type) == (bytes), #type " is " #bytes " bytes")

PLEAT_ASSERT_SIZE(pleat_header, 16);
PLEAT_ASSERT_LAYOUT(pleat_header, magic, 0);
PLEAT_ASSERT_LAYOUT(pleat_header, version, 4);
PLEAT_ASSERT_LAYOUT(pleat_header, flags, 6);
PLEAT_ASSERT_LAYOUT(pleat_header, size, 8);
PLEAT_ASSERT_LAYOUT(pleat_header, reserved, 12);

PLEAT_ASSERT_SIZE(pleat_span, 8);
PLEAT_ASSERT_LAYOUT(pleat_span, offset, 0);
PLEAT_ASSERT_LAYOUT(pleat_span, length, 4);

PLEAT_ASSERT_SIZE(pleat_batch, 24);
PLEAT_ASSERT_LAYOUT(pleat_batch, item_magic, 16);
PLEAT_ASSERT_LAYOUT(pleat_batch, count, 20);

PLEAT_ASSERT_SIZE(pleat_range, 48);
PLEAT_ASSERT_LAYOUT(pleat_range, document, 16);
PLEAT_ASSERT_LAYOUT(pleat_range, revision, 24);
PLEAT_ASSERT_LAYOUT(pleat_range, start, 32);
PLEAT_ASSERT_LAYOUT(pleat_range, end, 40);

PLEAT_ASSERT_SIZE(pleat_text_chunk, 64);
PLEAT_ASSERT_LAYOUT(pleat_text_chunk, document, 16);
PLEAT_ASSERT_LAYOUT(pleat_text_chunk, revision, 24);
PLEAT_ASSERT_LAYOUT(pleat_text_chunk, start, 32);
PLEAT_ASSERT_LAYOUT(pleat_text_chunk, end, 40);
PLEAT_ASSERT_LAYOUT(pleat_text_chunk, length, 48);
PLEAT_ASSERT_LAYOUT(pleat_text_chunk, text, 56);

PLEAT_ASSERT_SIZE(pleat_edit_entry, 24);
PLEAT_ASSERT_LAYOUT(pleat_edit_entry, start, 0);
PLEAT_ASSERT_LAYOUT(pleat_edit_entry, end, 8);
PLEAT_ASSERT_LAYOUT(pleat_edit_entry, text, 16);

PLEAT_ASSERT_SIZE(pleat_edit, 40);
PLEAT_ASSERT_LAYOUT(pleat_edit, document, 16);
PLEAT_ASSERT_LAYOUT(pleat_edit, base_revision, 24);
PLEAT_ASSERT_LAYOUT(pleat_edit, count, 32);
PLEAT_ASSERT_LAYOUT(pleat_edit, reserved, 36);

PLEAT_ASSERT_SIZE(pleat_edit_result, 32);
PLEAT_ASSERT_LAYOUT(pleat_edit_result, document, 16);
PLEAT_ASSERT_LAYOUT(pleat_edit_result, revision, 24);

PLEAT_ASSERT_SIZE(pleat_highlight_span, 24);
PLEAT_ASSERT_LAYOUT(pleat_highlight_span, start, 0);
PLEAT_ASSERT_LAYOUT(pleat_highlight_span, end, 8);
PLEAT_ASSERT_LAYOUT(pleat_highlight_span, style, 16);
PLEAT_ASSERT_LAYOUT(pleat_highlight_span, reserved, 20);

PLEAT_ASSERT_SIZE(pleat_highlight, 40);
PLEAT_ASSERT_LAYOUT(pleat_highlight, document, 16);
PLEAT_ASSERT_LAYOUT(pleat_highlight, revision, 24);
PLEAT_ASSERT_LAYOUT(pleat_highlight, count, 32);
PLEAT_ASSERT_LAYOUT(pleat_highlight, reserved, 36);

PLEAT_ASSERT_SIZE(pleat_render_node, 24);
PLEAT_ASSERT_LAYOUT(pleat_render_node, kind, 0);
PLEAT_ASSERT_LAYOUT(pleat_render_node, flags, 2);
PLEAT_ASSERT_LAYOUT(pleat_render_node, parent, 4);
PLEAT_ASSERT_LAYOUT(pleat_render_node, style, 8);
PLEAT_ASSERT_LAYOUT(pleat_render_node, value, 12);
PLEAT_ASSERT_LAYOUT(pleat_render_node, text, 16);

PLEAT_ASSERT_SIZE(pleat_render_tree, 48);
PLEAT_ASSERT_LAYOUT(pleat_render_tree, surface, 16);
PLEAT_ASSERT_LAYOUT(pleat_render_tree, document, 24);
PLEAT_ASSERT_LAYOUT(pleat_render_tree, revision, 32);
PLEAT_ASSERT_LAYOUT(pleat_render_tree, count, 40);
PLEAT_ASSERT_LAYOUT(pleat_render_tree, reserved, 44);

PLEAT_ASSERT_SIZE(pleat_command, 64);
PLEAT_ASSERT_LAYOUT(pleat_command, document, 16);
PLEAT_ASSERT_LAYOUT(pleat_command, revision, 24);
PLEAT_ASSERT_LAYOUT(pleat_command, anchor, 32);
PLEAT_ASSERT_LAYOUT(pleat_command, head, 40);
PLEAT_ASSERT_LAYOUT(pleat_command, command, 48);
PLEAT_ASSERT_LAYOUT(pleat_command, arguments, 56);

PLEAT_ASSERT_SIZE(pleat_highlight_request, 64);
PLEAT_ASSERT_LAYOUT(pleat_highlight_request, document, 16);
PLEAT_ASSERT_LAYOUT(pleat_highlight_request, revision, 24);
PLEAT_ASSERT_LAYOUT(pleat_highlight_request, start, 32);
PLEAT_ASSERT_LAYOUT(pleat_highlight_request, end, 40);
PLEAT_ASSERT_LAYOUT(pleat_highlight_request, highlighter, 48);
PLEAT_ASSERT_LAYOUT(pleat_highlight_request, language, 56);

PLEAT_ASSERT_SIZE(pleat_transform, 64);
PLEAT_ASSERT_LAYOUT(pleat_transform, document, 16);
PLEAT_ASSERT_LAYOUT(pleat_transform, revision, 24);
PLEAT_ASSERT_LAYOUT(pleat_transform, start, 32);
PLEAT_ASSERT_LAYOUT(pleat_transform, end, 40);
PLEAT_ASSERT_LAYOUT(pleat_transform, transform, 48);
PLEAT_ASSERT_LAYOUT(pleat_transform, text, 56);

PLEAT_ASSERT_SIZE(pleat_manifest_blob, 24);
PLEAT_ASSERT_LAYOUT(pleat_manifest_blob, json, 16);

/* The tables: a 16-byte header, then one pointer per function, in this
 * order. A reordered slot breaks every existing plugin. */
#define PLEAT_SLOT(index) (16 + (index) * sizeof(void (*)(void)))
PLEAT_ASSERT_SIZE(pleat_host_v1, PLEAT_SLOT(8));
PLEAT_ASSERT_LAYOUT(pleat_host_v1, input_read, PLEAT_SLOT(0));
PLEAT_ASSERT_LAYOUT(pleat_host_v1, output_write, PLEAT_SLOT(1));
PLEAT_ASSERT_LAYOUT(pleat_host_v1, error_set, PLEAT_SLOT(2));
PLEAT_ASSERT_LAYOUT(pleat_host_v1, error_get, PLEAT_SLOT(3));
PLEAT_ASSERT_LAYOUT(pleat_host_v1, is_cancelled, PLEAT_SLOT(4));
PLEAT_ASSERT_LAYOUT(pleat_host_v1, log, PLEAT_SLOT(5));
PLEAT_ASSERT_LAYOUT(pleat_host_v1, request, PLEAT_SLOT(6));
PLEAT_ASSERT_LAYOUT(pleat_host_v1, result_read, PLEAT_SLOT(7));
PLEAT_ASSERT_SIZE(pleat_plugin_v1, PLEAT_SLOT(3));
PLEAT_ASSERT_LAYOUT(pleat_plugin_v1, activate, PLEAT_SLOT(0));
PLEAT_ASSERT_LAYOUT(pleat_plugin_v1, deactivate, PLEAT_SLOT(1));
PLEAT_ASSERT_LAYOUT(pleat_plugin_v1, invoke, PLEAT_SLOT(2));

#ifdef __cplusplus
}
#endif

#endif /* PLEAT_ABI_H */
