;; Sample plugin (plan increments 4c and 9b): its command
;; `example.upper.run` turns the ASCII letters a-z of the selection into A-Z.
;; It speaks the plugin ABI v1 (docs/abi/v1.md).
(module
  (import "pleat_v1" "input_read"
    (func $input_read (param i64 i32 i32 i32 i32) (result i32)))
  (import "pleat_v1" "error_set"
    (func $error_set (param i64 i32 i32) (result i32)))
  (import "pleat_v1" "error_get"
    (func $error_get (param i64 i32 i32 i32) (result i32)))
  (import "pleat_v1" "request"
    (func $request (param i64 i32 i32 i32 i32) (result i32)))
  (import "pleat_v1" "result_read"
    (func $result_read (param i64 i32 i32 i32 i32) (result i32)))

  ;; 0: a length that the host writes. 16: a range record. 64: the command
  ;; record. 256: the input of `register`. 1024: a text chunk that becomes an
  ;; edit, or an error message. 16 pages hold a chunk of 1,000,000 bytes.
  (memory (export "memory") 16)
  ;; The range record: magic, version and flags, size, reserved.
  (data (i32.const 16) "PRNG\01\00\00\00\30\00\00\00\00\00\00\00")
  (data (i32.const 256)
    "{\"point\":\"command\",\"id\":\"example.upper.run\",\"title\":\"Upper case selection\",\"shortcut\":\"ctrl+shift+u\"}")

  ;; Runs a request. On an error, passes the host's message on.
  (func $ask (param $call i64) (param $kind i32) (param $at i32) (param $length i32)
    (result i32)
    (local $status i32)
    (local.set $status
      (call $request (local.get $call) (local.get $kind) (local.get $at)
        (local.get $length) (i32.const 0)))
    (if (local.get $status)
      (then
        (drop (call $error_get (local.get $call) (i32.const 1024) (i32.const 4096)
          (i32.const 0)))
        (drop (call $error_set (local.get $call) (i32.const 1024)
          (i32.load (i32.const 0))))))
    (local.get $status))

  (func (export "pleat_activate") (param $call i64) (result i32)
    (call $ask (local.get $call) (i32.const 0x0201) (i32.const 256) (i32.const 101)))

  (func (export "pleat_deactivate") (param $call i64) (result i32)
    (i32.const 0))

  ;; Uppercases the selection, one text chunk after the other.
  (func (export "pleat_invoke") (param $call i64) (param $kind i32) (param $length i32)
    (result i32)
    (local $status i32)
    (local $position i64)
    (local $end i64)
    ;; The fixed part of the command record.
    (local.set $status
      (call $input_read (local.get $call) (i32.const 0) (i32.const 64) (i32.const 64)
        (i32.const 0)))
    (if (local.get $status) (then (return (local.get $status))))
    ;; The selection's anchor and head, in either order.
    (local.set $position (i64.load (i32.const 96)))
    (local.set $end (i64.load (i32.const 104)))
    (if (i64.gt_u (local.get $position) (local.get $end))
      (then
        (local.set $position (i64.load (i32.const 104)))
        (local.set $end (i64.load (i32.const 96)))))
    ;; The range's document. Its revision stays 0: the current one.
    (i64.store (i32.const 32) (i64.load (i32.const 80)))
    (i64.store (i32.const 56) (local.get $end))
    (block $done
      (loop $next
        (br_if $done (i64.ge_u (local.get $position) (local.get $end)))
        (i64.store (i32.const 48) (local.get $position))
        (local.set $status
          (call $ask (local.get $call) (i32.const 0x0101) (i32.const 16) (i32.const 48)))
        (if (local.get $status) (then (return (local.get $status))))
        (local.set $status
          (call $result_read (local.get $call) (i32.const 0) (i32.const 1024)
            (i32.const 1000000) (i32.const 0)))
        (if (local.get $status) (then (return (local.get $status))))
        (local.set $position (i64.load (i32.const 1064)))
        (call $uppercase
          (i32.add (i32.const 1024) (i32.load (i32.const 1080)))
          (i32.load (i32.const 1084)))
        ;; The chunk becomes an edit of one entry: the size, the document, the
        ;; revision and the span of the text are at the same offsets in both.
        (i32.store (i32.const 1024) (i32.const 0x54444550)) ;; PEDT
        (i64.store (i32.const 1072) (i64.load (i32.const 1064))) ;; end
        (i64.store (i32.const 1064) (i64.load (i32.const 1056))) ;; start
        (i64.store (i32.const 1056) (i64.const 1)) ;; count, reserved
        (local.set $status
          (call $ask (local.get $call) (i32.const 0x0102) (i32.const 1024)
            (i32.load (i32.const 1032))))
        (if (local.get $status) (then (return (local.get $status))))
        (br $next)))
    (i32.const 0))

  ;; Uppercases the bytes at [$at, $at + $length) in place.
  (func $uppercase (param $at i32) (param $length i32)
    (local $end i32)
    (local $byte i32)
    (local.set $end (i32.add (local.get $at) (local.get $length)))
    (block $done
      (loop $next
        (br_if $done (i32.ge_u (local.get $at) (local.get $end)))
        (local.set $byte (i32.load8_u (local.get $at)))
        (if (i32.and
              (i32.ge_u (local.get $byte) (i32.const 97))
              (i32.le_u (local.get $byte) (i32.const 122)))
          (then
            (i32.store8 (local.get $at) (i32.sub (local.get $byte) (i32.const 32)))))
        (local.set $at (i32.add (local.get $at) (i32.const 1)))
        (br $next)))))
