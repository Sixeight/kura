use crate::cli::Cli;
use clap::Parser;
use clap::error::ErrorKind;

#[test]
fn version_flag_prints_package_version_and_build_time() {
    let err = Cli::try_parse_from(["kura", "--version"]).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::DisplayVersion);
    let out = err.to_string();
    assert!(out.contains(env!("CARGO_PKG_VERSION")), "{out}");
    assert!(out.contains(env!("KURA_BUILD_TIME")), "{out}");
}
