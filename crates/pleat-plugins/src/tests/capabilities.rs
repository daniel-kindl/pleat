//! AC-014: a hostile plugin gets nothing that its manifest does not declare
//! or that configuration does not grant.

use super::{ACTIVATE, MANIFEST, RUN, abc, host, module_text, named_files, sample, trusted};
use crate::manifest::CAPABILITIES;
use crate::manifest_section::{blob, with_section};
use crate::{Grants, Mode, PluginError, PluginHost, Policy, Quarantine, Settings, Status};

/// The requests of API 0.4 with the capability of each.
const REQUESTS: [(&str, u32); 18] = [
    ("document.read", 0x0101),
    ("document.edit", 0x0102),
    ("ui.render", 0x0103),
    ("services.call", 0x0203),
    ("services.call", 0x0204),
    ("events.subscribe", 0x0205),
    ("events.publish", 0x0206),
    ("jobs.spawn", 0x0207),
    ("jobs.spawn", 0x0208),
    ("storage.private", 0x0209),
    ("storage.private", 0x020A),
    ("workspace.read", 0x020B),
    ("workspace.read", 0x020C),
    ("workspace.read", 0x020D),
    ("workspace.read", 0x020E),
    ("document.read", 0x020F),
    ("document.read", 0x0210),
    ("document.read", 0x0211),
];

/// The extension points with their capabilities.
const POINTS: [(&str, &[&str]); 10] = [
    ("command", &["commands.register"]),
    ("highlighter", &["document.read"]),
    ("transform", &["document.read", "document.edit"]),
    ("panel", &["ui.render"]),
    ("surface", &["ui.render"]),
    ("service", &["services.provide"]),
    ("file_type", &["document.read"]),
    ("renderer", &["document.read", "ui.render"]),
    ("theme", &["ui.render"]),
    ("workspace_provider", &["workspace.read", "workspace.write"]),
];

fn grants(names: &[&str]) -> Grants {
    Grants::new(names.iter().copied()).unwrap_or_else(|error| panic!("{error}"))
}

/// `names` and what the plugin needs to have a command at all.
fn with_command<'a>(names: &[&'a str]) -> Vec<&'a str> {
    let mut names = names.to_vec();
    if !names.contains(&"commands.register") {
        names.push("commands.register");
    }
    names
}

/// The status of the only request that a plugin with these capabilities, and
/// what it needs for its command, makes when that command runs, or what else
/// the command ends with. The document must not change.
fn status(declared: &[&str], granted: &[&str], kind: u32, input: &str) -> Result<(), Option<i32>> {
    run(&with_command(declared), &with_command(granted), kind, input)
}

/// The same with only these capabilities. The plugin registers its command
/// when it starts.
fn run(declared: &[&str], granted: &[&str], kind: u32, input: &str) -> Result<(), Option<i32>> {
    let request = format!(
        "(call $request (local.get $call) (i32.const {kind}) (i32.const 3000)
           (i32.const {}) (i32.const 1000))",
        input.len()
    );
    let text = module_text(ACTIVATE, "(i32.const 0)", &request);
    let data = format!(
        "(data (i32.const 3000) \"{}\") (global $kept",
        input.replace('"', "\\\"")
    );
    let wasm = wat::parse_str(text.replace("(global $kept", &data))
        .unwrap_or_else(|error| panic!("{error}"));
    let old = r#"["document.read", "document.edit", "commands.register"]"#;
    assert_eq!(MANIFEST.matches(old).count(), 1);
    let manifest = MANIFEST.replace(old, &format!("{declared:?}"));
    let files = [with_section(wasm, &blob(&manifest))];
    let settings = trusted(&files, |_| Mode::Lazy);
    let mut host = PluginHost::new(
        named_files(&files),
        &Policy::Digest,
        &Quarantine::default(),
        |id| Settings {
            grants: grants(granted),
            ..settings(id)
        },
    );
    let mut buffer = abc();
    let result = host.run_command(super::RUN, &mut buffer);
    assert_eq!((buffer.text().as_str(), buffer.revision()), ("abc", 0));
    result.map_err(|error| match error {
        PluginError::Failed { status, .. } => Some(status),
        _ => None,
    })
}

#[test]
fn a_request_needs_a_declaration_and_a_grant() {
    let denied = Err(Some(Status::Denied.code()));
    for (capability, kind) in REQUESTS {
        let one = &[capability][..];
        assert_eq!(status(&[], &[], kind, "{}"), denied, "{kind:#06x}");
        assert_eq!(status(one, &[], kind, "{}"), denied, "{kind:#06x}");
        assert_eq!(status(&[], one, kind, "{}"), denied, "{kind:#06x}");
        // With both, the request goes on to its next problem, if it has one.
        let both = status(one, one, kind, "{}");
        let has_problem = ![0x0209, 0x020B].contains(&kind);
        assert!(
            both.is_err() == has_problem && both != denied,
            "{kind:#06x}: {both:?}"
        );
    }
}

#[test]
fn a_capability_that_no_request_uses_gives_nothing() {
    let used = |name: &str| {
        REQUESTS.iter().any(|(capability, _)| *capability == name)
            || POINTS.iter().any(|(_, needs)| needs.contains(&name))
    };
    let mut unused = CAPABILITIES.to_vec();
    unused.retain(|name| !used(name));
    let expected = [
        "fs.read",
        "fs.write",
        "clipboard.read",
        "clipboard.write",
        "network.http",
    ];
    assert_eq!(unused, expected);
    // Registering, whose capability the point decides, and the settings, which
    // need none.
    let others = [0x0201, 0x0202];
    let unsupported = Err(Some(Status::Unsupported.code()));
    for kind in 0..0x0300 {
        let without = status(&[], &[], kind, "{}");
        for (declared, granted) in [(&unused[..], &[][..]), (&[], &unused), (&unused, &unused)] {
            assert_eq!(
                status(declared, granted, kind, "{}"),
                without,
                "{kind:#06x}"
            );
        }
        // No other request does anything.
        if !others.contains(&kind) && REQUESTS.iter().all(|&(_, known)| known != kind) {
            assert_eq!(without, unsupported, "{kind:#06x}");
        }
    }
}

#[test]
fn an_extension_point_needs_a_declaration_and_a_grant() {
    let denied = Err(Some(Status::Denied.code()));
    for (point, needs) in POINTS {
        let input = format!(r#"{{"point":"{point}"}}"#);
        for missing in needs {
            // The next test: the command here needs this one.
            if *missing == "commands.register" {
                continue;
            }
            let others: Vec<_> = needs.iter().copied().filter(|n| n != missing).collect();
            assert_eq!(status(&others, needs, 0x0201, &input), denied, "{point}");
            assert_eq!(status(needs, &others, 0x0201, &input), denied, "{point}");
        }
        let both = status(needs, needs, 0x0201, &input);
        assert!(both.is_err() && both != denied, "{point}: {both:?}");
    }
}

#[test]
fn a_command_needs_a_declaration_and_a_grant() {
    let denied = Err(Some(Status::Denied.code()));
    // `document.read`, which the manifest declares and configuration grants,
    // does not help.
    let read = &["document.read"][..];
    let both = &["document.read", "commands.register"][..];
    let input = r#"{"point":"none"}"#;
    assert_eq!(run(read, read, 0x0201, input), denied);
    assert_eq!(run(both, read, 0x0201, input), denied);
    assert_eq!(run(read, both, 0x0201, input), denied);
    // With both, the plugin starts and its command makes the bad request.
    let bad = run(both, both, 0x0201, input);
    assert!(bad.is_err() && bad != denied, "{bad:?}");
}

#[test]
fn a_plugin_without_grants_does_not_start() {
    let files = [super::sample()];
    let settings = trusted(&files, |_| Mode::Lazy);
    let run = |names: &[&str]| {
        let mut host = PluginHost::new(
            named_files(&files),
            &Policy::Digest,
            &Quarantine::default(),
            |id| Settings {
                grants: grants(names),
                ..settings(id)
            },
        );
        let mut buffer = abc();
        let result = host.run_command(super::RUN, &mut buffer);
        (result, buffer.text())
    };
    let denied = |capability: &str, text: &str| {
        let error = PluginError::Failed {
            status: Status::Denied.code(),
            message: format!("configuration does not grant `{capability}`"),
        };
        (Err(error), text.to_owned())
    };
    assert_eq!(run(&[]), denied("commands.register", "abc"));
    assert_eq!(run(&["commands.register"]), denied("document.read", "abc"));
    let read = ["commands.register", "document.read"];
    assert_eq!(run(&read), denied("document.edit", "abc"));
    let all = ["commands.register", "document.read", "document.edit"];
    assert_eq!(run(&all), (Ok(()), "ABC".to_owned()));
}

#[test]
fn an_unknown_capability_cannot_be_granted() {
    for name in ["", "document", "document.read ", "Document.read"] {
        let refusal = Grants::new(["document.read", name]).err();
        let status = refusal.map(|refusal| refusal.status());
        assert_eq!(status, Some(Status::InvalidArgument), "{name:?}");
    }
}

#[test]
fn a_revoked_grant_holds_from_the_next_call() {
    let mut host = host(&[sample()]);
    let mut buffer = abc();
    assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
    assert_eq!(buffer.text(), "ABC");
    let mut buffer = abc();
    let settings = |names: &[&str]| Settings {
        grants: grants(names),
        ..Settings::default()
    };
    let revoked = settings(&["document.read"]);
    host.configure(|_| Some(&revoked), &mut buffer);
    let Err(PluginError::Failed { status, .. }) = host.run_command(RUN, &mut buffer) else {
        panic!("{host:?}");
    };
    assert_eq!(status, Status::Denied as i32);
    assert_eq!(buffer.text(), "abc");
    // And a grant that came back. Without settings, nothing changes.
    let granted = settings(&["document.read", "document.edit"]);
    host.configure(|_| Some(&granted), &mut buffer);
    host.configure(|_| None, &mut buffer);
    assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
}
