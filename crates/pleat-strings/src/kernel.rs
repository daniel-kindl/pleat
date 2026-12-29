//! What the editing kernel refuses.

texts! {
    offset_past_end(offset, len) = "offset {offset} is past the end of the text ({len} bytes)";
    offset_inside_character(offset) = "offset {offset} is inside a character";
    inverted_range(start, end) = "range {start}..{end} starts after it ends";
    NOT_UTF_8 = "the file is not UTF-8; other encodings are not supported yet";
}
