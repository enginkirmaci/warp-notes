//! The binary's launch contract at the process boundary: `--version` answers
//! before any window, migration or log opens, and an argument the platform
//! cannot decode is an ignored argument rather than a panic.
//!
//! These run the real binary (`CARGO_BIN_EXE_warp-notes`), so they cover
//! `main.rs` itself — a lib-level probe cannot reach argv.

use std::ffi::OsString;
use std::process::Command;

/// The binary under test, as cargo built it for this test run.
fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_warp-notes"))
}

#[test]
fn version_answers_with_the_support_line() {
    let output = binary().arg("--version").output().expect("the binary runs");
    assert!(output.status.success(), "--version exits 0");
    let line = String::from_utf8(output.stdout).expect("the support line is UTF-8");
    assert!(
        line.starts_with("Warp Notes "),
        "the family's product line: {line:?}"
    );
}

#[test]
fn the_short_flag_is_the_same_answer() {
    let long = binary().arg("--version").output().expect("runs");
    let short = binary().arg("-V").output().expect("runs");
    assert_eq!(long.stdout, short.stdout, "-V and --version agree");
}

/// A non-UTF-8 argument is legal on Unix, and `std::env::args()` panics on one
/// — the failure NT6 fixed. `args_os` degrades it to an ignored argument, so
/// `--version` still answers and no window is needed.
#[cfg(unix)]
#[test]
fn a_non_utf8_argument_does_not_panic_the_version_check() {
    use std::os::unix::ffi::OsStringExt as _;

    // 0xFF 0xFE is not valid UTF-8 in any position
    let undecodable = OsString::from_vec(vec![b'-', b'-', 0xFF, 0xFE]);
    let output = binary()
        .arg(undecodable)
        .arg("--version")
        .output()
        .expect("the binary runs");
    assert!(
        output.status.success(),
        "an undecodable argument must not abort the launch: {output:?}"
    );
    let line = String::from_utf8(output.stdout).expect("the support line is UTF-8");
    assert!(
        line.starts_with("Warp Notes "),
        "--version still answers past the bad argument: {line:?}"
    );
}
