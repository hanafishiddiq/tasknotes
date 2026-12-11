"""Builds the probe's fixtures from the traced core (see trace/README.md).

Usage: python3 -I gen_fixtures.py <migration-chain.jsonl> <all-analyzed.jsonl>
                                  <worst-analyzed.jsonl> <v28.db> <out dir>

Writes:
- migration-chain.json  every statement the core runs from an empty file to v28
- native-schema.json    the v28 schema objects (no shadow or sqlite_ tables)
- queries.json          every distinct statement the core's test suite ran, plus
                        the widest reads, with their bound-parameter counts
- limits.json           the ticket's named limit checks, built from the traced SQL
- semantic.json         synthetic rows and reads whose native answers the
                        Durable Object must reproduce (FTS, tree walk, Custom Order)
All data is synthetic.
"""

import json
import re
import shutil
import sqlite3
import sys
import tempfile

chain_path, all_path, worst_path, v28_path, out = sys.argv[1:6]


def write(name, value):
    with open(f"{out}/{name}", "w") as f:
        json.dump(value, f, indent=1, ensure_ascii=False)
        f.write("\n")


# --- migration chain --------------------------------------------------------
chain = [json.loads(line) for line in open(chain_path)]
write("migration-chain.json", chain)

# --- native v28 schema ------------------------------------------------------
db = sqlite3.connect(v28_path)
shadow = {r[1] for r in db.execute("PRAGMA table_list") if r[2] == "shadow"}
schema = [
    {"type": t, "name": n, "tbl_name": tb, "sql": s}
    for t, n, tb, s in db.execute(
        "SELECT type, name, tbl_name, sql FROM sqlite_master ORDER BY rowid"
    )
    if not n.startswith("sqlite_") and n not in shadow and s is not None
]
write("native-schema.json", schema)

# --- queries ----------------------------------------------------------------
def kind(sql):
    head = sql.lstrip().split(None, 1)[0].upper() if sql.strip() else ""
    if head in ("BEGIN", "COMMIT", "ROLLBACK", "SAVEPOINT", "RELEASE"):
        return "transaction-control"
    if head == "PRAGMA":
        return "pragma"
    if head in ("CREATE", "ALTER", "DROP"):
        return "ddl"
    if head in ("ATTACH", "DETACH", "VACUUM"):
        return "file"
    return "query"


seen = {}
for path, origin in ((all_path, "test-suite"), (worst_path, "widest-reads")):
    for line in open(path):
        row = json.loads(line)
        if row["sql"] in seen:
            continue
        row["origin"] = origin
        row["kind"] = kind(row["sql"])
        seen[row["sql"]] = row
queries = list(seen.values())
write("queries.json", queries)

# --- named limit checks -----------------------------------------------------
MARKS = re.compile(r"\?(?:\s*,\s*\?){5,}")


def widest(fragment):
    rows = [q for q in queries if "params" in q and fragment in q["sql"]]
    return max(rows, key=lambda q: q["params"])


def with_marks(sql, n):
    return MARKS.sub(", ".join(["?"] * n), sql, count=1)


limits = []
sites = [
    ("organization.rs hydrate_tags (unchunked)", "FROM task_tags tt JOIN tags t ON t.name=tt.tag_name\n        WHERE tt.task_id IN (", 0),
    ("subtasks.rs counts (chunks of 500)", "FROM task_subtasks", 0),
    ("also_in.rs hydrate_also_in (chunks of 500)", "SELECT task_id, list_id FROM task_list_links", 0),
    ("notes.rs snippets (page of up to 100, plus the MATCH term)", "snippet(notes_fts", 1),
]
for name, fragment, extra in sites:
    template = widest(fragment)
    for n in (100 - extra, 101 - extra, 500):
        if n == 500 and extra:
            continue
        limits.append({
            "check": f"{name}: {n + extra} bound parameters",
            "sql": with_marks(template["sql"], n),
            "params": n + extra,
            "expect": "ok" if n + extra <= 100 else "refused",
        })
for terms in (5, 6):
    limits.append({
        "check": f"compound SELECT with {terms} terms",
        "sql": " UNION ALL ".join(f"SELECT {i}" for i in range(terms)),
        "params": 0,
        "expect": "ok" if terms <= 5 else "refused",
    })
removed = widest("SELECT 'task' AS kind")
limits.append({
    "check": "removed.rs Removed search, 16 words (widest traced)",
    "sql": removed["sql"],
    "params": removed["params"],
    "expect": "ok",
})
recursive = [q for q in queries if "params" in q and "WITH RECURSIVE" in q["sql"]]
limits.append({
    "check": f"WITH RECURSIVE statements traced: {len(recursive)} (each also in queries.json)",
    "sql": max(recursive, key=lambda q: len(q["sql"]))["sql"],
    "params": max(recursive, key=lambda q: len(q["sql"]))["params"],
    "expect": "ok",
})
custom = [q for q in queries if "params" in q and "SELECT k.position" in q["sql"] and "ranked" in q["sql"]]
widest_list = max((q for q in queries if "params" in q and q["sql"].lstrip().startswith("WITH ranked")), key=lambda q: q["params"])
limits.append({"check": "Custom Order with Also In (traced)", "sql": custom[0]["sql"], "params": custom[0]["params"], "expect": "ok"})
limits.append({"check": "widest Task list query: 16 words and every filter", "sql": widest_list["sql"], "params": widest_list["params"], "expect": "ok"})
# removed.rs builds LIKE '%' || word || '%' from each search word; a List or
# Note Folder name is up to 100 characters, so a word can be that long.
like = "SELECT count(*) FROM lists l WHERE l.removed_at IS NOT NULL AND l.name LIKE '%' || ? || '%'"
for word, label in (
    ("a" * 48, "48 ASCII bytes (pattern 50 bytes)"),
    ("a" * 49, "49 ASCII bytes (pattern 51 bytes)"),
    ("é" * 24, "24 × é = 48 bytes (pattern 50 bytes)"),
    ("é" * 25, "25 × é = 50 bytes (pattern 52 bytes)"),
    ("a" * 100, "100 characters, the longest List name"),
):
    limits.append({
        "check": f"removed.rs LIKE with a word of {label}",
        "sql": like,
        "bind": [word],
        "params": 1,
        "expect": "ok" if len(word.encode()) + 2 <= 50 else "refused",
    })
limits.append({
    "check": "fix candidate: instr(lower(name), lower(word)) with a 99-character word",
    "sql": "SELECT count(*) FROM lists l WHERE l.removed_at IS NOT NULL AND instr(lower(l.name), lower(?)) > 0",
    "bind": ["A" * 99],
    "params": 1,
    "expect": "ok",
})
write("limits.json", limits)

# --- semantic checks (synthetic rows) ---------------------------------------
T0 = 1_765_281_600_000
seed = []


def row(table, **cols):
    names = ", ".join(cols)
    marks = ", ".join(["?"] * len(cols))
    seed.append({"sql": f"INSERT INTO {table} ({names}) VALUES ({marks})", "params": list(cols.values())})


# A List tree five levels deep, the root of a second tree Removed.
for i in range(5):
    row("lists", id=f"list-{i}", name=f"Level {i}", revision=1, created_at=T0 + i, updated_at=T0 + i,
        position=i, parent_id=(f"list-{i - 1}" if i else None))
row("lists", id="gone-root", name="Removed root", revision=1, created_at=T0, updated_at=T0, removed_at=T0 + 9, position=9)
for i in range(3):
    row("lists", id=f"gone-{i}", name=f"Under removed {i}", revision=1, created_at=T0, updated_at=T0,
        position=10 + i, parent_id=("gone-root" if i == 0 else f"gone-{i - 1}"))
row("lists", id="other", name="Other list", revision=1, created_at=T0, updated_at=T0, position=20)
titles = ["Café rapat pagi", "Résumé kandidat", "Crème brûlée resep", "Naïve plan", "Plain task",
          "ÅNGSTRÖM unit", "Kopi tubruk", "Cafeteria budget"]
for i, title in enumerate(titles):
    row("tasks", id=f"task-{i}", title=title, description=f"Synthetic description {i}",
        status=["ready", "in_progress", "completed"][i % 3], priority="medium",
        created_at=T0 + i, updated_at=T0 + i, list_id=("list-0" if i < 4 else "other"), position=i * 10)
row("tasks", id="task-hidden", title="In a removed list", created_at=T0, updated_at=T0, list_id="gone-2", position=5)
row("task_list_links", task_id="task-5", list_id="list-0", position=15, linked_at=T0 + 50)
row("task_list_links", task_id="task-6", list_id="list-0", position=-5, linked_at=T0 + 51)
row("task_list_links", task_id="task-7", list_id="list-0", position=25, linked_at=T0 + 52, unlinked_at=T0 + 60)
notes = ["# Café notes\nKopi di café dekat kantor, lalu rapat.", "# Résumé\nTulis résumé baru untuk crème project.",
         "# Plain\nNothing accented here at all."]
for i, md in enumerate(notes):
    row("notes", id=f"note-{i}", markdown=md, title=md.split("\n")[0][2:], revision=1, created_at=T0 + i, updated_at=T0 + i)

checks = [
    ("FTS prefix without accent finds accented title: \"cafe\"*",
     "SELECT t.id FROM tasks t WHERE t.rowid IN (SELECT rowid FROM task_fields_fts WHERE task_fields_fts MATCH ?) ORDER BY t.id",
     ['"cafe"*']),
    ("FTS accented, upper-case query: \"CAFÉ\"*",
     "SELECT t.id FROM tasks t WHERE t.rowid IN (SELECT rowid FROM task_fields_fts WHERE task_fields_fts MATCH ?) ORDER BY t.id",
     ['"CAFÉ"*']),
    ("FTS short prefix: \"caf\"*",
     "SELECT t.id FROM tasks t WHERE t.rowid IN (SELECT rowid FROM task_fields_fts WHERE task_fields_fts MATCH ?) ORDER BY t.id",
     ['"caf"*']),
    ("FTS two words, both required: \"creme\"* \"brulee\"*",
     "SELECT t.id FROM tasks t WHERE t.rowid IN (SELECT rowid FROM task_fields_fts WHERE task_fields_fts MATCH ?) ORDER BY t.id",
     ['"creme"* "brulee"*']),
    ("FTS Å/Ö folded: \"angstrom\"*",
     "SELECT t.id FROM tasks t WHERE t.rowid IN (SELECT rowid FROM task_fields_fts WHERE task_fields_fts MATCH ?) ORDER BY t.id",
     ['"angstrom"*']),
    ("notes.rs snippet() exactly as the core cuts it",
     "SELECT rowid, snippet(notes_fts, 0, char(2), char(3), '…', 12) FROM notes_fts WHERE notes_fts MATCH ? AND +rowid IN (?, ?, ?) ORDER BY rowid",
     ['"cafe"*', 1, 2, 3]),
    ("notes.rs snippet() for \"resume\"*",
     "SELECT rowid, snippet(notes_fts, 0, char(2), char(3), '…', 12) FROM notes_fts WHERE notes_fts MATCH ? AND +rowid IN (?, ?, ?) ORDER BY rowid",
     ['"resume"*', 1, 2, 3]),
    ("WITH RECURSIVE: Lists hidden under a Removed root",
     "WITH RECURSIVE hidden(id) AS (SELECT id FROM lists WHERE removed_at IS NOT NULL UNION SELECT c.id FROM lists c JOIN hidden h ON c.parent_id = h.id) SELECT id FROM hidden ORDER BY id",
     []),
    ("WITH RECURSIVE: ancestors of the deepest List (tree walk up)",
     "WITH RECURSIVE up(id, parent_id, level) AS (SELECT id, parent_id, 0 FROM lists WHERE id = ? UNION ALL SELECT l.id, l.parent_id, up.level + 1 FROM lists l JOIN up ON l.id = up.parent_id) SELECT id, level FROM up ORDER BY level",
     ["list-4"]),
    ("Custom Order of a List with Also In (traced SQL, ?1=?2=list, ?3=limit)",
     custom[0]["sql"], ["list-0", "list-0", 101]),
]
work = tempfile.mkdtemp()
shutil.copy(v28_path, f"{work}/v28.db")
native = sqlite3.connect(f"{work}/v28.db")
native.execute("PRAGMA foreign_keys = ON")
for s in seed:
    native.execute(s["sql"], s["params"])
semantic = {"seed": seed, "checks": []}
for name, sql, params in checks:
    rows = [list(r) for r in native.execute(sql, params)]
    semantic["checks"].append({"check": name, "sql": sql, "params": params, "native_rows": rows})
write("semantic.json", semantic)

print(f"chain {len(chain)}, schema {len(schema)}, queries {len(queries)}, limits {len(limits)}, semantic {len(checks)}")
