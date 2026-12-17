<div align="center">

<a href="https://github.com/iNesia-ID/ProNesiaCLI"><img src="docs/assets/banner.svg" alt="ProNesiaCLI: terminal AI dan alat proyek untuk Roblox Studio" width="100%" /></a>

<br />

<a href="RELEASE-NOTES.md"><img alt="Versi 0.5.12" src="https://img.shields.io/badge/versi-0.5.12-a78bfa?style=for-the-badge&amp;labelColor=0d1726" /></a>
<img alt="Roblox Studio" src="https://img.shields.io/badge/Roblox_Studio-plugin-38bdf8?style=for-the-badge&amp;logo=robloxstudio&amp;logoColor=white&amp;labelColor=0d1726" />
<img alt="Node.js 22+" src="https://img.shields.io/badge/Node.js-22%2B-64edc2?style=for-the-badge&amp;logo=nodedotjs&amp;logoColor=white&amp;labelColor=0d1726" />
<img alt="Windows 10 / 11" src="https://img.shields.io/badge/Windows-10%20%2F%2011-ffb26b?style=for-the-badge&amp;labelColor=0d1726" />
<a href="https://github.com/iNesia-ID/ProNesiaCLI/stargazers"><img alt="GitHub stars" src="https://img.shields.io/github/stars/iNesia-ID/ProNesiaCLI?style=for-the-badge&amp;logo=github&amp;color=f4f7fb&amp;labelColor=0d1726" /></a>

<br /><br />

Jalankan CLI AI, simpan konteks proyek, dan pakai alat Studio langsung dari dalam Roblox Studio.

<a href="#instalasi"><strong>Instalasi</strong></a> &nbsp;·&nbsp;
<a href="#fitur"><strong>Fitur</strong></a> &nbsp;·&nbsp;
<a href="#pemakaian"><strong>Pemakaian</strong></a> &nbsp;·&nbsp;
<a href="#dokumentasi"><strong>Dokumentasi</strong></a> &nbsp;·&nbsp;
<a href="CONTRIBUTING.md"><strong>Kontribusi</strong></a>

</div>

<br />

<a id="instalasi"></a>

## Instalasi

Butuh Windows 10 (1809+) atau 11, Roblox Studio, Node.js 22+, dan Git.

```bat
npm install --global github:iNesia-ID/ProNesiaCLI
pronesia install
```

`pronesia install` memasang integrasi Studio ke `%LOCALAPPDATA%\ProNesiaCLI` dan menyalakan bridge lokal. Setelah itu buka ulang Roblox Studio.

<details>
<summary><strong>Instal tanpa autostart atau tanpa CLI AI tambahan</strong></summary>

<br />

```bat
pronesia install --no-autostart --ai 0
```

Pilihan `--ai`: `1` Claude, `2` Codex, `3` Gemini, `4` ketiga CLI npm, `0` lewati. Bisa digabung pakai koma, misalnya `--ai 1,3`. Untuk Devin CLI, gunakan [installer Windows resmi](https://docs.devin.ai/cli).

</details>

<details>
<summary><strong>Update ke versi terbaru</strong></summary>

<br />

Jalankan dua perintah yang sama, dan Studio boleh tetap terbuka. Tidak perlu uninstall dulu, dan pengaturan serta data pribadi tidak ikut terhapus.

```bat
npm install --global github:iNesia-ID/ProNesiaCLI
pronesia install
```

Nomor versi bisa tetap sama di antara update, jadi pakai id build untuk memastikan kode baru sudah terpasang. `pronesia --version` menampilkan versi dan id build paket yang baru diunduh, misalnya `0.5.12 (build 4d492367d18d)`. `pronesia install` mengganti bridge yang masih berjalan dengan bridge baru, lalu menampilkan id build yang sama di baris `Bridge berjalan`.

Studio perlu dibuka ulang hanya kalau plugin ikut berubah, dan `pronesia install` memberi tahu di akhir. Kalau hanya bridge yang berubah, plugin yang sedang terbuka tersambung lagi sendiri. Supaya plugin baru juga termuat tanpa buka ulang, nyalakan sekali setelan Studio **Reload plugin on file changes** (File > Studio Settings, cari "reload"). Plugin dari file lokal seperti ProNesiaCLI tidak diperbarui lewat Plugin terkelola, jadi tanpa setelan itu Studio baru membaca file plugin baru saat dibuka.

</details>

<a id="fitur"></a>

## Fitur

<a href="#pemakaian"><img src="docs/assets/features.svg" alt="Fitur: Terminal AI (Claude, Codex, Gemini, Devin), AI dan konteks (memori proyek, skill Roblox bawaan), alat proyek (snapshot, board, flow, diagnostik), dan custom plugins (buat, ekspor, bagikan lewat paket JSON)" width="100%" /></a>

## Cara kerjanya

```mermaid
flowchart LR
    A["Roblox Studio<br/>plugin ProNesiaCLI"] <-->|"HTTP lokal"| B["Bridge<br/>localhost:38471"]
    B <--> C["CLI AI<br/>Claude, Codex, Gemini, Devin"]
    B <--> D["Data lokal<br/>memori, chat, skill"]
```

Plugin di Studio bicara ke bridge yang jalan di komputer kamu sendiri. Bridge hanya mendengarkan alamat lokal PC ini (`localhost`), jadi tidak ada server pihak ketiga di antaranya.

<a id="pemakaian"></a>

## Pemakaian

1. Buka ulang Roblox Studio setelah instalasi.
2. Buka place, lalu pilih **Plugins → ProNesiaCLI**.
3. Izinkan koneksi ke `localhost` saat Studio meminta izin.
4. Buka tab **Terminal** dan jalankan CLI AI yang kamu pakai. Login pakai akunmu sendiri; tab AI memakai API key milikmu.

**Tab AI:** Setiap jawaban dapat menjalankan hingga 60 putaran tool. Untuk mengubah batas ini, atur variabel lingkungan `PRONESIA_AI_MAX_STEPS` (bilangan bulat positif) sebelum menjalankan bridge. Batas yang lebih tinggi dapat menambah waktu dan pemakaian token. Jika batas tercapai, kirim `continue` untuk melanjutkan.

**Mode dan izin di tab AI:** **Langsung** (direct) langsung mengubah place, **Tinjau** (review) menaruh edit script di tab **Changes** (tampil sebagai diff baris hijau/merah) dan menanyakan dulu tool lain yang mengubah place, sedangkan **Rencana** (plan) hanya membaca place lalu menulis rencana; tombol **Jalankan rencana (Langsung)** atau **(Tinjau)** menjalankannya. `/mode` menerima nama Indonesia maupun Inggris, misalnya `/mode tinjau` atau `/mode review`. Izin per tool (Bawaan, Izinkan, Tanya, Tolak) untuk place yang sedang dibuka diatur di **Settings → Izin tool AI**; Tolak juga berlaku untuk CLI di Terminal yang memakai MCP ProNesiaCLI. Jawaban yang mengubah script atau menambah instance mendapat tombol **Batalkan jawaban ini**, yang mengembalikan perubahan jawaban itu saja dalam satu langkah Ctrl+Z dan melewati script yang sudah kamu edit setelahnya.

**Perintah dan konteks di tab AI:** Ketik `/` di kotak pesan untuk membuka daftar perintah (`/new`, `/resume`, `/rename`, `/branch`, `/export`, `/model`, `/mode`, `/plan`, `/undo`, `/compact`, `/stats`, `/skills`, `/mcp`, `/memory`, `/prompts`, `/queue`, `/clear`, `/init`, `/rules`, `/agents`, `/help`) beserta quick prompt milikmu; `/help` menampilkan semuanya. Quick prompt bisa disimpan untuk semua place atau hanya place ini lewat `/prompts`, dan versi per place ikut tersimpan di folder map. Ketik `@` (atau tombol **@**) untuk menyebut script, objek terpilih, dokumen, atau skill; isinya ikut dikirim sebagai konteks. Meter **Konteks** di atas chat menunjukkan pemakaian jendela konteks; klik untuk **Ringkas sekarang**, melihat statistik, mengatur ukuran jendela, atau menyalakan ringkas otomatis. Pesan yang dikirim saat AI masih bekerja masuk antrean dan dikirim satu per satu setelah jawaban selesai; **Stop** mengembalikan antrean ke kotak pesan. Awali dengan `//` untuk mengirim teks yang memang diawali garis miring.

**`/init` dan aturan AI:** `/init` meminta AI membaca place (struktur, script utama, RemoteEvent) lalu menulis `document.md` place itu: arsitektur, aturan, konvensi, dan keputusan. Di mode Tinjau hasilnya menunggu di tab **Changes**, di mode Rencana AI hanya menulis usulannya. Tambahkan fokus jika perlu, misalnya `/init sistem inventori`. `/rules` membuka **Settings → Aturan AI**. Di sana ada **aturan global** yang berlaku untuk semua place di PC ini (disimpan di `.pronesia\global-rules.md`, maksimal 20.000 karakter) dan **folder proyek Rojo** untuk place ini. Jika folder itu berisi `AGENTS.md` (atau `CLAUDE.md`), isinya ikut dibaca AI. Urutannya: aturan global, lalu `AGENTS.md` dari Rojo, lalu aturan yang dipin di place; aturan place menang jika bertentangan. Terminal CLI mendapat aturan yang sama di file konteksnya.

**Hooks:** Di **Settings → Hook** kamu bisa menambah pemeriksaan otomatis untuk place ini: **Sebelum tool** (sebelum tool jalan, bisa memblokir), **Setelah perubahan** (setelah AI mengubah place), dan **Jawaban selesai** (setelah jawaban selesai). Isinya bisa kode Luau yang jalan di Studio (tabel `hook` berisi `event`, `tool`, `path`, `args`; `return false, "alasan"` memblokir tool) atau perintah di PC, misalnya `selene src` atau `stylua --check src`. Perintah PC menerima data hook sebagai JSON di stdin dan variabel `PRONESIA_HOOK_EVENT`, `PRONESIA_HOOK_TOOL`, `PRONESIA_HOOK_PATH`, `PRONESIA_PLACE`; exit code 2 memblokir dengan teks error sebagai alasan, dan keluarannya dikirim balik ke AI. Perintah jalan di folder Rojo jika sudah diatur. Kolom **Tool** kosong berarti hanya tool yang mengubah place, `*` berarti semua tool, dan `roblox_*` memakai pola. Hooks berlaku untuk tab AI, `pronesia ask`, dan CLI di Terminal. Hooks hanya disimpan di PC ini dan tidak ikut ke folder map, jadi map dari orang lain tidak bisa menjalankan perintah di komputermu. Perintah PC jalan dengan hak akun Windows-mu, jadi tambahkan hanya perintah yang kamu percaya.

**Sub-agen:** AI di tab AI bisa menyerahkan satu tugas mandiri ke sub-agen lewat tool `delegate`. Sub-agen bekerja dengan konteksnya sendiri (tidak melihat chat), lalu mengirim laporan singkat, jadi chat tidak penuh oleh hasil baca yang panjang. Bawaannya ada tiga: **Penjelajah** (`penjelajah`, hanya membaca, memetakan place besar), **Peninjau** (`peninjau`, hanya membaca, memakai skill `roblox-code-review` dan `roblox-security`), dan **Pembangun** (`pembangun`, boleh mengubah place, untuk build atau perubahan panjang). Id lama `explorer`, `reviewer`, dan `builder` tetap diterima dan selalu berarti sub-agen bawaan itu, termasuk yang sudah dimatikan di `agents.json`. Langkah sub-agen tampil di chat dengan namanya, dan semuanya tetap mengikuti mode (Langsung, Tinjau, Rencana), izin tool, hooks, serta aturan `pronesia ask`. Di mode Rencana hanya sub-agen baca yang tersedia. `/agents` membuka **Settings → Sub-agen** untuk menyalakan atau mematikan sub-agen, melihat definisinya, dan membuat sub-agen sendiri. Sub-agen buatanmu berupa file Markdown di `.pronesia\agents\<id>.md` dan berlaku untuk semua place di PC ini. Bagian atasnya berisi `name`, `description` (kapan dipakai), `access` (`read` atau `write`), `tools` (daftar dipisah koma, `*` untuk semua, pola seperti `roblox_*`), `skills` (maksimal 6 id skill yang dibaca lebih dulu), dan `steps` (1-60); di bawahnya instruksinya. Setiap sub-agen memakai token tambahan dari provider yang sama.

**Dokumentasi Roblox bawaan:** AI punya tool `search_roblox_docs` dan `read_roblox_doc` tanpa perlu MCP tambahan. `read_roblox_doc` membaca referensi API resmi (misalnya `TweenService:Create`, `Part.Anchored` termasuk anggota turunan dari `BasePart`, `Enum.Material`, `task.wait`), halaman `create.roblox.com/docs`, atau topik DevForum. Dokumentasi resmi diambil dari repositori `Roblox/creator-docs` di GitHub, yaitu sumber halaman create.roblox.com/docs, dan DevForum dibaca lewat JSON publiknya. Hanya host itu yang boleh dihubungi. Daftar halaman untuk pencarian disimpan sehari di `.pronesia\cache\roblox-docs-index.json`, karena GitHub membatasi 60 permintaan per jam tanpa login. Tool ini juga tersedia untuk CLI di Terminal lewat MCP ProNesia. Isi DevForum adalah tulisan komunitas, jadi AI diminta mengecek API-nya ke referensi resmi.

**`pronesia ask` (tanpa panel):** Jalankan tugas AI dari terminal Windows biasa ke place yang sedang terbuka di Studio, misalnya `pronesia ask "cari script yang masih memakai wait()"`. Bridge dan plugin harus sedang tersambung; provider, model, dan mode mengikuti pilihan terakhir di tab AI kecuali diatur lewat `--provider`, `--model`, atau `--mode`. Tanpa izin tambahan, tool yang mengubah place ditolak. Izinkan per tool dengan `--allow run_luau,propose_change` atau semuanya dengan `--allow-writes`; aturan Deny di Settings tetap menang. `--json` mencetak hasil sebagai JSON (cocok untuk skrip), `--place <nama>` memilih place jika lebih dari satu tersambung, dan `pronesia places` menampilkan place yang tersambung. Chat-nya tersimpan di tab AI dengan judul berawalan `[ask]`.

**Kendalikan dari HP lewat Telegram:** Setiap pengguna memakai bot Telegram miliknya sendiri. Tidak ada bot atau token bersama di plugin maupun di paket, dan fitur ini mati sampai kamu nyalakan. Bridge yang menghubungi Telegram, jadi tidak ada port yang dibuka di PC.

1. Di Telegram, buka **@BotFather**, kirim `/newbot`, beri nama, lalu salin token yang diberikan. Token itu rahasia: siapa pun yang memegangnya bisa memakai bot-mu.
2. Di PC, jalankan `pronesia telegram token` dan tempel tokennya. Token disimpan hanya di `.pronesia\telegram.json` di PC ini, tidak di folder map.
3. Jalankan `pronesia telegram on`, lalu `pronesia telegram pair`. Perintah ini menampilkan kode 6 angka yang berlaku 10 menit dan sekali pakai.
4. Buka chat dengan bot-mu di HP dan kirim `/pair <kode>`. Setelah itu bot hanya menerima perintah dari chat pribadimu itu; chat lain tidak dijawab sama sekali.

Dari HP tersedia fitur yang sama dengan panel: pesan biasa ke agen AI (dengan mode dan izin tool yang sama, tombol **Izinkan sekali / Selalu di chat ini / Tolak** untuk tool yang perlu izin), `/terminal` untuk PowerShell atau cmd beserta CLI AI di dalamnya (berbagi terminal yang sama dengan tab Terminal, dengan tombol Enter, Ctrl+C, Esc, Tab, dan panah; output terminal, termasuk yang diketik di Studio, dikirim langsung ke chat selama terminal terbuka), `/foto` untuk gambar jendela Roblox Studio (hanya jendela Studio, bukan seluruh layar; `/foto auto` memperbaruinya tiap beberapa detik dan berhenti sendiri setelah 10 menit, `/foto stop` menghentikannya), `/perubahan` untuk menerapkan atau menolak usulan mode Tinjau, `/mode`, `/model`, `/izin`, `/docs`, `/doc`, `/status`, dan `/restart`. Kirim `/help` ke bot untuk daftar lengkapnya. Studio harus terbuka dengan place tersambung. Kunci API provider tetap diisi di tab AI di PC, tidak lewat Telegram.

Terminal lewat Telegram bisa menjalankan perintah apa pun dengan hak akun Windows-mu, jadi jaga akun Telegram dan token bot seperti kata sandi. Isi perintah dan jawaban melewati server Telegram (chat bot tidak terenkripsi ujung-ke-ujung). Jika HP hilang atau token bocor, jalankan `pronesia telegram unpair` atau `pronesia telegram off`, lalu buat token baru lewat `/revoke` di BotFather.

**Kotak chat Terminal:** Di bawah Terminal ada kotak pesan terpisah. **Enter** mengirim seluruh pesan sekaligus (Shift+Enter untuk baris baru), jadi teks banyak baris tetap satu pesan untuk Claude Code, Codex, Gemini, atau Devin. Tombolnya: **Kirim**, **Stop** (Esc), **Ctrl+C**, **Mode** (Shift+Tab), **/ Perintah** (daftar perintah CLI yang sedang tampil, bisa diubah lewat **Edit daftar**), **Prompt**, **Script** (menyisipkan path script yang terbuka), **Lampirkan**, **Riwayat** (pesan sebelumnya di place ini, juga lewat panah atas), dan **Kosongkan**. Tombol **Sembunyikan kotak chat** di baris tombol bawah menyembunyikannya; mengetik langsung di layar Terminal tetap bisa.

**Devin CLI:** Pasang versi terbaru (v3000.3 atau lebih baru), lalu buka ulang Studio dan bridge agar PATH terbaru terbaca. Klik **▶ devin** atau ketik `devin` di Terminal, lalu ikuti petunjuk masuk dan izinkan folder sesi jika diminta. Bridge mendaftarkan MCP per sesi, menyiapkan `AGENTS.md`, dan menyalin skill proyek aktif; konfigurasi global Devin tidak diubah. Gunakan `devin --continue` untuk melanjutkan percakapan terakhir di place itu. Jika Devin tidak terdeteksi, isi path `devin.exe` di **Settings** dan mulai ulang Terminal.

| Perintah | Fungsi |
| --- | --- |
| `pronesia install` | Memasang atau memperbarui integrasi Studio |
| `pronesia install --no-autostart` | Memasang tanpa start otomatis saat login Windows |
| `pronesia install --ai 0` | Melewati instalasi CLI AI tambahan |
| `pronesia start` | Menyalakan bridge di background tanpa install ulang, sekaligus memperbaiki autostart. Log ada di `.pronesia\autostart.log` |
| `pronesia stop` | Menghentikan bridge |
| `pronesia uninstall` | Menghapus integrasi dan menanyakan penghapusan data |
| `pronesia ask "<tugas>"` | Menjalankan tugas AI ke place yang terbuka di Studio tanpa panel. Opsi: `--place`, `--json`, `--allow`, `--allow-writes`, `--mode`, `--provider`, `--model` |
| `pronesia places` | Menampilkan place Studio yang sedang tersambung ke bridge |
| `pronesia telegram [token\|on\|off\|pair\|unpair]` | Mengatur bot Telegram pribadimu untuk mengendalikan ProNesiaCLI dari HP. Tanpa argumen menampilkan status |
| `pronesia --version` | Menampilkan versi dan id build paket perintah. Id build berubah setiap ada update, juga saat nomor versi tetap |

## Data dan uninstall

Data lokal ada di `%LOCALAPPDATA%\ProNesiaCLI\.pronesia`: token, API key, percakapan, dan memori proyek. Folder ini tidak ikut ke Git maupun paket npm, dan sebaiknya jangan dibagikan ke siapa pun.

Tab AI, terminal, dan tugas CLI memakai alur yang sama: cek memori dan Explorer sebelum mengubah place, rencanakan langkah seperlunya, lalu verifikasi hasil. Agen menyimpan catatan singkat (hasil dan pekerjaan tersisa) lewat `remember_work` di `projects/<project>/agent-work.json`. Memori ini lokal per place, bukan salinan lengkap percakapan: hingga 40 tugas disimpan, dan hanya beberapa catatan terbaru masuk ke konteks awal. Catatan lama yang masih tersimpan bisa dicari lewat `get_context` (bagian `work`).

Untuk uninstall, hapus integrasi Studio dulu, baru paket npm. Data pribadi hanya dihapus kalau kamu mengetik `YA` saat diminta.

```bat
pronesia uninstall
npm uninstall --global pronesia-cli
```

<a id="dokumentasi"></a>

## Dokumentasi

| Tujuan | Buka |
| --- | --- |
| Panduan lengkap | [Panduan HTML](Panduan%20ProNesiaCLI.html) (unduh, lalu buka di browser) |
| Membuat plugin sendiri | [Custom plugins](CUSTOM-PLUGINS.md) |
| Skill Roblox bawaan | [Daftar skill](skills/README.md) |
| Perubahan tiap versi | [Catatan rilis](RELEASE-NOTES.md) |
| Ikut mengembangkan | [Panduan kontribusi](CONTRIBUTING.md) · [Kode etik](CODE_OF_CONDUCT.md) |
| Asal komponen | [Atribusi dan lisensi](THIRD_PARTY_NOTICES.md) |

<details>
<summary><strong>Untuk developer</strong></summary>

<br />

Source bridge ada di `bridge/`, plugin Studio di `dist/ProNesiaCLI.rbxmx`, dan source modul custom plugin di `custom-plugin-src/`.

```bat
npm test
npm run test:build
npm run build:custom-plugins
npm pack --dry-run
```

Test dan build Python butuh Python 3.10+. `build:custom-plugins` memperbarui modul custom plugin di dalam dist yang sudah ada. Pengujian UI, terminal, dan pemasangan akhir harus di Windows dengan Roblox Studio.

</details>

## Kontribusi

Perbaikan kecil, dokumentasi, test, atau fitur baru bisa dimulai dari sini.

<table>
<tr>
<td width="33%" valign="top">
<strong>Kembangkan</strong><br />
Siapkan lingkungan, pilih perubahan, lalu ajukan pull request.<br /><br />
<a href="CONTRIBUTING.md">Panduan kontribusi →</a>
</td>
<td width="33%" valign="top">
<strong>Laporkan bug</strong><br />
Sertakan langkah reproduksi, lingkungan, dan hasil yang kamu dapat.<br /><br />
<a href="https://github.com/iNesia-ID/ProNesiaCLI/issues/new?template=bug_report.md">Buat laporan →</a>
</td>
<td width="33%" valign="top">
<strong>Usulkan ide</strong><br />
Ceritakan kebutuhanmu dan perilaku yang ingin diubah.<br /><br />
<a href="https://github.com/iNesia-ID/ProNesiaCLI/issues/new?template=feature_request.md">Ajukan fitur →</a>
</td>
</tr>
</table>

<a href="https://github.com/iNesia-ID/ProNesiaCLI/graphs/contributors"><img src="https://contrib.rocks/image?repo=iNesia-ID/ProNesiaCLI" alt="Kontributor ProNesiaCLI" /></a>

<br /><br />

<a href="#pemakaian"><img src="docs/assets/studio-workflow.svg" alt="Ilustrasi ProNesiaCLI: terminal terhubung melalui bridge lokal ke dunia Roblox isometrik" width="100%" /></a>

---

<div align="center">

ProNesiaCLI dikembangkan oleh komunitas [iNesia-ID](https://github.com/iNesia-ID).

<a href="#instalasi">Instalasi</a> · <a href="#fitur">Fitur</a> · <a href="CONTRIBUTING.md">Kontribusi</a> · <a href="THIRD_PARTY_NOTICES.md">Atribusi</a> · <a href="https://github.com/iNesia-ID/ProNesiaCLI">GitHub</a>

</div>
