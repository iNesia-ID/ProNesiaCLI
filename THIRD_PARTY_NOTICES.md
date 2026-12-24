# Asal komponen dan atribusi

[Beranda](README.md) / [Instalasi](README.md#instalasi) / [Dokumentasi](README.md#dokumentasi) / [Kontribusi](CONTRIBUTING.md) / [Kode etik](CODE_OF_CONDUCT.md)

Komponen pihak ketiga berikut disertakan bersama ProNesiaCLI. Ketentuan masing-masing komponen tersedia pada file lisensi yang ditautkan.

| Komponen | Lokasi | Sumber dan lisensi |
| --- | --- | --- |
| Roblox skills | `skills/` | `skills/README.md` menyebut EL4CTEO/roblox-skills, commit `a7538bc9a4355ab08ea141bd9d48670195078188`; lisensi di `skills/LICENSE-roblox-skills.txt` |
| RbxUI | `bridge/vendor/rbxui/` | Atribusi dan ketentuan pada `bridge/vendor/rbxui/LICENSE`; adaptor proyek di `bridge/rbxui.mjs` |
| JPEG decoder | `bridge/vendor/jpeg-decoder.cjs` | Lisensi pada `bridge/vendor/LICENSE-jpeg-js.txt` |
| Referensi RbxUI Studio | `skills/roblox-ui-studio/` | Ketentuan pada `skills/roblox-ui-studio/LICENSE-rbxui-studio.txt` |
| luau-lsp (opsional) | diunduh ke `<folder data>/tools/luau-lsp/` hanya saat pengguna menekan tombolnya di Pengaturan | JohnnyMorganz/luau-lsp rilis 1.71.0, lisensi MIT; definisi tipe Roblox `scripts/globalTypes.d.luau` dari repo yang sama. Tidak ikut di repo atau exe. |
| Daftar API Roblox usang | `pronesia2/src/assets/roblox-deprecated.json` | Diambil dari dokumentasi referensi resmi Roblox (repo Roblox/creator-docs, commit `e5efd26`), lisensi Creative Commons Attribution 4.0 (CC BY 4.0, https://creativecommons.org/licenses/by/4.0/). Perubahan: hanya nama yang bertanda Deprecated dan pesan penggantinya, tautan markup dibuang, pesan dipotong 400 karakter. Dibuat dengan `pronesia2/tools/gen_deprecated.py`. |

Saat memperbarui komponen, sertakan sumber, versi atau commit, perubahan lokal, dan lisensinya. Lisensi setiap komponen berlaku untuk komponen tersebut.
