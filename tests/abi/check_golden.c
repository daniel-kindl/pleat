/*
 * Checks the golden payloads of docs/abi/v1.md section 14.
 *
 * Each valid payload must pass the validation rules of v1.md 3.4 and
 * section 7, and its fields, read at the byte offsets of section 7, must
 * equal the expected values. The same fields read through the structs of
 * pleat_abi.h must agree. Each malformed payload must fail with its
 * expected status.
 *
 * Usage: check_golden <golden-directory>
 *
 * SPDX-License-Identifier: Apache-2.0
 */
#include "pleat_abi.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int failures = 0;
static const char *directory = ".";
static const char *current = "";

static void check(int condition, const char *text, int line) {
  if (!condition) {
    fprintf(stderr, "FAIL %s: %s (line %d)\n", current, text, line);
    failures++;
  }
}

#define CHECK(condition) check((condition) ? 1 : 0, #condition, __LINE__)

/* ---- File reading ------------------------------------------------------- */

static FILE *open_file(const char *name) {
  char path[1024];
  FILE *file = NULL;
  int written = snprintf(path, sizeof path, "%s/%s", directory, name);
  if (written < 0 || (size_t)written >= sizeof path) {
    return NULL;
  }
#if defined(_MSC_VER)
  if (fopen_s(&file, path, "rb") != 0) {
    return NULL;
  }
#else
  file = fopen(path, "rb");
#endif
  return file;
}

/* Reads a whole file. Returns NULL on failure. */
static unsigned char *read_file(const char *name, size_t *out_length) {
  FILE *file = open_file(name);
  unsigned char *data = NULL;
  size_t length = 0;
  size_t capacity = 0;
  int c;
  if (file == NULL) {
    fprintf(stderr, "FAIL %s: cannot open\n", name);
    failures++;
    return NULL;
  }
  while ((c = fgetc(file)) != EOF) {
    if (length == capacity) {
      size_t next = capacity == 0 ? 4096 : capacity * 2;
      unsigned char *grown = (unsigned char *)realloc(data, next);
      if (grown == NULL) {
        free(data);
        fclose(file);
        return NULL;
      }
      data = grown;
      capacity = next;
    }
    data[length++] = (unsigned char)c;
  }
  fclose(file);
  *out_length = length;
  return data;
}

static int hex_value(int c) {
  if (c >= '0' && c <= '9') {
    return c - '0';
  }
  if (c >= 'a' && c <= 'f') {
    return c - 'a' + 10;
  }
  if (c >= 'A' && c <= 'F') {
    return c - 'A' + 10;
  }
  return -1;
}

/* Parses a .hex golden file: hex digit pairs, whitespace, '#' comments. */
static unsigned char *read_hex(const char *name, uint32_t *out_length) {
  size_t text_length = 0;
  unsigned char *text = read_file(name, &text_length);
  unsigned char *bytes;
  uint32_t count = 0;
  size_t i = 0;
  if (text == NULL) {
    return NULL;
  }
  bytes = (unsigned char *)malloc(text_length / 2 + 1);
  if (bytes == NULL) {
    free(text);
    return NULL;
  }
  while (i < text_length) {
    int c = text[i];
    if (c == '#') {
      while (i < text_length && text[i] != '\n') {
        i++;
      }
    } else if (c == ' ' || c == '\n' || c == '\t' || c == '\r') {
      i++;
    } else {
      int high = hex_value(c);
      int low = i + 1 < text_length ? hex_value(text[i + 1]) : -1;
      if (high < 0 || low < 0) {
        fprintf(stderr, "FAIL %s: bad hex at byte %lu\n", name,
                (unsigned long)i);
        failures++;
        free(text);
        free(bytes);
        return NULL;
      }
      bytes[count++] = (unsigned char)(high * 16 + low);
      i += 2;
    }
  }
  free(text);
  *out_length = count;
  return bytes;
}

/* ---- Little-endian reads at explicit offsets ---------------------------- */

static uint16_t u16_at(const unsigned char *b, uint32_t offset) {
  return (uint16_t)(b[offset] | (b[offset + 1] << 8));
}

static uint32_t u32_at(const unsigned char *b, uint32_t offset) {
  return (uint32_t)b[offset] | ((uint32_t)b[offset + 1] << 8) |
         ((uint32_t)b[offset + 2] << 16) | ((uint32_t)b[offset + 3] << 24);
}

static uint64_t u64_at(const unsigned char *b, uint32_t offset) {
  return (uint64_t)u32_at(b, offset) |
         ((uint64_t)u32_at(b, offset + 4) << 32);
}

/* ---- Reference validation (v1.md 3.4 and section 7) --------------------- */

static int valid_utf8(const unsigned char *s, uint32_t length) {
  uint32_t i = 0;
  while (i < length) {
    unsigned char c = s[i];
    uint32_t need;
    uint32_t code;
    uint32_t minimum;
    if (c < 0x80) {
      i++;
      continue;
    }
    if (c >= 0xC2 && c <= 0xDF) {
      need = 1;
      code = c & 0x1Fu;
      minimum = 0x80;
    } else if (c >= 0xE0 && c <= 0xEF) {
      need = 2;
      code = c & 0x0Fu;
      minimum = 0x800;
    } else if (c >= 0xF0 && c <= 0xF4) {
      need = 3;
      code = c & 0x07u;
      minimum = 0x10000;
    } else {
      return 0;
    }
    if (length - i <= need) {
      return 0;
    }
    for (uint32_t k = 1; k <= need; k++) {
      if ((s[i + k] & 0xC0) != 0x80) {
        return 0;
      }
      code = (code << 6) | (s[i + k] & 0x3Fu);
    }
    if (code < minimum || code > 0x10FFFF ||
        (code >= 0xD800 && code <= 0xDFFF)) {
      return 0;
    }
    i += need + 1;
  }
  return 1;
}

/* The layout of each record type (v1.md section 7). */
typedef struct layout {
  uint32_t magic;
  uint32_t fixed;        /* size of the fixed part */
  uint32_t count_at;     /* offset of the array count, or 0 if no array */
  uint32_t entry_size;   /* size of one array entry */
  uint32_t entry_span;   /* offset of a span inside each entry, or 0 */
  uint32_t max_count;    /* the limit of section 6 */
  uint32_t spans[2];     /* offsets of spans in the fixed part, or 0 */
  int variable;          /* may carry variable data after the arrays */
} layout;

static const layout layouts[] = {
    {PLEAT_MAGIC_BATCH, 24, 20, 0, 0, PLEAT_MAX_BATCH_COUNT, {0, 0}, 1},
    {PLEAT_MAGIC_RANGE, 48, 0, 0, 0, 0, {0, 0}, 0},
    {PLEAT_MAGIC_TEXT_CHUNK, 64, 0, 0, 0, 0, {56, 0}, 1},
    {PLEAT_MAGIC_EDIT, 40, 32, 24, 16, PLEAT_MAX_EDIT_ENTRIES, {0, 0}, 1},
    {PLEAT_MAGIC_EDIT_RESULT, 32, 0, 0, 0, 0, {0, 0}, 0},
    {PLEAT_MAGIC_HIGHLIGHT, 40, 32, 24, 0, UINT32_MAX, {0, 0}, 0},
    {PLEAT_MAGIC_RENDER_TREE, 48, 40, 24, 16, PLEAT_MAX_RENDER_NODES, {0, 0},
     1},
    {PLEAT_MAGIC_COMMAND, 64, 0, 0, 0, 0, {48, 56}, 1},
    {PLEAT_MAGIC_HIGHLIGHT_REQUEST, 64, 0, 0, 0, 0, {48, 56}, 1},
    {PLEAT_MAGIC_TRANSFORM, 64, 0, 0, 0, 0, {48, 56}, 1},
    {PLEAT_MAGIC_MANIFEST, 24, 0, 0, 0, 0, {16, 0}, 1},
};

static const layout *find_layout(uint32_t magic) {
  for (size_t i = 0; i < sizeof layouts / sizeof layouts[0]; i++) {
    if (layouts[i].magic == magic) {
      return &layouts[i];
    }
  }
  return NULL;
}

/* Calls `visit` for the offset of every span of a record whose arrays are
 * known to fit. Stops at the first non-OK status. */
typedef pleat_status (*span_visitor)(const unsigned char *b, uint32_t at,
                                     uint32_t data_start, uint32_t size);

static pleat_status each_span(const unsigned char *b, const layout *l,
                              uint32_t count, uint32_t data_start,
                              uint32_t size, span_visitor visit) {
  for (size_t k = 0; k < 2; k++) {
    if (l->spans[k] != 0) {
      pleat_status status = visit(b, l->spans[k], data_start, size);
      if (status != PLEAT_OK) {
        return status;
      }
    }
  }
  if (l->entry_span != 0) {
    for (uint32_t i = 0; i < count; i++) {
      pleat_status status =
          visit(b, l->fixed + i * l->entry_size + l->entry_span, data_start,
                size);
      if (status != PLEAT_OK) {
        return status;
      }
    }
  }
  return PLEAT_OK;
}

/* Step 7: an empty span is (0, 0); any other lies in [data_start, size). */
static pleat_status span_bounds(const unsigned char *b, uint32_t at,
                                uint32_t data_start, uint32_t size) {
  uint64_t offset = u32_at(b, at);
  uint64_t length = u32_at(b, at + 4);
  if (length == 0) {
    return offset == 0 ? PLEAT_OK : PLEAT_ERR_BAD_LENGTH;
  }
  if (offset < data_start || offset + length > size) {
    return PLEAT_ERR_BAD_LENGTH;
  }
  return PLEAT_OK;
}

/* Step 8. */
static pleat_status span_utf8(const unsigned char *b, uint32_t at,
                              uint32_t data_start, uint32_t size) {
  (void)data_start;
  (void)size;
  return valid_utf8(b + u32_at(b, at), u32_at(b, at + 4))
             ? PLEAT_OK
             : PLEAT_ERR_INVALID_UTF8;
}

static pleat_status validate(const unsigned char *b, uint32_t length,
                             uint32_t magic);

/* The text of an input line: short, and without a control character. */
static int input_text_valid(const unsigned char *text, uint32_t length) {
  if (length > PLEAT_MAX_INPUT_TEXT) {
    return 0;
  }
  for (uint32_t i = 0; i < length; i++) {
    if (text[i] < 0x20 || text[i] == 0x7F ||
        (text[i] == 0xC2 && text[i + 1] < 0xA0)) {
      return 0;
    }
  }
  return 1;
}

/* The kind-specific value of a render node (v1.md 7.8). */
static int node_value_valid(uint16_t kind, uint32_t value,
                            uint64_t tree_document) {
  switch (kind) {
  case PLEAT_NODE_BORDER:
    return value <= 16;
  case PLEAT_NODE_TABLE:
    return value >= 1 && value <= 64;
  case PLEAT_NODE_BUTTON:
  case PLEAT_NODE_INPUT:
    return value >= 1 && value <= 65535;
  case PLEAT_NODE_IMAGE:
    return value == PLEAT_IMAGE_FROM_PLUGIN ||
           (value == PLEAT_IMAGE_FROM_DOCUMENT && tree_document != 0);
  default:
    return value == 0;
  }
}

/* The flags of a render node (v1.md 7.8). */
static int node_flags_valid(uint16_t kind, uint16_t flags) {
  switch (kind) {
  case PLEAT_NODE_TEXT:
    return (flags & ~0x071fu) == 0 && (flags >> 8) <= 6;
  case PLEAT_NODE_BORDER:
    return flags <= PLEAT_BORDER_LEFT;
  default:
    return flags == 0;
  }
}

static pleat_status validate_batch(const unsigned char *b, uint32_t size) {
  uint32_t item_magic = u32_at(b, 16);
  uint32_t count = u32_at(b, 20);
  uint64_t at = sizeof(pleat_batch);
  if (count > PLEAT_MAX_BATCH_COUNT) {
    return PLEAT_ERR_LIMIT_EXCEEDED;
  }
  if (count == 0 || item_magic == PLEAT_MAGIC_BATCH ||
      find_layout(item_magic) == NULL) {
    return PLEAT_ERR_INVALID_ARGUMENT;
  }
  for (uint32_t i = 0; i < count; i++) {
    uint32_t item_size;
    uint64_t end;
    pleat_status status;
    if (at + sizeof(pleat_header) > size) {
      return PLEAT_ERR_BAD_LENGTH;
    }
    item_size = u32_at(b, (uint32_t)at + 8);
    if (item_size < sizeof(pleat_header) || at + item_size > size) {
      return PLEAT_ERR_BAD_LENGTH;
    }
    status = validate(b + at, item_size, item_magic);
    if (status != PLEAT_OK) {
      return status;
    }
    end = at + item_size;
    at = (end + 7) & ~(uint64_t)7;
    if (at > size) {
      return PLEAT_ERR_BAD_SIZE;
    }
    for (uint64_t k = end; k < at; k++) {
      if (b[k] != 0) {
        return PLEAT_ERR_INVALID_ARGUMENT;
      }
    }
  }
  return at == size ? PLEAT_OK : PLEAT_ERR_BAD_SIZE;
}

/* Step 9 for render trees. */
static pleat_status render_rules(const unsigned char *b, uint32_t count) {
  const uint32_t fixed = (uint32_t)sizeof(pleat_render_tree);
  const uint32_t node_size = (uint32_t)sizeof(pleat_render_node);
  uint64_t tree_document = u64_at(b, 24);
  uint32_t *children;
  /* Whether each node is a button or in one. */
  unsigned char *pressed;
  uint32_t input_lines = 0;
  pleat_status status = PLEAT_OK;
  if (u32_at(b, 44) != 0 || count == 0 ||
      (tree_document == 0) != (u64_at(b, 32) == 0)) {
    return PLEAT_ERR_INVALID_ARGUMENT;
  }
  children = (uint32_t *)calloc(count, sizeof *children);
  pressed = (unsigned char *)calloc(count, 1);
  if (children == NULL || pressed == NULL) {
    free(children);
    free(pressed);
    return PLEAT_ERR_INTERNAL;
  }
  for (uint32_t i = 0; i < count && status == PLEAT_OK; i++) {
    uint32_t node = fixed + i * node_size;
    uint16_t kind = u16_at(b, node);
    uint32_t parent = u32_at(b, node + 4);
    uint32_t text_length = u32_at(b, node + 20);
    uint16_t parent_kind = 0;
    int leaf_with_text = kind == PLEAT_NODE_TEXT || kind == PLEAT_NODE_IMAGE ||
                         kind == PLEAT_NODE_INPUT;
    int is_known = (kind >= PLEAT_NODE_COLUMN && kind <= PLEAT_NODE_INPUT) ||
                   kind == PLEAT_NODE_PARAGRAPH;
    if (!is_known || !node_flags_valid(kind, u16_at(b, node + 2)) ||
        !node_value_valid(kind, u32_at(b, node + 12), tree_document) ||
        (!leaf_with_text && text_length != 0) ||
        (kind == PLEAT_NODE_IMAGE && text_length == 0) ||
        (kind == PLEAT_NODE_INPUT &&
         !input_text_valid(b + u32_at(b, node + 16), text_length))) {
      status = PLEAT_ERR_INVALID_ARGUMENT;
    } else if (i == 0) {
      if (parent != PLEAT_NODE_NO_PARENT || kind == PLEAT_NODE_TABLE_ROW ||
          kind == PLEAT_NODE_TABLE_CELL) {
        status = PLEAT_ERR_INVALID_ARGUMENT;
      }
    } else if (parent >= i) {
      status = PLEAT_ERR_INVALID_ARGUMENT;
    } else {
      parent_kind = u16_at(b, fixed + parent * node_size);
      if (parent_kind == PLEAT_NODE_TEXT || parent_kind == PLEAT_NODE_IMAGE ||
          parent_kind == PLEAT_NODE_INPUT ||
          (parent_kind == PLEAT_NODE_PARAGRAPH && kind != PLEAT_NODE_TEXT) ||
          (parent_kind == PLEAT_NODE_TABLE) != (kind == PLEAT_NODE_TABLE_ROW) ||
          (parent_kind == PLEAT_NODE_TABLE_ROW) !=
              (kind == PLEAT_NODE_TABLE_CELL)) {
        status = PLEAT_ERR_INVALID_ARGUMENT;
      } else if (kind == PLEAT_NODE_TABLE_CELL) {
        /* The row's parent is a table, checked when the row was visited. */
        uint32_t table = u32_at(b, fixed + parent * node_size + 4);
        children[parent]++;
        if (children[parent] > u32_at(b, fixed + table * node_size + 12)) {
          status = PLEAT_ERR_INVALID_ARGUMENT;
        }
      } else if (parent_kind == PLEAT_NODE_PARAGRAPH ||
                 parent_kind == PLEAT_NODE_BUTTON) {
        children[parent]++;
      }
      pressed[i] = pressed[parent];
    }
    if (kind == PLEAT_NODE_INPUT && ++input_lines > PLEAT_MAX_INPUT_LINES) {
      status = PLEAT_ERR_INVALID_ARGUMENT;
    }
    if (kind == PLEAT_NODE_BUTTON || kind == PLEAT_NODE_INPUT) {
      if (pressed[i]) {
        status = PLEAT_ERR_INVALID_ARGUMENT;
      }
      pressed[i] = kind == PLEAT_NODE_BUTTON;
      for (uint32_t k = 0; k < i; k++) {
        uint32_t other = fixed + k * node_size;
        if ((u16_at(b, other) == PLEAT_NODE_BUTTON ||
             u16_at(b, other) == PLEAT_NODE_INPUT) &&
            u32_at(b, other + 12) == u32_at(b, node + 12)) {
          status = PLEAT_ERR_INVALID_ARGUMENT;
        }
      }
    }
  }
  for (uint32_t i = 0; i < count && status == PLEAT_OK; i++) {
    uint16_t kind = u16_at(b, fixed + i * node_size);
    if ((kind == PLEAT_NODE_PARAGRAPH || kind == PLEAT_NODE_BUTTON) &&
        children[i] == 0) {
      status = PLEAT_ERR_INVALID_ARGUMENT;
    }
  }
  free(children);
  free(pressed);
  return status;
}

static int sorted_ranges(const unsigned char *b, uint32_t first,
                         uint32_t count, uint32_t entry_size,
                         int allow_empty) {
  for (uint32_t i = 0; i < count; i++) {
    uint32_t entry = first + i * entry_size;
    uint64_t start = u64_at(b, entry);
    uint64_t end = u64_at(b, entry + 8);
    if (start > end || (!allow_empty && start == end)) {
      return 0;
    }
    if (i > 0 && u64_at(b, entry - entry_size + 8) > start) {
      return 0;
    }
  }
  return 1;
}

static pleat_status validate(const unsigned char *b, uint32_t length,
                             uint32_t magic) {
  const layout *l;
  uint32_t size;
  uint32_t count = 0;
  uint64_t data_start;
  pleat_status status;

  /* Steps 1 to 4: the header only. */
  if (length < sizeof(pleat_header)) {
    return PLEAT_ERR_BAD_SIZE;
  }
  if (u32_at(b, 0) != magic) {
    return PLEAT_ERR_BAD_MAGIC;
  }
  if (u16_at(b, 4) != PLEAT_ABI_VERSION) {
    return PLEAT_ERR_BAD_VERSION;
  }
  if (u16_at(b, 6) != 0 || u32_at(b, 12) != 0) {
    return PLEAT_ERR_INVALID_ARGUMENT;
  }
  l = find_layout(magic);
  if (l == NULL) {
    return PLEAT_ERR_BAD_MAGIC;
  }

  /* Step 5. */
  size = u32_at(b, 8);
  if (size < l->fixed || size != length) {
    return PLEAT_ERR_BAD_SIZE;
  }
  if (magic == PLEAT_MAGIC_BATCH) {
    return validate_batch(b, size);
  }

  /* Step 6: limits. */
  if (magic == PLEAT_MAGIC_MANIFEST && size > PLEAT_MAX_MANIFEST_LENGTH) {
    return PLEAT_ERR_LIMIT_EXCEEDED;
  }
  if (l->count_at != 0) {
    count = u32_at(b, l->count_at);
    if (count > l->max_count) {
      return PLEAT_ERR_LIMIT_EXCEEDED;
    }
  }

  /* Step 6a: arrays fit; records without variable data have no more. */
  data_start = (uint64_t)l->fixed + (uint64_t)count * l->entry_size;
  if (data_start > size) {
    return PLEAT_ERR_BAD_LENGTH;
  }
  if (!l->variable && data_start != size) {
    return l->count_at != 0 ? PLEAT_ERR_BAD_LENGTH : PLEAT_ERR_BAD_SIZE;
  }

  /* Steps 7 and 8, each over all spans. */
  status = each_span(b, l, count, (uint32_t)data_start, size, span_bounds);
  if (status == PLEAT_OK) {
    status = each_span(b, l, count, (uint32_t)data_start, size, span_utf8);
  }
  if (status != PLEAT_OK) {
    return status;
  }

  /* Step 9: record rules. */
  switch (magic) {
  case PLEAT_MAGIC_RANGE:
    return u64_at(b, 32) <= u64_at(b, 40) ? PLEAT_OK
                                          : PLEAT_ERR_INVALID_ARGUMENT;
  case PLEAT_MAGIC_TEXT_CHUNK:
    if (u64_at(b, 24) == 0 || u64_at(b, 32) > u64_at(b, 40) ||
        u64_at(b, 40) > u64_at(b, 48) ||
        u64_at(b, 40) - u64_at(b, 32) != u32_at(b, 60)) {
      return PLEAT_ERR_INVALID_ARGUMENT;
    }
    return PLEAT_OK;
  case PLEAT_MAGIC_TRANSFORM:
    if (u64_at(b, 24) == 0 || u64_at(b, 32) > u64_at(b, 40) ||
        u64_at(b, 40) - u64_at(b, 32) != u32_at(b, 60) ||
        u32_at(b, 52) == 0) {
      return PLEAT_ERR_INVALID_ARGUMENT;
    }
    return PLEAT_OK;
  case PLEAT_MAGIC_COMMAND:
    if (u32_at(b, 52) == 0 ||
        (u64_at(b, 16) == 0
             ? (u64_at(b, 24) | u64_at(b, 32) | u64_at(b, 40)) != 0
             : u64_at(b, 24) == 0)) {
      return PLEAT_ERR_INVALID_ARGUMENT;
    }
    return PLEAT_OK;
  case PLEAT_MAGIC_HIGHLIGHT_REQUEST:
    if (u64_at(b, 24) == 0 || u64_at(b, 32) > u64_at(b, 40) ||
        u32_at(b, 52) == 0 || u32_at(b, 60) == 0) {
      return PLEAT_ERR_INVALID_ARGUMENT;
    }
    return PLEAT_OK;
  case PLEAT_MAGIC_EDIT:
    if (u64_at(b, 24) == 0 || u32_at(b, 36) != 0 || count == 0 ||
        !sorted_ranges(b, l->fixed, count, l->entry_size, 1)) {
      return PLEAT_ERR_INVALID_ARGUMENT;
    }
    return PLEAT_OK;
  case PLEAT_MAGIC_EDIT_RESULT:
    return u64_at(b, 24) != 0 ? PLEAT_OK : PLEAT_ERR_INVALID_ARGUMENT;
  case PLEAT_MAGIC_HIGHLIGHT:
    if (u64_at(b, 24) == 0 || u32_at(b, 36) != 0 ||
        !sorted_ranges(b, l->fixed, count, l->entry_size, 0)) {
      return PLEAT_ERR_INVALID_ARGUMENT;
    }
    for (uint32_t i = 0; i < count; i++) {
      if (u32_at(b, l->fixed + i * l->entry_size + 20) != 0) {
        return PLEAT_ERR_INVALID_ARGUMENT;
      }
    }
    return PLEAT_OK;
  case PLEAT_MAGIC_RENDER_TREE:
    return render_rules(b, count);
  case PLEAT_MAGIC_MANIFEST:
    return u32_at(b, 20) != 0 ? PLEAT_OK : PLEAT_ERR_INVALID_ARGUMENT;
  default:
    return PLEAT_OK;
  }
}

/* ---- JSON (v1.md 11.1) ------------------------------------------------- */

/* A strict RFC 8259 parser that also enforces 11.1: depth at most 64, no
 * duplicate keys, integers within +-(2^53 - 1) without fraction or
 * exponent. It records the keys of the top-level object. */
#define JSON_KEY_MAX 256

typedef struct json_key {
  unsigned char bytes[JSON_KEY_MAX];
  size_t length;
} json_key;

typedef struct json_parser {
  const unsigned char *s;
  size_t length;
  size_t at;
  json_key top_keys[64];
  size_t top_key_count;
} json_parser;

static uint32_t hex4(const unsigned char *s) {
  uint32_t value = 0;
  for (int k = 0; k < 4; k++) {
    value = value * 16 + (uint32_t)hex_value(s[k]);
  }
  return value;
}

/* Decodes the raw bytes of a JSON string (escapes included, already
 * checked by json_string) into UTF-8. Fails on a lone surrogate or a key
 * longer than JSON_KEY_MAX. */
static int json_decode(const unsigned char *s, size_t length, json_key *out) {
  size_t i = 0;
  out->length = 0;
  while (i < length) {
    uint32_t code;
    unsigned char c = s[i];
    if (c != '\\') {
      if (out->length == JSON_KEY_MAX) {
        return 0;
      }
      out->bytes[out->length++] = c;
      i++;
      continue;
    }
    c = s[i + 1];
    i += 2;
    if (c != 'u') {
      static const char from[] = "\"\\/bfnrt";
      static const char to[] = "\"\\/\b\f\n\r\t";
      const char *found = strchr(from, c);
      if (c == '\0' || found == NULL || out->length == JSON_KEY_MAX) {
        return 0;
      }
      out->bytes[out->length++] = (unsigned char)to[found - from];
      continue;
    }
    code = hex4(s + i);
    i += 4;
    if (code >= 0xD800 && code <= 0xDBFF) {
      uint32_t low;
      if (i + 6 > length || s[i] != '\\' || s[i + 1] != 'u') {
        return 0;
      }
      low = hex4(s + i + 2);
      if (low < 0xDC00 || low > 0xDFFF) {
        return 0;
      }
      code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
      i += 6;
    } else if (code >= 0xDC00 && code <= 0xDFFF) {
      return 0;
    }
    if (out->length + 4 > JSON_KEY_MAX) {
      return 0;
    }
    if (code < 0x80) {
      out->bytes[out->length++] = (unsigned char)code;
    } else if (code < 0x800) {
      out->bytes[out->length++] = (unsigned char)(0xC0 | (code >> 6));
      out->bytes[out->length++] = (unsigned char)(0x80 | (code & 0x3F));
    } else if (code < 0x10000) {
      out->bytes[out->length++] = (unsigned char)(0xE0 | (code >> 12));
      out->bytes[out->length++] = (unsigned char)(0x80 | ((code >> 6) & 0x3F));
      out->bytes[out->length++] = (unsigned char)(0x80 | (code & 0x3F));
    } else {
      out->bytes[out->length++] = (unsigned char)(0xF0 | (code >> 18));
      out->bytes[out->length++] =
          (unsigned char)(0x80 | ((code >> 12) & 0x3F));
      out->bytes[out->length++] = (unsigned char)(0x80 | ((code >> 6) & 0x3F));
      out->bytes[out->length++] = (unsigned char)(0x80 | (code & 0x3F));
    }
  }
  return 1;
}

static void json_space(json_parser *p) {
  while (p->at < p->length &&
         (p->s[p->at] == ' ' || p->s[p->at] == '\n' || p->s[p->at] == '\t' ||
          p->s[p->at] == '\r')) {
    p->at++;
  }
}

static int json_value(json_parser *p, int depth);

/* Parses a string; on success stores where its raw bytes are. */
static int json_string(json_parser *p, size_t *out_start, size_t *out_end) {
  if (p->at >= p->length || p->s[p->at] != '"') {
    return 0;
  }
  p->at++;
  *out_start = p->at;
  while (p->at < p->length) {
    unsigned char c = p->s[p->at];
    if (c == '"') {
      *out_end = p->at;
      p->at++;
      return 1;
    }
    if (c < 0x20) {
      return 0;
    }
    if (c == '\\') {
      p->at++;
      if (p->at >= p->length) {
        return 0;
      }
      c = p->s[p->at];
      if (c == 'u') {
        for (int k = 0; k < 4; k++) {
          p->at++;
          if (p->at >= p->length || hex_value(p->s[p->at]) < 0) {
            return 0;
          }
        }
      } else if (c == '\0' || strchr("\"\\/bfnrt", c) == NULL) {
        return 0;
      }
    }
    p->at++;
  }
  return 0;
}

static int json_number(json_parser *p) {
  size_t digits = 0;
  uint64_t value = 0;
  if (p->at < p->length && p->s[p->at] == '-') {
    p->at++;
  }
  if (p->at < p->length && p->s[p->at] == '0') {
    p->at++;
    digits = 1;
  } else {
    while (p->at < p->length && p->s[p->at] >= '0' && p->s[p->at] <= '9') {
      value = value * 10 + (uint64_t)(p->s[p->at] - '0');
      if (++digits > 16) {
        return 0;
      }
      p->at++;
    }
  }
  /* 11.1: integers only, within +-(2^53 - 1). */
  return digits > 0 && value <= 9007199254740991u;
}

static int json_object(json_parser *p, int depth) {
  json_key *keys = (json_key *)malloc(64 * sizeof *keys);
  size_t count = 0;
  int ok = 0;
  if (keys == NULL) {
    return 0;
  }
  p->at++; /* '{' */
  json_space(p);
  if (p->at < p->length && p->s[p->at] == '}') {
    p->at++;
    free(keys);
    return 1;
  }
  for (;;) {
    size_t start = 0;
    size_t end = 0;
    int duplicate = 0;
    json_space(p);
    if (!json_string(p, &start, &end) || count == 64 ||
        !json_decode(p->s + start, end - start, &keys[count])) {
      break;
    }
    /* 11.1: keys are compared after decoding escapes. */
    for (size_t k = 0; k < count; k++) {
      if (keys[k].length == keys[count].length &&
          memcmp(keys[k].bytes, keys[count].bytes, keys[k].length) == 0) {
        duplicate = 1;
      }
    }
    if (duplicate) {
      break;
    }
    if (depth == 1 && p->top_key_count < 64) {
      p->top_keys[p->top_key_count++] = keys[count];
    }
    count++;
    json_space(p);
    if (p->at >= p->length || p->s[p->at] != ':') {
      break;
    }
    p->at++;
    if (!json_value(p, depth)) {
      break;
    }
    json_space(p);
    if (p->at < p->length && p->s[p->at] == ',') {
      p->at++;
      continue;
    }
    if (p->at < p->length && p->s[p->at] == '}') {
      p->at++;
      ok = 1;
    }
    break;
  }
  free(keys);
  return ok;
}

static int json_array(json_parser *p, int depth) {
  p->at++; /* '[' */
  json_space(p);
  if (p->at < p->length && p->s[p->at] == ']') {
    p->at++;
    return 1;
  }
  for (;;) {
    if (!json_value(p, depth)) {
      return 0;
    }
    json_space(p);
    if (p->at < p->length && p->s[p->at] == ',') {
      p->at++;
      continue;
    }
    if (p->at < p->length && p->s[p->at] == ']') {
      p->at++;
      return 1;
    }
    return 0;
  }
}

static int json_literal(json_parser *p, const char *word) {
  size_t n = strlen(word);
  if (p->length - p->at < n || memcmp(p->s + p->at, word, n) != 0) {
    return 0;
  }
  p->at += n;
  return 1;
}

static int json_value(json_parser *p, int depth) {
  size_t start = 0;
  size_t end = 0;
  json_space(p);
  if (p->at >= p->length) {
    return 0;
  }
  switch (p->s[p->at]) {
  case '{':
    return depth < 64 && json_object(p, depth + 1);
  case '[':
    return depth < 64 && json_array(p, depth + 1);
  case '"':
    return json_string(p, &start, &end);
  case 't':
    return json_literal(p, "true");
  case 'f':
    return json_literal(p, "false");
  case 'n':
    return json_literal(p, "null");
  default:
    return json_number(p);
  }
}

/* Parses a whole document whose top level must be an object. */
static int json_parse(json_parser *p, const unsigned char *s, size_t length) {
  memset(p, 0, sizeof *p);
  p->s = s;
  p->length = length;
  json_space(p);
  if (p->at >= p->length || p->s[p->at] != '{' || !json_value(p, 0)) {
    return 0;
  }
  json_space(p);
  return p->at == p->length;
}

static int json_has_key(const json_parser *p, const char *key) {
  for (size_t k = 0; k < p->top_key_count; k++) {
    if (p->top_keys[k].length == strlen(key) &&
        memcmp(p->top_keys[k].bytes, key, p->top_keys[k].length) == 0) {
      return 1;
    }
  }
  return 0;
}

static int key_in(const json_key *key, const char *const *list) {
  for (size_t k = 0; list[k] != NULL; k++) {
    if (key->length == strlen(list[k]) &&
        memcmp(key->bytes, list[k], key->length) == 0) {
      return 1;
    }
  }
  return 0;
}

/* Every top-level key is allowed and every required key is present. */
static int json_keys_valid(const json_parser *p, const char *const *required,
                           const char *const *allowed) {
  for (size_t k = 0; required[k] != NULL; k++) {
    if (!json_has_key(p, required[k])) {
      return 0;
    }
  }
  for (size_t k = 0; k < p->top_key_count; k++) {
    if (!key_in(&p->top_keys[k], allowed)) {
      return 0;
    }
  }
  return 1;
}

/* ---- Golden checks ------------------------------------------------------ */

static unsigned char *load(const char *name, uint32_t magic,
                           uint32_t *out_length) {
  unsigned char *b;
  current = name;
  b = read_hex(name, out_length);
  if (b != NULL) {
    pleat_status status = validate(b, *out_length, magic);
    if (status != PLEAT_OK) {
      fprintf(stderr, "FAIL %s: validation returned %d\n", name, (int)status);
      failures++;
    }
  }
  return b;
}

static int span_is(const unsigned char *b, uint32_t at, const char *text) {
  uint32_t offset = u32_at(b, at);
  uint32_t length = u32_at(b, at + 4);
  return length == strlen(text) && memcmp(b + offset, text, length) == 0;
}

static void check_header(const unsigned char *b, uint32_t magic,
                         uint32_t size) {
  pleat_header header;
  CHECK(u32_at(b, 0) == magic);
  CHECK(u16_at(b, 4) == 1);
  CHECK(u16_at(b, 6) == 0);
  CHECK(u32_at(b, 8) == size);
  CHECK(u32_at(b, 12) == 0);
  memcpy(&header, b, sizeof header);
  CHECK(header.magic == magic && header.version == PLEAT_ABI_VERSION &&
        header.flags == 0 && header.size == size && header.reserved == 0);
}

static const uint64_t document = 0x0000000100000002u;

static void check_range(void) {
  uint32_t length = 0;
  unsigned char *b = load("range.hex", PLEAT_MAGIC_RANGE, &length);
  pleat_range range;
  if (b == NULL) {
    return;
  }
  CHECK(length == 48);
  check_header(b, PLEAT_MAGIC_RANGE, 48);
  CHECK(u64_at(b, 16) == document);
  CHECK(u64_at(b, 24) == 7);
  CHECK(u64_at(b, 32) == 4);
  CHECK(u64_at(b, 40) == 10);
  memcpy(&range, b, sizeof range);
  CHECK(range.document == document && range.revision == 7 &&
        range.start == 4 && range.end == 10);
  free(b);
}

static void check_chunk_at(const unsigned char *b, uint64_t start,
                           uint64_t end, const char *text) {
  pleat_text_chunk chunk;
  uint32_t size = 64 + (uint32_t)strlen(text);
  check_header(b, PLEAT_MAGIC_TEXT_CHUNK, size);
  CHECK(u64_at(b, 16) == document);
  CHECK(u64_at(b, 24) == 7);
  CHECK(u64_at(b, 32) == start);
  CHECK(u64_at(b, 40) == end);
  CHECK(u64_at(b, 48) == 16); /* "say h\xc3\xa9llo world" */
  CHECK(u32_at(b, 56) == 64);
  CHECK(span_is(b, 56, text));
  memcpy(&chunk, b, sizeof chunk);
  CHECK(chunk.start == start && chunk.end == end && chunk.length == 16 &&
        chunk.text.offset == 64 && chunk.text.length == strlen(text));
}

static void check_text_chunk(void) {
  uint32_t length = 0;
  unsigned char *b = load("text-chunk.hex", PLEAT_MAGIC_TEXT_CHUNK, &length);
  if (b == NULL) {
    return;
  }
  CHECK(length == 70);
  check_chunk_at(b, 4, 10, "h\xc3\xa9llo");
  free(b);
}

static void check_batch(void) {
  uint32_t length = 0;
  unsigned char *b =
      load("batch-text-chunks.hex", PLEAT_MAGIC_BATCH, &length);
  if (b == NULL) {
    return;
  }
  CHECK(length == 168);
  check_header(b, PLEAT_MAGIC_BATCH, 168);
  CHECK(u32_at(b, 16) == PLEAT_MAGIC_TEXT_CHUNK);
  CHECK(u32_at(b, 20) == 2);
  check_chunk_at(b + 24, 4, 10, "h\xc3\xa9llo");
  /* The first item is 70 bytes, so the second starts at 24 + 72. */
  CHECK(b[94] == 0 && b[95] == 0);
  check_chunk_at(b + 96, 0, 3, "say");
  for (uint32_t i = 163; i < 168; i++) {
    CHECK(b[i] == 0);
  }
  free(b);
}

static void check_edit(void) {
  uint32_t length = 0;
  unsigned char *b = load("edit.hex", PLEAT_MAGIC_EDIT, &length);
  pleat_edit edit;
  pleat_edit_entry entry;
  if (b == NULL) {
    return;
  }
  CHECK(length == 90);
  check_header(b, PLEAT_MAGIC_EDIT, 90);
  CHECK(u64_at(b, 16) == document);
  CHECK(u64_at(b, 24) == 7);
  CHECK(u32_at(b, 32) == 2);
  CHECK(u32_at(b, 36) == 0);
  CHECK(u64_at(b, 40) == 4 && u64_at(b, 48) == 5 && span_is(b, 56, "H"));
  CHECK(u64_at(b, 64) == 10 && u64_at(b, 72) == 10 && span_is(b, 80, "!"));
  CHECK(u32_at(b, 56) == 88 && u32_at(b, 80) == 89);
  memcpy(&edit, b, sizeof edit);
  memcpy(&entry, b + sizeof edit + sizeof entry, sizeof entry);
  CHECK(edit.base_revision == 7 && edit.count == 2);
  CHECK(entry.start == 10 && entry.end == 10 && entry.text.offset == 89 &&
        entry.text.length == 1);
  free(b);
}

static void check_edit_result(void) {
  uint32_t length = 0;
  unsigned char *b = load("edit-result.hex", PLEAT_MAGIC_EDIT_RESULT, &length);
  pleat_edit_result result;
  if (b == NULL) {
    return;
  }
  CHECK(length == 32);
  check_header(b, PLEAT_MAGIC_EDIT_RESULT, 32);
  CHECK(u64_at(b, 16) == document);
  CHECK(u64_at(b, 24) == 8);
  memcpy(&result, b, sizeof result);
  CHECK(result.document == document && result.revision == 8);
  free(b);
}

static void check_highlight(void) {
  uint32_t length = 0;
  unsigned char *b = load("highlight.hex", PLEAT_MAGIC_HIGHLIGHT, &length);
  pleat_highlight_span span;
  if (b == NULL) {
    return;
  }
  CHECK(length == 88);
  check_header(b, PLEAT_MAGIC_HIGHLIGHT, 88);
  CHECK(u64_at(b, 16) == document);
  CHECK(u64_at(b, 24) == 7);
  CHECK(u32_at(b, 32) == 2);
  CHECK(u64_at(b, 40) == 0 && u64_at(b, 48) == 3 && u32_at(b, 56) == 0);
  CHECK(u64_at(b, 64) == 4 && u64_at(b, 72) == 10 && u32_at(b, 80) == 1);
  memcpy(&span, b + sizeof(pleat_highlight) + sizeof span, sizeof span);
  CHECK(span.start == 4 && span.end == 10 && span.style == 1);
  free(b);
}

static void check_render_tree(void) {
  uint32_t length = 0;
  unsigned char *b = load("render-tree.hex", PLEAT_MAGIC_RENDER_TREE, &length);
  pleat_render_tree tree;
  pleat_render_node node;
  /* kind, parent, style, value for the six nodes. */
  static const uint32_t expected[6][4] = {
      {PLEAT_NODE_COLUMN, PLEAT_NODE_NO_PARENT, 0, 0},
      {PLEAT_NODE_TEXT, 0, 1, 0},
      {PLEAT_NODE_TABLE, 0, 0, 1},
      {PLEAT_NODE_TABLE_ROW, 2, 0, 0},
      {PLEAT_NODE_TABLE_CELL, 3, 0, 0},
      {PLEAT_NODE_TEXT, 4, 1, 0},
  };
  if (b == NULL) {
    return;
  }
  CHECK(length == 201);
  check_header(b, PLEAT_MAGIC_RENDER_TREE, 201);
  CHECK(u64_at(b, 16) == 0x0000000100000005u);
  CHECK(u64_at(b, 24) == document);
  CHECK(u64_at(b, 32) == 7);
  CHECK(u32_at(b, 40) == 6);
  CHECK(u32_at(b, 44) == 0);
  for (uint32_t i = 0; i < 6; i++) {
    uint32_t at = 48 + i * 24;
    CHECK(u16_at(b, at) == expected[i][0]);
    CHECK(u16_at(b, at + 2) == 0);
    CHECK(u32_at(b, at + 4) == expected[i][1]);
    CHECK(u32_at(b, at + 8) == expected[i][2]);
    CHECK(u32_at(b, at + 12) == expected[i][3]);
  }
  CHECK(span_is(b, 48 + 1 * 24 + 16, "Hello"));
  CHECK(span_is(b, 48 + 5 * 24 + 16, "cell"));
  CHECK(u32_at(b, 48 + 0 * 24 + 16) == 0 && u32_at(b, 48 + 0 * 24 + 20) == 0);
  memcpy(&tree, b, sizeof tree);
  CHECK(tree.document == document && tree.revision == 7 && tree.count == 6);
  memcpy(&node, b + sizeof(pleat_render_tree) + 2 * sizeof node, sizeof node);
  CHECK(node.kind == PLEAT_NODE_TABLE && node.parent == 0 && node.value == 1);
  free(b);
}

static void check_render_buttons(void) {
  uint32_t length = 0;
  unsigned char *b =
      load("render-buttons.hex", PLEAT_MAGIC_RENDER_TREE, &length);
  /* kind, parent, value for the six nodes. */
  static const uint32_t expected[6][3] = {
      {PLEAT_NODE_COLUMN, PLEAT_NODE_NO_PARENT, 0},
      {PLEAT_NODE_BUTTON, 0, 1},
      {PLEAT_NODE_TEXT, 1, 0},
      {PLEAT_NODE_BUTTON, 0, 65535},
      {PLEAT_NODE_ROW, 3, 0},
      {PLEAT_NODE_TEXT, 4, 0},
  };
  if (b == NULL) {
    return;
  }
  CHECK(length == 194);
  check_header(b, PLEAT_MAGIC_RENDER_TREE, 194);
  CHECK(u32_at(b, 40) == 6);
  for (uint32_t i = 0; i < 6; i++) {
    uint32_t at = 48 + i * 24;
    CHECK(u16_at(b, at) == expected[i][0]);
    CHECK(u32_at(b, at + 4) == expected[i][1]);
    CHECK(u32_at(b, at + 12) == expected[i][2]);
  }
  CHECK(span_is(b, 48 + 2 * 24 + 16, "a"));
  CHECK(span_is(b, 48 + 5 * 24 + 16, "b"));
  free(b);
}

static void check_render_input(void) {
  uint32_t length = 0;
  unsigned char *b =
      load("render-input.hex", PLEAT_MAGIC_RENDER_TREE, &length);
  if (b == NULL) {
    return;
  }
  CHECK(length == 127);
  check_header(b, PLEAT_MAGIC_RENDER_TREE, 127);
  CHECK(u32_at(b, 40) == 3);
  for (uint32_t i = 1; i < 3; i++) {
    uint32_t at = 48 + i * 24;
    CHECK(u16_at(b, at) == PLEAT_NODE_INPUT);
    CHECK(u32_at(b, at + 4) == 0);
    CHECK(u32_at(b, at + 12) == (i == 1 ? 1u : 65535u));
  }
  CHECK(span_is(b, 48 + 24 + 16, "n\xC3\xA9" "edle"));
  CHECK(span_is(b, 48 + 2 * 24 + 16, ""));
  free(b);
}

static void check_render_text(void) {
  uint32_t length = 0;
  unsigned char *b = load("render-text.hex", PLEAT_MAGIC_RENDER_TREE, &length);
  /* kind, flags, parent, value for the four nodes. */
  static const uint32_t expected[4][4] = {
      {PLEAT_NODE_BORDER, PLEAT_BORDER_LEFT, PLEAT_NODE_NO_PARENT, 3},
      {PLEAT_NODE_PARAGRAPH, 0, 0, 0},
      {PLEAT_NODE_TEXT, PLEAT_TEXT_HEADING(2), 1, 0},
      {PLEAT_NODE_TEXT,
       PLEAT_TEXT_BOLD | PLEAT_TEXT_ITALIC | PLEAT_TEXT_STRUCK |
           PLEAT_TEXT_UNDERLINED | PLEAT_TEXT_MONOSPACED,
       1, 0},
  };
  if (b == NULL) {
    return;
  }
  CHECK(length == 147);
  check_header(b, PLEAT_MAGIC_RENDER_TREE, 147);
  CHECK(u32_at(b, 40) == 4);
  for (uint32_t i = 0; i < 4; i++) {
    uint32_t at = 48 + i * 24;
    CHECK(u16_at(b, at) == expected[i][0]);
    CHECK(u16_at(b, at + 2) == expected[i][1]);
    CHECK(u32_at(b, at + 4) == expected[i][2]);
    CHECK(u32_at(b, at + 12) == expected[i][3]);
  }
  CHECK(span_is(b, 48 + 2 * 24 + 16, "a "));
  CHECK(span_is(b, 48 + 3 * 24 + 16, "b"));
  free(b);
}

static void check_command(void) {
  uint32_t length = 0;
  unsigned char *b = load("command.hex", PLEAT_MAGIC_COMMAND, &length);
  pleat_command command;
  if (b == NULL) {
    return;
  }
  CHECK(length == 97);
  check_header(b, PLEAT_MAGIC_COMMAND, 97);
  CHECK(u64_at(b, 16) == document);
  CHECK(u64_at(b, 24) == 7);
  CHECK(u64_at(b, 32) == 4);
  CHECK(u64_at(b, 40) == 10);
  CHECK(span_is(b, 48, "example.upper.run"));
  CHECK(span_is(b, 56, "{\"mode\":\"upper\"}"));
  memcpy(&command, b, sizeof command);
  CHECK(command.anchor == 4 && command.head == 10 &&
        command.command.offset == 64 && command.arguments.offset == 81);
  free(b);
}

static void check_highlight_request(void) {
  uint32_t length = 0;
  unsigned char *b = load("highlight-request.hex",
                          PLEAT_MAGIC_HIGHLIGHT_REQUEST, &length);
  pleat_highlight_request request;
  if (b == NULL) {
    return;
  }
  CHECK(length == 82);
  check_header(b, PLEAT_MAGIC_HIGHLIGHT_REQUEST, 82);
  CHECK(u64_at(b, 16) == document);
  CHECK(u64_at(b, 24) == 7);
  CHECK(u64_at(b, 32) == 0);
  CHECK(u64_at(b, 40) == 15);
  CHECK(span_is(b, 48, "example.syntax"));
  CHECK(span_is(b, 56, "rust"));
  memcpy(&request, b, sizeof request);
  CHECK(request.end == 15 && request.highlighter.offset == 64 &&
        request.language.offset == 78 && request.language.length == 4);
  free(b);
}

static void check_transform(void) {
  uint32_t length = 0;
  unsigned char *b = load("transform.hex", PLEAT_MAGIC_TRANSFORM, &length);
  pleat_transform transform;
  if (b == NULL) {
    return;
  }
  CHECK(length == 88);
  check_header(b, PLEAT_MAGIC_TRANSFORM, 88);
  CHECK(u64_at(b, 16) == document);
  CHECK(u64_at(b, 24) == 7);
  CHECK(u64_at(b, 32) == 4);
  CHECK(u64_at(b, 40) == 10);
  CHECK(span_is(b, 48, "example.case.upper"));
  CHECK(span_is(b, 56, "h\xc3\xa9llo"));
  memcpy(&transform, b, sizeof transform);
  CHECK(transform.transform.length == 18 && transform.text.offset == 82 &&
        transform.text.length == 6);
  free(b);
}

static void check_manifest(void) {
  uint32_t length = 0;
  size_t json_length = 0;
  unsigned char *json;
  unsigned char *b = load("manifest-blob.hex", PLEAT_MAGIC_MANIFEST, &length);
  if (b == NULL) {
    return;
  }
  json = read_file("manifest.json", &json_length);
  if (json != NULL) {
    check_header(b, PLEAT_MAGIC_MANIFEST, 24 + (uint32_t)json_length);
    CHECK(u32_at(b, 16) == 24);
    CHECK(u32_at(b, 20) == json_length);
    CHECK(length == 24 + json_length &&
          memcmp(b + 24, json, json_length) == 0);
    CHECK(valid_utf8(json, (uint32_t)json_length) && json[0] == '{');
    free(json);
  }
  free(b);
}

/* Checks a JSON golden: valid by 11.1, LF only, keys as its schema says. */
static void check_json(const char *name, const char *const *required,
                       const char *const *allowed) {
  size_t length = 0;
  unsigned char *json;
  json_parser parser;
  current = name;
  json = read_file(name, &length);
  if (json == NULL) {
    return;
  }
  CHECK(valid_utf8(json, (uint32_t)length));
  CHECK(memchr(json, '\r', length) == NULL);
  CHECK(json_parse(&parser, json, length));
  CHECK(json_keys_valid(&parser, required, allowed));
  free(json);
}

static const char *const register_required[] = {"point", "id", "title", NULL};
static const char *const register_allowed[] = {"point", "id", "title",
                                               "shortcut", NULL};

/* The JSON parser must reject what 11.1 rejects. */
static void check_json_rules(void) {
  static const char *const rejected[] = {
      "{",
      "{\"a\":1,\"a\":2}",
      "{\"a\":1.5}",
      "{\"a\":9007199254740992}",
      "{\"a\":[1,]}",
      "[1]",
      "{\"a\":tru}",
      "{\"title\":1,\"tit\\u006ce\":2}",
      NULL,
  };
  char deep[200];
  json_parser parser;
  current = "JSON rules";
  for (size_t k = 0; rejected[k] != NULL; k++) {
    CHECK(!json_parse(&parser, (const unsigned char *)rejected[k],
                      strlen(rejected[k])));
  }
  /* A backslash before a NUL byte is no escape, in a key or in a value. */
  {
    static const char nul_key[] = "{\"a\\\0\":1}";
    static const char nul_value[] = "{\"a\":\"b\\\0\"}";
    CHECK(!json_parse(&parser, (const unsigned char *)nul_key,
                      sizeof nul_key - 1));
    CHECK(!json_parse(&parser, (const unsigned char *)nul_value,
                      sizeof nul_value - 1));
  }
  /* Depth 64 (the top object and 63 arrays) passes; depth 65 fails. */
  for (int depth = 64; depth <= 65; depth++) {
    size_t n = 0;
    n += (size_t)snprintf(deep + n, sizeof deep - n, "{\"a\":");
    for (int k = 1; k < depth; k++) {
      deep[n++] = '[';
    }
    for (int k = 1; k < depth; k++) {
      deep[n++] = ']';
    }
    deep[n++] = '}';
    CHECK(json_parse(&parser, (const unsigned char *)deep, n) ==
          (depth == 64));
  }
  CHECK(json_parse(&parser, (const unsigned char *)"{\"a\":-9007199254740991}",
                   strlen("{\"a\":-9007199254740991}")));
  /* Unknown and missing keys fail the schema check. */
  {
    static const char unknown[] =
        "{\"point\":\"command\",\"id\":\"a.b\",\"title\":\"T\",\"typo\":1}";
    static const char escaped[] =
        "{\"point\":\"command\",\"id\":\"a.b\",\"tit\\u006ce\":\"T\"}";
    static const char missing[] = "{\"point\":\"command\",\"id\":\"a.b\"}";
    CHECK(json_parse(&parser, (const unsigned char *)unknown, strlen(unknown)));
    CHECK(!json_keys_valid(&parser, register_required, register_allowed));
    CHECK(json_parse(&parser, (const unsigned char *)escaped, strlen(escaped)));
    CHECK(json_keys_valid(&parser, register_required, register_allowed));
    CHECK(json_parse(&parser, (const unsigned char *)missing, strlen(missing)));
    CHECK(!json_keys_valid(&parser, register_required, register_allowed));
  }
}

static void check_malformed(const char *name, uint32_t magic,
                            pleat_status expected) {
  uint32_t length = 0;
  unsigned char *b;
  current = name;
  b = read_hex(name, &length);
  if (b == NULL) {
    return;
  }
  {
    pleat_status status = validate(b, length, magic);
    if (status != expected) {
      fprintf(stderr, "FAIL %s: expected %d, got %d\n", name, (int)expected,
              (int)status);
      failures++;
    }
  }
  free(b);
}

/* The validator itself must reject a mutated byte and a mutated field. */
static void check_mutations(void) {
  uint32_t length = 0;
  unsigned char *b;
  current = "text-chunk.hex (mutated)";
  b = read_hex("text-chunk.hex", &length);
  if (b == NULL) {
    return;
  }
  b[64 + 1] = 0xC3; /* breaks the two-byte sequence of the e-acute */
  b[64 + 2] = 0x28;
  CHECK(validate(b, length, PLEAT_MAGIC_TEXT_CHUNK) == PLEAT_ERR_INVALID_UTF8);
  b[64 + 1] = 0xC3;
  b[64 + 2] = 0xA9;
  b[40] = 3; /* end before start */
  CHECK(validate(b, length, PLEAT_MAGIC_TEXT_CHUNK) ==
        PLEAT_ERR_INVALID_ARGUMENT);
  b[40] = 10;
  b[6] = 1; /* flags */
  CHECK(validate(b, length, PLEAT_MAGIC_TEXT_CHUNK) ==
        PLEAT_ERR_INVALID_ARGUMENT);
  b[6] = 0;
  CHECK(validate(b, length - 1, PLEAT_MAGIC_TEXT_CHUNK) ==
        PLEAT_ERR_BAD_SIZE);
  CHECK(validate(b, length, PLEAT_MAGIC_TEXT_CHUNK) == PLEAT_OK);
  free(b);
}

int main(int argc, char **argv) {
  if (argc != 2) {
    fprintf(stderr, "usage: check_golden <golden-directory>\n");
    return 2;
  }
  directory = argv[1];

  check_range();
  check_text_chunk();
  check_batch();
  check_edit();
  check_edit_result();
  check_highlight();
  check_render_tree();
  check_render_text();
  check_render_buttons();
  check_render_input();
  check_command();
  check_highlight_request();
  check_transform();
  check_manifest();
  {
    static const char *const manifest_required[] = {
        "id", "name", "version", "api", "abi", "kind", "capabilities",
        "activation", NULL};
    static const char *const manifest_allowed[] = {
        "id", "name", "version", "api", "abi", "kind", "capabilities",
        "activation", "dependencies", "contributes", NULL};
    static const char *const outline_keys[] = {
        "surface", "document", "revision", "renderer", "language", "start",
        "state", "bytes", "lines", "ends", NULL};
    static const char *const parts_keys[] = {"parts", NULL};
    static const char *const render_part_keys[] = {
        "surface", "reason", "width", "height", "document", "revision",
        "renderer", "mode", "language", "part", NULL};
    check_json("manifest.json", manifest_required, manifest_allowed);
    check_json("register-command.json", register_required, register_allowed);
    check_json("outline-input.json", outline_keys, outline_keys);
    check_json("outline.json", parts_keys, parts_keys);
    check_json("render-part.json", render_part_keys, render_part_keys);
  }
  check_json_rules();

  check_malformed("bad-magic.hex", PLEAT_MAGIC_RANGE, PLEAT_ERR_BAD_MAGIC);
  check_malformed("bad-version.hex", PLEAT_MAGIC_RANGE, PLEAT_ERR_BAD_VERSION);
  check_malformed("bad-size.hex", PLEAT_MAGIC_RANGE, PLEAT_ERR_BAD_SIZE);
  check_malformed("bad-span.hex", PLEAT_MAGIC_TEXT_CHUNK, PLEAT_ERR_BAD_LENGTH);
  check_malformed("bad-utf8.hex", PLEAT_MAGIC_TEXT_CHUNK,
                  PLEAT_ERR_INVALID_UTF8);
  check_malformed("bad-edit-order.hex", PLEAT_MAGIC_EDIT,
                  PLEAT_ERR_INVALID_ARGUMENT);
  check_malformed("bad-render-parent.hex", PLEAT_MAGIC_RENDER_TREE,
                  PLEAT_ERR_INVALID_ARGUMENT);
  check_malformed("bad-empty-span.hex", PLEAT_MAGIC_COMMAND,
                  PLEAT_ERR_BAD_LENGTH);
  check_malformed("bad-render-flag.hex", PLEAT_MAGIC_RENDER_TREE,
                  PLEAT_ERR_INVALID_ARGUMENT);
  check_malformed("bad-empty-paragraph.hex", PLEAT_MAGIC_RENDER_TREE,
                  PLEAT_ERR_INVALID_ARGUMENT);
  check_malformed("bad-nested-button.hex", PLEAT_MAGIC_RENDER_TREE,
                  PLEAT_ERR_INVALID_ARGUMENT);
  check_malformed("bad-input-text.hex", PLEAT_MAGIC_RENDER_TREE,
                  PLEAT_ERR_INVALID_ARGUMENT);
  check_malformed("bad-root-row.hex", PLEAT_MAGIC_RENDER_TREE,
                  PLEAT_ERR_INVALID_ARGUMENT);
  check_malformed("bad-batch-count.hex", PLEAT_MAGIC_BATCH,
                  PLEAT_ERR_LIMIT_EXCEEDED);
  check_mutations();

  if (failures != 0) {
    fprintf(stderr, "%d check(s) failed\n", failures);
    return 1;
  }
  fprintf(stderr, "all golden payload checks passed\n");
  return 0;
}
