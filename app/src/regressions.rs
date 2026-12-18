//! Regression tests for bugs found in the playtests and action measurements.
//!
//! Most product regressions live next to the code they cover (jumplist ownership,
//! history retitle fallback, Servo attachment fallback, popup target, page-menu
//! probe, startup key hints). Tests whose fix is still in batch 6
//! (`ses_godri_mgr_integ6`) are marked `#[ignore]` with the reason so the suite
//! stays green until that batch lands and do not edit its source files.

/// PG-12 cosmetic filter: the injected stylesheet IIFE had a doubled closing
/// brace, making ExecuteScript silently fail and leave `##.selector` rules inactive.
#[test]
#[ignore = "fix in batch 6 (ses_godri_mgr_integ6): cosmetic.rs inject_script closing brace"]
fn cosmetic_inject_script_is_valid_iife() {
    let script = crate::cosmetic::inject_script(1, ".ad-banner{display:none!important}");
    assert!(script.ends_with(";d[k]=s;}catch(e){}})()"), "{script}");
    assert!(!script.contains("}}catch"), "{script}");
}

/// Servo 0.8 panics with `RefCell already borrowed` at servo.rs:1244 when the
/// ads cosmetic second pass evaluates JavaScript from inside an evaluation
/// callback. The fix (deferring the second pass to the end of the spin) is in
/// batch 6; the end-to-end check runs through
/// `bench/regressions.ps1 -IncludePending -Suite auto`.
#[test]
#[ignore = "Servo RefCell panic at servo.rs:1244 with adblock=ads; fix in batch 6 (ses_godri_mgr_integ6, servo_engine.rs)"]
fn servo_adblock_ads_cosmetic_second_pass_does_not_panic() {
    // marker kept so `cargo test -- --ignored` lists the pending regression
    // until batch 6 lands, when the ignored e2e case is enabled too.
}
