<div align="center">

<a href="https://github.com/iNesia-ID/ProNesiaCLI"><img src="docs/assets/banner.svg" alt="ProNesiaCLI — Terminal AI dan alat proyek untuk Roblox Studio" width="100%" /></a>

<br />

<a href="RELEASE-NOTES.md"><img alt="Versi 0.5.12" src="https://img.shields.io/badge/versi-0.5.12-a78bfa?style=for-the-badge&amp;labelColor=0d1726" /></a>
<img alt="Roblox Studio" src="https://img.shields.io/badge/Roblox_Studio-plugin-38bdf8?style=for-the-badge&amp;logo=robloxstudio&amp;logoColor=white&amp;labelColor=0d1726" />
<img alt="Node.js 22+" src="https://img.shields.io/badge/Node.js-22%2B-64edc2?style=for-the-badge&amp;logo=nodedotjs&amp;logoColor=white&amp;labelColor=0d1726" />
<img alt="Windows 10 / 11" src="https://img.shields.io/badge/Windows-10%20%2F%2011-ffb26b?style=for-the-badge&amp;labelColor=0d1726" />
<a href="https://github.com/iNesia-ID/ProNesiaCLI/stargazers"><img alt="GitHub stars" src="https://img.shields.io/github/stars/iNesia-ID/ProNesiaCLI?style=for-the-badge&amp;logo=github&amp;color=f4f7fb&amp;labelColor=0d1726" /></a>

<h3>Terminal AI, konteks proyek, dan alat Studio — semuanya di dalam Roblox Studio.</h3>

<a href="#instalasi"><strong>🚀 Mulai</strong></a> ·
<a href="#fitur"><strong>✨ Fitur</strong></a> ·
<a href="#pemakaian"><strong>🎮 Pemakaian</strong></a> ·
<a href="#dokumentasi"><strong>📚 Dokumentasi</strong></a> ·
<a href="CONTRIBUTING.md"><strong>🤝 Kontribusi</strong></a>

</div>

<br />

<a id="instalasi"></a>

## 🚀 Instalasi kilat

Cukup **dua perintah**. Tanpa ZIP, tanpa launcher CMD.

```bat
npm install --global github:iNesia-ID/ProNesiaCLI
pronesia install
```

> [!TIP]
> `pronesia install` memasang integrasi Studio ke `%LOCALAPPDATA%\ProNesiaCLI` lalu langsung menyalakan bridge lokal. Setelah itu, buka ulang Roblox Studio dan ProNesiaCLI sudah muncul di menu **Plugins**.

<details>
<summary><strong>📋 Kebutuhan sistem</strong></summary>

<br />

| Kebutuhan | Versi |
| --- | --- |
| Windows | 10 versi 1809+ atau 11 |
| Roblox Studio | Versi terbaru |
| Node.js | 22 atau lebih baru |
| Git | Diperlukan untuk instal dari GitHub |

</details>

<details>
<summary><strong>⚙️ Instal tanpa autostart / tanpa CLI AI tambahan</strong></summary>

<br />

```bat
pronesia install --no-autostart --ai 0
```

Pilihan `--ai`: `1` Claude · `2` Codex · `3` Gemini · `4` semua · `0` lewati. Bisa digabung dengan koma, misalnya `--ai 1,3`.

</details>

<details>
<summary><strong>🔄 Memperbarui ke versi terbaru</strong></summary>

<br />

```bat
npm install --global github:iNesia-ID/ProNesiaCLI
pronesia install
```

Pengaturan dan data pribadi tetap aman saat pemasangan ulang.

</details>

<a id="fitur"></a>

## ✨ Fitur

<a href="#pemakaian"><img src="docs/assets/features.svg" alt="Fitur: Terminal AI (Claude, Codex, Gemini), AI dan konteks (memori proyek, skill Roblox bawaan), alat proyek (snapshot, board, flow, diagnostik), dan custom plugins (buat, ekspor, bagikan lewat paket JSON)" width="100%" /></a>

## 🧩 Cara kerjanya

```mermaid
flowchart LR
    A["🎮 Roblox Studio<br/>Plugin ProNesiaCLI"] <-->|"HTTP lokal"| B["🌉 Bridge<br/>127.0.0.1:38471"]
    B <--> C["🤖 CLI AI<br/>Claude · Codex · Gemini"]
    B <--> D["🗂️ Data lokal<br/>memori · chat · skill"]
```

Semua berjalan **di komputer kamu sendiri**. Bridge hanya mendengarkan `127.0.0.1`, jadi tidak ada server pihak ketiga di tengah-tengah.

<a id="pemakaian"></a>

## 🎮 Pemakaian

1. **Buka ulang** Roblox Studio setelah instalasi.
2. Buka place, lalu pilih **Plugins → ProNesiaCLI**.
3. **Izinkan** koneksi ke `127.0.0.1` saat Studio meminta izin.
4. Buka tab **Terminal**, lalu jalankan CLI AI pilihanmu.

> [!NOTE]
> Kamu login dengan akunmu sendiri di CLI AI, dan tab AI memakai API key milikmu sendiri.

### Perintah harian

| Perintah | Fungsi |
| --- | --- |
| `pronesia install` | Memasang atau memperbarui integrasi Studio |
| `pronesia install --no-autostart` | Memasang tanpa start otomatis saat login Windows |
| `pronesia install --ai 0` | Melewati instalasi CLI AI tambahan |
| `pronesia start` | Menyalakan bridge di background |
| `pronesia stop` | Menghentikan bridge |
| `pronesia uninstall` | Menghapus integrasi dan menanyakan penghapusan data |
| `pronesia --version` | Menampilkan versi paket perintah |

## 🔒 Data & privasi

> [!IMPORTANT]
> Data lokal tersimpan di `%LOCALAPPDATA%\ProNesiaCLI\.pronesia`, termasuk **token, API key, percakapan, dan memori proyek**. Folder ini dikecualikan dari Git dan paket npm. **Jangan bagikan folder ini ke siapa pun.**

<details>
<summary><strong>🗑️ Cara uninstall</strong></summary>

<br />

Hapus integrasi Studio dulu, baru paket npm. Data pribadi hanya dihapus setelah kamu mengetik konfirmasi `YA`.

```bat
pronesia uninstall
npm uninstall --global pronesia-cli
```

</details>

<a id="dokumentasi"></a>

## 📚 Dokumentasi

| Tujuan kamu | Buka di sini |
| --- | --- |
| 📖 Panduan lengkap | [Panduan HTML](Panduan%20ProNesiaCLI.html), unduh lalu buka di browser |
| 🧩 Membuat plugin sendiri | [Custom plugins](CUSTOM-PLUGINS.md) |
| 🧠 Menjelajahi skill Roblox | [Daftar skill bawaan](skills/README.md) |
| 📝 Melihat perubahan versi | [Catatan rilis](RELEASE-NOTES.md) |
| 🤝 Ikut mengembangkan | [Panduan kontribusi](CONTRIBUTING.md) · [Kode etik](CODE_OF_CONDUCT.md) |
| ⚖️ Asal komponen | [Atribusi dan lisensi](THIRD_PARTY_NOTICES.md) |

<details>
<summary><strong>🛠️ Untuk developer</strong></summary>

<br />

| Folder | Isi |
| --- | --- |
| `bridge/` | Source bridge lokal |
| `dist/ProNesiaCLI.rbxmx` | Plugin Studio |
| `custom-plugin-src/` | Source modul custom plugin |

```bat
npm test
npm run test:build
npm run build:custom-plugins
npm pack --dry-run
```

Test dan build Python memerlukan Python 3.10+. `build:custom-plugins` memperbarui modul custom plugin di dalam dist yang sudah ada. Pengujian UI, terminal, dan pemasangan akhir memerlukan Windows dengan Roblox Studio.

</details>

## 🤝 Gabung komunitas

Perbaikan kecil, dokumentasi, pengujian, sampai fitur baru, semuanya diterima!

<table>
<tr>
<td width="33%" valign="top">

### 🛠️ Kembangkan
Siapkan lingkungan, pilih perubahan, lalu ajukan pull request.

<a href="CONTRIBUTING.md"><strong>Panduan kontribusi →</strong></a>

</td>
<td width="33%" valign="top">

### 🐛 Laporkan bug
Sertakan langkah reproduksi, lingkungan, dan hasil yang kamu temukan.

<a href="https://github.com/iNesia-ID/ProNesiaCLI/issues/new?template=bug_report.md"><strong>Buat laporan →</strong></a>

</td>
<td width="33%" valign="top">

### 💡 Usulkan ide
Ceritakan kebutuhanmu dan perilaku yang ingin diperbaiki.

<a href="https://github.com/iNesia-ID/ProNesiaCLI/issues/new?template=feature_request.md"><strong>Ajukan fitur →</strong></a>

</td>
</tr>
</table>

### Kontributor

<a href="https://github.com/iNesia-ID/ProNesiaCLI/graphs/contributors"><img src="https://contrib.rocks/image?repo=iNesia-ID/ProNesiaCLI" alt="Kontributor ProNesiaCLI" /></a>

<br />

<a href="#pemakaian"><img src="docs/assets/studio-workflow.svg" alt="Ilustrasi orisinal ProNesiaCLI: terminal terhubung melalui bridge lokal ke dunia Roblox isometrik" width="100%" /></a>

---

<div align="center">

**ProNesiaCLI** dibuat dengan 💚 oleh komunitas [iNesia-ID](https://github.com/iNesia-ID)

<sub>Kalau project ini membantu, kasih ⭐ ya, biar makin banyak yang tahu!</sub>

<br /><br />

<a href="#instalasi">Instalasi</a> · <a href="#fitur">Fitur</a> · <a href="CONTRIBUTING.md">Kontribusi</a> · <a href="THIRD_PARTY_NOTICES.md">Atribusi</a> · <a href="https://github.com/iNesia-ID/ProNesiaCLI">GitHub</a>

</div>
