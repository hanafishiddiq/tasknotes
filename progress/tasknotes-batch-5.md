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
- [ ] Klik kanan Task: set Difficulty dan Move to List lain (termasuk sub-list)
  - [x] Menu klik kanan: submenu Difficulty dan Move to (sub-list menjorok di bawah induknya, List di Removed tidak muncul, tempat sekarang dicentang)
  - [x] Review independen; diperbaiki: List yang belum dimuat tetap tercentang, tooltip ganda hilang, menu panjang bisa di-scroll tanpa menutup
  - [x] Draft PR #67, semua tes lulus (1692)
  - [ ] Merge ke main (menunggu "ya" Han)
- [ ] Notes Task baru: foto langsung dan Cmd+Enter menyimpan
  - [x] Inti: Task dan fotonya ditulis dalam satu transaksi; foto yang ditolak tidak meninggalkan apa pun
  - [x] Jendela: notes Task baru memakai editor yang sama dengan Task terbuka; foto tampil sebelum Task ada; ⌘↩ menambah Task, ↩ baris baru; draf tetap ada saat gagal
  - [x] Draft PR #69, semua tes lulus (inti, shell 82, jendela 1699)
  - [x] Review independen; diperbaiki: foto yang di-copy dari draf ke Task lain tetap tampil, foto draf tidak tertahan di memori sesudah halaman dimuat ulang, draf tetap terbuka selama foto masih dikirim, Add task menampilkan ⌘↵
  - [ ] Merge ke main (menunggu "ya" Han)
- [ ] Jendela mengingat ukuran dan posisi terakhir
  - [x] Disimpan saat dipindah/di-resize (dalam 1 detik), saat ditutup/disembunyikan, dan saat quit; full screen tidak dipulihkan
  - [x] Tempat di luar layar atau di bawah ukuran minimum kembali ke tengah; ukuran lebih besar dari layar dipotong
  - [x] Review independen dan perbaikannya; dicek native di app debug (pindah, quit, buka lagi, full screen, kill -9, di luar layar)
  - [x] Draft PR #68, semua tes lulus
  - [ ] Merge ke main (menunggu "ya" Han)
- [ ] Semua PR di main, satu build ke /Applications
  - [x] Uji gabungan kelima PR di satu cabang sementara: tanpa konflik, semua tes lulus
- [ ] App batch 5 dicek Han

## Perlu Han lakukan

- [ ] Beri "ya" untuk merge PR #64–#69 ke main
  - Cara: balas "ya merge batch 5" di chat
  - Menahan: Semua PR di main, satu build ke /Applications
- [ ] Beri "ya" untuk satu build dan pasang ke /Applications (store asli di-backup dulu), lalu hapus cache build
  - Cara: balas "ya build" di chat; selama build dan pasang, Tasknotes ditutup sebentar
  - Menahan: Semua PR di main, satu build ke /Applications
- [ ] Cek app batch 5 sesudah dipasang (sekitar 10 menit): ejaan Tag, sort, klik kanan, foto di Task baru + ⌘↩, jendela ingat tempat
  - Cara: daftar langkah uji ada di laporan sesudah build
  - Menahan: App batch 5 dicek Han

## Riwayat sesi
