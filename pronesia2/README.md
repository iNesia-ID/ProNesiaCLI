# ProNesia CLI 2 (alpha)

ProNesiaCLI sebagai **aplikasi terpisah di luar Roblox Studio**, ditulis dengan Rust. Studio hanya memakai plugin
penghubung kecil tanpa jendela (**ProNesia Connector**), karena API Studio hanya bisa dipakai dari dalam plugin.

```
pronesia2.exe  ── jendela aplikasi sendiri (WebView2)
     │   http://127.0.0.1:38475
     ├── terminal (PowerShell/cmd) + claude / codex / gemini / devin tersambung ke tool ProNesia (MCP)
     ├── chat AI (12 provider) dengan tool Studio
     └── plugin ProNesia Connector di Roblox Studio (long-poll, token PC ini)
```

## Mencoba di Windows

Klik dua kali `pronesia2.exe`, dari folder mana pun. Itu saja. (Kalau unduhannya bernama `.bin`, ganti dulu akhirannya
menjadi `.exe`.)

Saat dibuka, aplikasi:

- memasang atau memperbarui plugin penghubung di `%LOCALAPPDATA%\Roblox\Plugins\ProNesiaConnector.rbxmx` dengan token
  PC ini, lalu memberi tahu di jendela kalau plugin diperbarui;
- membuka ProNesia CLI 2 di **jendela sendiri** (WebView2 bawaan Windows 10/11), tanpa Chrome atau browser lain, tanpa
  tab dan tanpa ekstensi. Kalau WebView2 Runtime tidak ada, aplikasi terbuka di browser bawaan seperti sebelumnya, dan
  alasannya dicatat di `pronesia2.log`;
- berjalan tanpa jendela konsol. Menutup jendela (X) atau menekan **Keluar** menghentikan aplikasi dan memutus Studio;
  kalau masih ada terminal yang berjalan, aplikasi bertanya dulu. Klik dua kali `pronesia2.exe` saat aplikasi sudah
  jalan memunculkan jendela yang ada, tidak membuka jendela kedua. Data WebView2 disimpan di folder data
  (`webview2\`), bukan di samping exe. Tautan luar (misalnya halaman kunci API) dibuka di browser bawaan.

Buka place di Roblox Studio. Di Output muncul `[ProNesia CLI 2] Tersambung ke ProNesia CLI 2.` dan di aplikasi lencana
berubah menjadi **Studio terhubung**. Plugin menunggu sekitar 5 detik setelah Studio terbuka, lalu menyambung dan
mencoba lagi sendiri kalau aplikasi belum dibuka. Plugin ini tidak punya tombol toolbar.
Kalau belum tersambung, Output menuliskan alasannya (aplikasi belum dibuka, token tidak cocok, place masih tercatat
di jendela Studio yang baru ditutup, atau galat lain dari Studio). Aplikasi otomatis pindah ke place yang baru
tersambung kalau place yang sedang dipilih tidak tersambung, dan Studio yang membuka ulang place yang sama tersambung
lagi dalam beberapa detik. Studio tidak perlu ditutup untuk menyambung: plugin terus mencari aplikasi selama Studio
terbuka (aplikasi dibuka belakangan, dibuka ulang, atau sambungan putus). Setelah plugin diperbarui, Studio yang sedang
terbuka tetap tersambung dengan plugin lamanya, dan lencana menulis "plugin versi lama" sampai Studio memuat plugin
baru (otomatis kalau pengaturan Studio "Reload plugin on file changes" menyala, atau saat place dibuka lagi).

**Beberapa Studio sekaligus**: semua Studio di PC ini tersambung ke satu ProNesia CLI 2 (satu port dan token), dan
tiap place muncul sebagai **tab** di bawah judul, dengan nama seperti di tab Studio (diperbarui begitu place disimpan
atau dipublikasikan dengan nama lain). Tab yang aktif disorot, dan tulisan di kanan menyebut place yang dipakai semua
menu di bawahnya. Pindah tab (klik, atau Ctrl+1 … Ctrl+9) tidak menghentikan apa pun: AI dan terminal di place lain
tetap berjalan, tabnya menandai "AI bekerja", "perlu kamu" (menunggu persetujuan), usulan yang menunggu dan terminal
yang terbuka, dan kembali ke tab membuka lagi tab, chat dan terminal yang terakhir dipakai di place itu. Place yang
sama dibuka di dua Studio diberitahukan di aplikasi; salinan map lokal (Save As) yang terbuka bersamaan mendapat place
sendiri. Untuk melihat dua game sekaligus, tekan **⧉** di tabnya: jendela kedua
dibuka untuk Studio lain yang tersambung, dan tiap jendela memegang place-nya sendiri (judul jendela memuat nama
place). Menutup jendela tambahan tidak menghentikan aplikasi; menutup jendela utama atau Keluar menghentikan semuanya.

**Blok dan salin di terminal**: seret mouse untuk memblok, klik dua kali untuk satu kata, tiga kali untuk satu baris,
Shift+klik untuk memperpanjang. Blok tetap ada walaupun CLI terus menulis, termasuk teks yang sedang diketik di prompt.
Salin dengan Ctrl+C (tanpa blok, Ctrl+C tetap menghentikan program), Ctrl+Shift+C, Ctrl+Insert, atau klik kanan lalu
**Salin**. Klik kanan juga punya **Tempel**, **Pilih semua yang terlihat** (Ctrl+Shift+A) dan **Salin semua isi terminal**.
Spasi pengisi di ujung baris dibuang dan baris yang dilipat karena terlalu panjang digabung lagi. Esc atau mengetik
membatalkan blok.

**Kunci terminal (CLI tidak hilang)**: tekan **Kunci** di tab Terminal. Terminal yang dikunci dibuka lagi setiap kali
ProNesia CLI 2 dinyalakan, setelah aplikasi ditutup, diperbarui, atau PC dinyalakan ulang, lengkap dengan isi layar
terakhirnya (disimpan tiap 15 detik dan saat aplikasi berhenti). Proses yang sedang berjalan tidak bisa bertahan
melewati restart; yang dilanjutkan adalah percakapan yang disimpan CLI itu sendiri. Di atas terminal muncul tombol
**Lanjutkan sesi**: `claude --resume <id>` (ProNesia memberi setiap peluncuran claude id sesi sendiri), `codex resume <id>`
(sesinya dicari di folder sesi Codex berdasarkan folder place dan waktu mulai), atau `gemini --resume <id>`. Kalau sesi
persisnya tidak bisa dipastikan, tombolnya membuka daftar sesi CLI itu untuk dipilih sendiri; Devin CLI dan shell biasa
tidak bisa dilanjutkan. Tidak ada perintah yang dijalankan sendiri: sesi dilanjutkan hanya saat tombol ditekan, dan
satu sesi hanya diakui satu terminal. **Mulai baru** melupakan sesi itu, dan menutup terminal terkunci melepas kuncinya.
Pencatatan sesi bekerja di terminal PowerShell (bawaan), tidak di cmd. Menutup Studio tidak pernah menutup terminal.

**Gambar ke terminal**: seret gambar atau berkas dari Explorer atau desktop ke terminal, atau tempel tangkapan layar
(Ctrl+V). Berkasnya disimpan di folder terminal place itu (`dropped/`) dan jalurnya diketik di terminal, jadi
`claude`, `codex` atau `gemini` bisa membacanya.

**Memperbarui tanpa menutup Studio**: nyalakan sekali setelan resmi Studio **File > Studio Settings > tab Studio >
Reload plugin on file changes**. Setelah itu cukup buka `pronesia2.exe` yang baru: versi lama dihentikan, plugin baru
ditulis ke folder Plugins, Studio memuatnya sendiri, dan plugin menyambung lagi. Pengaturan aplikasi menunjukkan apakah
setelan itu sudah menyala (dibaca dari berkas setelan Studio, tidak pernah diubah).

Kalau ada yang gagal, aplikasi menampilkan kotak pesan dan mencatatnya di `pronesia2.log` di folder data. Membuka exe
versi baru saat versi lama masih jalan menghentikan versi lama lebih dulu.

**Bersama ProNesiaCLI v1:** v2 memakai folder data yang sama (`%LOCALAPPDATA%\ProNesiaCLI\.pronesia`): token, kunci
API, chat, dokumen, skill dan riwayat place terbaca di kedua versi. Port-nya beda (v1 38471, v2 38475) dan plugin-nya
beda, jadi keduanya bisa terpasang. Untuk satu place, pakai salah satu saja dalam satu waktu supaya tidak saling
menimpa berkas yang sama.

## Perintah

| Perintah | Fungsi |
| --- | --- |
| `pronesia2` | Buka aplikasi (sama dengan klik dua kali) |
| `pronesia2 serve` | Server saja, mencetak alamat jendela sekali pakai |
| `pronesia2 install [--plugins-dir DIR] [--animator]` | Pasang atau perbarui plugin penghubung (dan editor animasi) |
| `pronesia2 token` | Tampilkan folder data dan lokasi token |
| `pronesia2 telegram [status\|token\|on\|off\|pair\|unpair\|notif on\|off]` | Atur bot Telegram dari terminal (token dibaca dari pipa, bukan argumen) |
| `pronesia2 mcp` | Server MCP stdio, dipakai otomatis oleh CLI di terminal ProNesia |
| `pronesia2 studio-mcp` | Server MCP Roblox Studio untuk CLI di terminal ProNesia (meneruskan ke `mcp.bat` Studio) |

Variabel lingkungan: `PRONESIA_DATA` (folder data lain), `PRONESIA2_PORT` (port lain; plugin tetap memakai 38475),
`PRONESIA_PLUGINS_DIR` (folder plugin Studio lain).

## Fitur di versi ini

- **Terminal**: PowerShell, PowerShell 7 atau cmd di dalam jendela (ConPTY), banyak tab, warna, riwayat gulir 5000 baris
  (roda mouse, touchpad, atau Shift+PageUp/PageDown; tanda di pojok kanan atas menunjukkan sedang melihat riwayat).
  Di program layar penuh, gulir diteruskan ke programnya seperti di Windows Terminal.
  `claude`, `codex`, `gemini` dan `devin` otomatis memakai tool ProNesia lewat MCP dengan token khusus terminal itu
  (Devin CLI lewat `.devin/mcp_config.local.json`). Kalau server MCP Roblox Studio sudah diaktifkan, keempatnya juga
  mendapat `Roblox_Studio`. Skill yang menyala ditulis ke `.claude/skills`, `.devin/skills` dan `.agents/skills` supaya
  Claude Code, Devin CLI, Codex CLI dan Gemini CLI memakainya langsung (dimuat sendiri saat tugasnya cocok).
- **AI**: chat dengan OpenAI, Anthropic, Gemini, OpenRouter, Groq, DeepSeek, Mistral, xAI, 9router, Ollama, LM Studio
  dan provider custom. Mode Tinjau, Langsung dan Rencana, effort, daftar model, tugas AI, kartu persetujuan untuk
  `run_luau`, `anim_build` dan `anim_nesia` (sekali, untuk chat ini, atau tolak).
- **Tool Studio untuk AI dan CLI**: struktur place (instance yang namanya sama dengan saudaranya diberi nomor, misalnya
  `Workspace/Map/Pohon[2]`, supaya tetap bisa dibaca dan diubah; pesan "tidak ditemukan" menyebut anak yang ada), cari dan baca script, seleksi, sunting sebagian script (`edit_script`:
  ganti baris tertentu saja, isi script dibaca utuh dari Studio dan tetap lewat tab Perubahan), cek Luau (`check_luau`;
  script yang diusulkan selalu dikompilasi dulu dengan kompiler Luau Studio, yang gagal tidak diusulkan, ditambah
  peringatan kesalahan Roblox yang umum), usul perubahan script/instance/dokumen,
  status perubahan, jalankan Luau, baca rig dan bangun animasi, Output Studio, checkpoint dan catatan kerja, dokumen,
  skill.
- **Tes skenario dengan bot pemain**: minta AI "buat tes skenario bernama Beli pedang: jalan ke toko, beli, cek koin
  berkurang". AI memakai `run_scenario`: playtest dimulai, karakter berjalan (`walk_to`), kode dijalankan di server atau
  client, input keyboard/mouse dikirim lewat Studio, lalu tiap `expect` dinilai lulus atau gagal dan playtest dihentikan.
  Skenario bernama tersimpan per place; tombol **Skenario** di tab Output menjalankannya lagi setelah perubahan. Perlu
  server MCP bawaan Studio aktif. Penulisan DataStore dan HTTP dari kode tes tetap sungguhan.
- **Cek tipe Luau (luau-lsp)**: di Pengaturan, tombol **Unduh dan pasang luau-lsp** mengunduh luau-lsp 1.71.0 (open source,
  MIT) dari rilis resminya (SHA-256 dicek) dan definisi tipe Roblox. Setelah itu script yang diusulkan dan `check_luau`
  juga dicek nama property/method-nya (`Part.Anchord`, `tween:Paly()`, global salah ketik). Tidak ada yang diunduh
  sebelum tombol itu ditekan.
- **Audit place sekali klik**: tombol **Audit place** di tab Output (dan tool `audit_place`) memeriksa semua script: remote
  tanpa validasi, client yang mengirim harga atau mengubah leaderstats, backdoor model gratis (`require(id)`, `loadstring`,
  string tersamar), DataStore tanpa pcall/BindToClose, kerja tiap frame, loop `wait()`, Touched tanpa debounce. Setiap
  temuan punya tautan buka dan perbaiki dengan AI.
- **Peta proyek**: `project_map` mendaftar semua script (server, client, modul) dengan fungsi yang diekspor, modul yang di-require
  dan siapa yang me-require-nya, RemoteEvent yang dipakai, dan kemungkinan masalah (remote dikirim tapi tidak ditangani,
  dua modul bernama sama). AI membacanya sebelum menulis kode; `edit_script` pada modul menyebut script yang memakainya.
- **Output yang bisa diklik**: baris galat di tab Output yang menyebut script punya tautan **buka** (membuka script di baris itu
  di Studio) dan **perbaiki dengan AI** (chat baru berisi galat, script dan barisnya). Tombol **Perbaiki galat dengan AI**
  mengirim semua galat berbeda sekaligus.
- **API Roblox yang usang**: daftar resmi dari referensi API Roblox (repo Roblox/creator-docs: 52 class, 573 member,
  12 global, 171 enum bertanda Deprecated) tertanam di aplikasi. Script yang diusulkan, `check_luau` dan `run_luau`
  memberi peringatan per baris dengan pengganti dari dokumentasi resmi (misalnya `BodyVelocity` → `LinearVelocity`,
  `FindPartOnRay` → `Raycast`), dan AI diberi aturan memakai API modern. Perbarui datanya dengan
  `python3 pronesia2/tools/gen_deprecated.py <checkout creator-docs>`.
- **Ringkasan galat playtest**: `playtest test` dan `studio_output` menyebut setiap galat/peringatan sekali, dengan script
  dan baris di mode edit (salinan di Players dipetakan kembali ke StarterPlayerScripts, StarterGui atau StarterPack).
- **Cek rencana bangunan**: `inspect_build` dengan `expect` (ukuran W x H x D studs, jumlah part, letak dasar) membandingkan
  model dengan rencana yang ditulis AI sebelum membangun dan menyebut yang harus diperbaiki (terlalu besar/kecil, terputar,
  melayang atau terbenam).
- **Build kit 3D** (sama seperti v1): kode `run_luau` yang memakai `Build.` otomatis mendapat pustaka Build kit
  (`bridge/buildkit.luau`): dinding 0,5 stud dengan lubang pintu dan jendela yang pas, atap, silinder, cermin, grup per
  bagian, dan `Build.finish` yang mengembalikan laporan mutu. `inspect_build` membaca laporan yang sama untuk model mana
  pun (bagian melayang, bertumpuk, tidak di-anchor, terlalu tipis). Juga berlaku untuk `roblox_execute_luau` di tab AI;
  CLI di terminal membangun lewat `run_luau` ProNesia.
- **Uji dan lihat (baru)**: AI dan CLI di terminal bisa menekan Play/Stop (`playtest`, termasuk `test`: main beberapa
  detik, baca Output, lalu berhenti), membaca Output Studio (`studio_output`) dan mengambil screenshot viewport
  (`studio_screenshot`, tampil di tab AI dan dilihat model). Dengan `views` (misalnya `["all"]` = depan, kanan, atas,
  miring) dan `model`, kamera viewport diarahkan ke model dari tiap sudut, semua gambar digabung menjadi satu lembar,
  lalu kamera dikembalikan ke posisi semula. AI memakainya sesudah membangun model 3D untuk membandingkan hasil dengan
  permintaan atau gambar referensi (mode edit). Semua tool bawaan Roblox Studio ikut tersedia sebagai
  `roblox_*` (yang mengubah place memakai kartu persetujuan). Ini memakai server MCP bawaan Studio, bukan plugin
  penghubung, jadi plugin tetap ringan. Aktifkan sekali di Studio: Assistant > ... > Manage MCP Servers >
  **Enable Studio as MCP server**. Tanpa itu, screenshot memakai gambar jendela Studio.
- **Perubahan**: usulan menunggu dengan diff, Terapkan atau Tolak, cek bentrok lewat `expectedSource`, cadangan
  sebelum menerapkan, riwayat.
- **Dokumen**: `document.md` dan dokumen tambahan, sematkan, hapus (salinan ke backups).
- **Explorer** (baru): telusuri instance place, baca script, pilih atau buka script di Studio.
- **Output**: Output Studio (mode edit dan Play) terkirim ke aplikasi.
- **Skill**: skill bawaan, skill buatan sendiri, dan skill dari GitHub (Impor GitHub: pratinjau dulu, dipatok ke satu commit,
  dipasang dalam keadaan mati, Cek pembaruan dari sumber yang sama), nyala/mati per place.
- **Sub-agen** (sama seperti v1): AI bisa menyerahkan tugas besar ke Penjelajah (membaca), Peninjau (mengulas) atau
  Pembangun (membangun) lewat `delegate`. Sub-agen punya konteks dan batas langkah sendiri, langkahnya tampil di chat
  dengan namanya, dan persetujuan tetap ditanyakan ke kamu. Buat, matikan atau hapus sub-agen sendiri di tab Skill;
  file `agents/*.md` dan `agents.json` dipakai bersama v1.
- **Aturan global** dari `global-rules.md` ikut dibaca AI.
- **Tidak mengarang, tidak dobel, tidak tambal sulam**: AI di tab AI, sub-agen dan CLI di terminal diminta memeriksa API,
  path dan nama script dengan tool sebelum memakainya, mencari script, modul, fungsi atau RemoteEvent yang sudah ada dan
  memakai ulang atau melengkapinya (bukan membuat versi kedua), lalu memperbaiki akar masalah tanpa script penimpa,
  `pcall` yang menelan galat, atau tambalan di atas tambalan. Kalau perbaikan yang benar lebih besar dari permintaan,
  AI menjelaskan dan bertanya dulu.
- **Snapshot dan batalkan jawaban** (sama seperti v1, filenya dipakai bersama): tab Perubahan menyimpan salinan semua
  script (tanpa AI) dan memulihkannya sebagai satu langkah Undo Studio. Mode Langsung menyimpan snapshot otomatis
  sebelum AI bekerja. Setiap jawaban AI yang mengubah place mendapat tombol "Batalkan jawaban ini" yang mengembalikan
  hanya script dan instance dari jawaban itu; yang diedit lagi sesudahnya dibiarkan dan disebutkan. Lebih baik dari v1:
  sebelum memulihkan atau membatalkan, jendela menunjukkan dulu script mana yang akan berubah.
- **Flow** (tab Flow): papan diagram per place (format `boards` sama dengan v1, `flow` lama dipindah ke papan
  "Main"), template, node dan panah, swimlane, tata letak otomatis TB/LR, Mermaid (lihat, salin, terapkan), impor
  dan ekspor `.flow.json`/`.flows.json`/`.mmd`. AI menggambar dengan `draw_flow` dan membaca dengan `read_flow`.
  Lebih dari v1: undo/redo di panel, dan simpanan panel tidak menimpa gambar AI yang lebih baru.
- **Ringkas, antrean, cabang** (tab AI, sama seperti v1, file chat dipakai bersama): meteran konteks per chat (klik
  untuk mengisi ukuran konteks model sendiri), tombol Ringkas dengan catatan opsional, dan ringkas otomatis saat konteks
  ~80% penuh (bisa dimatikan). Pesan asli yang diringkas tetap disimpan di `<chat>.archive.jsonl` untuk ekspor dan
  statistik. Pesan yang dikirim saat AI masih menjawab masuk antrean (maks. 10, bisa dihapus satu-satu); setelah Stop
  atau galat, pesan di antrean dikembalikan ke kotak ketik. Cabang dari jawaban mana pun, cari di semua chat, ekspor chat
  ke dokumen, dan statistik token. Lebih dari v1: pesan berikutnya di antrean langsung dikirim oleh aplikasi, jadi tetap
  jalan walaupun jendela ditutup, dan tiap jawaban tetap punya tombol "Batalkan jawaban ini" sendiri.
- **`pronesia2 ask` dan `pronesia2 places`** (terminal atau skrip, sama seperti `pronesia ask` v1): agen tab AI tanpa
  jendela, misalnya `pronesia2 ask "daftar RemoteEvent di place ini" --place Lobi`. Opsi sama dengan v1: `--place`,
  `--json`, `--allow run_luau,propose_change`, `--allow-writes`, `--mode`, `--provider`, `--model`; tugas juga bisa
  lewat stdin. Tool yang mengubah place ditolak kecuali diizinkan dengan `--allow`, Ctrl+C menghentikan jawabannya,
  kode keluar 0 kalau selesai. Jawabannya tersimpan sebagai chat "[ask] …" di tab AI. Rutenya (`/places`, `/ai/ask`,
  `/ai/ask/poll`, `/ai/ask/cancel`) sama dengan bridge v1, jadi `pronesia ask` v1 juga bisa dipakai ke v2 dengan
  `PRONESIA_BRIDGE_URL=http://127.0.0.1:38475`. Lebih dari v1: memakai perintah dari terminal tidak mengubah
  provider, model dan mode pilihan di jendela.
- **Lampiran di tab AI** (sama seperti v1, file dipakai bersama): tombol Lampirkan, tempel (Ctrl+V) atau seret berkas
  ke chat. Gambar (PNG/JPG/WebP/GIF, maks. 5 MB) dilihat model, PDF (maks. 20 MB) dibaca Claude, OpenAI dan OpenRouter,
  berkas teks/kode (maks. 4 MB) dimasukkan ke pesan dan sisanya dibaca AI dengan `read_attachment`. Maks. 10 lampiran
  per pesan; gambar hanya dikirim ulang untuk 2 pesan terbaru supaya hemat token. Kalau model tidak bisa membaca
  gambar/PDF, jawabannya diulang tanpa lampiran itu dengan pemberitahuan. Lebih dari v1: lampiran ikut tersimpan di
  pesan antrean, provider tanpa dukungan PDF langsung diberi tahu, dan screenshot Studio tetap tampil di chat walaupun
  model tidak bisa melihatnya.
- **Hook per place** (tab Skill, file `hooks.json` sama dengan v1): "kalau X terjadi, jalankan Y" sebelum tool AI
  berjalan, setelah AI mengubah place, atau setelah jawaban selesai. Aksinya Luau di Studio (tanpa langkah Undo) atau
  satu perintah di PC (data hook sebagai JSON di stdin, variabel `PRONESIA_HOOK_*`, folder kerja = folder Rojo place
  kalau diatur). Sebelum tool bisa memblokir dengan Luau `return false, "alasan"` atau kode keluar 2; keluaran setelah
  perubahan dibaca AI (misalnya peringatan Selene). Berlaku juga untuk CLI di terminal dan `pronesia2 ask`. Lebih
  dari v1: tombol Uji, urutan bisa diubah, dan hasil terakhir tiap hook tampil di daftar.
- **GUI dengan RbxUI** (tool `ui_check`, `ui_install`, `ui_pull`, `ui_list`, `ui_examples`, sama dengan v1): AI menulis
  layar sebagai dokumen rbxui (pohon JSON Instance Roblox asli), dicek terhadap API resmi Roblox dan checklist desain,
  lalu dipasang di StarterGui dalam satu langkah Undo (GUI lama bernama sama pindah ke `ServerStorage.RbxUI_Backup`)
  beserta LocalScript `RbxUINative`. `ui_install` perlu izin di tab AI. Gambar lampiran (`attachment:<id>`) diunggah
  ke Roblox sekali per place lewat connector dan dicatat di `rbxui-assets.json` (dipakai bersama v1). 15 contoh GUI
  bawaan dari skill roblox-ui-studio. Hasil cek dan kode Luau sama persis dengan v1 (dites dengan keluaran v1); kartu
  izin menampilkan nama layar dan berapa gambar yang akan diunggah.
- **Dokumentasi Roblox bawaan** (tool `search_roblox_docs` dan `read_roblox_doc`, sama dengan v1): referensi API resmi
  (misalnya `TweenService:Create`, `Part.Anchored` termasuk anggota turunan dari `BasePart`, `Enum.Material`,
  `task.wait`), halaman `create.roblox.com/docs`, dan topik DevForum. Diambil dari repo `Roblox/creator-docs` di GitHub
  dan JSON publik DevForum; host lain ditolak. Daftar halaman disimpan sehari di `cache/roblox-docs-index.json` (file
  yang sama dengan v1). Bisa dipakai di mode Rencana, oleh sub-agen, dan oleh CLI di terminal. Keluarannya sama persis
  dengan v1 (dites pada file referensi Roblox asli).
- **Editor animasi Nesia** (Pengaturan > Editor animasi): editor animasi v1 lengkap dengan Masukkan Karakter dan Weld
  Cepat, dipasang sebagai plugin Studio terpisah `ProNesiaAnimator.rbxmx` (sekitar 11 MB) hanya kalau diminta, supaya
  plugin penghubung tetap ringan. Mesinnya sama dengan v1 dan baru dimuat saat editor dibuka. Tombolnya ada di toolbar
  Studio dan di Pengaturan. Animasi dari `anim_build` langsung terbuka di editor, dan AI bisa memakai editor lewat
  `anim_nesia` (status, buka, aksi editor; perlu persetujuan). Kalau sudah terpasang, ikut diperbarui saat aplikasi
  dibuka. Dari terminal: `pronesia2 install --animator`. Jangan aktifkan editor animasi di plugin v1 bersamaan.
- **Plugin kustom** (tab Plugin, sama dengan v1): pustaka plugin Studio lengkap `nesia-plugin-v1` (beberapa modul, panel,
  pengaturan, Undo) yang dipasang, dibuka, dihentikan, dinonaktifkan, dipulihkan ke versi sebelumnya, diekspor dan
  dihapus dari jendela, termasuk impor dan simpan file `.json` untuk berbagi. Paket disimpan di pengaturan plugin Studio
  dan dijalankan oleh plugin penghubung dengan batasan v1 (tanpa akses ke `script`, token, `getfenv` atau `_G`
  ProNesia). Ada juga perintah Luau kustom per place (`custom-plugins.json`, file yang sama dengan v1): simpan, cek
  kompilasi, jalankan (bisa Ctrl+Z), nyalakan/matikan dan hapus. Tool AI sama dengan v1 (`manage_hosted_plugin`,
  `list_hosted_plugins`, `read_hosted_plugin`, `hosted_plugin_example`, `custom_plugin_reference`, `save_custom_plugin`,
  `check_custom_plugin`, `list_custom_plugins`, `run_custom_plugin`); `manage_hosted_plugin` dan `run_custom_plugin` perlu
  persetujuan.
- **Aturan AI** (Pengaturan > Aturan AI, sama dengan v1): aturan global untuk semua place dan folder Rojo per place.
  AI membaca aturan global, AGENTS.md atau CLAUDE.md di folder Rojo, lalu dokumen yang disematkan, dengan batas ukuran
  yang sama seperti v1. Terminal menulis AGENTS.md, CLAUDE.md dan GEMINI.md berisi aturan dan daftar skill, dan berkas
  itu diperbarui saat aturan, skill atau dokumen sematan berubah.
- **Bot Telegram** (Pengaturan > Telegram): perintah dari HP lewat bot sendiri (buat di @BotFather). Tidak membuka
  port; aplikasi yang menghubungi Telegram. Hanya satu chat pribadi yang dipasangkan dengan kode 6 angka dari PC
  (berlaku 10 menit, 5 kali salah) yang bisa memberi perintah. Token dan HP yang sudah dipasangkan di v1 ikut terpakai
  (`telegram.json`), tetapi nyala/mati v2 disimpan sendiri (`telegram-v2.json`); kalau bot yang sama masih menyala di
  v1, jendela menjelaskannya. Kunci API provider tidak bisa diisi lewat Telegram.
  - Satu pesan dari HP dibalas satu pesan. Selama dikerjakan hanya ada tanda "sedang mengetik"; kalau lebih dari beberapa
    detik, satu pesan status tanpa bunyi (langkah sekarang, tombol Hentikan) yang hilang begitu jawabannya datang. HP
    hanya berbunyi untuk jawaban, dan untuk izin atau pertanyaan yang menunggu. Yang dikerjakan di PC tidak dikirim;
    `/notif on` mengirim permintaan izinnya saja.
  - Pesan biasa masuk ke satu tujuan yang dipilih di `/menu`: AI ProNesia, atau terminal. `/terminal` menyambung ke
    terminal yang sudah terbuka di PC, `/terminalbaru` membuka yang baru. Pilihan terakhir diingat setelah aplikasi
    atau PC dinyalakan ulang, dan pesan yang tujuannya sudah ditutup ditahan sampai tujuannya dipilih.
  - Jawaban CLI AI di terminal diambil dari CLI-nya sendiri, bukan disalin dari layar: hook Claude Code (`--settings`),
    `notify` Codex, hook Gemini CLI, dan server lokal OpenCode 1.x (`--port`, hanya di komputer ini, dijaga token sesi
    terminal). Itu hanya dipasang untuk CLI yang dijalankan di terminal ProNesia. CLI lain (Devin CLI, OpenCode 2)
    dibaca dari layar sekali, setelah layarnya tenang.
  - Izin dan pertanyaan CLI, juga daftar pilihan di layarnya (percayai folder, pilih model), tampil sebagai tombol.
    Dijawab di HP atau di PC, yang duluan berlaku. Menulis "ya" atau "tidak" juga bisa.
  - Perintah shell dibalas keluarannya saja setelah selesai; yang panjang dipotong, lengkapnya lewat tombol sebagai
    berkas. `/layar` menampilkan layar apa adanya dengan tombol panah, Enter dan Esc.
  - `/foto` (juga otomatis), `/output`, `/play`, `/tes [detik]`, `/perubahan` (satu pesan, geser dan terapkan), `/docs`,
    `/mode`, `/model`, `/izin`. Di CLI AI, `/model` dan perintah lain yang bukan milik bot diteruskan ke CLI-nya.

## Belum ada di versi ini

Hub MCP dan konektor (Figma dll.) tetap ada di ProNesiaCLI v1.

## Keamanan

- Plugin dan aplikasi memakai token PC ini (`connection-token.txt`) yang sama dengan v1.
- Jendela dibuka lewat kode sekali pakai (berlaku 2 menit) yang ditukar menjadi cookie HttpOnly. API jendela menolak
  Host dan Origin lain, jadi situs web lain tidak bisa memakai aplikasi ini.
- Terminal mendapat token sesi sendiri untuk MCP, bukan token utama. Perubahan dari CLI selalu menunggu di tab
  Perubahan.
- Kunci API tidak pernah dikirim ke jendela.

## Membangun sendiri

Butuh Rust 1.80+ (`rustup`). Di Windows dengan toolchain MSVC:

```bat
cd pronesia2
cargo build --release
target\release\pronesia2.exe
```

Dari Linux bisa silang ke Windows dengan mingw-w64: `cargo build --release --target x86_64-pc-windows-gnu`.

Plugin penghubung dibangun dari modul plugin v1 (`dist/ProNesiaCLI.rbxmx`) ditambah `connector/src`:

```sh
python3 pronesia2/connector/build.py          # tulis connector/ProNesiaConnector.rbxmx
python3 pronesia2/connector/build.py --check  # pastikan sudah terbaru
```

Tes: `cargo test` (unit dan ujung ke ujung dengan plugin dan provider AI tiruan).
