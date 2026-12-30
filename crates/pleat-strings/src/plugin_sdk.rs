//! Why a plugin that uses the SDK fails a call. The user can read it in a
//! message about the plugin. `pleat-plugin-sdk` builds this file in, as it may
//! depend on the plugin API alone.

// What the plugin does not answer.
texts! {
    has_no(what) = "the plugin has no {what}";
    COMMANDS = "commands";
    HIGHLIGHTERS = "highlighters";
    TRANSFORMS = "transforms";
    PANELS = "panels";
    PARTS = "parts of a document";
    BUTTONS = "buttons";
    SERVICES = "services";
    EVENTS = "events";
    JOBS = "jobs";
    WORKSPACES = "workspaces";
}

// A call that fails.
texts! {
    ENDED = "the plugin stopped in the middle of an earlier call: restart Pleat to use it";
    panicked(message) = "the plugin panicked: {message}";
    NO_MESSAGE = "no message";
    NOT_ACTIVE = "the plugin is not active";
    unknown_invocation(kind) = "the SDK does not know the invocation {kind}";
    unknown_reason(reason) = "the SDK does not know the reason {reason} to render";
    unknown_mode(mode) = "the SDK does not know the mode {mode} of a view";
    unknown_action_kind(kind) = "the SDK does not know the kind {kind} of an action";
    unknown_workspace_action(action) =
        "the SDK does not know the action {action} of a workspace";
}

// A host that breaks the ABI.
texts! {
    host_message(reason) = "a message of the host {reason}";
    NOT_UTF_8 = "is not UTF-8";
    NOT_AN_OBJECT = "is not a JSON object";
    no_key(key) = "has no {key}";
    no_string(key) = "has no string as {key}";
    no_strings(key) = "has no strings as {key}";
    no_objects(key) = "has no objects as {key}";
    no_integer(key) = "has no integer as {key}";
    no_handle(key) = "has no handle as {key}";
    NO_STATUS = "the status is no integer";
    NO_ACTION_NUMBER = "the action has no number";
    NO_SETTING = "a setting is no value";
    NOT_UTF_8_ANSWER = "the answer is not UTF-8";
    LOG_NOT_TAKEN = "the host did not take the log message";
    OUTPUT_NOT_TAKEN = "the host did not take the output";
    GAVE_LESS = "the host gave less than it promised";
    refused_to_be_read(code) = "the host refused to be read: {code}";
}
