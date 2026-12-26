/*
 * Checks what the entry function of include/pleat_plugin.h does with the table
 * of the host (docs/abi/v1.md, section 9): it refuses one that is not of
 * version 1 or is too small, and takes a larger one of a later API version.
 * The plugin is the sample in C11. Run by scripts/check-abi.sh.
 *
 * SPDX-License-Identifier: Apache-2.0
 */
#include <stdio.h>

#include "../../examples/c-plugin/uppercase.c"

static int failures = 0;

/* The functions of a host. Nothing calls them here. */
static pleat_status read_bytes(pleat_handle call, uint32_t offset,
                               uint8_t *bytes, uint32_t capacity,
                               uint32_t *out_length) {
  (void)call, (void)offset, (void)bytes, (void)capacity, (void)out_length;
  return PLEAT_ERR_INTERNAL;
}
static pleat_status write_bytes(pleat_handle call, const uint8_t *data,
                                uint32_t length) {
  (void)call, (void)data, (void)length;
  return PLEAT_ERR_INTERNAL;
}
static pleat_status get_error(pleat_handle call, uint8_t *bytes,
                              uint32_t capacity, uint32_t *out_length) {
  (void)call, (void)bytes, (void)capacity, (void)out_length;
  return PLEAT_ERR_INTERNAL;
}
static pleat_status is_cancelled(pleat_handle call) {
  (void)call;
  return PLEAT_ERR_INTERNAL;
}
static pleat_status write_log(pleat_handle call, uint32_t level,
                              const uint8_t *message, uint32_t length) {
  (void)call, (void)level, (void)message, (void)length;
  return PLEAT_ERR_INTERNAL;
}
static pleat_status request(pleat_handle call, uint32_t kind,
                            const uint8_t *input, uint32_t input_length,
                            uint32_t *out_result_length) {
  (void)call, (void)kind, (void)input, (void)input_length;
  (void)out_result_length;
  return PLEAT_ERR_INTERNAL;
}

static void expect(const char *name, const pleat_host_v1 *table,
                   pleat_status expected) {
  const pleat_plugin_v1 *plugin_table = NULL;
  pleat_host = NULL;
  pleat_status status = pleat_plugin_v1_entry(table, &plugin_table);
  int accepted = pleat_host == table && plugin_table != NULL;
  int refused = pleat_host == NULL && plugin_table == NULL;
  if (status != expected || !(expected == PLEAT_OK ? accepted : refused)) {
    printf("FAIL %s: status %d, expected %d\n", name, (int)status,
           (int)expected);
    failures++;
  }
}

int main(void) {
  static const pleat_host_v1 good = {
      {PLEAT_MAGIC_HOST_TABLE, PLEAT_ABI_VERSION, 0, sizeof(pleat_host_v1), 0},
      read_bytes,
      write_bytes,
      write_bytes,
      get_error,
      is_cancelled,
      write_log,
      request,
      read_bytes};
  pleat_host_v1 table = good;
  expect("the table of version 1", &table, PLEAT_OK);
  table.header.size += 8;
  expect("a larger table", &table, PLEAT_OK);
  table = good;
  table.header.size -= 1;
  expect("a table that is too small", &table, PLEAT_ERR_BAD_SIZE);
  table = good;
  table.header.magic = PLEAT_MAGIC_PLUGIN_TABLE;
  expect("another record", &table, PLEAT_ERR_BAD_MAGIC);
  table = good;
  table.header.version = 2;
  expect("another ABI version", &table, PLEAT_ERR_BAD_VERSION);
  table = good;
  table.header.flags = 1;
  expect("a flag", &table, PLEAT_ERR_INVALID_ARGUMENT);
  table = good;
  table.header.reserved = 1;
  expect("a reserved field", &table, PLEAT_ERR_INVALID_ARGUMENT);
  table = good;
  table.result_read = NULL;
  expect("a missing function", &table, PLEAT_ERR_INVALID_ARGUMENT);
  expect("no table", NULL, PLEAT_ERR_INVALID_ARGUMENT);
  if (pleat_plugin_v1_entry(&good, NULL) != PLEAT_ERR_INVALID_ARGUMENT) {
    printf("FAIL no place for the plugin's table\n");
    failures++;
  }
  if (failures == 0) {
    printf("the entry function checks the table of the host\n");
  }
  return failures == 0 ? 0 : 1;
}
