//! Batch 5 (owner, 2026-12-09): sorting by Priority or Difficulty puts the
//! highest level first across In Progress and Ready together; Completed
//! stays below. Newest and Custom keep the three work-status groups.

mod support;
use support::*;

use std::collections::HashSet;

use tasknotes_core::tasks::{
    ChangeTask, CreateTask, Difficulty, Priority, SortMode, Task, TaskQuery, TaskStore, WorkStatus,
};

fn store_at(path: &TestDb) -> TaskStore {
    open(path).expect("open isolated synthetic Tasknotes DB")
}

fn make(
    store: &TaskStore,
    title: &str,
    status: WorkStatus,
    priority: Priority,
    difficulty: Option<Difficulty>,
) -> Task {
    let created = store
        .create_task(CreateTask {
            title: title.into(),
            description: String::new(),
        })
        .unwrap();
    let progress = match status {
        WorkStatus::Ready => None,
        WorkStatus::InProgress => Some(40),
        WorkStatus::Completed => Some(100),
    };
    store
        .change_task(ChangeTask {
            id: created.id,
            expected_revision: created.revision,
            priority: Some(priority),
            progress,
            difficulty: Some(difficulty),
            ..Default::default()
        })
        .unwrap()
}

fn titles(store: &TaskStore, sort: SortMode, page: u32) -> Vec<String> {
    let query = TaskQuery {
        sort,
        ..TaskQuery::default()
    };
    let mut seen = Vec::new();
    let mut cursor = None;
    for pages in 1.. {
        assert!(pages <= 100, "paging did not terminate");
        let next = store.query_tasks(&query, page, cursor.as_deref()).unwrap();
        seen.extend(next.items.into_iter().map(|task| task.title));
        match next.next_cursor {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    seen
}

/// Six Tasks, oldest first. Each is a second newer than the one before:
/// two made within one millisecond would tie on `created_at` and fall back
/// to their random ids, which made `Newest` fail now and then.
fn sample(db: &TestDb, store: &TaskStore) {
    use Difficulty::*;
    use Priority::*;
    use WorkStatus::*;
    let made = [
        make(store, "Done very high", Completed, VeryHigh, Some(VeryHard)),
        make(store, "Started low", InProgress, Low, Some(Easy)),
        make(store, "Ready very high", Ready, VeryHigh, Some(Hard)),
        make(store, "Ready high", Ready, High, Some(VeryHard)),
        make(
            store,
            "Started very high",
            InProgress,
            VeryHigh,
            Some(VeryEasy),
        ),
        make(store, "Ready low, newer", Ready, Low, None),
    ];
    let conn = sql(db).unwrap();
    for (n, task) in made.iter().enumerate() {
        conn.execute(
            "UPDATE tasks SET created_at = ?1 WHERE id = ?2",
            params![1_000_000 + 1_000 * n as i64, task.id],
        )
        .unwrap();
    }
}

#[test]
fn priority_puts_very_high_first_whatever_the_unfinished_status() {
    let dir = TestDb::new();
    let store = store_at(&dir);
    sample(&dir, &store);
    let expected = vec![
        // In Progress before Ready at the same level, then the newest.
        "Started very high",
        "Ready very high",
        "Ready high",
        "Started low",
        "Ready low, newer",
        "Done very high",
    ];
    for page in [1, 2, 50] {
        assert_eq!(
            titles(&store, SortMode::Priority, page),
            expected,
            "page {page}"
        );
    }
}

#[test]
fn difficulty_puts_very_hard_first_whatever_the_unfinished_status() {
    let dir = TestDb::new();
    let store = store_at(&dir);
    sample(&dir, &store);
    let expected = vec![
        "Ready high",
        "Ready very high",
        "Started low",
        "Started very high",
        // No Difficulty last among the unfinished.
        "Ready low, newer",
        "Done very high",
    ];
    for page in [1, 3, 50] {
        assert_eq!(
            titles(&store, SortMode::Difficulty, page),
            expected,
            "page {page}"
        );
    }
}

#[test]
fn newest_keeps_the_three_groups() {
    let dir = TestDb::new();
    let store = store_at(&dir);
    sample(&dir, &store);
    assert_eq!(
        titles(&store, SortMode::Newest, 2),
        vec![
            "Started very high",
            "Started low",
            "Ready low, newer",
            "Ready high",
            "Ready very high",
            "Done very high",
        ]
    );
}

#[test]
fn mixed_pages_never_repeat_or_skip() {
    let dir = TestDb::new();
    let store = store_at(&dir);
    let statuses = [
        WorkStatus::Ready,
        WorkStatus::InProgress,
        WorkStatus::Completed,
    ];
    let priorities = [Priority::Low, Priority::High, Priority::VeryHigh];
    let mut all = HashSet::new();
    for n in 0..90 {
        let task = make(
            &store,
            &format!("Synthetic {n}"),
            statuses[n % 3],
            priorities[(n / 3) % 3],
            Difficulty::ALL.get(n % 6).copied(), // the sixth is No Difficulty
        );
        all.insert(task.id);
    }
    for sort in [SortMode::Priority, SortMode::Difficulty] {
        let query = TaskQuery {
            sort,
            ..TaskQuery::default()
        };
        let mut seen = Vec::new();
        let mut cursor = None;
        for pages in 1.. {
            assert!(pages <= 50, "paging did not terminate");
            let page = store.query_tasks(&query, 7, cursor.as_deref()).unwrap();
            seen.extend(page.items);
            match page.next_cursor {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        let ids: HashSet<_> = seen.iter().map(|task| task.id.clone()).collect();
        assert_eq!(ids.len(), seen.len(), "{sort:?}: no Task repeats");
        assert_eq!(ids, all, "{sort:?}: none skipped");
        let key = |task: &Task| {
            let level = match sort {
                SortMode::Priority => Priority::ALL
                    .iter()
                    .position(|level| *level == task.priority)
                    .unwrap() as i64,
                _ => task.difficulty.map_or(0, |level| {
                    Difficulty::ALL.iter().position(|d| *d == level).unwrap() as i64 + 1
                }),
            };
            let status = match task.status {
                WorkStatus::InProgress => 0,
                WorkStatus::Ready => 1,
                WorkStatus::Completed => 2,
            };
            ((status == 2) as i64, -level, status)
        };
        assert!(
            seen.windows(2).all(|pair| key(&pair[0]) <= key(&pair[1])),
            "{sort:?}: unfinished by level, then Completed"
        );
    }
}
