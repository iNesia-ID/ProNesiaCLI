# Custom Plugins — plugin Studio lokal di dalam Nesia

[Beranda](README.md) / [Instalasi](README.md#instalasi) / [Dokumentasi](README.md#dokumentasi) / [Kontribusi](CONTRIBUTING.md) / [Kode etik](CODE_OF_CONDUCT.md)

Custom Plugins sekarang menyimpan paket plugin lengkap di pengaturan lokal Roblox Studio. Plugin dapat memiliki beberapa modul Luau, panel dock sendiri, event, pengaturan persisten dan akses objek Plugin milik Nesia. Setelah dipasang, membuka dan menggunakan plugin tidak memerlukan AI, terminal atau bridge. Fitur plugin yang memakai jaringan tetap membutuhkan koneksi.

Library ini berlaku untuk pengguna Studio lokal dan tersedia lintas place. Plugin tetap membutuhkan Nesia sebagai host; paket JSON bukan plugin `.rbxmx` mandiri. Kode tidak dimasukkan ke game yang dipublikasikan.

## Cara mencoba

1. Jalankan `pronesia install` setelah memperbarui paket npm, lalu buka ulang Studio.
2. Buka Nesia → **Custom Plugins**. Halaman ini berfungsi walaupun indikator bridge Offline.
3. Klik **Load Selection Tools example**, lalu **Install package** dan **Open**.
4. Pilih beberapa Part. Panel Selection Tools menunjukkan jumlah objek, menyimpan pilihan Anchored, dan menerapkannya dengan Undo.
5. Gunakan **Stop**, **Open**, **Disable/Enable**, **Export / edit**, atau **Remove**. Remove memerlukan klik konfirmasi dan menghapus pengaturan plugin juga.

Saat meminta AI membuat plugin: `Buat plugin Studio offline pembuat jalan dengan panel pengaturan. Baca custom_plugin_reference dan gunakan manage_hosted_plugin untuk memasang paket nesia-plugin-v1.` AI perlu bridge untuk memasang/mengubah kode; pengguna tidak memerlukannya setelah paket terpasang.

## Berbagi plugin antar pengguna

Plugin bisa dibagikan ke pengguna ProNesiaCLI lain atau dipindahkan ke komputer lain melalui paket JSON. Pengirim dan penerima menggunakan halaman **Custom Plugins**; tidak perlu membuat ulang plugin atau meminta AI mengerjakannya kembali.

### Pengirim: export dan bagikan

1. Pilih plugin di library, lalu klik **Export / edit**.
2. Paket JSON muncul di editor. Salin seluruh isinya dan simpan sebagai file, misalnya `selection-tools.json`.
3. Kirim file tersebut melalui chat, repository GitHub, atau media berbagi file pilihanmu.

### Penerima: import dan jalankan

1. Pasang ProNesiaCLI dan buka **Custom Plugins** di Roblox Studio.
2. Klik **Clear / new import** untuk membersihkan draft sebelumnya.
3. Buka file `.json` yang diterima, salin seluruh isinya, lalu tempel ke editor paket.
4. Periksa kode paket, lalu klik **Install package**. Paket dikompilasi dan disimpan ke library lokal.
5. Klik **Open** untuk menjalankan plugin. Sesudah terpasang, plugin dapat digunakan lintas place pada pengguna Studio tersebut.

Export menampilkan JSON di editor; penyimpanan dan pembukaan file dilakukan dengan salin-tempel. Paket membawa metadata dan source modul plugin. Pengaturan pribadi plugin, data place, serta sesi runtime tidak ikut diekspor. Resource eksternal yang dipakai kode plugin tetap memerlukan akses dari komputer penerima.

Paket berbagi menjalankan kode Luau dengan akses plugin Studio, jadi periksa kode dari pengirim sebelum menekan **Open**. Instalasi sendiri tidak menjalankan entry plugin.

### Memperbarui plugin yang dibagikan

Pengirim mempertahankan ID plugin dan menaikkan versi paket. Penerima memilih **Export / edit** pada plugin yang sudah terpasang untuk merekam versi lokal, mengganti isi editor dengan JSON versi baru, lalu menekan **Install package**. Versi baru harus lebih tinggi; gunakan **Refresh library** jika library berubah dari jendela Studio lain.

## Paket dan SDK

Kontrak lengkap: `bridge/plugin-reference.md`. Contoh paket: `custom-plugin-src/examples/selection-tools.json` (juga tersedia dari tool `hosted_plugin_example`).

Runtime/editor: `custom-plugin-src/HostedPlugins.luau` dan `PageCustomPlugins.luau`. Jalankan `python scripts/build_custom_plugins.py` setelah mengubah source untuk memasukkannya ke `dist/ProNesiaCLI.rbxmx`.

- Instalasi mengompilasi seluruh modul sebelum menyimpan, tetapi tidak menjalankannya.
- Open menjalankan entry; tombol Open berikutnya membuka kembali panel yang sama.
- Update harus menaikkan versi dan menyebut versi sebelumnya. Runtime berhenti setelah update. Satu versi sebelumnya disimpan untuk rollback.
- `ctx.panel`, `ctx.connect`, `ctx.track`, `ctx.defer` mengelola UI dan cleanup.
- `ctx.getSetting/setSetting` menyimpan konfigurasi dengan namespace per plugin.
- `ctx.undo` membungkus perubahan place dalam recording Undo.
- `ctx.plugin` (juga global `plugin`) memberi akses terbatas ke Plugin host: toolbar, dock widget, action/menu, mouse, OpenScript, dan `GetSetting/SetSetting` dengan namespace paket. Pohon instance dan pengaturan Nesia sendiri (termasuk token bridge) tidak tersedia. Resource yang dibuat lewat API langsung harus didaftarkan untuk cleanup.
- Kode paket tidak bisa memakai `script`, `getfenv`/`setfenv`, `debug` (selain traceback/profilebegin/profileend), atau `_G` milik Nesia; `_G` terpisah per paket.
- Library tersimpan sebagai JSON dalam Plugin settings, dibatasi 3 MB; paket maksimal 32 modul / 300 KB source. Ekspor ke editor JSON dan salin ke file sebagai backup.
- Jika perubahan dari jendela Studio lain terdeteksi, penulisan ditolak; gunakan Refresh library untuk membaca library terbaru. Pemeriksaan ini bukan transaksi lintas proses yang atomik.

## Batas dan status verifikasi

Ini bukan sandbox atau penghenti paksa kode. Loop tanpa akhir dan task/event yang tidak didaftarkan ke lifecycle tidak dapat dijamin berhenti. Library tidak autostart kode; pengguna membuka plugin dari Nesia. Menutup panel menyembunyikannya, sedangkan Stop menjalankan cleanup. Pengaturan tersimpan; log runtime dibatasi 40 pesan per plugin dan hanya untuk sesi saat ini.

Tool command Luau lama tetap tersedia untuk kompatibilitas, tetapi tidak sama dengan library plugin offline dan tidak ditampilkan di halaman baru.

Pengujian backend: `node --test tests/*.test.mjs`. Pemeriksaan distribusi: `python -m unittest discover -s tests -p "test_*.py"`. Untuk memeriksa eksekusi Luau dan tampilan plugin, gunakan langkah pengujian Studio berikut.

## Uji penerimaan di Studio

- Install contoh, Open, periksa panel dan jumlah selection.
- Ubah pilihan Anchored, jalankan, periksa Part dan Undo/Redo.
- Stop → pastikan panel hilang dan handler selection tidak aktif; Open → panel tunggal muncul kembali dengan pengaturan tersimpan.
- Disable → Open harus ditolak; Enable → Open kembali berhasil.
- Putuskan bridge lalu ulangi Open, penggunaan panel, Stop dan pengaturan.
- Tutup/buka Studio tanpa bridge; library dan pengaturan harus tetap tersedia.
- Export, naikkan versi, ubah label, Install update; pastikan versi lama berhenti. Rollback lalu Open memulihkan implementasi sebelumnya.
- Instal kode sintaks salah: paket lama harus tetap utuh. Instal kode yang error pada entry: log error muncul dan resource yang tracked dibersihkan.
- Buka dua jendela Studio dan ubah library; perubahan stale harus ditolak saat terdeteksi.
- Export backup lalu Remove; paket dan pengaturannya hilang. Import backup mengembalikan kode (settings tidak termasuk ekspor).


## Perbaikan konflik instalasi

Refresh library sekarang membaca ulang Plugin settings, bukan hanya menggambar
ulang UI. AI dapat memanggil manage_hosted_plugin operation refresh tanpa id.
Untuk paket baru, expectedVersion harus dihilangkan atau 0; untuk update, isi
versi yang sedang terpasang dan naikkan package.version. Error sekarang
membedakan library stale, versi tidak cocok, versi tidak naik, dan paket belum
terpasang. Refresh tidak menimpa draft editor atau mengizinkan overwrite paksa.
