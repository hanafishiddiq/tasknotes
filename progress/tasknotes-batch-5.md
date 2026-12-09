# Tasknotes batch 5

Tujuan akhir: Tasknotes di /Applications berisi 7 perubahan batch 5 dari List "Tasknotes Features", dipasang dengan satu build dan dicek Han.

Keputusan Han (2026-12-09): 7 item kecil dulu; Database Online per akun, versi website, versi Windows, dan Assign Task to People dirancang sesudahnya lewat /grill-with-docs. Ejaan tag yang dibetulkan berlaku di semua Task. Sort Priority/Difficulty mengabaikan grup status (Completed tetap di bawah). Spec: `.scratch/tasknotes-batch-5/spec.md`.

## Progres

- [x] Cakupan dan spec batch 5 tertulis
- [ ] Bug: ejaan tag bisa dibetulkan (berlaku di semua Task)
  - [x] Penyebab dibuktikan: inti menolak perubahan yang hanya beda huruf besar-kecil ("Nothing to save"), dan ejaan pertama selalu menang
  - [x] Diperbaiki dengan TDD di inti; CLI, MCP, jendela ikut (tes masing-masing); GLOSSARY entri Tag
  - [x] Review independen; diperbaiki: Task lain naik revisi sekali per simpan dan waktu Updated ikut bergerak
  - [x] Draft PR #65, semua tes lulus di folder build terpisah
  - [ ] Merge ke main (menunggu "ya" Han)
- [ ] Sort Priority/Difficulty: Very High paling atas, tanpa grup In Progress/Ready
  - [x] Inti dengan TDD: urutan baru, paging tanpa dobel/terlewat, indeks baru skema v28 (dibuktikan lewat query plan)
  - [x] Jendela: satu blok tanpa judul, Completed di bawah; judul khusus pembaca layar agar aksesibilitas tetap lulus
  - [x] ADR 0014, AGENTS.md, README, PRODUCT, DESIGN, teks alat MCP
  - [x] Review independen; diperbaiki: drop yang tidak mengubah urutan dalam statusnya tidak lagi memunculkan "Nothing to save"
  - [x] Draft PR #66, semua tes lulus
  - [ ] Merge ke main (menunggu "ya" Han)
- [ ] Klik kanan Task: set Difficulty
- [ ] Klik kanan Task: Move to List lain (termasuk sub-list)
- [ ] Cmd+Enter di notes Task baru menyimpan
- [ ] Foto langsung di notes Task baru
- [ ] Jendela mengingat ukuran dan posisi terakhir
- [ ] Semua PR di main, satu build ke /Applications
- [ ] App batch 5 dicek Han

## Perlu Han lakukan

## Riwayat sesi
