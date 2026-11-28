//! Port of tests/plugin-multi-repo.test.ts
#[macro_use]
mod common;

use common::{init_repo, put};
use ctxhub_plugin::repo::repo_root_of;

hook_cases!(
    a_session_in_the_parent_folder_journals_each_edit_in_the_repo_that_holds_the_file,
    the_first_touch_of_another_repo_injects_its_state_block_once,
    the_state_block_and_the_file_hint_come_together_on_a_first_touch_each_within_its_cap,
    a_file_in_a_nested_repo_belongs_to_the_nested_repo_not_to_the_enrolled_parent,
    a_file_outside_every_known_root_prints_nothing_and_writes_nothing,
    prompt_recall_in_the_parent_folder_searches_the_last_touched_repo_and_nothing_before_any_touch,
    a_state_block_whose_fetch_failed_comes_on_a_later_touch_at_most_one_try_a_minute,
    with_the_hub_down_a_repo_never_resolved_is_not_silenced_and_a_cached_repo_still_journals,
    a_session_opened_inside_a_repo_behaves_as_before,
    one_stop_asks_once_for_two_repos_and_names_both_note_files,
    both_notes_are_submitted_on_the_next_stop_each_with_its_own_files_only,
    two_checkouts_of_one_origin_on_different_branches_each_keep_their_note_a_new_session_in_each_sees_its_own,
    a_parent_folder_session_that_edits_the_main_repo_and_its_worktree_files_two_notes_on_two_branches_of_one_repo,
    a_seventh_touched_repo_waits_one_stop_handles_five_repos_newest_first,
    five_repos_that_were_only_read_do_not_push_out_the_repo_that_was_edited,
    a_note_file_written_for_a_repo_outside_the_five_named_ones_is_still_collected_on_the_next_stop,
    a_sixth_repo_with_un_noted_work_is_asked_about_on_a_later_stop,
    a_repo_asked_less_than_30_minutes_ago_takes_no_slot,
    session_end_submits_one_auto_note_per_touched_repo,
    a_stop_in_a_session_that_touched_nothing_asks_nothing,
    the_work_note_ask_for_two_repos_and_the_ba_ask_give_one_block,
    hub_down_the_stop_hook_exits_0_with_empty_stdout_in_under_2_s_with_five_touched_repos,
);

#[test]
fn repo_root_of_finds_the_nearest_root_nested_repo_folder_root_none() {
    let dir = tempfile::tempdir().unwrap();
    let parent = std::fs::canonicalize(dir.path()).unwrap();
    let his = parent.join("his");
    std::fs::create_dir_all(&his).unwrap();
    init_repo(&his, Some("git@example.com:org/his.git"));
    std::fs::create_dir_all(his.join("inner").join(".git")).unwrap();
    std::fs::create_dir_all(his.join("inner").join("src")).unwrap();
    assert_eq!(repo_root_of(&his.join("inner").join("src").join("x.cs")), Some(his.join("inner")));
    assert_eq!(repo_root_of(&his.join("src").join("a.cs")), Some(his.clone())); // a directory that does not exist yet
    let folder = parent.join("docs");
    put(&folder, ".ctxhub/repo.json", "{}");
    assert_eq!(repo_root_of(&folder.join("a").join("b.txt")), Some(folder));
    assert_eq!(repo_root_of(&parent.join("loose.txt")), None);
}
