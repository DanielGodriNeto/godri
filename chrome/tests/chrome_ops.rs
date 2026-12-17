use godri_chrome::headless;
use godri_chrome::state::ChromeState;

#[test]
fn open_switch_and_close_tabs_keep_one_active_tab() {
    let mut state = ChromeState::default();
    assert!(state.snap.tabs.is_empty());

    let a = state.open_tab("A");
    let b = state.open_tab("B");
    let c = state.open_tab("C");
    assert_eq!(state.snap.tabs.len(), 3);
    assert_eq!(state.snap.active_id, Some(c));
    assert_eq!(state.snap.tabs.iter().filter(|t| t.active).count(), 1);

    assert!(state.switch_tab(a));
    assert_eq!(state.snap.active_id, Some(a));
    assert_eq!(state.snap.active_title, "A");
    assert_eq!(state.snap.tabs.iter().filter(|t| t.active).count(), 1);

    assert!(state.close_tab(b));
    assert_eq!(state.snap.tabs.len(), 2);
    assert!(state.close_tab(a));
    assert_eq!(state.snap.active_id, Some(c));
    assert_eq!(state.snap.tabs.len(), 1);

    assert!(state.close_tab(c));
    assert!(state.snap.tabs.is_empty());
    assert_eq!(state.snap.active_id, None);
    assert_eq!(state.snap.active_url, "");
    assert!(!state.close_tab(999));
}

#[test]
fn headless_run_times_every_operation_without_a_window() {
    let r = headless::run(16, 3);
    assert_eq!(r.tabs, 16);
    assert_eq!(r.iters, 3);
    assert_eq!(r.layout.ops, 3);
    assert_eq!(r.draw.ops, 3);
    assert_eq!(r.open.ops, 16);
    assert_eq!(r.switch.ops, 16);
    assert_eq!(r.close.ops, 16);
    assert!(r.draw.commands > 0);
    assert!(r.open.commands > 0);
    assert!(r.switch.commands > 0);
    assert!(r.close.commands > 0);
    assert!(r.layout.checksum != r.draw.checksum);
}

#[test]
fn cli_runs_headless_and_prints_every_operation() {
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_godri-chrome"));
    cmd.args(["--tabs", "8", "--iters", "2"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().expect("run headless CLI");
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8_lossy(&out.stdout);
    for name in ["layout", "draw", "open", "switch", "close"] {
        assert!(text.contains(name), "missing {name} in: {text}");
    }
}
