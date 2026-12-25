# Tasknotes batch 6

Tujuan akhir: Han bisa memakai Tasknotes dari akun online di Mac, browser (termasuk HP), dan Windows, serta memberi Task ke orang lain. Sesi desain berhenti di keputusan, spec, dan tiket dalam Draft PR; implementasi dirinci setelah tiket disetujui.

Keputusan Han (2026-12-09, putaran 1): login hanya dengan Google, tiap akun memakai database sendiri, siapa saja boleh daftar (maks 10 akun dulu, belum dipublikasikan resmi); data online-first dengan syarat app tetap responsif dan tidak terlihat ngelag; website nyaman di HP; app Windows dibuat sesudah website.

## Progres

- [x] Konteks dibaca (docs, ADR, 4 Task Han)
- [x] Keputusan produk diputuskan Han (grilling)
  - [x] Putaran 1: pemakai, sumber data, web di HP, Windows
  - [x] Putaran 2: hosting (Cloudflare penuh), migrasi data, Shared List, alamat, pendaftaran (maks 10), Agent key, urutan
  - [x] Putaran 3: peran di Shared List, assign, Note di Shared List, app desktop untuk orang lain, privasi data pengguna lain
  - [x] Ringkasan desain disetujui Han
- [x] Glossary dan ADR mencatat keputusan, termasuk konflik invariant (cloud, network exposure, Exclude from AI, satu pemakai)
- [x] Spec dan tiket tertulis di `.scratch/tasknotes-batch-6/`
  - [x] Spec dan 6 tiket (01 core di Cloudflare, 02 akun dan Agent Key, 03 app Mac, 04 website dan HP, 05 Shared List dan Assign, 06 Windows dan unduhan)
  - [x] Review independen; 12 temuan diperbaiki (database lama tidak pernah dipakai ulang, pindah data lewat Snapshot, Custom Order bersama, resync, satu klien Google, batas daftar 1 sampai website jadi, batas query di Durable Object, nama asli diganti)
- [x] Draft PR dokumen ke main (#70, `claude/batch6-design-fd7e11`)
- [x] Draft PR batch 6 disetujui Han ("Ya, setuju", 2026-12-09)
- [ ] Implementasi per tiket
  - [ ] Tiket 01: core di Cloudflare
    - [x] Step 0 go/no-go: **GO** (2026-12-09). `transactionSync` dari Rust, FTS5 aksen, dan semua query core lolos di Durable Object sungguhan (lokal dan akun Cloudflare Han, Worker uji sudah dihapus). Ada 5 aturan desain untuk step 1, bukti di Comments tiket 01 dan `spike-01-go-no-go/evidence/`
    - [x] Han menyetujui vonis GO dan 5 aturannya ("Yes, go on to step 1", 2026-12-09)
    - [x] Step 1: seam `Db` (rusqlite + Durable Object), `schema_meta` (v29), 5 aturan, core jalan di dalam Durable Object (skenario conformance di Miniflare sama persis dengan native; 463 tes native hijau)
    - [x] Command envelope dan change feed (schema v30): satu command = satu transaksi, feed tanpa celah, `client_change_id` tidak pernah diterapkan dua kali, resync setelah 30 hari atau Restore. 483 tes native hijau; conformance Durable Object sama persis (28 baris)
    - [x] Seluruh tes core jalan di Durable Object (2026-12-10): 310 tes integrasi lulus di Miniflare, tiap tes di Durable Object baru; 105 khusus file dengan alasan tertulis (Backup, upgrade file lama, ekspor ke file, file akses AI, jam, banyak penulis). Mutation check menangkap rehearsal yang tidak di-rollback dan cek foreign key yang dimatikan
    - [x] Worker API (2026-12-10): `POST /v1/db/<id>/commands`, baca per halaman (`rows`), WebSocket feed yang hibernasi dan lanjut tepat setelah `after`. Sign-in masih stub token lokal; hanya `desktop` boleh baca rows/feed. 8 tes `wrangler dev` hijau, mutation check menangkap; belum di-deploy
    - [x] Pengaman panic (2026-12-10): request yang panic dijawab 500 dalam ~0,1 detik, tidak ada yang tersimpan, request berikutnya jalan normal. Tes Worker 9/9; tanpa pengaman, tesnya gagal
    - [x] Gambar ke R2 dan Snapshot (2026-12-10): byte gambar disimpan di R2, database hanya menyimpan keterangannya (schema v32, aturan ADR 0012 tetap). Snapshot Daily 7/4/3, Manual 10, Pre-restore tidak pernah dihapus; restore memakai aturan Restore glosarium; Snapshot dari file masuk ke Akun kosong sama persis per karakter. Tes Worker 14/14, 331 tes di Durable Object hijau
    - [x] Zona waktu (2026-12-10): tiap database menyimpan zona IANA Akun (schema v31); hari backup dan riwayat Pomodoro ikut zona itu di Mac, Windows dan Durable Object. App desktop menyamakannya dengan zona Mac
    - [x] Audit `web`, ukuran wasm dan angka 5.000 Task, dokumentasi (2026-12-11): website jadi antarmuka `web` dengan hak sama seperti app Mac, tiap Audit Entry mencatat Akun (schema v33). Akun 5.000 Task: command ~5 ms, halaman 100 baris ~4 ms, Snapshot 67 ms, Restore 279 ms (lokal). wasm 663 KB gzip dari batas 3 MB
    - [x] `/code-review` (2026-12-11): 6 temuan diperbaiki, masing-masing dengan tes (AI tidak membaca baris atau menambah gambar lewat core; restore menjaga keputusan dari website dan feed; restore yang ditolak tidak menyisakan Snapshot). Han menerima 3 rekomendasi dan menyetujui merge PR #71 setelah CI hijau ("Ya, merge")
    - [x] PR #71 di-merge ke `main` (2026-12-11, `811ad4a`), semua CI hijau
  - [ ] Tiket 02: akun, login, Admin, Agent Key (`feat/batch6-02-accounts`)
    - [x] A: login Google, Directory, batas daftar dan Waitlist, sesi website (2026-12-11). 7 tes core (native dan Durable Object), 6 tes Worker dengan Google palsu
    - [x] B: login app desktop lewat kode sekali pakai ke loopback (2026-12-11). Sisi Worker selesai; listener di app Mac menyusul di Tiket 03
    - [x] C: Agent Key (menggantikan dev token), nama key di Audit (2026-12-11, schema v34). Dev token hanya ada di build tes
    - [x] D: MCP online di `/mcp` (2026-12-11). Tool sama persis dengan MCP lokal, hanya Agent Key, perubahan agent masuk feed, tes privasi di-port. Claude Code dan claude.ai (API key sebagai Bearer) bisa memakainya
    - [x] E: Admin, hapus Akun, halaman privasi, kuota, rate limit (2026-12-11). Admin hanya untuk email Operator (secret saat deploy), tanpa konten; hapus Akun perlu ketik email; kuota 1 GB; 429 untuk sign-in, request, tulis dan AI
    - [x] F: CLI dan MCP stdio jadi thin client (2026-12-11). Dengan Agent Key (`TASKNOTES_AGENT_KEY` atau keychain) dan `TASKNOTES_URL`, perintah dan output CLI sama persis karena Akun menjalankan kode CLI yang sama. Tanpa key atau dengan `--data-dir`, tetap lokal sampai Tiket 03 (keputusan Han). Suite CLI dan MCP jalan di `wrangler dev`: 28 dari 70 tes CLI dan 22 dari 58 tes MCP, sisanya khusus file lokal
    - [x] `/code-review` (2026-12-11): 10 temuan, semua rekomendasi diperbaiki atas persetujuan Han. Cookie website kini ikut diperpanjang tiap dipakai; sesi app desktop tidak bisa membuka Admin; `/mcp` selalu tercatat `mcp`; aturan kuota, nama feed, dan tolak-setelah-Restore pindah ke core; Admin memakai istilah Account Deletion dan gaya DESIGN.md. Zona waktu di Directory dipindah ke Tiket 03
    - [x] PR #72 di-merge ke `main` (2026-12-11, `2f44095`), semua CI hijau
    - [x] Deploy pertama (2026-12-11, "ya" Han): `main` `2f44095` live di `tasknotes.adamaja.store` (custom domain, bucket R2 `tasknotes-files`). OAuth client Google "Tasknotes website" di project GCP "Tasknotes", status In production. Semua setelan Worker disimpan sebagai secret Cloudflare, tidak ada di repo. Dicek live: `/privacy` tampil, `/signin` → Google tanpa error, Han masuk sebagai Operator, Admin menampilkan 1 Akun dan Sign-up Limit 1. `/` masih 404 sampai Tiket 04
  - [ ] Tiket 03: app Mac di dalam Akun (`feat/batch6-03-mac-app`)
    - [x] Device Copy dan Pending Changes di core (2026-12-11): perubahan langsung tampil, id sama dengan yang dibuat Akun, 12 tes urutan (edit dari luar sebelum konfirmasi, penolakan di bawah perubahan lain, sambung ulang, resync)
    - [x] Login lewat browser + kode ke loopback, sesi di Keychain, panggilan Akun, pindah data sekali dengan hitungan baris (2026-12-11). Pindah data sintetis: semua tabel dan gambar sama persis, file lama tidak tersentuh, percobaan kedua ditolak
    - [x] Directory mencatat zona waktu Akun dari Mac; suite Mac jalan di `wrangler dev` dengan browser palsu. Perubahan dari klien lain tampil p95 57 ms dari 50 percobaan (target 1 detik)
    - [x] App Mac di Akun (2026-12-11): baca dari Device Copy, layar login, banner "Offline, read only", Agent Key dan nama tampilan di Settings, Backup = Snapshot Akun, transport tunggal + capability. 59 file tes jendela hijau (57 lama tanpa diubah)
    - [x] CLI dan MCP lokal dipensiunkan (2026-12-11): hanya Agent Key; `--data-dir`, `TASKNOTES_DATA_DIR`, `access grant` dijawab pesan yang menunjuk ke Agent Key; `ai_access` dan crate e2e dihapus; suite CLI (61) dan MCP (47) jalan in-process di kode yang sama dengan Akun
    - [x] Anggaran 5.000 Task di Device Copy (2026-12-11): halaman daftar p95 4,9 ms, cari 6,9 ms, umpan balik perubahan p95 22 ms (satu-satu) dan 50 ms (100 beruntun, sebelumnya 86 ms; tulisan ke copy kini bergiliran)
    - [x] Draft PR #73 + `/code-review` (2026-12-11): 5 bug dari review diperbaiki, masing-masing dengan tes yang gagal tanpa perbaikannya. Perubahan yang ditolak kini hilang dari layar; catatan "perubahan dibuang" bertahan saat reload; pindah data yang terputus bisa dilanjutkan; copy Akun lain tidak lagi dihapus diam-diam; aturan gambar ada di satu tempat. Semua suite hijau lokal
    - [x] Offline (Han, 2026-12-11): edit tetap jalan saat offline; versi yang diedit paling akhir menang, versi lain disimpan di bagian khusus. Ini jadi Tiket 07 sesudah deploy
    - [x] Backups (Han, 2026-12-11): Settings menampilkan Snapshot Akun, termasuk restore. Ini jadi Tiket 08
    - [x] 🔒 Dry run di salinan database asli ke `wrangler dev` lokal (Han "ya", 2026-12-11): lulus. 17 tabel sama baris per baris, gambar sama SHA-256, copy Mac sama, percobaan kedua ditolak, file asli tidak berubah; salinan dihapus sesudahnya
    - [x] PR #73 di-merge ke `main` (`1c81466`, "ya" Han 2026-12-11, CI hijau) dan di-redeploy (versi Worker `e05bdb62`); Admin dan Akun Han tetap terbuka sesudahnya
    - [x] Pindah sungguhan (2026-12-11, Han: "coba kamu saja yang melakukannya"): dijalankan agen lewat Settings di app terpasang. `moved.json` mencatat jumlah tiap tabel sebelum = sesudah (17 tabel); salinan Akun di Mac juga sama; Admin: 1,1 MB, 2 Snapshot. Backup lokal di `before-account/`, database lama tidak berubah (SHA sama)
    - [x] Build install (2026-12-11, "ya" Han): app, `tasknotes` dan `tasknotes-mcp` dari `main` `1c81466` terpasang; app di-re-sign (`store.adamaja.tasknotes`, verify lolos) dan menampilkan layar masuk. Backup di `~/Library/Application Support/store.adamaja.tasknotes.pre-batch6-20261211/` (`data/` SHA sama, integrity ok; `old-programs/`). Database lokal tidak tersentuh. Cache build (18 GB) dihapus
    - [x] Han masuk di app (2026-12-11)
    - [x] Agent Key untuk MCP Claude (2026-12-11): key dibuat Han di Settings dan disimpan Han di Keychain (`tasknotes`/`agent-key`); MCP lokal folder tasknotes memakai `TASKNOTES_URL=https://tasknotes.adamaja.store`. Dicek: CLI membaca Task dari Akun, MCP Connected
    - [ ] Cek di jendela sesudah pindah: scroll dengan wheel asli, Pomodoro, menu bar, Quick Capture
  - [ ] Tiket 04: website dan HP (`feat/batch6-04-website`)
    - [x] Tiket dicocokkan dengan keputusan sesudahnya (2026-12-25): "Offline seperti Tiket 03" diganti aturan Tiket 07 (edit saat Offline hanya bila salinan tersimpan di browser), dan Settings memakai Snapshots (08) serta Overwritten (07)
    - [x] Core jalan di browser dengan SQLite tersimpan (OPFS), dan salinan di memori sebagai cadangan (2026-12-25): dibuktikan di Chromium, Firefox, dan WebKit; jendela privat memakai salinan di memori
    - [x] Mesin sinkronisasi satu untuk Mac dan website (aturan kirim, feed, Offline), tes Mac tetap hijau (2026-12-25)
    - [x] Daftar perintah jendela satu untuk Mac dan website (2026-12-25), dijaga tes: perintah baru yang tidak dijawab website membuat tes gagal
    - [x] Website dilayani Worker: halaman, login, keamanan (CSP), manifest dan ikon (2026-12-25, hanya `wrangler dev`; belum di-deploy)
    - [x] Fitur setara app Mac di website (2026-12-25): Settings, Agent Key, persetujuan Bulk Change, Undo, Removed, ekspor, riwayat Pomodoro. Beda satu: New task memakai ⌥N, karena browser menahan ⌘N
    - [x] Tampilan HP di bawah 768 px (2026-12-25): sidebar jadi drawer, Task terbuka jadi lembar penuh, tombol Kembali menutup lapisan teratas, tahan lalu seret untuk mengurutkan. Axe, tap target 44 px, dan tanpa scroll samping diuji di tiga browser
    - [x] Pengukuran 5.000 Task (2026-12-25, lokal): Task pertama di HP yang diperlambat 3,8 detik saat belum ada salinan (seluruh Akun 11,9 detik) dan 0,25 detik dari salinan; halaman daftar p95 2,9 ms, centang p95 48 ms, perubahan dari perangkat lain p95 35 ms
    - [x] Uji Tiket 04 di Chromium, WebKit, dan Firefox lewat `wrangler dev` hijau di CI (2026-12-25, `a1117d9`, 18/18 cek)
    - [x] `/code-review` Tiket 04 (2026-12-25): 10 bug dari review dan tes sesudahnya diperbaiki. Terberat: ganti Akun di browser yang sama membuang perubahan yang belum terkirim; kini perubahan itu menunggu sampai Akunnya masuk lagi. Note yang diketik tepat sebelum tab ditutup juga tidak hilang
    - [x] PR Tiket 04 ke `main` dengan CI hijau (PR #77, di-merge 2026-12-25 `3ebf29a`, "ya" Han, 18/18 cek)
    - [x] Tiket 04 live (2026-12-25 23:38, "ya" Han): Snapshot Akun manual 23:34, lalu Worker `bc77f407` dengan website di-deploy dari `3ebf29a` (sebelumnya `143829b5`; schema tetap v35). Dicek: halaman dan semua berkasnya sama dengan hasil build, layar masuk tampil di ukuran HP, `/signin` → Google, `/admin` dan `/v1/me` tanpa sesi 401, CLI dan MCP membaca Akun. Diketahui: Cloudflare menyisipkan skrip Web Analytics yang ditolak CSP website (tidak berpengaruh ke pemakaian)
      - Cara deploy: worktree bersih dari `main`, `pnpm install`, `pnpm build:web`, lalu di `crates/tasknotes-worker` `npm ci` dan `npx wrangler deploy --domain tasknotes.adamaja.store`
    - [ ] Website dicek di HP sungguhan (Han)
  - [ ] Tiket 05–06
- [x] Tiket 08: Snapshot Akun di Settings, dengan restore (keputusan Han 2026-12-11)
  - [x] Dibangun (2026-12-11, branch `feat/batch6-08-snapshots-in-settings`): Settings menampilkan Snapshot Akun (terbaru dulu, jenis, waktu, ukuran; Pre-restore ditandai tidak pernah dihapus otomatis), "Take a Snapshot now", restore yang bertanya dulu dan menyebut apa yang tetap disimpan; jendela reload setelah copy Mac ini dibangun ulang lalu kembali ke Settings. Snapshot schema lama (v33) dibawa maju lewat migrasi yang sama dengan Backup file, dibuktikan dengan fixture asli dari kode v33
  - [x] Draft PR #74 + `/code-review` (2026-12-11): tidak ada pelanggaran aturan; 5 temuan diperbaiki dengan tes. Durable Object sementara untuk Snapshot lama tidak pernah menyimpan data Akun (transaksinya selalu dibatalkan); urutan tabel di Snapshot tidak lagi membuat restore ditolak; tes menjaga tiap migrasi berhenti di schema yang diminta; ukuran Snapshot ikut di jawaban; jendela tetap reload 20 detik sesudah restore walau Mac sedang offline. Semua suite hijau lokal kecuali satu tes jendela pencarian yang lolos 3/3 saat dijalankan sendiri dan tidak disentuh branch ini
  - [x] PR #74 di-merge ke `main` (`57d12d9`, "ya" Han 2026-12-11, CI hijau) dan di-deploy (versi Worker `526ffe03`, "ya" Han; rollback ke `e05bdb62`). Dicek live: `/privacy` 200, `/signin` → Google, `/admin` dan Snapshot tanpa sesi 401, Akun Han terbaca lewat MCP. Bagian Settings baru tampil di app Mac sesudah build install berikutnya, dan di website lewat Tiket 04
- [ ] Tiket 07: edit saat Offline (keputusan Han 2026-12-11)
  - [x] `/grill-with-docs` selesai (2026-12-11, 3 ronde, Han "ya semua"): per field, yang diedit terakhir menurut jam menang, versi lain jadi Overwritten Version di Settings dan disimpan sampai di-dismiss. Private selalu menang; CLI/MCP tetap pakai cek revisi; tag digabung; tidak ada edit yang dibuang tanpa jalan kembali. Dicatat di ADR 0021, glosarium, dan file tiket
  - [x] `/to-spec` (2026-12-12): spec di file tiket 07, status ready-for-agent. 50 user story; aturannya hidup di core dan diuji di tiga titik yang Han setujui (core di file + Durable Object, client Mac in-process dengan jam palsu, jendela), plus satu uji ujung-ke-ujung lewat Worker lokal. Schema v35
  - [x] Dibangun (2026-12-12, branch `feat/batch6-07-offline-editing`): Mac menerima semua edit saat Offline (banner "Offline — your changes are sent when you're back" + jumlah yang menunggu); field yang sama diedit di dua tempat diputus jam, versi yang kalah jadi Overwritten Version di Settings › Overwritten (Bring back, Dismiss, Show dismissed, Undismiss). Schema v35 (`field_clocks`, `overwritten_versions`). Mac yang lewat 30 hari tetap mengirim perubahannya; sesudah Restore perubahan disimpan jadi Overwritten Version. Pending Change tahan restart dan sign-out. Approve/Decline Bulk Change mati saat Offline. Admin hanya melihat jumlah. Ikut diperbaiki: bug lama di mana memilih sort lagi, menautkan Note lagi, atau menampilkan Task di List lagi gagal di dalam command (upsert vs trigger feed)
  - [x] Draft PR #75 + `/code-review` (2026-12-12): 4 temuan nyata diperbaiki dengan tes. (1) Claude/CLI yang mengaku "simpan sebagai Overwritten" bisa menulis menimpa hasil Restore; sekarang tetap ditolak `database_restored`. (2) Bring back judul/status/teks Note belum tercatat di riwayat (Audit Entry); sekarang tercatat. (3) Gambar yang menunggu saat ada Restore membuat Mac membangun ulang tanpa henti dan menahan semua perubahan di belakangnya; sekarang gambar tetap ditambahkan (tidak bisa bentrok). (4) Perubahan yang hanya mengubah tag sebelum Restore hilang tanpa jejak; sekarang disimpan utuh sebagai Overwritten Version. Semua suite hijau lokal
  - [x] PR #75 di-merge ke `main` (`a03a047`, "ya" Han 2026-12-12, CI PR hijau 16/16)
  - [x] Deploy Worker dan build install Mac, berurutan langsung ("ya" Han 2026-12-12). Diuji 2026-12-12 dengan core app terpasang (`1c81466`) dan core baru, data sintetis: sesudah deploy, app lama menolak feed baru (`Unknown table "field_clocks"`), jadi berhenti menerima perubahan dan tampil Offline sampai app baru dipasang; perubahannya yang belum terkirim tetap sampai ke Akun. App baru membuka copy lama, mengejar feed, dan semua tabel sama dengan Akun. App baru di depan Worker lama juga tidak bisa membangun ulang copy. Urutan: build app dulu (belum dipasang), tutup app, deploy, langsung pasang
  - [x] Live (2026-12-12): Snapshot Akun manual 13:57 dan backup `store.adamaja.tasknotes.pre-ticket07-20261212` (data + program lama, sama persis), lalu Worker `143829b5` di-deploy 14:03 dan app, CLI, MCP baru dipasang langsung sesudahnya. Dicek: `/privacy` 200, `/signin` → Google, `/admin` dan `/v1/me` 401; copy Mac naik ke schema v35 dengan 229 Task, 8 Note, 0 perubahan menunggu; Settings › Overwritten dan Snapshots tampil; CLI dan MCP membaca Akun. Tidak bisa rollback ke Worker lama (v35), perbaikan hanya maju. Belum diuji di Akun Han: edit sungguhan saat Offline
  - [ ] Jendela putih sesudah pasang versi baru
    - [x] Penyebab (2026-12-12): app membaca Keychain di thread utama saat start. macOS menahan jawabannya sampai Han mengklik dialog (tiap install, karena signature ad-hoc berubah), WebKit tidak bisa menyalakan halaman selama itu, prosesnya mati, lalu "no current item to reload". Log kejadian asli dan uji dengan Keychain palsu menunjukkan jejak yang sama
    - [x] Perbaikan (Draft PR #76, branch `fix/keychain-wait-at-start`): Akun dibuka di thread sendiri; selama menunggu, jendela bilang "Opening your Account…" dan menyuruh memilih Always Allow. Dibuktikan di app debug: jendela hidup selama menunggu dan pulih walau proses halamannya dimatikan. `/code-review`: tanpa pelanggaran; ⌘Q saat menunggu kini langsung keluar (tadinya 15 detik). Dialog Keychain-nya sendiri tetap muncul tiap install
    - [x] PR #76 di-merge ke `main` (`340e185`, "ya" Han 2026-12-12, CI hijau 16/16). Ikut diperbaiki: tes jam miring yang kadang merah di CI karena tidak menunggu jawaban yang mengukur jam; kode app-nya benar
    - [ ] Terpasang lewat build install berikutnya, lalu dicek dengan dialog Keychain asli
- [ ] Han memakai Tasknotes online di Mac, browser, dan Windows, dan memberi Task ke orang lain

## Perlu Han lakukan

- [ ] 🔒 "ya" untuk merge PR #77 (website dan tampilan HP) ke `main`
  - Cara: balas "ya, merge #77" di chat; dikerjakan agen. Merge tidak men-deploy apa pun
  - Menahan: Tiket 04 live dan dicek di HP sungguhan
- [ ] 🔒 "ya" untuk deploy Worker supaya website terbuka di `tasknotes.adamaja.store`
  - Cara: sesudah merge, balas "ya, deploy website" di chat; dikerjakan agen
  - Menahan: Tiket 04 live dan dicek di HP sungguhan
- [ ] Cek website di HP sungguhan (Safari iPhone atau Chrome Android)
  - Cara: sesudah deploy, buka `tasknotes.adamaja.store` di HP: tambah Task, tambah foto, ketik di Note, tahan lalu seret Task, tambahkan ke layar utama
  - Menahan: Tiket 04 live dan dicek di HP sungguhan
- [ ] 🔒 "ya" untuk menaikkan Sign-up Limit dari 1 ke 10
  - Cara: sesudah website dicek, balas "ya, naikkan ke 10" di chat; dikerjakan agen lewat Admin
  - Menahan: Han memakai Tasknotes online di Mac, browser, dan Windows, dan memberi Task ke orang lain
- [ ] 🔒 "ya" untuk pasang build baru di Mac
  - Cara: balas "ya, pasang" di chat; dikerjakan agen dengan backup dulu. Membawa perbaikan jendela putih dan permintaan Bulk Change yang langsung muncul
  - Menahan: Terpasang lewat build install berikutnya, lalu dicek dengan dialog Keychain asli

- [x] 🔒 "ya" untuk merge perbaikan jendela putih ke `main`
  - Cara: balas "ya, merge" di chat; dikerjakan agen. Belum memasang apa pun; ikut di build install berikutnya
  - Menahan: Jendela putih sesudah pasang versi baru
- [x] 🔒 "ya" untuk deploy Worker dan pasang app Mac baru (Tiket 07)
  - Cara: balas "ya, deploy dan pasang" di chat; dikerjakan agen. Sesudah deploy, Worker lama menolak schema v35, jadi perbaikan hanya bisa maju
  - Menahan: Tiket 07: edit saat Offline (keputusan Han 2026-12-11)


## Riwayat sesi

- 2026-12-09 · 53bb3154
- 2026-12-09 · 97e95a1d
- 2026-12-11 · 94ade3fe
- 2026-12-12 · 074a97f6
- 2026-12-25 · 746ec388
