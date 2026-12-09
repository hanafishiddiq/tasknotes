//! Runs the core's widest reads once each, so the trace holds their SQL at
//! the most bound parameters a caller can reach: 16 search words with every
//! filter, Custom Order of a List with Also In, Removed search, Note search.
use tasknotes_core::notes::{NoteQuery, NoteScope};
use tasknotes_core::tasks::{CreateList, SortMode, TaskQuery, TaskStore, TaskView};

fn main() {
    let path = std::env::args().nth(1).unwrap();
    let store = TaskStore::open(std::path::Path::new(&path)).unwrap();
    let list = store.create_list(CreateList { name: "Synthetic list".into() }).unwrap();
    let words = "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima mike november oscar papa";
    let base: TaskQuery = serde_json::from_value(serde_json::json!({
        "text": words,
        "status": "in_progress",
        "priority": "high",
        "difficulty": "none",
        "wont_do": false,
        "tag": "synthetic",
        "hide_completed": true
    }))
    .unwrap_or_else(|e| panic!("query json: {e}"));
    for sort in [SortMode::Custom, SortMode::Priority, SortMode::Newest, SortMode::Difficulty] {
        for view in [TaskView::List(list.id.clone()), TaskView::Inbox, TaskView::All] {
            if sort == SortMode::Custom && view == TaskView::All { continue; }
            let q = TaskQuery { sort, view: view.clone(), ..base.clone() };
            println!("{sort:?} {view:?}: {:?}", store.query_tasks(&q, 100, None).map(|p| p.items.len()));
            println!("count: {:?}", store.count_tasks(&q));
        }
    }
    println!("removed: {:?}", store.list_removed(words, 100, None).map(|p| p.items.len()));
    let nq = NoteQuery { text: words.into(), folder: NoteScope::All };
    println!("notes: {:?}", store.query_notes(&nq, 100, None).map(|p| p.items.len()));
}
