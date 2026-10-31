<div align="center">

<a href="https://github.com/anam2801/ProNesiaCLI"><img src="docs/assets/banner.svg" alt="ProNesiaCLI / Terminal AI dan alat proyek untuk Roblox Studio" width="100%" /></a>

<br />

<a href="#instalasi"><img alt="Mulai instalasi" src="https://img.shields.io/badge/MULAI-INSTALASI-22c99a?style=for-the-badge&amp;labelColor=122033" /></a>
<a href="CONTRIBUTING.md"><img alt="Ikut kontribusi" src="https://img.shields.io/badge/IKUT-KONTRIBUSI-8b7cf6?style=for-the-badge&amp;labelColor=122033" /></a>
<a href="https://github.com/anam2801/ProNesiaCLI/issues"><img alt="Diskusi di issues" src="https://img.shields.io/badge/BUG_%26_IDE-ISSUES-ffb26b?style=for-the-badge&amp;labelColor=122033" /></a>

<br /><br />

<a href="#fitur">Fitur</a> &nbsp; / &nbsp;
<a href="#instalasi">Instalasi</a> &nbsp; / &nbsp;
<a href="#pemakaian">Pemakaian</a> &nbsp; / &nbsp;
<a href="#dokumentasi">Dokumentasi</a> &nbsp; / &nbsp;
<a href="CONTRIBUTING.md">Kontribusi</a> &nbsp; / &nbsp;
<a href="CODE_OF_CONDUCT.md">Kode etik</a>

<br /><br />

<img alt="Windows 10 / 11" src="https://img.shields.io/badge/Windows-10%20%2F%2011-38bdf8?style=flat-square&amp;labelColor=122033" />
<img alt="Node.js 22+" src="https://img.shields.io/badge/Node.js-22%2B-64edc2?style=flat-square&amp;labelColor=122033" />
<a href="RELEASE-NOTES.md"><img alt="Versi 0.5.12" src="https://img.shields.io/badge/Versi-0.5.12-c4b5fd?style=flat-square&amp;labelColor=122033" /></a>

</div>

<a id="fitur"></a>

## Dari ide ke place, dalam satu workspace

ProNesiaCLI menghubungkan plugin Roblox Studio dengan bridge lokal di Windows. Jalankan CLI AI dari tab Terminal, gunakan konteks proyek, dan kelola alat Studio dari workspace yang sama.

| Bagian | Kegunaan |
| --- | --- |
| Terminal | Menjalankan CLI AI yang terpasang di komputer |
| AI & konteks | Percakapan, memori proyek, dan skill Roblox bawaan |
| Alat proyek | Snapshot, board, flow, dan diagnostik Studio |
| Custom plugins | Mengelola paket plugin lokal melalui manager bawaan |

## Instalasi

Instalasi melalui npm. Siapkan Windows 10 versi 1809+ atau Windows 11, Roblox Studio, Node.js 22+, dan Git untuk instalasi dari GitHub.

```bat
npm install --global github:anam2801/ProNesiaCLI
pronesia install
```

Tidak perlu mengunduh ZIP atau menjalankan launcher CMD. npm menyediakan perintah `pronesia`; `pronesia install` memasang integrasi Studio ke `%LOCALAPPDATA%\ProNesiaCLI` dan menyalakan bridge lokal.

Untuk melewati instalasi CLI AI tambahan dan menonaktifkan autostart:

```bat
pronesia install --no-autostart --ai 0
```

### Memperbarui

```bat
npm install --global github:anam2801/ProNesiaCLI
pronesia install
```

Pengaturan dan data pribadi tetap disimpan saat pemasangan ulang.

## Pemakaian

1. Buka ulang Roblox Studio setelah instalasi.
2. Buka place, lalu pilih **Plugins → ProNesiaCLI**.
3. Izinkan koneksi ke `127.0.0.1` ketika Studio meminta izin.
4. Buka tab Terminal dan jalankan CLI AI yang kamu gunakan. Login menggunakan akunmu sendiri; tab AI menggunakan API key milikmu.

| Perintah | Fungsi |
| --- | --- |
| `pronesia install` | Memasang atau memperbarui integrasi Studio |
| `pronesia install --no-autostart` | Memasang tanpa start otomatis saat login Windows |
| `pronesia install --ai 0` | Melewati instalasi CLI AI tambahan |
| `pronesia start` | Menyalakan bridge di background |
| `pronesia stop` | Menghentikan bridge |
| `pronesia uninstall` | Menghapus integrasi dan menanyakan penghapusan data |
| `pronesia --version` | Menampilkan versi paket perintah |

Pilihan `--ai`: `1` Claude, `2` Codex, `3` Gemini, `4` semua, `0` lewati. Gabungkan dengan koma, misalnya `--ai 1,3`.

Panduan lengkap: unduh [Panduan ProNesiaCLI.html](Panduan%20ProNesiaCLI.html) dan buka di browser. Lihat juga [custom plugins](CUSTOM-PLUGINS.md).

## Data & uninstall

Bridge memakai `127.0.0.1:38471`. Data lokal berada di `%LOCALAPPDATA%\ProNesiaCLI\.pronesia`, termasuk token, API key, percakapan, dan memori proyek. Folder tersebut dikecualikan dari Git dan paket npm.

Hapus integrasi Studio terlebih dahulu, lalu paket npm. Data pribadi hanya dihapus setelah konfirmasi `YA`:

```bat
pronesia uninstall
npm uninstall --global pronesia-cli
```

## Pengembangan

Source bridge tersedia di `bridge/`, plugin Studio di `dist/ProNesiaCLI.rbxmx`, dan source modul custom plugin di `custom-plugin-src/`. Perintah build di bawah memperbarui modul custom plugin pada plugin Studio yang disertakan.

```bat
npm test
npm run test:build
npm run build:custom-plugins
npm pack --dry-run
```

Test dan build Python memerlukan Python 3.10+. `build:custom-plugins` memperbarui modul custom plugin di dalam dist yang sudah ada. Pengujian interaksi UI, terminal, dan pemasangan akhir memerlukan Windows dengan Roblox Studio.

## Dokumentasi

| Tujuan kamu | Buka di sini |
| --- | --- |
| Mulai menggunakan ProNesiaCLI | [Instalasi](#instalasi) / [Perintah harian](#pemakaian) |
| Membaca panduan lengkap | [Panduan HTML](Panduan%20ProNesiaCLI.html) / unduh lalu buka di browser |
| Membuat plugin sendiri | [Custom plugins](CUSTOM-PLUGINS.md) |
| Menjelajahi skill Roblox | [Daftar skill bawaan](skills/README.md) |
| Melihat perubahan versi | [Catatan rilis](RELEASE-NOTES.md) |
| Ikut mengembangkan | [Panduan kontribusi](CONTRIBUTING.md) / [Kode etik](CODE_OF_CONDUCT.md) |
| Memeriksa asal komponen | [Atribusi dan lisensi](THIRD_PARTY_NOTICES.md) |

## Kontribusi

Perbaikan kecil, dokumentasi, pengujian, maupun fitur baru bisa dimulai dari sini.

<table>
<tr>
<td width="33%" valign="top">
<h3>Kembangkan</h3>
<p>Siapkan lingkungan, pilih perubahan, lalu ajukan pull request.</p>
<a href="CONTRIBUTING.md"><strong>Panduan kontribusi &rarr;</strong></a>
</td>
<td width="33%" valign="top">
<h3>Laporkan bug</h3>
<p>Sertakan langkah reproduksi, lingkungan, dan hasil yang kamu temukan.</p>
<a href="https://github.com/anam2801/ProNesiaCLI/issues/new?template=bug_report.md"><strong>Buat laporan &rarr;</strong></a>
</td>
<td width="33%" valign="top">
<h3>Usulkan ide</h3>
<p>Ceritakan kebutuhan pengguna dan perilaku yang ingin diperbaiki.</p>
<a href="https://github.com/anam2801/ProNesiaCLI/issues/new?template=feature_request.md"><strong>Ajukan fitur &rarr;</strong></a>
</td>
</tr>
</table>

[Issue terbuka](https://github.com/anam2801/ProNesiaCLI/issues) / [Pull request](https://github.com/anam2801/ProNesiaCLI/pulls) / [Aturan komunitas](CODE_OF_CONDUCT.md)

## Dari perintah ke dunia yang kamu bangun

<a href="#pemakaian"><img src="docs/assets/studio-workflow.svg" alt="Ilustrasi orisinal ProNesiaCLI: terminal terhubung melalui bridge lokal ke dunia Roblox isometrik" width="100%" /></a>

<sub>Desain vektor khusus ProNesiaCLI. Ilustrasi konsep alur kerja, bukan screenshot aplikasi.</sub>

## Atribusi

Lihat [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) untuk sumber dan lisensi komponen pihak ketiga.


---

<div align="center">

<strong>ProNesiaCLI</strong><br />
<a href="#fitur">Kembali ke fitur</a> / <a href="#instalasi">Instalasi</a> / <a href="CONTRIBUTING.md">Kontribusi</a> / <a href="https://github.com/anam2801/ProNesiaCLI">GitHub</a>

</div>
