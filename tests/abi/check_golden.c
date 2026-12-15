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

/* Checks the span at `at` against [data_start, size) and its UTF-8. */
static pleat_status check_span(const unsigned char *b, uint32_t at,
                               uint32_t data_start, uint32_t size) {
  uint64_t offset = u32_at(b, at);
  uint64_t length = u32_at(b, at + 4);
  if (length == 0) {
    return offset == 0 ? PLEAT_OK : PLEAT_ERR_BAD_LENGTH;
  }
  if (offset < data_start || offset + length > size) {
    return PLEAT_ERR_BAD_LENGTH;
  }
  return valid_utf8(b + offset, (uint32_t)length) ? PLEAT_OK
                                                  : PLEAT_ERR_INVALID_UTF8;
}

static pleat_status validate(const unsigned char *b, uint32_t length,
                             uint32_t magic);

/* The kind-specific value of a render node (v1.md 7.8). */
static int node_value_valid(uint16_t kind, uint32_t value) {
  switch (kind) {
  case PLEAT_NODE_BORDER:
    return value <= 16;
  case PLEAT_NODE_TABLE:
    return value >= 1 && value <= 64;
  default:
    return value == 0;
  }
}

/* Fixed size of each record type, or 0 if unknown. */
static uint32_t fixed_size(uint32_t magic) {
  switch (magic) {
  case PLEAT_MAGIC_BATCH:
    return (uint32_t)sizeof(pleat_batch);
  case PLEAT_MAGIC_RANGE:
    return (uint32_t)sizeof(pleat_range);
  case PLEAT_MAGIC_TEXT_CHUNK:
    return (uint32_t)sizeof(pleat_text_chunk);
  case PLEAT_MAGIC_EDIT:
    return (uint32_t)sizeof(pleat_edit);
  case PLEAT_MAGIC_EDIT_RESULT:
    return (uint32_t)sizeof(pleat_edit_result);
  case PLEAT_MAGIC_HIGHLIGHT:
    return (uint32_t)sizeof(pleat_highlight);
  case PLEAT_MAGIC_RENDER_TREE:
    return (uint32_t)sizeof(pleat_render_tree);
  case PLEAT_MAGIC_COMMAND:
    return (uint32_t)sizeof(pleat_command);
  case PLEAT_MAGIC_MANIFEST:
    return (uint32_t)sizeof(pleat_manifest_blob);
  default:
    return 0;
  }
}

static pleat_status validate_batch(const unsigned char *b, uint32_t size) {
  uint32_t item_magic = u32_at(b, 16);
  uint32_t count = u32_at(b, 20);
  uint64_t at = sizeof(pleat_batch);
  uint64_t end;
  if (item_magic == PLEAT_MAGIC_BATCH || fixed_size(item_magic) == 0) {
    return PLEAT_ERR_INVALID_ARGUMENT;
  }
  if (count == 0 || count > PLEAT_MAX_BATCH_COUNT) {
    return PLEAT_ERR_BAD_LENGTH;
  }
  for (uint32_t i = 0; i < count; i++) {
    uint32_t item_size;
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
  if (at != size) {
    return PLEAT_ERR_BAD_SIZE;
  }
  return PLEAT_OK;
}

static pleat_status validate(const unsigned char *b, uint32_t length,
                             uint32_t magic) {
  uint32_t fixed;
  uint32_t size;
  uint32_t count;
  uint64_t data_start;
  pleat_status status;

  /* Steps 1 to 5. */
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
  fixed = fixed_size(magic);
  size = u32_at(b, 8);
  if (fixed == 0) {
    return PLEAT_ERR_BAD_MAGIC;
  }
  if (size < fixed || size != length) {
    return PLEAT_ERR_BAD_SIZE;
  }

  /* Steps 6 to 9, per record type. */
  switch (magic) {
  case PLEAT_MAGIC_BATCH:
    return validate_batch(b, size);
  case PLEAT_MAGIC_RANGE:
    if (size != fixed) {
      return PLEAT_ERR_BAD_SIZE;
    }
    return u64_at(b, 32) <= u64_at(b, 40) ? PLEAT_OK
                                          : PLEAT_ERR_INVALID_ARGUMENT;
  case PLEAT_MAGIC_TEXT_CHUNK:
    status = check_span(b, 48, fixed, size);
    if (status != PLEAT_OK) {
      return status;
    }
    if (u64_at(b, 24) == 0 || u64_at(b, 32) > u64_at(b, 40) ||
        u64_at(b, 40) - u64_at(b, 32) != u32_at(b, 52)) {
      return PLEAT_ERR_INVALID_ARGUMENT;
    }
    return PLEAT_OK;
  case PLEAT_MAGIC_EDIT:
    count = u32_at(b, 32);
    if (count == 0 || count > PLEAT_MAX_BATCH_COUNT) {
      return PLEAT_ERR_BAD_LENGTH;
    }
    data_start = (uint64_t)fixed + (uint64_t)count * sizeof(pleat_edit_entry);
    if (data_start > size) {
      return PLEAT_ERR_BAD_LENGTH;
    }
    for (uint32_t i = 0; i < count; i++) {
      uint32_t entry = fixed + i * (uint32_t)sizeof(pleat_edit_entry);
      status = check_span(b, entry + 16, (uint32_t)data_start, size);
      if (status != PLEAT_OK) {
        return status;
      }
    }
    if (u64_at(b, 24) == 0 || u32_at(b, 36) != 0) {
      return PLEAT_ERR_INVALID_ARGUMENT;
    }
    for (uint32_t i = 0; i < count; i++) {
      uint32_t entry = fixed + i * (uint32_t)sizeof(pleat_edit_entry);
      if (u64_at(b, entry) > u64_at(b, entry + 8)) {
        return PLEAT_ERR_INVALID_ARGUMENT;
      }
      if (i > 0 && u64_at(b, entry - (uint32_t)sizeof(pleat_edit_entry) +
                                 8) > u64_at(b, entry)) {
        return PLEAT_ERR_INVALID_ARGUMENT;
      }
    }
    return PLEAT_OK;
  case PLEAT_MAGIC_EDIT_RESULT:
    if (size != fixed) {
      return PLEAT_ERR_BAD_SIZE;
    }
    return u64_at(b, 24) != 0 ? PLEAT_OK : PLEAT_ERR_INVALID_ARGUMENT;
  case PLEAT_MAGIC_HIGHLIGHT:
    count = u32_at(b, 32);
    if ((uint64_t)fixed + (uint64_t)count * sizeof(pleat_highlight_span) !=
        size) {
      return PLEAT_ERR_BAD_LENGTH;
    }
    if (u64_at(b, 24) == 0 || u32_at(b, 36) != 0) {
      return PLEAT_ERR_INVALID_ARGUMENT;
    }
    for (uint32_t i = 0; i < count; i++) {
      uint32_t span = fixed + i * (uint32_t)sizeof(pleat_highlight_span);
      if (u32_at(b, span + 20) != 0 || u64_at(b, span) >= u64_at(b, span + 8)) {
        return PLEAT_ERR_INVALID_ARGUMENT;
      }
      if (i > 0 && u64_at(b, span - (uint32_t)sizeof(pleat_highlight_span) +
                                 8) > u64_at(b, span)) {
        return PLEAT_ERR_INVALID_ARGUMENT;
      }
    }
    return PLEAT_OK;
  case PLEAT_MAGIC_RENDER_TREE:
    count = u32_at(b, 40);
    if (count == 0 || count > PLEAT_MAX_RENDER_NODES) {
      return PLEAT_ERR_BAD_LENGTH;
    }
    data_start =
        (uint64_t)fixed + (uint64_t)count * sizeof(pleat_render_node);
    if (data_start > size) {
      return PLEAT_ERR_BAD_LENGTH;
    }
    for (uint32_t i = 0; i < count; i++) {
      uint32_t node = fixed + i * (uint32_t)sizeof(pleat_render_node);
      status = check_span(b, node + 16, (uint32_t)data_start, size);
      if (status != PLEAT_OK) {
        return status;
      }
    }
    if (u32_at(b, 44) != 0 || (u64_at(b, 24) == 0) != (u64_at(b, 32) == 0)) {
      return PLEAT_ERR_INVALID_ARGUMENT;
    }
    for (uint32_t i = 0; i < count; i++) {
      uint32_t node = fixed + i * (uint32_t)sizeof(pleat_render_node);
      uint16_t kind = u16_at(b, node);
      uint32_t parent = u32_at(b, node + 4);
      uint16_t parent_kind = 0;
      if (u16_at(b, node + 2) != 0 || kind < PLEAT_NODE_COLUMN ||
          kind > PLEAT_NODE_IMAGE) {
        return PLEAT_ERR_INVALID_ARGUMENT;
      }
      if ((i == 0) != (parent == PLEAT_NODE_NO_PARENT)) {
        return PLEAT_ERR_INVALID_ARGUMENT;
      }
      if (!node_value_valid(kind, u32_at(b, node + 12))) {
        return PLEAT_ERR_INVALID_ARGUMENT;
      }
      if (i > 0) {
        if (parent >= i) {
          return PLEAT_ERR_INVALID_ARGUMENT;
        }
        parent_kind =
            u16_at(b, fixed + parent * (uint32_t)sizeof(pleat_render_node));
        if (parent_kind == PLEAT_NODE_TEXT || parent_kind == PLEAT_NODE_IMAGE) {
          return PLEAT_ERR_INVALID_ARGUMENT;
        }
        if ((parent_kind == PLEAT_NODE_TABLE) !=
                (kind == PLEAT_NODE_TABLE_ROW) ||
            (parent_kind == PLEAT_NODE_TABLE_ROW) !=
                (kind == PLEAT_NODE_TABLE_CELL)) {
          return PLEAT_ERR_INVALID_ARGUMENT;
        }
      }
    }
    /* A table row has at most as many cells as its table has columns. */
    for (uint32_t i = 0; i < count; i++) {
      uint32_t row = fixed + i * (uint32_t)sizeof(pleat_render_node);
      uint32_t cells = 0;
      if (u16_at(b, row) != PLEAT_NODE_TABLE_ROW) {
        continue;
      }
      for (uint32_t k = i + 1; k < count; k++) {
        if (u32_at(b, fixed + k * (uint32_t)sizeof(pleat_render_node) + 4) ==
            i) {
          cells++;
        }
      }
      if (cells > u32_at(b, fixed +
                                u32_at(b, row + 4) *
                                    (uint32_t)sizeof(pleat_render_node) +
                                12)) {
        return PLEAT_ERR_INVALID_ARGUMENT;
      }
    }
    return PLEAT_OK;
  case PLEAT_MAGIC_COMMAND:
    status = check_span(b, 48, fixed, size);
    if (status == PLEAT_OK) {
      status = check_span(b, 56, fixed, size);
    }
    return status;
  case PLEAT_MAGIC_MANIFEST:
    if (size > PLEAT_MAX_MANIFEST_LENGTH) {
      return PLEAT_ERR_LIMIT_EXCEEDED;
    }
    return check_span(b, 16, fixed, size);
  default:
    return PLEAT_ERR_BAD_MAGIC;
  }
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
  uint32_t size = 56 + (uint32_t)strlen(text);
  check_header(b, PLEAT_MAGIC_TEXT_CHUNK, size);
  CHECK(u64_at(b, 16) == document);
  CHECK(u64_at(b, 24) == 7);
  CHECK(u64_at(b, 32) == start);
  CHECK(u64_at(b, 40) == end);
  CHECK(u32_at(b, 48) == 56);
  CHECK(span_is(b, 48, text));
  memcpy(&chunk, b, sizeof chunk);
  CHECK(chunk.start == start && chunk.end == end && chunk.text.offset == 56 &&
        chunk.text.length == strlen(text));
}

static void check_text_chunk(void) {
  uint32_t length = 0;
  unsigned char *b = load("text-chunk.hex", PLEAT_MAGIC_TEXT_CHUNK, &length);
  if (b == NULL) {
    return;
  }
  CHECK(length == 62);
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
  CHECK(length == 152);
  check_header(b, PLEAT_MAGIC_BATCH, 152);
  CHECK(u32_at(b, 16) == PLEAT_MAGIC_TEXT_CHUNK);
  CHECK(u32_at(b, 20) == 2);
  check_chunk_at(b + 24, 4, 10, "h\xc3\xa9llo");
  /* The first item is 62 bytes, so the second starts at 24 + 64. */
  CHECK(b[86] == 0 && b[87] == 0);
  check_chunk_at(b + 88, 0, 3, "say");
  for (uint32_t i = 147; i < 152; i++) {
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

static void check_json(const char *name) {
  size_t length = 0;
  unsigned char *json;
  current = name;
  json = read_file(name, &length);
  if (json == NULL) {
    return;
  }
  CHECK(length > 0 && json[0] == '{');
  CHECK(valid_utf8(json, (uint32_t)length));
  CHECK(memchr(json, '\r', length) == NULL);
  free(json);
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
  b[56 + 1] = 0xC3; /* breaks the two-byte sequence of the e-acute */
  b[56 + 2] = 0x28;
  CHECK(validate(b, length, PLEAT_MAGIC_TEXT_CHUNK) == PLEAT_ERR_INVALID_UTF8);
  b[56 + 1] = 0xC3;
  b[56 + 2] = 0xA9;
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
  check_command();
  check_manifest();
  check_json("manifest.json");
  check_json("register-command.json");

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
  check_mutations();

  if (failures != 0) {
    fprintf(stderr, "%d check(s) failed\n", failures);
    return 1;
  }
  fprintf(stderr, "all golden payload checks passed\n");
  return 0;
}
