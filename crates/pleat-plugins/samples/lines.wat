;; Sample plugin (plan increment 11c2): its panel `example.lines.panel` counts
;; the line breaks of the document in a table, and draws that many borders
;; inside each other, at most 10,000, around the word `inside`.
;; It speaks the plugin ABI v1 (docs/abi/v1.md).
(module
  (import "pleat_v1" "input_read"
    (func $input_read (param i64 i32 i32 i32 i32) (result i32)))
  (import "pleat_v1" "output_write"
    (func $output_write (param i64 i32 i32) (result i32)))
  (import "pleat_v1" "error_set"
    (func $error_set (param i64 i32 i32) (result i32)))
  (import "pleat_v1" "error_get"
    (func $error_get (param i64 i32 i32 i32) (result i32)))
  (import "pleat_v1" "request"
    (func $request (param i64 i32 i32 i32 i32) (result i32)))
  (import "pleat_v1" "result_read"
    (func $result_read (param i64 i32 i32 i32 i32) (result i32)))

  ;; 0: a length that the host writes. 16: a range record. 256: the input of `register`. 512: the input of
  ;; `render`. 1024: a text chunk of 1,000,000 bytes. 1,048,576: the tree:
  ;; 48 bytes, the 7 nodes of the table, the borders, a text node, the texts.
  (memory (export "memory") 21)
  (global $tree i32 (i32.const 1048576))
  ;; The range record: magic, version and flags, size, reserved.
  (data (i32.const 16) "PRNG\01\00\00\00\30\00\00\00\00\00\00\00")
  (data (i32.const 256)
    "{\"point\":\"panel\",\"id\":\"example.lines.panel\",\"title\":\"Lines\",\"styles\":[\"text\",\"line\"],\"document_bound\":true}")
  (data (i32.const 1048576) "PRND\01\00\00\00")
  ;; The words of the texts, then the digits of the count.
  (data (i32.const 768) "Line breaksinside")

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
    (call $ask (local.get $call) (i32.const 0x0201) (i32.const 256) (i32.const 107)))

  (func (export "pleat_deactivate") (param $call i64) (result i32)
    (i32.const 0))

  ;; The handle whose 16 hexadecimal digits are at $at.
  (func $handle (param $at i32) (result i64)
    (local $value i64)
    (local $digit i64)
    (local $end i32)
    (local.set $end (i32.add (local.get $at) (i32.const 16)))
    (loop $next
      (local.set $digit (i64.load8_u (local.get $at)))
      (local.set $value
        (i64.or
          (i64.shl (local.get $value) (i64.const 4))
          (i64.sub (local.get $digit)
            (select (i64.const 87) (i64.const 48)
              (i64.gt_u (local.get $digit) (i64.const 57))))))
      (local.set $at (i32.add (local.get $at) (i32.const 1)))
      (br_if $next (i32.lt_u (local.get $at) (local.get $end))))
    (local.get $value))

  ;; Writes node $index of the tree. A border has the second style, and
  ;; every other node the first one.
  (func $node (param $index i32) (param $kind i32) (param $parent i32) (param $value i32)
    (param $text i32) (param $length i32)
    (local $at i32)
    (local.set $at
      (i32.add (global.get $tree)
        (i32.add (i32.const 48) (i32.mul (local.get $index) (i32.const 24)))))
    (i32.store (local.get $at) (local.get $kind))
    (i32.store offset=4 (local.get $at) (local.get $parent))
    (i32.store offset=8 (local.get $at) (i32.eq (local.get $kind) (i32.const 4)))
    (i32.store offset=12 (local.get $at) (local.get $value))
    (i32.store offset=16 (local.get $at) (local.get $text))
    (i32.store offset=20 (local.get $at) (local.get $length)))

  ;; Asks for the text from the range record and leaves the chunk at 1024.
  (func $read (param $call i64) (result i32)
    (local $status i32)
    (local.set $status
      (call $ask (local.get $call) (i32.const 0x0101) (i32.const 16) (i32.const 48)))
    (if (local.get $status) (then (return (local.get $status))))
    (call $result_read (local.get $call) (i32.const 0) (i32.const 1024)
      (i32.const 1000000) (i32.const 0)))

  ;; The only invocation is `render`.
  (func (export "pleat_invoke") (param $call i64) (param $kind i32) (param $length i32)
    (result i32)
    (local $status i32)
    (local $at i32)
    (local $end i32)
    (local $breaks i32)
    (local $borders i32)
    (local $digits i32)
    (local $texts i32)
    (local.set $status
      (call $input_read (local.get $call) (i32.const 0) (i32.const 512) (i32.const 256)
        (i32.const 0)))
    (if (local.get $status) (then (return (local.get $status))))
    ;; `{"surface":"` comes first. The document's handle comes after the
    ;; second `":"` that follows, since the reason has the first.
    (i64.store offset=16 (global.get $tree) (call $handle (i32.const 524)))
    (local.set $at (i32.const 541))
    (loop $next
      (local.set $at (i32.add (local.get $at) (i32.const 1)))
      (br_if $next
        (i32.ne (i32.and (i32.load (local.get $at)) (i32.const 0xffffff))
          (i32.const 0x223a22)))
      (local.set $end (i32.add (local.get $end) (i32.const 1)))
      (br_if $next (i32.lt_u (local.get $end) (i32.const 2))))
    (i64.store (i32.const 32) (call $handle (i32.add (local.get $at) (i32.const 3))))

    ;; An empty range tells the document's length and revision.
    (i64.store (i32.const 48) (i64.const 0))
    (i64.store (i32.const 56) (i64.const 0))
    (local.set $status (call $read (local.get $call)))
    (if (local.get $status) (then (return (local.get $status))))
    (i64.store offset=24 (global.get $tree) (i64.load (i32.const 1040)))
    (i64.store offset=32 (global.get $tree) (i64.load (i32.const 1048)))
    (i64.store (i32.const 56) (i64.load (i32.const 1072)))
    (block $done
      (loop $next
        (br_if $done (i64.ge_u (i64.load (i32.const 48)) (i64.load (i32.const 56))))
        (local.set $status (call $read (local.get $call)))
        (if (local.get $status) (then (return (local.get $status))))
        (i64.store (i32.const 48) (i64.load (i32.const 1064)))
        (local.set $at (i32.add (i32.const 1024) (i32.load (i32.const 1080))))
        (local.set $end (i32.add (local.get $at) (i32.load (i32.const 1084))))
        (block $counted
          (loop $byte
            (br_if $counted (i32.ge_u (local.get $at) (local.get $end)))
            (local.set $breaks
              (i32.add (local.get $breaks)
                (i32.eq (i32.load8_u (local.get $at)) (i32.const 10))))
            (local.set $at (i32.add (local.get $at) (i32.const 1)))
            (br $byte)))
        (br $next)))

    ;; The digits of the count, from the last one, end at 800.
    (local.set $borders
      (select (local.get $breaks) (i32.const 10000)
        (i32.lt_u (local.get $breaks) (i32.const 10000))))
    (local.set $at (i32.const 800))
    (loop $digit
      (local.set $at (i32.sub (local.get $at) (i32.const 1)))
      (i32.store8 (local.get $at)
        (i32.add (i32.const 48) (i32.rem_u (local.get $breaks) (i32.const 10))))
      (local.set $breaks (i32.div_u (local.get $breaks) (i32.const 10)))
      (br_if $digit (local.get $breaks)))
    (local.set $digits (i32.sub (i32.const 800) (local.get $at)))

    ;; The texts come after the nodes: 11 bytes, 6 bytes, the digits.
    (local.set $texts
      (i32.add (i32.const 48)
        (i32.mul (i32.add (local.get $borders) (i32.const 8)) (i32.const 24))))
    (memory.copy (i32.add (global.get $tree) (local.get $texts))
      (i32.const 768) (i32.const 17))
    (memory.copy
      (i32.add (global.get $tree) (i32.add (local.get $texts) (i32.const 17)))
      (local.get $at) (local.get $digits))
    (local.set $end
      (i32.add (local.get $texts) (i32.add (i32.const 17) (local.get $digits))))
    (i32.store offset=8 (global.get $tree) (local.get $end))
    (i32.store offset=40 (global.get $tree) (i32.add (local.get $borders) (i32.const 8)))

    ;; A column with a table of one row and two cells.
    (call $node (i32.const 0) (i32.const 1) (i32.const -1) (i32.const 0) (i32.const 0) (i32.const 0))
    (call $node (i32.const 1) (i32.const 5) (i32.const 0) (i32.const 2) (i32.const 0) (i32.const 0))
    (call $node (i32.const 2) (i32.const 6) (i32.const 1) (i32.const 0) (i32.const 0) (i32.const 0))
    (call $node (i32.const 3) (i32.const 7) (i32.const 2) (i32.const 0) (i32.const 0) (i32.const 0))
    (call $node (i32.const 4) (i32.const 3) (i32.const 3) (i32.const 0)
      (local.get $texts) (i32.const 11))
    (call $node (i32.const 5) (i32.const 7) (i32.const 2) (i32.const 0) (i32.const 0) (i32.const 0))
    (call $node (i32.const 6) (i32.const 3) (i32.const 5) (i32.const 0)
      (i32.add (local.get $texts) (i32.const 17)) (local.get $digits))
    ;; The borders, each in the one before it. The first is in the column.
    (local.set $at (i32.const 0))
    (block $done
      (loop $next
        (br_if $done (i32.ge_u (local.get $at) (local.get $borders)))
        (call $node (i32.add (local.get $at) (i32.const 7)) (i32.const 4)
          (select (i32.add (local.get $at) (i32.const 6)) (i32.const 0) (local.get $at))
          (i32.const 1) (i32.const 0) (i32.const 0))
        (local.set $at (i32.add (local.get $at) (i32.const 1)))
        (br $next)))
    (call $node (i32.add (local.get $borders) (i32.const 7)) (i32.const 3)
      (select (i32.add (local.get $borders) (i32.const 6)) (i32.const 0) (local.get $borders))
      (i32.const 0) (i32.add (local.get $texts) (i32.const 11)) (i32.const 6))
    (call $output_write (local.get $call) (global.get $tree) (local.get $end))))
