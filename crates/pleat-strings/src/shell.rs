//! What a window shows and what the command line answers.

/// The titles of the commands, as the palette lists them.
pub mod command {
    texts! {
        PALETTE = "Show all commands";
        UNDO = "Undo";
        REDO = "Redo";
        SELECT_ALL = "Select all";
        COPY = "Copy";
        CUT = "Cut";
        PASTE = "Paste";
        OPEN = "Open file…";
        OPEN_FOLDER = "Open folder…";
        CLOSE_FOLDER = "Close folder";
        OPEN_WORKSPACE = "Open workspace…";
        SAVE_WORKSPACE = "Save workspace…";
        NEW_WINDOW = "New window";
        SAVE = "Save";
        SAVE_AS = "Save as…";
        SAVE_AS_UTF_8 = "Save as UTF-8";
        REOPEN_WITH_NEXT_ENCODING = "Reopen with the next encoding";
        RELOAD_FROM_DISK = "Reload from disk";
        OVERWRITE = "Overwrite the file on disk";
        COMPARE_WITH_DISK = "Compare with the file on disk";
        RECOVER = "Recover edits";
        DISCARD_RECOVERY = "Discard recovered edits";
        SHOW_PANEL = "Show or hide the panels";
        SHOW_PREVIEW = "Show or hide the preview";
        SHOW_SPLIT_VIEW = "Show or hide the split view";
        KEEP_PLUGINS_OFF = "Keep plugins off";
        TURN_PLUGINS_ON = "Turn plugins on";
        CLOSE_BANNER = "Close the first banner of a plugin";
        CLOSE = "Close tab";
        NEXT_TAB = "Next tab";
        PREVIOUS_TAB = "Previous tab";
        SHOW_DOCUMENT_LIST = "Show or hide the document list";
        SPLIT_PANE = "Move the tab to a new pane";
        NEXT_PANE = "Next pane";
        PREVIOUS_PANE = "Previous pane";
        SHOW_PLUGIN_METRICS = "Show the metrics of the plugins";
        TOGGLE_PROFILE = "Start or stop a profile";
        show_surface(title) = "Show or hide {title}";
        enable(name) = "Enable {name}";
    }
}

/// The buttons of the banners and of the questions.
pub mod button {
    texts! {
        COMPARE = "Compare";
        RELOAD = "Reload";
        SAVE = "Save";
        SAVE_AS = "Save as";
        SAVE_AS_UTF_8 = "Save as UTF-8";
        OVERWRITE = "Overwrite";
        TRY_AGAIN = "Try again";
        CANCEL = "Cancel";
        RECOVER = "Recover";
        DISCARD = "Discard";
        DO_NOT_SAVE = "Don't save";
        DISCARD_AND_RELOAD = "Discard and reload";
        SHOW_FOLDERS = "Show";
        LEAVE_OUT = "Leave out";
        USE_SAFE_MODE = "Use safe mode";
        TURN_PLUGINS_ON = "Turn plugins on";
        ENABLE = "Enable";
        CLOSE = "Close";
        ESCAPE = "Esc";
    }
}

// The command line and the start.
texts! {
    USAGE = "pleat [--safe-mode] [--set KEY=VALUE]... [FILE]\n       pleat --verify";
    VERIFY_ALONE = "--verify takes no other word";
    signed_release(version, commit, system) =
        "Pleat {version}, commit {commit}, {system}: signed with the release key";
    files_as_signed(count) = "{count} files are as signed";
    NOT_CHECKED =
        "Not checked: pleat.toml, which is yours, and files that the release does not have";
    added_plugin(path) = "{path}: not part of the release, so not checked";
    file_not_as_signed(path, problem) = "{path}: {problem}";
    files_not_as_signed(count, all) = "Not verified: {count} of {all} files are not as signed";
    not_verified(reason) = "Not verified: {reason}";
    NO_SETTING = "--set has no setting";
    setting_not_utf_8(setting) = "--set: `{setting}` is not UTF-8";
    wrong_setting(problem) = "--set: {problem}";
    MORE_THAN_ONE_FILE = "more than one file";
    ALREADY_RUNS = "Pleat already runs from this installation: close it first";
    PROGRAM_FOLDER_UNKNOWN = "the program's folder is unknown";
    variable_is_empty(variable) = "{variable} is empty";
    cannot_find_installation(error) = "cannot find the installation: {error}";
    cannot_wait_for_launches(error) = "cannot wait for later launches: {error}";
    cannot_open_window(error) = "cannot open the window: {error:#}";
    cannot_open_at_launch(file, error) = "cannot open {file}: {error}";
}

// The settings, the shortcuts and the themes.
texts! {
    warning(problem) = "Warning: {problem}";
    more(count) = " (and {count} more)";
    cannot_read_it(error) = "cannot read it: {error}";
    NO_SETTING_HOLDS = "no setting of the file holds";
    SETTINGS_BEFORE_HOLD = "the settings before it hold";
    COLORS_BEFORE_HOLD = "the colors before it hold";
    restart_to_apply(settings) = "Restart Pleat to apply: {settings}";
    not_a_shortcut(command, proposal, expected) = "{command}: {proposal} is not {expected}";
    AND = " and ";
    shortcut_of_several(keys, commands) =
        "{keys} does nothing, because {commands} want it: choose in [keys] of pleat.toml";
    no_theme(folder, name) =
        "there is no {folder}/{name}.toml, and no plugin that runs has the theme {name}";
}

// The document, its name and its file.
texts! {
    UNTITLED = "untitled";
    THE_UNTITLED_DOCUMENT = "the untitled document";
    on_disk(name) = "{name} on disk";
    window_title(name) = "{name} - pleat";
    with_bom(encoding) = "{encoding} with BOM";
    place_of_caret(line, column) = "Line {line}, column {column}";
    CRLF = "CRLF";
    CR = "CR";
    LF = "LF";
    READ_ONLY = "read-only";
    COMPARISON_OPENED = "Read-only: the file as it is on disk now";
    COMPARISON_IS_READ_ONLY = "Read-only: this window shows the file as it is on disk";
    read_only(problem) = "Read-only: {problem}. F6: reopen with another encoding";
    invalid_bytes(encoding, offset) = "invalid {encoding} bytes at byte {offset}";
    would_change(encoding, offset) =
        "saving as {encoding} would change the bytes from byte {offset}";
    opened(file) = "Opened {file}";
    cannot_open(file, error) = "Cannot open {file}: {error}";
    file_not_there(file) = "{file} does not exist any more";
    cannot_read(file, error) = "Cannot read {file}: {error}";
    open_in_another_window(file) = "{file} is open in another window";
    SAVE_BEFORE_REOPENING = "Save the file before reopening it";
    SAVE_OR_UNDO_BEFORE_REOPENING =
        "Save or undo the edits before reopening with another encoding";
    OPEN_DIALOG_CLOSED = "The open dialog closed without an answer";
    cannot_show_open_dialog(error) = "Cannot show the open dialog: {error:#}";
    SAVE_DIALOG_CLOSED = "The save dialog closed without an answer";
    cannot_show_save_dialog(error) = "Cannot show the save dialog: {error:#}";
    ONLY_ONE_TAB = "This pane has only one tab";
    FOLDERS = "Folders";
    FOLDER_MISSING = "missing";
    FOLDER_ELSEWHERE = "leads elsewhere";
    FOLDER_UNCHECKED = "cannot be checked";
    NO_FOLDER = "This window has no folder";
    cannot_open_folder(path) = "Cannot open the folder {path}: Pleat cannot write down this path";
    NO_WORKSPACE_PROVIDER = "No plugin that runs keeps workspaces";
    save_with(provider) = "Save with {provider}";
    saved_workspace(title) = "Saved the workspace {title}";
    show_folders(plugin) =
        "The plugin {plugin} names folders that you have not opened before. Show them?";
}

// To save, and the questions before edits are lost.
texts! {
    saved(file, format) = "Saved {file} as {format}";
    cannot_save(file, error) = "Cannot save {file}: {error}";
    autosaved(name, format) = "Autosaved {name} as {format}";
    cannot_autosave(name, error) = "Cannot autosave {name}: {error}";
    NOTHING_TO_SAVE_AS_UTF_8 = "F8 answers a save that was refused: save first";
    NOT_SAVED_OTHER_DOCUMENT = "Not saved: another document was opened during Save As";
    not_saved_changed(name) = "Not saved: {name} changed on disk";
    not_saved_open(file, place) = "Not saved: {file} is open in {place}. Ctrl+Shift+S: save as";
    ANOTHER_TAB = "another tab";
    ANOTHER_WINDOW = "another window";
    save_edits(name) = "Save the edits of {name}?";
    discard_edits_and_reload(name) = "Discard the edits of {name} and reload it?";
    not_closed(name) = "Not closed: {name} is not saved";
}

// A file that changed on disk.
texts! {
    changed_on_disk(name) = "{name} changed on disk";
    deleted_on_disk(name) = "{name} was deleted on disk";
    did_not_change(name) = "{name} did not change on disk";
    reloaded(name) = "Reloaded {name}";
    reloaded_by_itself(name) = "Reloaded {name}: it changed on disk";
    cannot_reload(file, error) = "Cannot reload {file}: {error}";
    NOTHING_TO_OVERWRITE = "Alt+O overwrites a file that changed on disk: there is none";
    NOTHING_TO_COMPARE = "Alt+C compares with a file that changed on disk: there is none";
}

// The recovery of edits.
texts! {
    AN_UNTITLED_DOCUMENT = "an untitled document";
    A_DOCUMENT = "a document";
    READ_ONLY_INSTALLATION = "Pleat cannot write to its folder, so it keeps no settings changes, session, unsaved edits, plugin data, logs, disabled plugins or count of failed starts";
    recovery_is_off(error) = "Recovery is off: {error}";
    cannot_use(folder, error) = "cannot use {folder}: {error}";
    recovery_storage_is_full(megabytes) = "the recovery storage is full ({megabytes} MB)";
    cannot_write_checkpoint(error) = "cannot write a recovery checkpoint: {error}";
    not_protected(reason, name) = "{reason}; the latest edits of {name} are not protected";
    unsaved_edits(name) = "Unsaved edits of {name} from an earlier session";
    NOTHING_TO_RECOVER = "F9 recovers edits of an earlier session: there are none";
    SAVE_OR_UNDO_BEFORE_RECOVERING = "Save or undo the edits before recovering";
    cannot_recover_open(file, place) = "Cannot recover: {file} is open in {place}. Close it first";
    cannot_recover(error) = "Cannot recover the edits: {error}";
    EDITS_ARE_GONE = "The edits are gone: another Pleat recovered or discarded them";
    recovered(name) = "Recovered the edits of {name}: save to keep them";
    NOTHING_TO_DISCARD = "Shift+F9 discards edits of an earlier session: there are none";
    DISCARDING = "Discarding the edits";
    DISCARDED = "Discarded the edits";
    cannot_discard(error) = "Cannot discard the edits: {error}; they are still offered";
}

// The plugins.
texts! {
    SAFE_MODE = "Safe mode: plugins are off, and the last session stays closed";
    FAILED_TO_START_TWICE = "Pleat failed to start twice, so plugins are off and the last session stays closed";
    plugins_are_off(failure) = "{failure}: plugins are off";
    plugins_are_off_because(error) = "Plugins are off: {error}";
    cannot_find_plugins(error) = "cannot find the plugins: {error}";
    cannot_read_plugin(file, error) = "cannot read {file}: {error}; restart Pleat to try again";
    restart_for_new_files(folder, names) =
        "Restart Pleat to use the new files in `{folder}`: {names}";
    PLUGIN_DID_NOT_RUN = "The plugin did not run";
    command_failed(command, error) = "{command} failed: {error}";
    a_plugin_failed(state) = "A plugin failed{state}";
    NOW_DISABLED = ". It is now disabled";
    DID_NOT_START_AGAIN = ". It did not start again";
    did_not_start_again(error) = ". It did not start again: {error}";
    cannot_keep_disabled(error) = ". Pleat cannot keep it disabled after a restart: {error}";
    off_because_it_failed(name) = "{name} is off because it failed 3 times in 10 minutes";
    off_again_after_restart(name, error) = "{name} is off again after a restart: {error}";
    cannot_read_file(file, error) = "cannot read {file}: {error}";
    cannot_write_file(file, error) = "cannot write {file}: {error}";
    NO_BANNER_TO_CLOSE = "There is no banner of a plugin to close";
}

// The palette, the panels and the views of a document.
texts! {
    NO_COMMAND_MATCHES = "No command matches";
    NO_WORKSPACE_MATCHES = "No workspace matches";
    RENDERING = "Rendering…";
    OUTDATED = "(out of date)";
    STOP = "Stop";
    STOPPING = "Stopping…";
    PANEL_TOO_LARGE = "This panel is too large to show";
    DOCUMENT_TOO_LARGE = "This document is too large for a view";
    PART_TOO_LARGE = "This part of the document is too large to show";
    DOCUMENT_GOES_ON = "The document goes on, but a view has no room for more";
    NO_PANEL_OPENED = "No panel opened";
    no_plugin_has_panel(failure) = "{failure}: no plugin that runs has one";
    NO_PANEL_FOR_READ_ONLY = "Nothing to show: the document is read-only";
    the_plugin_failed(error) = "The plugin failed: {error}";
    the_renderer_failed(error) = "The renderer failed: {error}";
    PREVIEW = "preview";
    SPLIT_VIEW = "split view";
    VIEW = "view";
    view_did_not_open(view) = "The {view} did not open";
    view_closed(view, error) = "The {view} closed: {error}";
    LANGUAGE_UNKNOWN = "no plugin knows its language";
    NOW_READ_ONLY = "the document is read-only now";
    loading_image(path) = "Loading {path}";
    IMAGE_NOT_LOADED = "cannot be loaded";
    IMAGE_TOO_LARGE = "too large with the other images";
    TOO_MANY_IMAGES = "too many images";
    NO_FOLDER_FOR_IMAGES = "the document has no folder yet";
    cannot_find_program(error) = "cannot find the program: {error}";
}

// The metrics and the profile.
texts! {
    PROFILE_RUNS = "The profile runs until the same command";
    profile_of(seconds) = "Profile of {seconds:.1} s";
    texts_drawn(count) = "texts drawn: {count}";
    time_of_a_text(average, longest) = "time of a text: {average} on average, the longest {longest}";
    NO_PLUGIN_RAN = "No plugin ran";
    METRICS = "Metrics of the plugins of this window";
    NO_PLUGIN = "No plugin is installed or on";
    NOT_STARTED = "not started";
    starts(count, last) = "starts: {count}, the last took {last}";
    calls(count, failed) = "calls: {count}, {failed} failed";
    time_of_calls(all, longest) = "time: {all}, the longest call {longest}";
    fuel(count) = "fuel: {count}";
    memory(megabytes, tenth) = "memory: {megabytes}.{tenth} MB";
    milliseconds(count) = "{count:.1} ms";
}
