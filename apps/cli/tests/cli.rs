use std::process::Command;
#[test]
fn reports_without_claiming_support() {
    let result = Command::new(env!("CARGO_BIN_EXE_nexus"))
        .arg("doctor")
        .output()
        .unwrap();
    assert!(result.status.success());
    let output = String::from_utf8(result.stdout).unwrap();
    for field in [
        "Platform:",
        "Input monitoring:",
        "Input posting:",
        "Screen capture:",
        "untested",
    ] {
        assert!(output.contains(field), "{output}");
    }
    #[cfg(not(target_os = "macos"))]
    assert_eq!(output.matches("not checked").count(), 3);
}
#[test]
fn rejects_extra_arguments() {
    let result = Command::new(env!("CARGO_BIN_EXE_nexus"))
        .args(["doctor", "--grant"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(result.stdout.is_empty());
}

#[test]
fn loopback_reports_local_sample_count() {
    let result = Command::new(env!("CARGO_BIN_EXE_nexus"))
        .arg("loopback")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{:?}",
        String::from_utf8_lossy(&result.stderr)
    );
    let output = String::from_utf8(result.stdout).unwrap();
    for expected in ["Loopback", "100 pings", "p50", "p95"] {
        assert!(output.contains(expected), "{output}");
    }
}
