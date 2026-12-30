use std::process::Command;

fn check_version(executable: &str, prefix: &str) {
    let output = Command::new(executable).arg("--version").output().expect("version command");
    assert!(output.status.success(), "version command failed");
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(),
        format!("{} {}", prefix, env!("CARGO_PKG_VERSION")));
}

#[test]
fn cli_product_version_matches_cargo() {
    check_version(env!("CARGO_BIN_EXE_atomdb"), "ATOM DB");
}

#[cfg(feature="server")]
#[test]
fn server_product_version_matches_cargo() {
    check_version(env!("CARGO_BIN_EXE_atomdb-server"), "ATOM DB server");
}

#[cfg(feature="pq-identity")]
#[test]
fn election_product_version_matches_cargo() {
    check_version(env!("CARGO_BIN_EXE_atomdb-election"), "ATOM DB election");
}
