use std::path::PathBuf;

use super::{Digest, Distrust, Policy, Publisher};
use crate::tests::lifecycle::dependent;
use crate::tests::{abc, named, sample, sample_grants};
use crate::versions::Api;
use crate::{
    DependencyProblem, Diagnostic, Limits, Mode, PluginError, PluginFile, PluginHost, Problem,
    Quarantine, Settings, Trigger, Unavailable,
};

const SIGNED: &str = include_str!("fixtures/signed.hex");
const SIGNATURE: &str = include_str!("fixtures/signed.minisig");
const OTHER_SIGNATURE: &str = include_str!("fixtures/other.minisig");
const FORGED_SIGNATURE: &str = include_str!("fixtures/forged.minisig");
const LEGACY_SIGNATURE: &str = include_str!("fixtures/legacy.minisig");
const PUBLISHER: &str = "RWTgESwh+bpeMCSVbmnG9OVBfxvu1F/Lu15f2ooi6dmiXcKQ8qA27D3Y";
const OTHER: &str = "RWS2g9U0bj0jde6fG17rBJ3vW0fBZW0Jb9tpA3mxaieen8ZVXUMPPKBv";

/// The plugin API of the signed plugin, whose bytes cannot follow Pleat's.
static SIGNED_API: Api = Api {
    version: (0, 1),
    deprecations: &[],
};

/// The signed plugin, `example.signed`, which starts on the language
/// `signed`.
fn signed() -> Vec<u8> {
    let digits: String = SIGNED.split_whitespace().collect();
    let (pairs, _) = digits.as_bytes().as_chunks::<2>();
    let byte = |pair: &[u8; 2]| {
        let text = std::str::from_utf8(pair).unwrap_or_default();
        u8::from_str_radix(text, 16).unwrap_or_else(|error| panic!("{error}"))
    };
    pairs.iter().map(byte).collect()
}

/// The signed plugin with another name: it is as good a plugin, but not the
/// one that was signed.
fn renamed() -> Vec<u8> {
    let mut file = signed();
    let name = b"Signed";
    let at = file.windows(name.len()).position(|part| part == name);
    file[at.unwrap_or_default()] = b's';
    file
}

fn publisher(key: &str) -> Publisher {
    key.parse().unwrap_or_else(|error| panic!("{error}"))
}

fn by_signature(keys: &[&str], signature: &str) -> Result<(), Distrust> {
    let policy = Policy::Signed(keys.iter().map(|key| publisher(key)).collect());
    policy.check(&signed(), None, Some(signature.as_bytes()))
}

#[test]
fn a_digest_is_the_sha_256_of_the_file() {
    // FIPS 180-2, example B.1.
    let text = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    let digest = Digest::of(b"abc");
    assert_eq!(digest.to_string(), text);
    assert_eq!(text.parse(), Ok(digest));
    assert_eq!(text.to_uppercase().parse(), Ok(digest));
    for bad in [
        "",
        &text[1..],
        &text[2..],
        &format!("{text}00"),
        &format!(" {}", &text[1..]),
        &format!("+{}", &text[1..]),
        &format!("g{}", &text[1..]),
        &format!("é{}", &text[2..]),
    ] {
        assert!(bad.parse::<Digest>().is_err(), "{bad:?}");
    }
}

#[test]
fn the_digest_policy_needs_the_recorded_digest() {
    let file = signed();
    let digest = Digest::of(&file);
    let check = |file: &[u8], recorded| Policy::Digest.check(file, recorded, None);
    assert_eq!(check(&file, Some(digest)), Ok(()));
    assert_eq!(check(&file, None), Err(Distrust::NoDigest));
    for at in [0, file.len() / 2, file.len() - 1] {
        let mut modified = file.clone();
        modified[at] ^= 1;
        let result = check(&modified, Some(digest));
        assert_eq!(result, Err(Distrust::Modified), "{at}");
    }
    assert_eq!(check(&file[1..], Some(digest)), Err(Distrust::Modified));
    // A good signature is no digest.
    let signature = Some(SIGNATURE.as_bytes());
    let result = Policy::Digest.check(&file, None, signature);
    assert_eq!(result, Err(Distrust::NoDigest));
}

#[test]
fn the_signed_policy_needs_a_signature_of_a_known_publisher() {
    assert_eq!(by_signature(&[PUBLISHER], SIGNATURE), Ok(()));
    assert_eq!(by_signature(&[OTHER, PUBLISHER], SIGNATURE), Ok(()));
    assert_eq!(by_signature(&[OTHER], OTHER_SIGNATURE), Ok(()));
    let crlf = SIGNATURE.replace('\n', "\r\n");
    assert_eq!(by_signature(&[PUBLISHER], &crlf), Ok(()));
    let unknown = Err(Distrust::UnknownPublisher);
    assert_eq!(by_signature(&[PUBLISHER], OTHER_SIGNATURE), unknown);
    assert_eq!(by_signature(&[], SIGNATURE), unknown);
    // The digest does not stand in for the signature.
    let file = signed();
    let policy = Policy::Signed(vec![publisher(PUBLISHER)]);
    let result = policy.check(&file, Some(Digest::of(&file)), None);
    assert_eq!(result, Err(Distrust::NoSignature));
}

#[test]
fn a_signature_of_something_else_is_refused() {
    let wrong = Err(Distrust::WrongSignature);
    let policy = Policy::Signed(vec![publisher(PUBLISHER)]);
    let mut modified = signed();
    modified[40] ^= 1;
    let result = policy.check(&modified, None, Some(SIGNATURE.as_bytes()));
    assert_eq!(result, wrong);
    // The trusted comment is signed too.
    let comment = SIGNATURE.replace("comment: signed.wasm", "comment: other.wasm");
    assert_ne!(comment, SIGNATURE);
    assert_eq!(by_signature(&[PUBLISHER], &comment), wrong);
    // Made by the other key, but with the identifier of the publisher's.
    assert_eq!(by_signature(&[PUBLISHER], FORGED_SIGNATURE), wrong);
    assert_eq!(by_signature(&[OTHER, PUBLISHER], FORGED_SIGNATURE), wrong);
}

#[test]
fn a_signature_that_minisign_would_not_make_is_refused() {
    let policy = Policy::Signed(vec![publisher(PUBLISHER)]);
    let lines: Vec<_> = SIGNATURE.lines().collect();
    for bad in [
        String::new(),
        lines[..1].join("\n"),
        lines[..3].join("\n"),
        lines[1..].join("\n"),
        SIGNATURE.replace("RUTg", "RUT"),
        SIGNATURE.replace("trusted comment: signed", "comment: signed"),
        // Made with `minisign -S -l`, without the hash.
        LEGACY_SIGNATURE.to_owned(),
        // Another algorithm than Ed25519.
        SIGNATURE.replace("RUTg", "U0zg"),
    ] {
        let result = policy.check(&signed(), None, Some(bad.as_bytes()));
        assert_eq!(result, Err(Distrust::MalformedSignature), "{bad:?}");
    }
    let result = policy.check(&signed(), None, Some(b"\xff\xfe"));
    assert_eq!(result, Err(Distrust::MalformedSignature));
}

#[test]
fn only_an_ed25519_key_is_a_publisher() {
    for bad in [
        "",
        &PUBLISHER[4..],
        &PUBLISHER[..52],
        // `SL`, the post-quantum keys that minisign 2 has, and no known one.
        &PUBLISHER.replacen("RWTg", "U0zg", 1),
        &PUBLISHER.replacen("RWTg", "AATg", 1),
    ] {
        assert!(bad.parse::<Publisher>().is_err(), "{bad:?}");
    }
}

fn file(name: &str, bytes: Vec<u8>, signature: Option<&str>) -> PluginFile {
    PluginFile {
        name: name.to_owned(),
        path: PathBuf::new(),
        bytes,
        signature: signature.map(|text| text.as_bytes().to_vec()),
    }
}

/// Every plugin is eager, so an untrusted one would start with the host.
fn eager(files: Vec<PluginFile>, policy: &Policy, digest: Option<Digest>) -> PluginHost {
    let mode = Mode::Eager;
    let settings = |_: &str| Settings {
        mode,
        digest,
        native_trusted: false,
        limits: Limits::default(),
        grants: sample_grants(),
    };
    let quarantine = Quarantine::default();
    let mut host = PluginHost::with_api(files, policy, &quarantine, settings, &SIGNED_API);
    host.start(&mut pleat_kernel::Buffer::default());
    host
}

#[test]
fn an_untrusted_plugin_loads_nothing() {
    let bytes = signed();
    let digest = Digest::of(&bytes);
    let signed = Policy::Signed(vec![publisher(PUBLISHER)]);
    let good = file("signed.wasm", bytes.clone(), Some(SIGNATURE));
    for (policy, recorded) in [(&Policy::Digest, Some(digest)), (&signed, None)] {
        let host = eager(vec![good.clone()], policy, recorded);
        assert_eq!(host.diagnostics(), []);
        assert_eq!(host.stores_created(), 1);
    }
    for (untrusted, policy, recorded, reason) in [
        (good.clone(), &Policy::Digest, None, Distrust::NoDigest),
        (
            file("signed.wasm", renamed(), None),
            &Policy::Digest,
            Some(digest),
            Distrust::Modified,
        ),
        (
            file("signed.wasm", bytes.clone(), None),
            &signed,
            Some(digest),
            Distrust::NoSignature,
        ),
        (
            file("signed.wasm", renamed(), Some(SIGNATURE)),
            &signed,
            Some(digest),
            Distrust::WrongSignature,
        ),
        (
            file("signed.wasm", bytes, Some(OTHER_SIGNATURE)),
            &signed,
            Some(digest),
            Distrust::UnknownPublisher,
        ),
    ] {
        let mut host = eager(vec![untrusted], policy, recorded);
        host.trigger(
            Trigger::Language("signed"),
            &mut pleat_kernel::Buffer::default(),
        );
        assert_eq!((host.engines_created(), host.stores_created()), (0, 0));
        let expected = Diagnostic {
            plugin: "example.signed".to_owned(),
            problem: Problem::Untrusted(reason),
        };
        assert_eq!(host.diagnostics(), [expected]);
    }
}

#[test]
fn an_untrusted_plugin_offers_nothing_and_blocks_who_requires_it() {
    let untrusted = "example.lower";
    let dependent = dependent("example.upper", untrusted);
    let digest = Digest::of(&dependent);
    let files = || {
        vec![
            file("lower.wasm", named(&sample(), untrusted), None),
            file("needs.wasm", dependent.clone(), None),
        ]
    };
    let mut host = PluginHost::new(files(), &Policy::Digest, &Quarantine::default(), |id| {
        Settings {
            mode: Mode::Lazy,
            digest: (id != untrusted).then_some(digest),
            native_trusted: false,
            limits: Limits::default(),
            grants: sample_grants(),
        }
    });
    assert_eq!(host.commands().len(), 0);
    let problems: Vec<_> = host.diagnostics().iter().map(|d| &d.problem).collect();
    assert_eq!(
        problems,
        [
            &Problem::Untrusted(Distrust::NoDigest),
            &Problem::Dependency(DependencyProblem::Required {
                id: untrusted.to_owned(),
                reason: Unavailable::Untrusted
            })
        ]
    );
    let command = "example.lower.run";
    let result = host.run_command(command, &mut abc());
    assert_eq!(result, Err(PluginError::UnknownCommand(command.to_owned())));
    assert_eq!(host.stores_created(), 0);
    // Nobody asks whether a disabled plugin is trusted.
    let disabled = |_: &str| Settings {
        mode: Mode::Disabled,
        digest: None,
        native_trusted: false,
        limits: Limits::default(),
        grants: sample_grants(),
    };
    let host = PluginHost::new(files(), &Policy::Digest, &Quarantine::default(), disabled);
    assert_eq!(host.diagnostics(), []);
}

#[test]
fn an_untrusted_copy_still_counts_as_a_duplicate() {
    // R-019: with two files of one identifier, neither loads.
    let digest = Some(Digest::of(&signed()));
    let files = vec![
        file("one.wasm", signed(), None),
        file("two.wasm", renamed(), None),
    ];
    let host = eager(files, &Policy::Digest, digest);
    assert_eq!(host.stores_created(), 0);
    let duplicate = |diagnostic: &&Diagnostic| {
        diagnostic.problem == Problem::Dependency(DependencyProblem::Duplicate)
    };
    assert_eq!(host.diagnostics().iter().filter(duplicate).count(), 2);
}

/// Under `signed` too: the signature says who made the file, not that the
/// user lets it run outside the sandbox.
#[test]
fn native_trust_is_for_one_digest() {
    let file = b"a library";
    let right = Some(Digest::of(file));
    let other = Some(Digest::of(b"another library"));
    let check = |trusted, digest| super::check_native(file, trusted, digest);
    assert_eq!(check(true, right), Ok(()));
    assert_eq!(check(true, None), Err(Distrust::NoDigest));
    assert_eq!(check(true, other), Err(Distrust::Modified));
    assert_eq!(check(false, right), Err(Distrust::Native));
}

#[test]
fn a_refused_text_says_what_it_is_not() {
    let digest = "no".parse::<Digest>().map_err(|error| error.to_string());
    let publisher = "no".parse::<Publisher>().map(drop);
    let publisher = publisher.map_err(|error| error.to_string());
    assert_eq!(
        (digest, publisher),
        (
            Err("this is not a SHA-256 of 64 hexadecimal digits".to_owned()),
            Err("this is not an Ed25519 public key of minisign".to_owned()),
        )
    );
}

#[test]
fn distrust_says_its_reason() {
    assert_eq!(
        Distrust::NoDigest.to_string(),
        "no SHA-256 is recorded for it"
    );
    let native =
        "it is native code, which can do all that Pleat can, and it is not trusted for that";
    assert_eq!(Distrust::Native.to_string(), native);
}
