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
- [ ] Draft PR batch 6 disetujui Han
- [ ] Implementasi per tiket (dirinci setelah tiket disetujui)
- [ ] Han memakai Tasknotes online di Mac, browser, dan Windows, dan memberi Task ke orang lain

## Perlu Han lakukan

- [ ] Baca dan setujui Draft PR dokumen batch 6 (spec, 6 tiket, ADR 0015–0020)
  - Cara: buka Draft PR #70 di GitHub, atau baca `.scratch/tasknotes-batch-6/spec.md`; balas "ya" atau sebutkan yang diubah
  - Menahan: Draft PR batch 6 disetujui Han

## Riwayat sesi

- 2026-12-09 · 53bb3154
