# Third-party notices

This Rust rewrite keeps the original project's GPL-3.0-or-later license (see
`COPYING`) and uses the following open-source components.

## Runtime libraries

| Component | Purpose | License |
|---|---|---|
| GPUI Kit / GPUI Component / GPUI | native desktop UI | Apache-2.0 / MIT (see upstream crates) |
| lofty | audio tag and cover read/write | MIT / Apache-2.0 |
| reqwest / rustls or native-tls | QQ Music API requests | MIT / Apache-2.0 |
| serde / serde_json | JSON parsing | MIT / Apache-2.0 |
| rusqlite + SQLite | in-memory KGG key database queries | MIT / public domain (SQLite) |
| aes, md-5, base64 | container decryption and ekey derivation | MIT / Apache-2.0 |
| rfd, walkdir, winreg, windows-sys | native dialogs, directory scanning, Windows integration | MIT / Apache-2.0 / Unlicense |
| FFmpeg | MP3 / FLAC / WAV transcoding (separate executable) | LGPL/GPL depending on build; see `FFMPEG-SOURCE.md` in `legacy-go/` |

The complete lockfile is `Cargo.lock`.

## Algorithm references

The QMC static/MAP/RC4 ciphers and QQ Music TEA key derivation are a Rust port
of the algorithms in **unlock-music/cli** (`unlock-music.dev/cli`), which is
distributed under the MIT License. Test vectors under
`tests/fixtures/qmc/` are taken from that project's `algo/qmc/testdata` and are
used only for verifying byte-for-byte compatibility. A copy of that project's
MIT license is at `tests/fixtures/qmc/LICENSE_unlock-music.txt`.

The KGM v3/v5, NCM, KWM and KGG database algorithms were ported from the
previous implementation in this repository (`legacy-go/`) and the same
unlock-music algorithm family.

The QQ Music public metadata endpoints and the `GetEVkey` request shape come
from the original Kugo Music Converter / QQMeta Studio implementation. This
project is not affiliated with Tencent, QQ Music, KuGou, NetEase Cloud Music or
Kuwo.
