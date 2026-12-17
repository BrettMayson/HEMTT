#![allow(clippy::unwrap_used)]

//! `hemtt release` end to end: every PBO it produces must carry a signature
//! that verifies against the key it ships, and `hemtt utils verify` must
//! agree, including failing when it shouldn't verify.

mod common;

use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use common::{files_with_extension, fixture, read, run, write};
use hemtt_pbo::ReadablePbo;
use hemtt_signing::{BIPrivateKey, BIPublicKey, BISign, HEMTTPrivateKey, KDFParams};
use hemtt_test::directory::TemporaryDirectory;
use sealed_test::prelude::*;

const RELEASE: &str = ".hemttout/release";

/// Release `workspace_simple`, keep the returned directory alive for the test
#[must_use]
fn release() -> TemporaryDirectory {
    let directory = fixture("workspace_simple");
    run(&["release", "--no-archive"]).succeeds();
    directory
}

fn key() -> PathBuf {
    let keys = files_with_extension(format!("{RELEASE}/keys"), "bikey");
    assert_eq!(keys.len(), 1, "one key is shipped: {keys:?}");
    keys.into_iter().next().unwrap()
}

fn signature_for(pbo: &Path, authority: &str) -> PathBuf {
    pbo.with_extension(format!("pbo.{authority}.bisign"))
}

#[sealed_test]
fn every_pbo_is_signed_and_verifies() {
    let _directory = fixture("workspace_simple");
    run(&["release", "--no-archive"]).succeeds();

    let public = BIPublicKey::read(&mut fs_err::File::open(key()).unwrap()).unwrap();
    let pbos = files_with_extension(format!("{RELEASE}/addons"), "pbo");
    assert_eq!(pbos.len(), 2, "both addons are built: {pbos:?}");
    for pbo_path in pbos {
        let mut pbo = ReadablePbo::from(fs_err::File::open(&pbo_path).unwrap()).unwrap();
        assert!(pbo.is_sorted().is_ok(), "{}", pbo_path.display());
        assert_eq!(
            &pbo.gen_checksum().unwrap(),
            pbo.checksum(),
            "{}",
            pbo_path.display()
        );
        assert!(
            pbo.properties().contains_key("prefix"),
            "{}",
            pbo_path.display()
        );

        let signature_path = signature_for(&pbo_path, public.authority());
        let signature = BISign::read(&mut fs_err::File::open(&signature_path).unwrap()).unwrap();
        public
            .verify(&mut pbo, &signature)
            .unwrap_or_else(|e| panic!("{}: {e}", pbo_path.display()));
    }
}

#[sealed_test]
fn utils_verify_accepts_a_release() {
    let _directory = release();
    let key = key();
    for pbo in files_with_extension(format!("{RELEASE}/addons"), "pbo") {
        run(&[
            "utils",
            "verify",
            pbo.to_str().unwrap(),
            key.to_str().unwrap(),
        ])
        .succeeds()
        .prints("Verified!");
    }
}

#[sealed_test]
fn utils_verify_rejects_a_tampered_pbo() {
    let _directory = release();
    let key = key();
    let pbo = files_with_extension(format!("{RELEASE}/addons"), "pbo")
        .into_iter()
        .next()
        .unwrap();
    // Flip a byte in the file data, after the headers
    let mut bytes = fs_err::read(&pbo).unwrap();
    let at = bytes.len() - 30;
    bytes[at] ^= 0xFF;
    fs_err::write(&pbo, bytes).unwrap();

    let result = run(&[
        "utils",
        "verify",
        pbo.to_str().unwrap(),
        key.to_str().unwrap(),
    ]);
    result.fails();
    result.does_not_print("Verified!");
}

#[sealed_test]
fn utils_verify_rejects_another_projects_key() {
    let _directory = release();
    let key = key();
    let pbo = files_with_extension(format!("{RELEASE}/addons"), "pbo")
        .into_iter()
        .next()
        .unwrap();
    let authority = BIPublicKey::read(&mut fs_err::File::open(&key).unwrap())
        .unwrap()
        .authority()
        .to_string();

    // A second release generates a new key with the same authority,
    // its signature must not verify against the first key
    let first_key = fs_err::read(&key).unwrap();
    run(&["release", "--no-archive"]).succeeds();
    fs_err::write(&key, first_key).unwrap();
    assert!(signature_for(&pbo, &authority).exists());

    let result = run(&[
        "utils",
        "verify",
        pbo.to_str().unwrap(),
        key.to_str().unwrap(),
    ]);
    result.fails();
    result.does_not_print("Verified!");
}

#[sealed_test]
fn utils_verify_missing_signature_is_an_error() {
    let _directory = release();
    let key = key();
    let pbo = files_with_extension(format!("{RELEASE}/addons"), "pbo")
        .into_iter()
        .next()
        .unwrap();
    for signature in files_with_extension(format!("{RELEASE}/addons"), "bisign") {
        fs_err::remove_file(signature).unwrap();
    }
    run(&[
        "utils",
        "verify",
        pbo.to_str().unwrap(),
        key.to_str().unwrap(),
    ])
    .fails();
}

/// Run the real binary, as the password is read from the stdin of the process
fn release_with_stdin(input: &str, ci: bool) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_hemtt"));
    // The tests themselves may be running in CI
    if ci {
        command.env("CI", "true");
    } else {
        command.env_remove("CI");
    }
    let mut child = command
        .args(["release", "--no-archive"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // HEMTT may refuse the key and exit before reading the password, closing the pipe
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    child.wait_with_output().unwrap()
}

/// Set up `workspace_simple` to sign with a private key, with the password `correct-password`
#[must_use]
fn private_key_project() -> (TemporaryDirectory, HEMTTPrivateKey) {
    let directory = fixture("workspace_simple");
    let repo = git2::Repository::init(".").unwrap();
    let tree = repo.index().unwrap().write_tree().unwrap();
    let author = git2::Signature::now("Test", "test@example.com").unwrap();
    let commit = repo
        .commit(
            Some("HEAD"),
            &author,
            &author,
            "Initial commit",
            &repo.find_tree(tree).unwrap(),
            &[],
        )
        .unwrap();

    let private = HEMTTPrivateKey {
        bi: BIPrivateKey::generate(1024, "test").unwrap(),
        prefix: "test".to_string(),
        project: "My Mod".to_string(),
        git_hash: commit.to_string(),
    };
    private
        .write_encrypted(
            &mut fs_err::File::create("test.hemttprivatekey").unwrap(),
            "correct-password",
            KDFParams::default(),
        )
        .unwrap();
    let config = read(".hemtt/project.toml");
    write(
        ".hemtt/project.toml",
        format!(
            "{config}\n[signing]\nprivate_key_hash = \"{}\"\n",
            private.validation_hash().unwrap()
        ),
    );
    (directory, private)
}

#[sealed_test]
fn private_key_password_is_read_from_stdin() {
    let (_directory, private) = private_key_project();

    let output = release_with_stdin("wrong-password\n", false);
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(
        files_with_extension(RELEASE, "bisign"),
        Vec::<PathBuf>::new()
    );

    let output = release_with_stdin("correct-password\n", false);
    assert!(output.status.success(), "{output:?}");
    let public = private.bi.to_public_key();
    let pbos = files_with_extension(format!("{RELEASE}/addons"), "pbo");
    assert_eq!(pbos.len(), 2, "both addons are built: {pbos:?}");
    for pbo_path in pbos {
        let mut pbo = ReadablePbo::from(fs_err::File::open(&pbo_path).unwrap()).unwrap();
        let signature_path = signature_for(&pbo_path, "test");
        let signature = BISign::read(&mut fs_err::File::open(&signature_path).unwrap()).unwrap();
        public
            .verify(&mut pbo, &signature)
            .unwrap_or_else(|e| panic!("{}: {e}", pbo_path.display()));
    }
}

#[sealed_test]
fn private_key_in_ci_needs_to_be_allowed() {
    let (_directory, _private) = private_key_project();

    let output = release_with_stdin("correct-password\n", true);
    assert!(!output.status.success(), "{output:?}");
    let printed = [output.stdout, output.stderr].concat();
    let printed = String::from_utf8_lossy(&printed);
    assert!(printed.contains("allow_private_key_in_ci"), "{printed}");
    assert_eq!(
        files_with_extension(RELEASE, "bisign"),
        Vec::<PathBuf>::new()
    );

    let config = read(".hemtt/project.toml");
    write(
        ".hemtt/project.toml",
        format!("{config}allow_private_key_in_ci = true\n"),
    );
    let output = release_with_stdin("correct-password\n", true);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(files_with_extension(RELEASE, "bisign").len(), 2);
}

#[sealed_test]
fn private_key_tracked_by_git_is_refused() {
    let (_directory, _private) = private_key_project();
    let config = read(".hemtt/project.toml");
    write(
        ".hemtt/project.toml",
        format!("{config}allow_private_key_in_ci = true\n"),
    );
    let repo = git2::Repository::open(".").unwrap();
    let mut index = repo.index().unwrap();
    index.add_path(Path::new("test.hemttprivatekey")).unwrap();
    index.write().unwrap();

    for ci in [false, true] {
        let output = release_with_stdin("correct-password\n", ci);
        assert!(!output.status.success(), "ci: {ci}, {output:?}");
        let printed = [output.stdout, output.stderr].concat();
        let printed = String::from_utf8_lossy(&printed);
        assert!(
            printed.contains("tracking a private key in git"),
            "{printed}"
        );
        assert_eq!(
            files_with_extension(RELEASE, "bisign"),
            Vec::<PathBuf>::new()
        );
    }
}
