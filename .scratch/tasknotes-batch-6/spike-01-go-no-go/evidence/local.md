### 1. transactionSync from Rust (28 ms)
```json
{
 "1_commit": {
  "expect": "Ok, 2 rows",
  "result": "Ok(\"body returned Ok\")",
  "rows": 2
 },
 "2_body_error_rolls_back": {
  "expect": "Err, 0 rows",
  "result": "Err(\"the command refused (synthetic)\")",
  "rows": 0
 },
 "3_failed_statement_propagated": {
  "expect": "Err (UNIQUE), 0 rows",
  "result": "Err(\"Error: UNIQUE constraint failed: probe.id: SQLITE_CONSTRAINT (extended: SQLITE_CONSTRAINT_PRIMARYKEY)\")",
  "rows": 0
 },
 "4_failed_statement_handled": {
  "expect": "Ok(Some(UNIQUE error)), 2 rows",
  "result": "Ok(Some(\"Error: UNIQUE constraint failed: probe.id: SQLITE_CONSTRAINT (extended: SQLITE_CONSTRAINT_PRIMARYKEY)\"))",
  "rows": 2
 },
 "5_ddl_rolls_back": {
  "column_left": "Ok([[Number(0)]])",
  "expect": "Err, table 0, column 0",
  "result": "Err(\"migration failed (synthetic)\")",
  "table_left": "Ok([[Number(0)]])"
 },
 "6_nested": {
  "expect": "documented by observation",
  "result": "Ok(Some(\"inner refused (synthetic)\"))",
  "rows": "Ok([[String(\"nested-outer-a\")], [String(\"nested-outer-b\")]])"
 },
 "7_foreign_keys": {
  "after_rename_expect_new-key,new-key": "Ok([[String(\"new-key\"), String(\"new-key\")]])",
  "after_violation_expect_new-key": "Ok([[String(\"new-key\")]])",
  "deferred_rename_expect_ok": "Ok(())",
  "deferred_violation_checked_expect_err": "Err(\"foreign_key_check: [[String(\\\"fk_child\\\"), Number(1), String(\\\"fk_parent\\\"), Number(0)]]\")",
  "orphan_insert_expect_err": "Err(\"Error: FOREIGN KEY constraint failed: SQLITE_CONSTRAINT (extended: SQLITE_CONSTRAINT_FOREIGNKEY)\")",
  "pragma_foreign_keys": "Ok([[Number(1)]])",
  "seed": "Ok([])"
 },
 "8_integers": "Ok([[Number(1765281600000), Number(4503599627370496), Number(9007199254740991)]])",
 "setup": "Ok([]) / Ok([])"
}
```
Deferred foreign-key violation left at commit: HTTP 500 `{"status":500,"text":"INTERNAL SERVER ERROR"}`; next request on the same object: `{"rows":"Err(\"Error: no such table: fk_child: SQLITE_ERROR\")"}`

### 1b. How a Rust integer binds
- SqlStorageValue::Integer(7) (JS number): `Ok([[String("real"), String("7.0"), Number(3.5)]])`
- JS BigInt 7n: `Err("TypeError: Cannot convert a BigInt value to a number")`
- JS BigInt 2^53 + 1: `Err("TypeError: Cannot convert a BigInt value to a number")`
- JS number 7.5: `Ok([[String("real"), String("7.5"), Number(3.75)]])`
- JS true: `Ok([[String("text"), String("true"), Number(0)]])`
- JS number 7 with CAST(?1 AS INTEGER) in SQL: `Ok([[String("integer"), Number(3)]])`

### 2. Migration chain, empty file → v28, statement by statement
207 statements, 122 accepted, 85 refused:
- 54 × `Error: To execute a transaction, please use the state.storage.transaction() or state.storage.transactionSync() APIs instead of the SQL BEGIN TRANSACTION or SAVEPOINT statements. The JavaScript API is safer because it will automatically roll back on exceptions, and because it interacts correctly with Durable Objects' automatic atomic write coalescing.`
- 31 × `Error: not authorized`
  - `PRAGMA user_version`
  - `PRAGMA user_version`
  - `PRAGMA journal_mode='WAL'`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 1;`
  - `PRAGMA user_version = 2;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 3;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 4;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 5;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 6;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 7;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 8;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 9;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 10;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 11;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 12;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 13;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 14;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 15;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 16;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 17;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 18;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 19;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 20;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 21;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 22;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 23;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 24;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 25;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 26;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 27;`
  - `COMMIT`
  - `BEGIN DEFERRED`
  - `PRAGMA user_version = 28;`
  - `COMMIT`

The 122 accepted statements again, inside one transactionSync: `Ok(())`

Schema after the chain compared with the native v28 file: native 59 objects, Durable Object 59, missing 0, extra 0. Host tables left out: __miniflare_do_name.
The 59 CREATE statements of the final v28 schema on an empty object: 59 accepted, 0 refused.

### 3. Every distinct statement the core's test suite ran, plus the widest reads (the text "1" bound to every parameter)
- **query**: 328 statements, 298 ran, 4 refused by a limit or the authorizer, 26 other errors; widest accepted 51 parameters.
  - refused 1 × `Error: too many SQL variables at offset 306`
  - refused 1 × `Error: too many SQL variables at offset 422`
  - refused 1 × `Error: too many SQL variables at offset 400`
  - refused 1 × `Error: too many SQL variables at offset 433`
    - 101 params: `SELECT tt.task_id,t.name FROM task_tags tt JOIN tags t ON t.name=tt.ta`
    - 101 params: `SELECT task_id, count(*), coalesce(sum(done), 0) FROM task_subtasks WH`
    - 101 params: `SELECT task_id, list_id FROM task_list_links WHERE unlinked_at IS NULL`
    - 101 params: `SELECT rowid, snippet(notes_fts, 0, char(2), char(3), '…', 12) FROM no`
  - other 9 × `Error: no such table …`
  - other 7 × `Error: FOREIGN KEY constraint failed: SQLITE_CONSTRAINT (extended: SQLITE_CONSTRAINT_FOREIGNKEY)`
  - other 2 × `Error: CHECK constraint failed: parent_id IS NULL OR parent_id <> id: SQLITE_CONSTRAINT (extended: SQLITE_CONSTRAINT_CHE`
  - other 2 × `Error: CHECK constraint failed: media_type IN ('image/png', 'image/jpeg', 'image/gif', 'image/webp'): SQLITE_CONSTRAINT `
  - other 1 × `Error: CHECK constraint failed: interface IN ('desktop', 'cli', 'mcp'): SQLITE_CONSTRAINT (extended: SQLITE_CONSTRAINT_C`
  - other 1 × `Error: CHECK constraint failed: status IN ('ready', 'in_progress', 'completed'): SQLITE_CONSTRAINT (extended: SQLITE_CON`
  - other 1 × `Error: CHECK constraint failed: previous_status IN ('ready', 'in_progress', 'completed'): SQLITE_CONSTRAINT (extended: S`
  - other 1 × `Error: CHECK constraint failed: sort IN ('priority', 'newest', 'difficulty', 'custom'): SQLITE_CONSTRAINT (extended: SQL`
  - other 1 × `Error: CHECK constraint failed: requested_by IN ('desktop', 'cli', 'mcp'): SQLITE_CONSTRAINT (extended: SQLITE_CONSTRAIN`
  - other 1 × `Error: CHECK constraint failed: planned_seconds BETWEEN 60 AND 10800: SQLITE_CONSTRAINT (extended: SQLITE_CONSTRAINT_CHE`
    - `Error: no such table: pomodoro_sessions_v24: SQLITE_ERROR`: `INSERT INTO pomodoro_sessions_v24 (sequence, id, task_id, started_at, planned_seconds, ove`
    - `Error: no such table: live.audit_entries: SQLITE_ERROR`: `INSERT INTO main.audit_entries (id, created_at, interface, action, entity_id, outcome, err`
    - `Error: no such table: live.retired_revisions: SQLITE_ERROR`: `INSERT INTO main.retired_revisions (entity_id, revision) SELECT entity_id, revision FROM l`
    - `Error: no such table: live.tasks: SQLITE_ERROR`: `INSERT INTO main.retired_revisions (entity_id, revision) SELECT l.id, l.revision FROM live`
    - `Error: no such table: live.notes: SQLITE_ERROR`: `INSERT INTO main.retired_revisions (entity_id, revision) SELECT l.id, l.revision FROM live`
    - `Error: no such table: live.lists: SQLITE_ERROR`: `INSERT INTO main.retired_revisions (entity_id, revision) SELECT l.id, l.revision FROM live`
    - `Error: no such table: live.note_folders: SQLITE_ERROR`: `INSERT INTO main.retired_revisions (entity_id, revision) SELECT l.id, l.revision FROM live`
    - `Error: no such table: live.notes: SQLITE_ERROR`: `UPDATE main.notes SET exclude_from_ai = 1 WHERE id IN (SELECT id FROM live.notes WHERE exc`
    - `Error: no such table: live.bulk_requests: SQLITE_ERROR`: `UPDATE main.bulk_requests SET (status, decided_at) = (SELECT l.status, l.decided_at FROM l`
- **pragma**: 36 statements, 2 ran, 34 refused by a limit or the authorizer, 0 other errors; widest accepted 0 parameters.
  - refused 34 × `Error: not authorized`
  - ran: `PRAGMA foreign_keys=1`
  - ran: `PRAGMA defer_foreign_keys=1`
- **ddl**: 105 statements, 105 ran, 0 refused by a limit or the authorizer, 0 other errors; widest accepted 0 parameters.
  - ran: `CREATE TABLE IF NOT EXISTS tasks ( id TEXT PRIMARY KEY NOT NULL, title TEXT NOT `
  - ran: `CREATE INDEX IF NOT EXISTS tasks_created_order ON tasks(created_at DESC, id DESC`
  - ran: `ALTER TABLE tasks ADD COLUMN previous_incomplete_progress INTEGER NOT NULL DEFAU`
  - ran: `CREATE INDEX IF NOT EXISTS tasks_status_priority_order ON tasks ( CASE status WH`
  - ran: `CREATE INDEX IF NOT EXISTS tasks_status_newest_order ON tasks ( CASE status WHEN`
  - ran: `ALTER TABLE tasks ADD COLUMN next_step TEXT NOT NULL DEFAULT '';`
  - ran: `CREATE TABLE progress_entries ( sequence INTEGER PRIMARY KEY AUTOINCREMENT, id T`
  - ran: `CREATE INDEX progress_entries_task_sequence ON progress_entries(task_id, sequenc`
  - ran: `CREATE TABLE lists ( id TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL CHECK(leng`
  - ran: `CREATE UNIQUE INDEX lists_active_name ON lists(name COLLATE NOCASE) WHERE remove`
  - ran: `CREATE INDEX lists_created_order ON lists(created_at DESC, id DESC);`
  - ran: `ALTER TABLE tasks ADD COLUMN list_id TEXT REFERENCES lists(id) ON DELETE RESTRIC`
  - ran: `ALTER TABLE tasks ADD COLUMN due_date TEXT CHECK(due_date IS NULL OR length(due_`
  - ran: `CREATE INDEX tasks_list_created ON tasks(list_id, created_at DESC, id DESC);`
  - ran: `CREATE TABLE tags ( name TEXT PRIMARY KEY COLLATE NOCASE NOT NULL CHECK(length(t`
  - ran: `CREATE TABLE task_tags ( task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE RE`
  - ran: `CREATE INDEX task_tags_tag_name ON task_tags(tag_name, task_id);`
  - ran: `ALTER TABLE tasks ADD COLUMN removed_at INTEGER;`
  - ran: `CREATE VIRTUAL TABLE task_fields_fts USING fts5(title, description, next_step, t`
  - ran: `CREATE VIRTUAL TABLE progress_fts USING fts5(note, next_step, task_rowid UNINDEX`
  - ran: `CREATE TRIGGER tasks_fts_insert AFTER INSERT ON tasks BEGIN INSERT INTO task_fie`
  - ran: `CREATE TRIGGER tasks_fts_update AFTER UPDATE OF title, description, next_step ON`
  - ran: `CREATE TRIGGER tasks_fts_delete AFTER DELETE ON tasks BEGIN DELETE FROM task_fie`
  - ran: `CREATE TRIGGER progress_fts_insert AFTER INSERT ON progress_entries WHEN new.not`
  - ran: `CREATE TABLE notes ( id TEXT PRIMARY KEY NOT NULL, markdown TEXT NOT NULL, title`
  - ran: `CREATE INDEX notes_updated_order ON notes(updated_at DESC, id DESC);`
  - ran: `CREATE TABLE task_note_links ( id TEXT PRIMARY KEY NOT NULL, task_id TEXT NOT NU`
  - ran: `CREATE INDEX task_note_links_task_order ON task_note_links(task_id, linked_at DE`
  - ran: `CREATE INDEX task_note_links_note_order ON task_note_links(note_id, linked_at DE`
  - ran: `CREATE TABLE note_folders ( id TEXT PRIMARY KEY NOT NULL, parent_id TEXT REFEREN`
  - ran: `CREATE UNIQUE INDEX note_folders_sibling_name ON note_folders(coalesce(parent_id`
  - ran: `ALTER TABLE notes ADD COLUMN folder_id TEXT REFERENCES note_folders(id) ON DELET`
  - ran: `ALTER TABLE notes ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0 CHECK(pinned IN (`
  - ran: `DROP INDEX notes_updated_order;`
  - ran: `CREATE INDEX notes_all_order ON notes(pinned DESC, updated_at DESC, id DESC);`
  - ran: `CREATE INDEX notes_folder_order ON notes(folder_id, pinned DESC, updated_at DESC`
  - ran: `CREATE VIRTUAL TABLE notes_fts USING fts5( markdown, content='notes', content_ro`
  - ran: `CREATE TRIGGER notes_fts_insert AFTER INSERT ON notes BEGIN INSERT INTO notes_ft`
  - ran: `CREATE TRIGGER notes_fts_update AFTER UPDATE OF markdown ON notes BEGIN INSERT I`
  - ran: `CREATE TRIGGER notes_fts_delete AFTER DELETE ON notes BEGIN INSERT INTO notes_ft`
  - ran: `ALTER TABLE notes ADD COLUMN removed_at INTEGER;`
  - ran: `ALTER TABLE note_folders ADD COLUMN removed_at INTEGER;`
  - ran: `DROP INDEX note_folders_sibling_name;`
  - ran: `CREATE UNIQUE INDEX note_folders_sibling_name ON note_folders(coalesce(parent_id`
  - ran: `CREATE INDEX tasks_removed_order ON tasks(removed_at DESC, id DESC) WHERE remove`
  - ran: `CREATE INDEX notes_removed_order ON notes(removed_at DESC, id DESC) WHERE remove`
  - ran: `CREATE INDEX lists_removed_order ON lists(removed_at DESC, id DESC) WHERE remove`
  - ran: `CREATE INDEX note_folders_removed_order ON note_folders(removed_at DESC, id DESC`
  - ran: `CREATE TABLE audit_entries ( sequence INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT`
  - ran: `CREATE INDEX audit_entries_entity ON audit_entries(entity_id, sequence DESC);`
  - ran: `CREATE TRIGGER audit_entries_append_only_update BEFORE UPDATE ON audit_entries B`
  - ran: `CREATE TRIGGER audit_entries_append_only_delete BEFORE DELETE ON audit_entries B`
  - ran: `ALTER TABLE notes ADD COLUMN exclude_from_ai INTEGER NOT NULL DEFAULT 0 CHECK(ex`
  - ran: `ALTER TABLE audit_entries ADD COLUMN hidden_from_ai INTEGER NOT NULL DEFAULT 0 C`
  - ran: `CREATE TABLE IF NOT EXISTS database_epoch ( id INTEGER PRIMARY KEY CHECK(id = 1)`
  - ran: `CREATE TABLE bulk_requests ( id TEXT PRIMARY KEY NOT NULL, requested_by TEXT NOT`
  - ran: `CREATE INDEX bulk_requests_pending ON bulk_requests(status, created_at DESC);`
  - ran: `ALTER TABLE audit_entries ADD COLUMN requested_by TEXT CHECK(requested_by IS NUL`
  - ran: `CREATE TABLE retired_revisions ( entity_id TEXT PRIMARY KEY NOT NULL, revision I`
  - ran: `ALTER TABLE lists ADD COLUMN position INTEGER NOT NULL DEFAULT 0;`
  - ran: `DROP INDEX IF EXISTS lists_created_order;`
  - ran: `CREATE INDEX lists_manual_order ON lists(position, id);`
  - ran: `ALTER TABLE note_folders ADD COLUMN position INTEGER NOT NULL DEFAULT 0;`
  - ran: `CREATE INDEX note_folders_manual_order ON note_folders(coalesce(parent_id, ''), `
  - ran: `ALTER TABLE tasks ADD COLUMN difficulty TEXT CHECK (difficulty IS NULL OR diffic`
  - ran: `CREATE INDEX tasks_status_difficulty_order ON tasks ( CASE status WHEN 'in_progr`
  - ran: `ALTER TABLE tasks ADD COLUMN wont_do INTEGER NOT NULL DEFAULT 0 CHECK (wont_do I`
  - ran: `ALTER TABLE tasks ADD COLUMN wont_do_from TEXT CHECK ((wont_do = 0 AND wont_do_f`
  - ran: `ALTER TABLE progress_entries ADD COLUMN previous_wont_do INTEGER NOT NULL DEFAUL`
  - ran: `ALTER TABLE progress_entries ADD COLUMN wont_do INTEGER NOT NULL DEFAULT 0 CHECK`
  - ran: `ALTER TABLE lists ADD COLUMN icon TEXT CHECK (icon IS NULL OR length(icon) BETWE`
  - ran: `ALTER TABLE lists ADD COLUMN color TEXT CHECK (color IS NULL OR length(color) BE`
  - ran: `ALTER TABLE note_folders ADD COLUMN icon TEXT CHECK (icon IS NULL OR length(icon`
  - ran: `ALTER TABLE note_folders ADD COLUMN color TEXT CHECK (color IS NULL OR length(co`
  - ran: `ALTER TABLE tasks ADD COLUMN position INTEGER NOT NULL DEFAULT 0;`
  - ran: `CREATE INDEX tasks_custom_order ON tasks(list_id, CASE status WHEN 'in_progress'`
  - ran: `CREATE TABLE view_sorts ( view TEXT PRIMARY KEY NOT NULL CHECK (length(view) BET`
  - ran: `ALTER TABLE lists ADD COLUMN parent_id TEXT REFERENCES lists(id) ON DELETE RESTR`
  - ran: `DROP INDEX IF EXISTS lists_active_name;`
  - ran: `CREATE UNIQUE INDEX lists_sibling_name ON lists(coalesce(parent_id, ''), name CO`
  - ran: `DROP INDEX IF EXISTS lists_manual_order;`
  - ran: `CREATE INDEX lists_manual_order ON lists(coalesce(parent_id, ''), position, id);`
  - ran: `CREATE INDEX lists_parent ON lists(parent_id) WHERE parent_id IS NOT NULL;`
  - ran: `CREATE TABLE pomodoro_sessions ( sequence INTEGER PRIMARY KEY AUTOINCREMENT, id `
  - ran: `CREATE INDEX pomodoro_sessions_started ON pomodoro_sessions(started_at, sequence`
  - ran: `CREATE INDEX pomodoro_sessions_task ON pomodoro_sessions(task_id, started_at) WH`
  - ran: `CREATE TRIGGER pomodoro_sessions_append_only_update BEFORE UPDATE ON pomodoro_se`
  - ran: `CREATE TRIGGER pomodoro_sessions_append_only_delete BEFORE DELETE ON pomodoro_se`
  - ran: `ALTER TABLE pomodoro_sessions ADD COLUMN utc_offset_seconds INTEGER CHECK (utc_o`
  - ran: `ALTER TABLE pomodoro_sessions ADD COLUMN stopped_after_seconds INTEGER CHECK (st`
  - ran: `DROP TRIGGER pomodoro_sessions_append_only_update;`
  - ran: `DROP TRIGGER pomodoro_sessions_append_only_delete;`
  - ran: `CREATE TABLE pomodoro_sessions_v24 ( sequence INTEGER PRIMARY KEY AUTOINCREMENT,`
  - ran: `DROP TABLE pomodoro_sessions;`
  - ran: `ALTER TABLE pomodoro_sessions_v24 RENAME TO pomodoro_sessions;`
  - ran: `CREATE TABLE IF NOT EXISTS task_subtasks ( id TEXT PRIMARY KEY NOT NULL, task_id`
  - ran: `CREATE INDEX IF NOT EXISTS task_subtasks_order ON task_subtasks(task_id, positio`
  - ran: `CREATE TABLE IF NOT EXISTS task_images ( id TEXT PRIMARY KEY NOT NULL, task_id T`
  - ran: `CREATE INDEX IF NOT EXISTS task_images_task ON task_images(task_id, created_at);`
  - ran: `CREATE TABLE IF NOT EXISTS task_list_links ( task_id TEXT NOT NULL REFERENCES ta`
  - ran: `CREATE INDEX IF NOT EXISTS task_list_links_list ON task_list_links(list_id, posi`
  - ran: `DROP INDEX IF EXISTS tasks_status_priority_order;`
  - ran: `DROP INDEX IF EXISTS tasks_status_difficulty_order;`
  - ran: `CREATE INDEX IF NOT EXISTS tasks_open_priority_order ON tasks ( CASE status WHEN`
  - ran: `CREATE INDEX IF NOT EXISTS tasks_open_difficulty_order ON tasks ( CASE status WH`
- **transaction-control**: 4 statements, 0 ran, 0 refused by a limit or the authorizer, 4 other errors; widest accepted 0 parameters.
  - other 4 × `Error: To execute a transaction, please use the state.storage.transaction() or state.storage.transactionSync() APIs inst`
- **file**: 3 statements, 0 ran, 2 refused by a limit or the authorizer, 1 other errors; widest accepted 0 parameters.
  - refused 2 × `Error: not authorized`
  - other 1 × `Error: cannot VACUUM from within a transaction`

### 4. Named limit checks
| Check | Params | Expected | Durable Object |
|---|---|---|---|
| organization.rs hydrate_tags (unchunked): 100 bound parameters | 100 | ok | ok [] |
| organization.rs hydrate_tags (unchunked): 101 bound parameters | 101 | refused | refused: `Error: too many SQL variables at offset 406: SQLITE_ERROR` |
| organization.rs hydrate_tags (unchunked): 500 bound parameters | 500 | refused | refused: `Error: too many SQL variables at offset 406: SQLITE_ERROR` |
| subtasks.rs counts (chunks of 500): 100 bound parameters | 100 | ok | ok [] |
| subtasks.rs counts (chunks of 500): 101 bound parameters | 101 | refused | refused: `Error: too many SQL variables at offset 422: SQLITE_ERROR` |
| subtasks.rs counts (chunks of 500): 500 bound parameters | 500 | refused | refused: `Error: too many SQL variables at offset 422: SQLITE_ERROR` |
| also_in.rs hydrate_also_in (chunks of 500): 100 bound parameters | 100 | ok | ok [] |
| also_in.rs hydrate_also_in (chunks of 500): 101 bound parameters | 101 | refused | refused: `Error: too many SQL variables at offset 400: SQLITE_ERROR` |
| also_in.rs hydrate_also_in (chunks of 500): 500 bound parameters | 500 | refused | refused: `Error: too many SQL variables at offset 400: SQLITE_ERROR` |
| notes.rs snippets (page of up to 100, plus the MATCH term): 100 bound parameters | 100 | ok | ok [] |
| notes.rs snippets (page of up to 100, plus the MATCH term): 101 bound parameters | 101 | refused | refused: `Error: too many SQL variables at offset 433: SQLITE_ERROR` |
| compound SELECT with 5 terms | 0 | ok | ok [0] |
| compound SELECT with 6 terms | 0 | refused | refused: `Error: too many terms in compound SELECT: SQLITE_ERROR` |
| removed.rs Removed search, 16 words (widest traced) | 33 | ok | ok [] |
| WITH RECURSIVE statements traced: 116 (each also in queries.json) | 33 | ok | ok [] |
| Custom Order with Also In (traced) | 3 | ok | ok [] |
| widest Task list query: 16 words and every filter | 21 | ok | ok [] |
| removed.rs LIKE with a word of 48 ASCII bytes (pattern 50 bytes) | 1 | ok | ok [1] |
| removed.rs LIKE with a word of 49 ASCII bytes (pattern 51 bytes) | 1 | refused | refused: `Error: LIKE or GLOB pattern too complex: SQLITE_ERROR` |
| removed.rs LIKE with a word of 24 × é = 48 bytes (pattern 50 bytes) | 1 | ok | ok [0] |
| removed.rs LIKE with a word of 25 × é = 50 bytes (pattern 52 bytes) | 1 | refused | refused: `Error: LIKE or GLOB pattern too complex: SQLITE_ERROR` |
| removed.rs LIKE with a word of 100 characters, the longest List name | 1 | refused | refused: `Error: LIKE or GLOB pattern too complex: SQLITE_ERROR` |
| fix candidate: instr(lower(name), lower(word)) with a 99-character word | 1 | ok | ok [1] |

### 5. Same answers as native SQLite (synthetic rows; seed in one transactionSync: `Ok(())`)
- same: FTS prefix without accent finds accented title: "cafe"* → `[["task-0"],["task-7"]]`
- same: FTS accented, upper-case query: "CAFÉ"* → `[["task-0"],["task-7"]]`
- same: FTS short prefix: "caf"* → `[["task-0"],["task-7"]]`
- same: FTS two words, both required: "creme"* "brulee"* → `[["task-2"]]`
- same: FTS Å/Ö folded: "angstrom"* → `[["task-5"]]`
- same: notes.rs snippet() exactly as the core cuts it → `[[1,"# \u0002Café\u0003 notes\nKopi di \u0002café\u0003 dekat kantor, lalu rapat."]]`
- same: notes.rs snippet() for "resume"* → `[[2,"# \u0002Résumé\u0003\nTulis \u0002résumé\u0003 baru untuk crème project."]]`
- same: WITH RECURSIVE: Lists hidden under a Removed root → `[["gone-0"],["gone-1"],["gone-2"],["gone-root"]]`
- same: WITH RECURSIVE: ancestors of the deepest List (tree walk up) → `[["list-4",0],["list-3",1],["list-2",2],["list-1",3],["list-0",4]]`
- same: Custom Order of a List with Also In (traced SQL, ?1=?2=list, ?3=limit) → `[["task-1","Résumé kandidat","Synthetic description 1","in_progress","medium",0,1,1765281600001,1765281600001,"","list-0",null,null,null,0,null,10],["task-6","K`

### 6. Rust panic inside transactionSync
- the request: HTTP no answer `{"error":"TimeoutError: The operation was aborted due to timeout"}`
- next request, same object: HTTP 200 `{"rows":"Ok([])"}`
- next request, another object: HTTP 200 `{"rows":"Ok([[String(\"commit\"), Number(2)], [String(\"handled\"), Number(2)], [String(\"nested\"), Number(2)]])"}`
