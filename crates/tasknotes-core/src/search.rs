use std::collections::BTreeMap;

use rusqlite::{Transaction, params, params_from_iter, types::Value};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::tasks::{
    COLUMN_COUNT, COLUMNS, Difficulty, DifficultyFilter, Priority, SortMode, TaskError, TaskPage,
    TaskStore, TaskView, WorkStatus, read_task,
};

/// Whether a query looks at active Tasks or only at Removed ones (ADR-0002).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskScope {
    #[default]
    Active,
    Removed,
}

/// Every Task listing goes through this one query: search text, filters,
/// scope and sort. Newest and Custom keep the work-status groups In Progress
/// → Ready → Completed; Priority and Difficulty mix In Progress and Ready and
/// keep Completed below (owner, batch 5, 2026-12-09; ADR 0014).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TaskQuery {
    pub text: String,
    pub status: Option<WorkStatus>,
    pub priority: Option<Priority>,
    /// `None` is Any Difficulty: no filter.
    pub difficulty: Option<DifficultyFilter>,
    /// `Some(true)` keeps only Won't Do Tasks, `Some(false)` only the others;
    /// `None` keeps both.
    pub wont_do: Option<bool>,
    pub tag: Option<String>,
    pub view: TaskView,
    pub scope: TaskScope,
    pub sort: SortMode,
    /// Narrow the query to one Task, to ask whether it matches the rest.
    pub task_id: Option<String>,
    /// Leave Completed Tasks (Won't Do included) out: a view's Hide Completed.
    pub hide_completed: bool,
}

const MAX_SEARCH_WORDS: usize = 16;

pub(crate) const STATUS_RANK: &str =
    "CASE status WHEN 'in_progress' THEN 0 WHEN 'ready' THEN 1 ELSE 2 END";
/// Unfinished (In Progress or Ready) before Completed: the only group the
/// Priority and Difficulty sorts keep. Must match the v28 indexes.
pub(crate) const DONE_RANK: &str = "CASE status WHEN 'completed' THEN 1 ELSE 0 END";
const PRIORITY_RANK: &str = "CASE priority WHEN 'very_high' THEN 5 WHEN 'high' THEN 4 WHEN 'medium' THEN 3 WHEN 'low' THEN 2 ELSE 1 END";
/// Must match the v28 index expression and `Difficulty::rank`; the tests
/// below check both.
const DIFFICULTY_RANK: &str =
    "CASE difficulty WHEN 'very_hard' THEN 5 WHEN 'hard' THEN 4 WHEN 'medium' THEN 3
               WHEN 'easy' THEN 2 WHEN 'very_easy' THEN 1 ELSE 0 END";
const TOKENIZER: &str = "tokenize='unicode61 remove_diacritics 2'";

/// The value a sort ranks each Task by, read as `sort_rank`.
const fn rank_expr(sort: SortMode) -> &'static str {
    match sort {
        SortMode::Priority => PRIORITY_RANK,
        SortMode::Difficulty => DIFFICULTY_RANK,
        SortMode::Newest => "0",
        SortMode::Custom => "position",
    }
}

/// Rows of `tasks` matching `filter`, each with `columns`, its `status_rank`
/// and its `sort_rank` under `sort`: what `order_by` sorts. A page of Tasks
/// and the start of a Custom Order from the order on screen both read this,
/// so the two cannot drift apart.
pub(crate) fn ranked(sort: SortMode, columns: &str, filter: &str) -> String {
    ranked_by(rank_expr(sort), columns, filter)
}

/// `ranked` with the sort's rank given as SQL: in one List's Custom Order a
/// Task also shown there ranks by its place in that List (batch 4).
pub(crate) fn ranked_by(rank: &str, columns: &str, filter: &str) -> String {
    format!(
        "SELECT {columns}, {DONE_RANK} AS done_rank, {STATUS_RANK} AS status_rank,
         {rank} AS sort_rank FROM tasks WHERE {filter}"
    )
}

/// How `sort` orders `ranked` rows, the id settling ties. Newest and Custom:
/// In Progress → Ready → Completed first, then the sort. Priority and
/// Difficulty: unfinished before Completed, then the level, highest first,
/// then In Progress before Ready at the same level, then the newest (owner,
/// batch 5). Newest has no `sort_rank` key: a constant one makes SQLite build
/// a temporary B-tree instead of reading the index.
pub(crate) const fn order_by(sort: SortMode) -> &'static str {
    match sort {
        SortMode::Newest => "status_rank ASC, created_at DESC, id DESC",
        SortMode::Custom => "status_rank ASC, sort_rank ASC, id ASC",
        SortMode::Priority | SortMode::Difficulty => {
            "done_rank ASC, sort_rank DESC, status_rank ASC, created_at DESC, id DESC"
        }
    }
}

/// Schema v28 (owner, batch 5): the Priority and Difficulty sorts read
/// unfinished Tasks by level across In Progress and Ready, so their indexes
/// lead with `DONE_RANK` and keep `STATUS_RANK` as the tie-break. The old
/// group-first indexes serve nothing any more and go.
pub(crate) fn migrate_v28(migration: &Transaction) -> Result<(), TaskError> {
    migration.execute_batch(&format!(
        "DROP INDEX IF EXISTS tasks_status_priority_order;
         DROP INDEX IF EXISTS tasks_status_difficulty_order;
         CREATE INDEX IF NOT EXISTS tasks_open_priority_order ON tasks (
             {DONE_RANK} ASC, {PRIORITY_RANK} DESC, {STATUS_RANK} ASC,
             created_at DESC, id DESC
         );
         CREATE INDEX IF NOT EXISTS tasks_open_difficulty_order ON tasks (
             {DONE_RANK} ASC, {DIFFICULTY_RANK} DESC, {STATUS_RANK} ASC,
             created_at DESC, id DESC
         );
         PRAGMA user_version = 28;"
    ))?;
    Ok(())
}

/// Schema v5: the Task Removed disposition plus FTS5 indexes kept in sync by
/// triggers, so every writer of this SQLite file maintains them.
pub(crate) fn migrate_v5(migration: &Transaction) -> Result<(), TaskError> {
    migration.execute_batch(&format!(
        "ALTER TABLE tasks ADD COLUMN removed_at INTEGER;
         CREATE VIRTUAL TABLE task_fields_fts USING fts5(title, description, next_step, {TOKENIZER});
         CREATE VIRTUAL TABLE progress_fts USING fts5(note, next_step, task_rowid UNINDEXED, {TOKENIZER});
         INSERT INTO task_fields_fts(rowid, title, description, next_step)
           SELECT rowid, title, description, next_step FROM tasks;
         INSERT INTO progress_fts(rowid, note, next_step, task_rowid)
           SELECT p.sequence, p.note, p.next_step, t.rowid
           FROM progress_entries p JOIN tasks t ON t.id = p.task_id
           WHERE p.note <> '' OR p.next_step <> '';
         CREATE TRIGGER tasks_fts_insert AFTER INSERT ON tasks BEGIN
           INSERT INTO task_fields_fts(rowid, title, description, next_step)
           VALUES (new.rowid, new.title, new.description, new.next_step);
         END;
         CREATE TRIGGER tasks_fts_update AFTER UPDATE OF title, description, next_step ON tasks BEGIN
           DELETE FROM task_fields_fts WHERE rowid = old.rowid;
           INSERT INTO task_fields_fts(rowid, title, description, next_step)
           VALUES (new.rowid, new.title, new.description, new.next_step);
         END;
         CREATE TRIGGER tasks_fts_delete AFTER DELETE ON tasks BEGIN
           DELETE FROM task_fields_fts WHERE rowid = old.rowid;
         END;
         CREATE TRIGGER progress_fts_insert AFTER INSERT ON progress_entries
           WHEN new.note <> '' OR new.next_step <> '' BEGIN
           INSERT INTO progress_fts(rowid, note, next_step, task_rowid)
           VALUES (new.sequence, new.note, new.next_step,
                   (SELECT rowid FROM tasks WHERE id = new.task_id));
         END;
         PRAGMA user_version = 5;"
    ))?;
    Ok(())
}

/// Split user text into plain words. Each becomes a quoted prefix term, so the
/// input can never reach FTS5 query syntax. Extra words are refused rather than
/// dropped, so a result never silently ignores part of the search.
pub(crate) fn search_terms(text: &str) -> Result<Vec<String>, TaskError> {
    let terms: Vec<_> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| format!("\"{word}\"*"))
        .collect();
    if terms.len() > MAX_SEARCH_WORDS {
        return Err(TaskError::TooManySearchWords);
    }
    Ok(terms)
}

/// A `version|time|id` keyset cursor, as the Removed view and link lists
/// hand out; anything else is `invalid`.
pub(crate) fn parse_time_id_cursor(
    value: &str,
    version: &str,
    invalid: TaskError,
) -> Result<(i64, String), TaskError> {
    let mut fields = value.split('|');
    match (fields.next(), fields.next(), fields.next(), fields.next()) {
        (Some(v), Some(time), Some(id), None) if v == version && Uuid::parse_str(id).is_ok() => {
            match time.parse() {
                Ok(time) => Ok((time, id.to_owned())),
                Err(_) => Err(invalid),
            }
        }
        _ => Err(invalid),
    }
}

/// FNV-1a: binds a cursor to the exact query that produced it.
pub(crate) fn fingerprint(parts: &[&str]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in parts.join("\u{0}").bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

struct After {
    status: i64,
    /// The Priority or Difficulty rank of the sort, or the Custom Order
    /// position; 0 under Newest.
    rank: i64,
    time: i64,
    id: String,
}

fn parse_cursor(value: &str, key: &str, sort: SortMode) -> Result<After, TaskError> {
    let fields: Vec<_> = value.split('|').collect();
    if fields.len() != 6 || fields[0] != "v4" || fields[1] != key {
        return Err(TaskError::InvalidCursor);
    }
    let number = |text: &str| text.parse::<i64>().map_err(|_| TaskError::InvalidCursor);
    let after = After {
        status: number(fields[2])?,
        rank: number(fields[3])?,
        time: number(fields[4])?,
        id: fields[5].to_owned(),
    };
    if !(0..=2).contains(&after.status)
        || !match sort {
            SortMode::Priority => (1..=5).contains(&after.rank),
            SortMode::Difficulty => (0..=5).contains(&after.rank),
            SortMode::Newest => after.rank == 0,
            SortMode::Custom => true,
        }
        || after.time < 0
        || Uuid::parse_str(&after.id).is_err()
    {
        return Err(TaskError::InvalidCursor);
    }
    Ok(after)
}

/// How many unfinished Tasks (Ready or In Progress) each place holds, the
/// numbers beside the sidebar's folders (batch 3, Q45). Completed, Won't Do
/// and Removed never count, as in every view; a List counts only its own
/// Tasks, never those of the Lists inside it (GLOSSARY "List").
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnfinishedCounts {
    /// Every unfinished Task not in Removed: All tasks.
    pub all: i64,
    pub inbox: i64,
    /// By List id; a List with none is left out.
    pub lists: BTreeMap<String, i64>,
}

impl TaskStore {
    /// [`UnfinishedCounts`] in one grouped count: SQLite counts the visible
    /// rows, and only the numbers come back, never a Task.
    pub fn unfinished_counts(&self) -> Result<UnfinishedCounts, TaskError> {
        let conn = self.connect()?;
        let mut stmt = conn.prepare(concat!(
            "SELECT tasks.list_id, COUNT(*) FROM tasks WHERE ",
            task_visible!("tasks"),
            " AND tasks.status IN ('ready', 'in_progress') GROUP BY tasks.list_id"
        ))?;
        let mut counts = UnfinishedCounts::default();
        // A Task also shown in a List counts there too, and once in All tasks.
        let mut also = conn.prepare(concat!(
            "SELECT k.list_id, COUNT(*) FROM task_list_links k JOIN tasks ON tasks.id = k.task_id
             WHERE k.unlinked_at IS NULL AND tasks.list_id IS NOT k.list_id AND ",
            task_visible!("tasks"),
            " AND tasks.status IN ('ready', 'in_progress') GROUP BY k.list_id"
        ))?;
        let also: Vec<(String, i64)> = also
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let count: i64 = row.get(1)?;
            counts.all += count;
            match row.get::<_, Option<String>>(0)? {
                None => counts.inbox = count,
                Some(list_id) => {
                    counts.lists.insert(list_id, count);
                }
            }
        }
        for (list_id, count) in also {
            *counts.lists.entry(list_id).or_default() += count;
        }
        Ok(counts)
    }

    /// How many Tasks match `query` (its sort and cursor aside): what a
    /// view's "Show Completed (N)" says, counted by SQLite.
    pub fn count_tasks(&self, query: &TaskQuery) -> Result<i64, TaskError> {
        let terms = search_terms(&query.text)?;
        let tag_fold = query
            .tag
            .as_deref()
            .map(|tag| crate::organization::tag_fold(tag.trim()));
        let mut values = Vec::new();
        let conn = self.connect()?;
        let also = shows_others(&conn, &query.view)?;
        let filters = where_filters(query, terms, tag_fold, also, &mut values);
        if let (TaskScope::Active, TaskView::List(id)) = (query.scope, &query.view) {
            crate::organization::require_active_list(&conn, id)?;
        }
        let sql = format!("SELECT COUNT(*) FROM tasks WHERE {}", filters.join(" AND "));
        Ok(conn.query_row(&sql, params_from_iter(values), |row| row.get(0))?)
    }

    /// Bounded keyset page over one query. A cursor is valid only for the
    /// query that produced it, so pages never repeat or skip across queries.
    pub fn query_tasks(
        &self,
        query: &TaskQuery,
        limit: u32,
        cursor: Option<&str>,
    ) -> Result<TaskPage, TaskError> {
        if !(1..=100).contains(&limit) {
            return Err(TaskError::InvalidPageSize);
        }
        let terms = search_terms(&query.text)?;
        let tag_fold = query
            .tag
            .as_deref()
            .map(|tag| crate::organization::tag_fold(tag.trim()));
        let sort = query.sort;
        if sort == SortMode::Custom && query.view == TaskView::All {
            return Err(TaskError::CustomOrderNeedsOneList);
        }
        let key = fingerprint(&[
            sort.as_cursor(),
            &query.view.cursor_key(),
            match query.scope {
                TaskScope::Active => "active",
                TaskScope::Removed => "removed",
            },
            query.status.map_or("", WorkStatus::as_sql),
            query.priority.map_or("", Priority::as_sql),
            query.difficulty.map_or("", DifficultyFilter::as_name),
            match query.wont_do {
                None => "",
                Some(true) => "wont_do",
                Some(false) => "not_wont_do",
            },
            tag_fold.as_deref().unwrap_or(""),
            &terms.join(" "),
            query.task_id.as_deref().unwrap_or(""),
            if query.hide_completed {
                "hide_completed"
            } else {
                ""
            },
        ]);
        let after = cursor
            .map(|value| parse_cursor(value, &key, sort))
            .transpose()?;

        let conn = self.connect()?;
        let also = shows_others(&conn, &query.view)?;
        let (sql, values) = page_sql(query, terms, tag_fold, also, after.as_ref(), limit);

        if let (TaskScope::Active, TaskView::List(id)) = (query.scope, &query.view) {
            crate::organization::require_active_list(&conn, id)?;
        }
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(values))?;
        let mut items = Vec::with_capacity(limit as usize + 1);
        let mut positions = Vec::with_capacity(limit as usize + 1);
        while let Some(row) = rows.next()? {
            items.push(read_task(row)?);
            positions.push(row.get::<_, i64>(COLUMN_COUNT)?);
        }
        drop(rows);
        drop(stmt);
        crate::tasks::hydrate(&conn, &mut items)?;

        let next_cursor = if items.len() > limit as usize {
            items.pop();
            items.last().map(|task| {
                let rank = match sort {
                    SortMode::Priority => task.priority.rank(),
                    SortMode::Difficulty => Difficulty::rank(task.difficulty),
                    SortMode::Newest => 0,
                    // A Task carries no position; the query read it.
                    SortMode::Custom => positions[items.len() - 1],
                };
                // Custom Order ties fall back to the id alone.
                let time = if sort == SortMode::Custom {
                    0
                } else {
                    task.created_at
                };
                format!("v4|{key}|{}|{rank}|{time}|{}", task.status.rank(), task.id)
            })
        } else {
            None
        };
        Ok(TaskPage { items, next_cursor })
    }
}

/// The filters every Task query applies (scope, view, fields, words), each
/// binding its values into `values`: a page and a count share them, so the
/// two cannot drift apart.
/// Whether the List `view` names shows a Task of another List (batch 4).
fn shows_others(conn: &rusqlite::Connection, view: &TaskView) -> Result<bool, TaskError> {
    let TaskView::List(id) = view else {
        return Ok(false);
    };
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM task_list_links WHERE list_id = ?1 AND unlinked_at IS NULL)",
        params![id],
        |row| row.get(0),
    )?)
}

fn where_filters(
    query: &TaskQuery,
    terms: Vec<String>,
    tag_fold: Option<String>,
    also: bool,
    values: &mut Vec<Value>,
) -> Vec<String> {
    let mut bind = |value: Value| {
        values.push(value);
        format!("?{}", values.len())
    };
    let mut filters = vec![match query.scope {
        TaskScope::Active => task_visible!("tasks").to_owned(),
        TaskScope::Removed => "tasks.removed_at IS NOT NULL".to_owned(),
    }];
    match &query.view {
        TaskView::All => {}
        TaskView::Inbox => filters.push("tasks.list_id IS NULL".to_owned()),
        // Its own List, or one it is also shown in (batch 4). A List that
        // shows no other List's Task keeps the plain filter its index serves.
        TaskView::List(id) => {
            let list = bind(Value::Text(id.clone()));
            filters.push(if also {
                crate::also_in::in_list_sql("tasks", &list)
            } else {
                format!("tasks.list_id = {list}")
            });
        }
    }
    if let Some(id) = &query.task_id {
        filters.push(format!("tasks.id = {}", bind(Value::Text(id.clone()))));
    }
    if let Some(status) = query.status {
        filters.push(format!(
            "status = {}",
            bind(Value::Text(status.as_sql().into()))
        ));
    }
    if let Some(priority) = query.priority {
        filters.push(format!(
            "priority = {}",
            bind(Value::Text(priority.as_sql().into()))
        ));
    }
    match query.difficulty {
        None => {}
        Some(DifficultyFilter::NoDifficulty) => filters.push("difficulty IS NULL".to_owned()),
        Some(DifficultyFilter::Is(difficulty)) => filters.push(format!(
            "difficulty = {}",
            bind(Value::Text(difficulty.as_sql().into()))
        )),
    }
    if let Some(wont_do) = query.wont_do {
        filters.push(format!("wont_do = {}", i64::from(wont_do)));
    }
    if let Some(fold) = tag_fold {
        filters.push(format!(
            "EXISTS (SELECT 1 FROM task_tags tt JOIN tags t ON t.name = tt.tag_name
               WHERE tt.task_id = tasks.id AND t.fold = {})",
            bind(Value::Text(fold))
        ));
    }
    // Every word must match the Task's fields or any of its Progress Entries.
    for term in terms {
        let term = bind(Value::Text(term));
        filters.push(format!(
            "(tasks.rowid IN (SELECT rowid FROM task_fields_fts WHERE task_fields_fts MATCH {term})
              OR tasks.rowid IN (SELECT task_rowid FROM progress_fts WHERE progress_fts MATCH {term}))"
        ));
    }
    if query.hide_completed {
        filters.push("tasks.status <> 'completed'".to_owned());
    }
    filters
}

/// The SQL of one page of a query, and its bound values.
fn page_sql(
    query: &TaskQuery,
    terms: Vec<String>,
    tag_fold: Option<String>,
    also: bool,
    after: Option<&After>,
    limit: u32,
) -> (String, Vec<Value>) {
    let sort = query.sort;
    let mut values: Vec<Value> = Vec::new();
    let filters = where_filters(query, terms, tag_fold, also, &mut values);
    let mut bind = |value: Value| {
        values.push(value);
        format!("?{}", values.len())
    };

    let cursor_filter = match after {
        None => "1".to_owned(),
        Some(after) => {
            let status = bind(Value::Integer(after.status));
            let time = bind(Value::Integer(after.time));
            let id = bind(Value::Text(after.id.clone()));
            if sort == SortMode::Custom {
                let rank = bind(Value::Integer(after.rank));
                format!(
                    "(status_rank > {status}
                      OR (status_rank = {status} AND sort_rank > {rank})
                      OR (status_rank = {status} AND sort_rank = {rank} AND id > {id}))"
                )
            } else if sort == SortMode::Newest {
                format!(
                    "(status_rank > {status}
                      OR (status_rank = {status} AND created_at < {time})
                      OR (status_rank = {status} AND created_at = {time} AND id < {id}))"
                )
            } else {
                let rank = bind(Value::Integer(after.rank));
                let done = bind(Value::Integer(i64::from(after.status == 2)));
                format!(
                    "(done_rank > {done}
                      OR (done_rank = {done} AND sort_rank < {rank})
                      OR (done_rank = {done} AND sort_rank = {rank} AND status_rank > {status})
                      OR (done_rank = {done} AND sort_rank = {rank} AND status_rank = {status}
                          AND created_at < {time})
                      OR (done_rank = {done} AND sort_rank = {rank} AND status_rank = {status}
                          AND created_at = {time} AND id < {id}))"
                )
            }
        }
    };
    let rank = match (&query.view, sort) {
        (TaskView::List(id), SortMode::Custom) if also => {
            let list = bind(Value::Text(id.clone()));
            crate::also_in::position_in_sql("tasks", &list)
        }
        _ => rank_expr(sort).to_owned(),
    };
    let page_size = bind(Value::Integer(i64::from(limit) + 1));
    let sql = format!(
        "WITH ranked AS ({})
         SELECT {COLUMNS}, sort_rank FROM ranked
         WHERE {cursor_filter}
         ORDER BY {}
         LIMIT {page_size}",
        ranked_by(&rank, COLUMNS, &filters.join(" AND ")),
        order_by(sort)
    );
    (sql, values)
}

#[cfg(test)]
mod difficulty_rank_tests {
    use super::*;

    fn squeeze(sql: &str) -> String {
        sql.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// `DIFFICULTY_RANK`, `Difficulty::rank` (cursors) and the v28 index
    /// expression rank alike, so they cannot drift apart unnoticed.
    #[test]
    fn the_difficulty_rank_agrees_with_difficulty_rank_and_the_v28_index() {
        let dir = tempfile::tempdir().unwrap();
        let store = TaskStore::open(&dir.path().join("t.db")).unwrap();
        let conn = store.connect().unwrap();

        let levels = std::iter::once(None).chain(Difficulty::ALL.into_iter().map(Some));
        for difficulty in levels {
            let rank: i64 = conn
                .query_row(
                    &format!("SELECT {DIFFICULTY_RANK} FROM (SELECT ?1 AS difficulty)"),
                    [difficulty.map(Difficulty::as_sql)],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(rank, Difficulty::rank(difficulty), "{difficulty:?}");
        }

        let index: String = conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE name = 'tasks_open_difficulty_order'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(
            squeeze(&index).contains(&squeeze(DIFFICULTY_RANK)),
            "{index}"
        );

        // The Difficulty sort is served by the index, with no sort of its own.
        for after in [
            None,
            Some(After {
                status: 1,
                rank: 3,
                time: 1,
                id: Uuid::nil().to_string(),
            }),
        ] {
            let query = TaskQuery {
                sort: SortMode::Difficulty,
                ..TaskQuery::default()
            };
            let (sql, values) = page_sql(&query, Vec::new(), None, false, after.as_ref(), 50);
            let mut statement = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            let plan: Vec<String> = statement
                .query_map(params_from_iter(values), |row| row.get::<_, String>(3))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            let plan = plan.join("\n");
            assert!(plan.contains("tasks_open_difficulty_order"), "{plan}");
            assert!(!plan.contains("TEMP B-TREE"), "{plan}");
        }
    }

    /// Batch 5: the Priority sort, unfinished Tasks mixed, is read from its
    /// v28 index with no sort of its own, from the start and after a cursor.
    #[test]
    fn the_priority_sort_is_served_by_its_v28_index() {
        let dir = tempfile::tempdir().unwrap();
        let store = TaskStore::open(&dir.path().join("t.db")).unwrap();
        let conn = store.connect().unwrap();
        for after in [
            None,
            Some(After {
                status: 0,
                rank: 4,
                time: 1,
                id: Uuid::nil().to_string(),
            }),
        ] {
            let query = TaskQuery {
                sort: SortMode::Priority,
                ..TaskQuery::default()
            };
            let (sql, values) = page_sql(&query, Vec::new(), None, false, after.as_ref(), 50);
            let mut statement = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            let plan: Vec<String> = statement
                .query_map(params_from_iter(values), |row| row.get::<_, String>(3))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            let plan = plan.join("\n");
            assert!(plan.contains("tasks_open_priority_order"), "{plan}");
            assert!(!plan.contains("TEMP B-TREE"), "{plan}");
        }
    }

    /// A List's Custom Order is read from its index, with no sort of its own.
    #[test]
    fn the_custom_sort_is_served_by_its_index() {
        let dir = tempfile::tempdir().unwrap();
        let store = TaskStore::open(&dir.path().join("t.db")).unwrap();
        let conn = store.connect().unwrap();
        for view in [TaskView::Inbox, TaskView::List(Uuid::nil().to_string())] {
            for after in [
                None,
                Some(After {
                    status: 1,
                    rank: -3,
                    time: 0,
                    id: Uuid::nil().to_string(),
                }),
            ] {
                let query = TaskQuery {
                    sort: SortMode::Custom,
                    view: view.clone(),
                    ..TaskQuery::default()
                };
                let (sql, values) = page_sql(&query, Vec::new(), None, false, after.as_ref(), 50);
                let mut statement = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
                let plan: Vec<String> = statement
                    .query_map(params_from_iter(values), |row| row.get::<_, String>(3))
                    .unwrap()
                    .collect::<rusqlite::Result<_>>()
                    .unwrap();
                let plan = plan.join("\n");
                assert!(plan.contains("tasks_custom_order"), "{plan}");
                assert!(!plan.contains("TEMP B-TREE"), "{plan}");
            }
        }
    }
}
