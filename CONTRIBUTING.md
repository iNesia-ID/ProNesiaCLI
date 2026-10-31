# Berkontribusi ke ProNesiaCLI

[Beranda](README.md) / [Instalasi](README.md#instalasi) / [Dokumentasi](README.md#dokumentasi) / [Kontribusi](CONTRIBUTING.md) / [Kode etik](CODE_OF_CONDUCT.md)

Kontribusi berupa perbaikan bug, dokumentasi, pengujian, dan fitur dipersilakan. Gunakan bahasa Indonesia atau Inggris yang jelas dalam issue, commit, dan pull request (PR). Semua peserta mengikuti [Kode Etik](CODE_OF_CONDUCT.md).

## Sebelum mulai

- Cari issue dan PR yang sudah ada agar pekerjaan tidak terduplikasi.
- Untuk fitur besar, dependensi baru, atau perubahan arsitektur, buka issue terlebih dahulu untuk menyepakati masalah dan ruang lingkup dengan maintainer.
- Perbaikan kecil dan dokumentasi boleh langsung diajukan melalui PR.
- Laporkan bug dengan langkah reproduksi, hasil yang diharapkan, hasil aktual, dan versi lingkungan. Jangan menyertakan token atau data pribadi.

## Menyiapkan lingkungan

Gunakan Windows 10 versi 1809+ atau Windows 11, Node.js 22+, dan Git. Python 3.10+ diperlukan untuk test dan build modul custom plugin. Roblox Studio diperlukan untuk menguji integrasi.

1. Fork repository ke akunmu, lalu clone fork tersebut.
2. Buat branch dari branch default terbaru, misalnya `fix/terminal-reconnect`, `feat/plugin-search`, atau `docs/install-guide`.
3. Buka terminal di folder repository. Test Node memakai modul bawaan Node.js dan tidak memerlukan instalasi dependensi tambahan saat ini.

```bat
git switch -c fix/nama-perbaikan
npm test
npm run test:build
```

Installer mengubah instalasi lokal, plugin Studio, dan pengaturan autostart. Untuk menguji pemasangan tanpa autostart dan tanpa menambah CLI AI:

```bat
npm install --global .
pronesia install --no-autostart --ai 0
```

## Peta kode

| Lokasi | Tanggung jawab |
| --- | --- |
| `bin/` | Perintah npm `pronesia` |
| `bridge/` | Server lokal, terminal, integrasi AI, dan alat proyek |
| `scripts/` | Installer, pengelolaan bridge, dan build modul custom plugin |
| `custom-plugin-src/` | Source Luau manager dan runtime custom plugin |
| `dist/ProNesiaCLI.rbxmx` | Plugin Studio distribusi |
| `skills/` | Materi dan referensi skill bawaan |
| `tests/` | Test Node.js dan Python |

Untuk perubahan di `custom-plugin-src/`, jalankan `npm run build:custom-plugins` dan sertakan perubahan dist yang dihasilkan. Builder ini memperbarui modul custom plugin pada dist yang disertakan. Jelaskan perubahan langsung pada dist yang tidak dapat direproduksi lewat builder tersebut. Jangan mengubah asset tertanam atau vendor tanpa alasan dan asal perubahan yang jelas.

## Aturan perubahan

- Satu PR menangani satu masalah atau fitur yang saling terkait. Hindari pemformatan ulang massal di luar ruang lingkup.
- Ikuti gaya kode file yang disentuh. Gunakan nama yang jelas dan komentar hanya saat diperlukan untuk menjelaskan alasan atau batasan perilaku.
- Pertahankan kompatibilitas Windows, Node.js 22+, instalasi npm. Perubahan yang memutus kompatibilitas harus dijelaskan di issue dan PR.
- Pertahankan bind loopback, validasi token, pemeriksaan request, dan konfirmasi penghapusan data pribadi.
- Tambahkan test regresi untuk bug atau perilaku baru jika memungkinkan. Perubahan dokumentasi saja tidak memerlukan test kode baru.
- Perbarui dokumentasi ketika perintah, konfigurasi, atau perilaku pengguna berubah.
- Jangan commit `.pronesia/`, `.env`, API key, token, log pribadi, cache, backup, atau hasil paket `.tgz`.
- Jangan menghapus atribusi dan lisensi komponen. Kontribusikan hanya materi yang berhak kamu bagikan; catat sumber dan lisensi dependensi atau asset baru di `THIRD_PARTY_NOTICES.md`.
- Bantuan AI boleh digunakan, tetapi pengirim PR bertanggung jawab memahami, meninjau, dan memverifikasi perubahan tersebut.

## Validasi sebelum PR

Untuk perubahan kode, jalankan:

```bat
npm test
npm run test:build
```

Tambahkan pemeriksaan sesuai bagian yang berubah:

| Perubahan | Pemeriksaan tambahan |
| --- | --- |
| Source custom plugin | `npm run build:custom-plugins`, lalu jalankan kembali test Python |
| Packaging / perintah npm | `npm pack --dry-run`; uji arsip dengan prefix npm terisolasi dan periksa `pronesia --help` |
| Installer npm / PowerShell | Uji pemasangan dan pembaruan di Windows; pastikan data pengguna tetap tersimpan |
| UI / terminal / integrasi Studio | Reproduksi langsung di Roblox Studio dan sertakan hasil atau screenshot yang relevan |
| Dokumentasi | Periksa tautan, nama file, dan contoh perintah |

Test otomatis tidak menggantikan pengujian Studio. Dalam PR, tuliskan perintah yang dijalankan dan hasilnya. Sebutkan pemeriksaan yang belum dapat dilakukan beserta alasannya; jangan menyatakan pengujian berhasil tanpa menjalankannya.

## Commit dan pull request

Gunakan judul commit ringkas yang menjelaskan perubahan, misalnya `fix: pertahankan exit code installer` atau `docs: jelaskan instalasi npm`. Prefix `feat:`, `fix:`, `docs:`, `test:`, `refactor:`, dan `chore:` dianjurkan.

1. Push branch ke fork kamu dan buka PR menuju branch default repository utama.
2. Isi template PR: masalah, perubahan, cara validasi, serta risiko atau keterbatasan.
3. Tautkan issue terkait; gunakan `Closes #123` hanya jika PR benar-benar menyelesaikannya.
4. Sertakan screenshot sebelum/sesudah untuk perubahan UI. Tutupi informasi pribadi.
5. Gunakan draft PR jika pekerjaan belum siap ditinjau.
6. Tanggapi review dan selesaikan konflik dengan branch tujuan. Hindari force-push saat review tanpa memberi tahu reviewer.

Maintainer menilai kesesuaian fitur, kualitas kode, kompatibilitas, dan bukti pengujian sebelum merge. PR dapat diminta dipecah, direvisi, atau ditutup dengan alasan. Persetujuan review tidak memberikan hak untuk menerbitkan rilis; versi dan publikasi dikelola maintainer.

## Lisensi

Pertahankan atribusi dan ketentuan komponen pihak ketiga yang dicatat di [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Sertakan sumber dan lisensi untuk materi pihak ketiga yang ditambahkan. Panduan kontribusi ini tidak mengubah kepemilikan kode atau memberikan lisensi baru.
