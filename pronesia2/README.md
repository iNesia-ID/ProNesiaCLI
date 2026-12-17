# ProNesia CLI 2 (alpha)

ProNesiaCLI sebagai **aplikasi terpisah di luar Roblox Studio**, ditulis dengan Rust. Studio hanya memakai plugin
penghubung kecil tanpa jendela (**ProNesia Connector**), karena API Studio hanya bisa dipakai dari dalam plugin.

```
pronesia2.exe  ── jendela aplikasi (Edge mode aplikasi)
     │   http://127.0.0.1:38475
     ├── terminal (PowerShell/cmd) + claude / codex / gemini tersambung ke tool ProNesia (MCP)
     ├── chat AI (12 provider) dengan tool Studio
     └── plugin ProNesia Connector di Roblox Studio (long-poll, token PC ini)
```

## Mencoba di Windows

1. Ambil `pronesia2.exe` (artefak build Windows, atau bangun sendiri: lihat di bawah). Simpan di folder tetap, misalnya
   `%LOCALAPPDATA%\ProNesiaCLI2\pronesia2.exe`.
2. Pasang plugin penghubung ke Studio:
   ```bat
   pronesia2 install
   ```
   Plugin ditulis ke `%LOCALAPPDATA%\Roblox\Plugins\ProNesiaConnector.rbxmx` dengan token PC ini.
3. Jalankan aplikasinya: klik dua kali `pronesia2.exe` (atau `pronesia2` di terminal). Jendela ProNesia CLI 2 terbuka.
   Biarkan jendela konsolnya terbuka; menutupnya menutup aplikasi.
4. Buka place di Roblox Studio. Di Output muncul `[ProNesia 2] Tersambung ke ProNesia CLI 2.` dan di aplikasi
   lencana berubah menjadi **Studio terhubung**. Tombol toolbar **ProNesia 2** menyambung ulang kalau perlu.

Menjalankan `pronesia2.exe` lagi saat aplikasi sudah jalan hanya membuka jendela baru.

**Bersama ProNesiaCLI v1:** v2 memakai folder data yang sama (`%LOCALAPPDATA%\ProNesiaCLI\.pronesia`): token, kunci
API, chat, dokumen, skill dan riwayat place terbaca di kedua versi. Port-nya beda (v1 38471, v2 38475) dan plugin-nya
beda, jadi keduanya bisa terpasang. Untuk satu place, pakai salah satu saja dalam satu waktu supaya tidak saling
menimpa berkas yang sama.

## Perintah

| Perintah | Fungsi |
| --- | --- |
| `pronesia2` | Buka aplikasi (server lokal + jendela) |
| `pronesia2 serve` | Server saja, mencetak alamat jendela sekali pakai |
| `pronesia2 install [--plugins-dir DIR]` | Pasang atau perbarui plugin penghubung |
| `pronesia2 token` | Tampilkan folder data dan lokasi token |
| `pronesia2 mcp` | Server MCP stdio, dipakai otomatis oleh CLI di terminal ProNesia |

Variabel lingkungan: `PRONESIA_DATA` (folder data lain), `PRONESIA2_PORT` (port lain; plugin tetap memakai 38475),
`PRONESIA_PLUGINS_DIR` (folder plugin Studio lain).

## Fitur di versi ini

- **Terminal**: PowerShell, PowerShell 7 atau cmd di dalam jendela (ConPTY), banyak tab, warna, riwayat gulir.
  `claude`, `codex` dan `gemini` otomatis memakai tool ProNesia lewat MCP dengan token khusus terminal itu.
- **AI**: chat dengan OpenAI, Anthropic, Gemini, OpenRouter, Groq, DeepSeek, Mistral, xAI, 9router, Ollama, LM Studio
  dan provider custom. Mode Tinjau, Langsung dan Rencana, effort, daftar model, tugas AI, kartu persetujuan untuk
  `run_luau` dan `anim_build` (sekali, untuk chat ini, atau tolak).
- **Tool Studio untuk AI dan CLI**: struktur place, cari dan baca script, seleksi, usul perubahan script/instance/dokumen,
  status perubahan, jalankan Luau, baca rig dan bangun animasi, Output Studio, checkpoint dan catatan kerja, dokumen,
  skill.
- **Perubahan**: usulan menunggu dengan diff, Terapkan atau Tolak, cek bentrok lewat `expectedSource`, cadangan
  sebelum menerapkan, riwayat.
- **Dokumen**: `document.md` dan dokumen tambahan, sematkan, hapus (salinan ke backups).
- **Explorer** (baru): telusuri instance place, baca script, pilih atau buka script di Studio.
- **Output**: Output Studio (mode edit dan Play) terkirim ke aplikasi.
- **Skill**: skill bawaan dan skill buatan sendiri, nyala/mati per place.
- **Aturan global** dari `global-rules.md` ikut dibaca AI.

## Belum ada di versi ini

Flow, Animator UI (Nesia), hub MCP dan konektor (Figma dll.), hooks, sub-agen, bot Telegram, plugin custom/hosted,
tool `ui_*` (rbxui), pencarian dokumentasi Roblox, lampiran dan screenshot (`upload_image`), snapshot/undo, ringkas
chat, cabang dan antrean chat, `pronesia ask` dari terminal, pasang skill dari GitHub, konfigurasi MCP untuk Devin,
pengaturan aturan global dan folder Rojo dari jendela. Semua itu tetap ada di ProNesiaCLI v1.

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
