use std::process::Command;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_flux-iso"))
}

#[test]
fn a_missing_plan_exits_2_and_names_the_path() {
    let out = bin()
        .args(["--plan", "missing.json", "--root", "tests/fixtures/root", "--flux-dir", "tests/fixtures/flux"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("missing.json"), "{err}");
}

#[test]
fn a_plan_with_the_wrong_version_exits_2() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.json");
    std::fs::write(&path, r#"{"version": 9}"#).unwrap();
    let out = bin().arg("--plan").arg(&path).args(["--root", "tests/fixtures/root"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("version"));
}

#[test]
fn help_prints_the_usage() {
    let out = bin().arg("--help").output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains(flux_iso::cli::USAGE));
}

#[test]
fn an_unknown_language_exits_2() {
    let out = bin().args(["--lang", "xx"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn a_missing_resume_file_exits_2_and_names_the_path() {
    let out = bin()
        .args(["--resume", "missing.json", "--root", "tests/fixtures/root", "--flux-dir", "tests/fixtures/flux"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("missing.json"));
}

#[test]
fn a_bad_live_session_exits_2() {
    let out = bin().args(["--live", "bogus"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}
