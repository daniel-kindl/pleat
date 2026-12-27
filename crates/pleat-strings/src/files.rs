//! Why a file cannot be read, saved or recovered.

texts! {
    NOT_A_REGULAR_FILE = "it is not a regular file";
    more_than(bytes) = "it has more than {bytes} bytes";
    CHANGED_ON_DISK = "the file changed on disk";
    unrepresentable(character, code, line, encoding) =
        "'{character}' (U+{code}) on line {line} cannot be saved as {encoding}";
    FILE_IS_READ_ONLY = "the file is read-only";
    LINK_TO_NOTHING = "the symbolic link points to a missing file";
    PRIVATE_FILE_EXISTS = "a private file must be new, and this one exists";
    TEMPORARY_FILE_REPLACED =
        "another process replaced the save's temporary file; nothing was saved";
    SAVED_FILE_REPLACED = "another process replaced the saved file right after the save";
    text_is_in(error, file) = "{error}; the text is in {file}";
    old_file_is_now(error, file) = "{error}; the old file is now {file}";
    access_list_lost(error) = "the file's access list cannot be kept: {error}";
    belongs_to(user) = "the file belongs to user {user}";
    group_lost(group) = "the file's group {group} cannot be kept";
    mode_lost(wanted, got) = "the file's mode {wanted} cannot be kept (it would be {got})";
    saved_but_not_flushed(error) =
        "the file was saved, but flushing its folder to disk failed: {error}";
    CHECKPOINT_DAMAGED = "the checkpoint is damaged";
    not_a_plain_file(path) = "{path} is not a plain file";
    not_a_plain_folder(path) = "{path} is not a plain folder";
    recovery_is_a_link(path) = "{path} is a link: the recovery store must not move";
}
