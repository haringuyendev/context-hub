//! Port of tests/plugin-action-line.test.ts
#[macro_use]
mod common;

use ctxhub_core::error_line::error_line_of;
use std::path::Path;

hook_cases!(
    a_decision_about_the_folder_gives_one_line_under_the_file_hints_cap_on_the_first_touch,
    a_rejected_item_about_the_folder_shows_as_an_avoid_line,
    two_earlier_sessions_that_edited_the_file_and_ran_a_passing_test_give_that_test_command,
    a_file_with_nothing_specific_gives_no_line,
    the_same_line_is_not_shown_twice_in_a_session,
    an_error_stored_from_one_session_is_offered_in_another_through_the_real_hook_path,
    after_a_failing_command_the_fix_command_from_an_earlier_session_is_offered,
    a_force_push_hard_reset_or_recursive_delete_is_never_offered,
    a_hub_that_does_not_know_the_error_an_interrupt_and_an_exit_code_alone_add_nothing,
    a_hub_slower_than_150_ms_adds_nothing_and_the_hook_still_returns_in_time,
);

#[test]
fn error_line_of_drops_the_exit_code_generic_lines_and_stack_frames() {
    assert_eq!(error_line_of("Exit code 2\nerror CS0246: type not found\nBuild FAILED.").as_deref(), Some("error CS0246: type not found"));
    assert_eq!(error_line_of("Exit code 1"), None);
    assert_eq!(error_line_of("Command failed"), None);
    assert_eq!(error_line_of("Exit code 1\nsome output\nmore output").as_deref(), Some("more output"));
    assert_eq!(error_line_of("TypeError: x is not a function\n    at Foo.Bar (/src/a.js:3:9)\n    at run (/src/b.js:1:1)").as_deref(), Some("TypeError: x is not a function"));
    assert_eq!(error_line_of("npm ERR! code ELIFECYCLE\nnpm ERR! errno 1"), None);
    assert_eq!(error_line_of("   at Foo.Bar() in /src/a.cs:line 12"), None);
}

/// Task 20 review item (c): the plugin and the hub now call one function (ctxhub_core::error_line), so "one rule" is by construction;
/// the hub side (store handoff/hint) re-exports it privately, so only the one function is exercised; this keeps the TS case's seven inputs and, while the TS copies exist, their byte identity.
#[test]
fn the_plugin_and_the_hub_pick_the_error_line_with_one_rule() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    if let (Ok(plugin), Ok(server)) = (std::fs::read_to_string(root.join("plugin/core/error-line.ts")), std::fs::read_to_string(root.join("src/error-line.ts"))) {
        assert_eq!(server, plugin); // a byte-identical copy
    }
    let long = "x".repeat(900);
    let cases: [(&str, Option<&str>); 7] = [
        ("Exit code 2\nerror CS0246: x\nBuild FAILED.", Some("error CS0246: x")),
        ("Exit code 1", None),
        ("a\nb", Some("b")),
        ("TypeError: q\n  at f (/a.js:1:1)", Some("TypeError: q")),
        ("npm ERR! code X", None),
        (&long, Some(&long[..300])),
        ("lỗi: không tìm thấy\nExit code 4", Some("lỗi: không tìm thấy")),
    ];
    for (out, want) in cases {
        assert_eq!(error_line_of(out).as_deref(), want);
    }
}
