//! Shared by the tests that fake an older database from a new one.

/// What schema v29 (`schema_meta`) and v30 (the change feed) added: a
/// fixture runs it before setting an older `user_version`, because a file
/// from before them has none of it.
pub const BEFORE_V29: &str = "
     DROP TABLE IF EXISTS schema_meta;
     DROP TABLE IF EXISTS feed_state;
     DROP TABLE IF EXISTS change_feed;
     DROP TABLE IF EXISTS feed_capture;
     DROP TABLE IF EXISTS command_results;
     DROP TRIGGER IF EXISTS feed_lists_insert;
     DROP TRIGGER IF EXISTS feed_lists_update;
     DROP TRIGGER IF EXISTS feed_lists_delete;
     DROP TRIGGER IF EXISTS feed_note_folders_insert;
     DROP TRIGGER IF EXISTS feed_note_folders_update;
     DROP TRIGGER IF EXISTS feed_note_folders_delete;
     DROP TRIGGER IF EXISTS feed_tags_insert;
     DROP TRIGGER IF EXISTS feed_tags_update;
     DROP TRIGGER IF EXISTS feed_tags_delete;
     DROP TRIGGER IF EXISTS feed_tasks_insert;
     DROP TRIGGER IF EXISTS feed_tasks_update;
     DROP TRIGGER IF EXISTS feed_tasks_delete;
     DROP TRIGGER IF EXISTS feed_notes_insert;
     DROP TRIGGER IF EXISTS feed_notes_update;
     DROP TRIGGER IF EXISTS feed_notes_delete;
     DROP TRIGGER IF EXISTS feed_task_list_links_insert;
     DROP TRIGGER IF EXISTS feed_task_list_links_update;
     DROP TRIGGER IF EXISTS feed_task_list_links_delete;
     DROP TRIGGER IF EXISTS feed_task_tags_insert;
     DROP TRIGGER IF EXISTS feed_task_tags_update;
     DROP TRIGGER IF EXISTS feed_task_tags_delete;
     DROP TRIGGER IF EXISTS feed_task_note_links_insert;
     DROP TRIGGER IF EXISTS feed_task_note_links_update;
     DROP TRIGGER IF EXISTS feed_task_note_links_delete;
     DROP TRIGGER IF EXISTS feed_task_subtasks_insert;
     DROP TRIGGER IF EXISTS feed_task_subtasks_update;
     DROP TRIGGER IF EXISTS feed_task_subtasks_delete;
     DROP TRIGGER IF EXISTS feed_task_images_insert;
     DROP TRIGGER IF EXISTS feed_task_images_update;
     DROP TRIGGER IF EXISTS feed_task_images_delete;
     DROP TRIGGER IF EXISTS feed_progress_entries_insert;
     DROP TRIGGER IF EXISTS feed_progress_entries_update;
     DROP TRIGGER IF EXISTS feed_progress_entries_delete;
     DROP TRIGGER IF EXISTS feed_pomodoro_sessions_insert;
     DROP TRIGGER IF EXISTS feed_pomodoro_sessions_update;
     DROP TRIGGER IF EXISTS feed_pomodoro_sessions_delete;
     DROP TRIGGER IF EXISTS feed_bulk_requests_insert;
     DROP TRIGGER IF EXISTS feed_bulk_requests_update;
     DROP TRIGGER IF EXISTS feed_bulk_requests_delete;
     DROP TRIGGER IF EXISTS feed_audit_entries_insert;
     DROP TRIGGER IF EXISTS feed_audit_entries_update;
     DROP TRIGGER IF EXISTS feed_audit_entries_delete;
     DROP TRIGGER IF EXISTS feed_retired_revisions_insert;
     DROP TRIGGER IF EXISTS feed_retired_revisions_update;
     DROP TRIGGER IF EXISTS feed_retired_revisions_delete;
     DROP TRIGGER IF EXISTS feed_view_sorts_insert;
     DROP TRIGGER IF EXISTS feed_view_sorts_update;
     DROP TRIGGER IF EXISTS feed_view_sorts_delete;
";
