use super::*;

#[cfg(not(target_os = "macos"))]
#[test]
fn browser_open_command_prefers_open_over_xdg_open_on_non_macos() {
    let dir = TempBinDir::new("prefer-open");
    let open_bin = dir.add_file("open", true);
    dir.add_file("xdg-open", true);

    let url = "https://linear.app/sixeight/issue/SIX-48";
    let (prog, args) = browser_open_command_in(url, Some(dir.0.as_os_str())).unwrap();
    assert_eq!(prog, open_bin.to_string_lossy());
    assert_eq!(args, vec![url]);
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn browser_open_command_skips_openvt_symlink_and_falls_back_to_xdg_open() {
    let dir = TempBinDir::new("skip-openvt");
    let openvt = dir.add_file("openvt", true);
    std::os::unix::fs::symlink(&openvt, dir.0.join("open")).unwrap();
    dir.add_file("xdg-open", true);

    let url = "https://linear.app/sixeight/issue/SIX-48";
    let (prog, args) = browser_open_command_in(url, Some(dir.0.as_os_str())).unwrap();
    assert_eq!(prog, "xdg-open");
    assert_eq!(args, vec![url]);
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn browser_open_command_finds_real_open_after_openvt_in_path() {
    let sys_dir = TempBinDir::new("sys-openvt");
    let openvt = sys_dir.add_file("openvt", true);
    std::os::unix::fs::symlink(&openvt, sys_dir.0.join("open")).unwrap();
    sys_dir.add_file("xdg-open", true);

    let user_dir = TempBinDir::new("user-open");
    let user_open = user_dir.add_file("open", true);

    let joined = std::env::join_paths([&sys_dir.0, &user_dir.0]).unwrap();
    let url = "https://linear.app/sixeight/issue/SIX-48";
    let (prog, args) = browser_open_command_in(url, Some(joined.as_os_str())).unwrap();
    assert_eq!(prog, user_open.to_string_lossy());
    assert_eq!(args, vec![url]);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn browser_open_command_falls_back_to_xdg_open_when_open_missing() {
    let dir = TempBinDir::new("only-xdg");
    dir.add_file("xdg-open", true);

    let url = "https://linear.app/sixeight/issue/SIX-48";
    let (prog, args) = browser_open_command_in(url, Some(dir.0.as_os_str())).unwrap();
    assert_eq!(prog, "xdg-open");
    assert_eq!(args, vec![url]);
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn browser_open_command_ignores_non_executable_open() {
    let dir = TempBinDir::new("non-exec-open");
    dir.add_file("open", false);
    dir.add_file("xdg-open", true);

    let url = "https://linear.app/sixeight/issue/SIX-48";
    let (prog, args) = browser_open_command_in(url, Some(dir.0.as_os_str())).unwrap();
    assert_eq!(prog, "xdg-open");
    assert_eq!(args, vec![url]);
}

#[test]
fn browser_open_command_returns_none_when_no_opener_in_path() {
    let dir = TempBinDir::new("empty");
    assert_eq!(
        browser_open_command_in(
            "https://linear.app/sixeight/issue/SIX-48",
            Some(dir.0.as_os_str())
        ),
        None
    );
    assert_eq!(
        browser_open_command_in("https://linear.app/sixeight/issue/SIX-48", None),
        None
    );
}
