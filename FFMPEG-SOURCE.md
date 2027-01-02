# Bundled FFmpeg source and build provenance

Kugo Music Converter 0.8.2 and later Windows x64 releases embed the following FFmpeg executable:

| Field | Value |
|---|---|
| Distributor | Gyan.dev Windows builds |
| Binary build | `9.1-essentials_build-www.gyan.dev` |
| FFmpeg release | 9.1 (tag `n9.1`) |
| FFmpeg commit | `9d106a4c5a139fac2a62c349817017191217a9d8` |
| Compiler | GCC 16.2.0 (Rev6, built by MSYS2 project) |
| Binary size | 110590976 bytes |
| SHA-256 | `ed8f66cb877087a96f5bbb40a2944f0e764f2ad8870d5cb647360d912e62bc07` |
| License | GPL-3.0-or-later for this enabled configuration |

## Corresponding source

- Exact FFmpeg source archive: <https://github.com/FFmpeg/FFmpeg/archive/refs/tags/n9.1.tar.gz>
- Exact FFmpeg commit: <https://github.com/FFmpeg/FFmpeg/commit/9d106a4c5a139fac2a62c349817017191217a9d8>
- Binary distributor and build resources: <https://www.gyan.dev/ffmpeg/builds/>
- Pinned binary package used to assemble the release: <https://www.gyan.dev/ffmpeg/builds/packages/ffmpeg-9.1-essentials_build.zip>
- Distributor support repository: <https://github.com/GyanD/codexffmpeg>

`build.ps1` copies the executable given by `-FfmpegPath` or the `KUGO_FFMPEG` environment variable beside the application. CI (`.github/workflows/build-windows.yml`) downloads the pinned package above, verifies that the result is a runnable single-file static build containing the `libmp3lame` encoder, and only then packages it; the same verification runs again against `dist/ffmpeg.exe`. The application source tag contains this provenance document, the GPL text and the release scripts; each Windows asset is published with its own SHA-256 file. If the embedded FFmpeg executable is replaced, update the build string, commit, compiler, size and SHA-256 in this file before release.

## Build configuration

```text
--enable-gpl --enable-version3 --enable-static --disable-w32threads
--disable-autodetect --enable-cairo --enable-fontconfig --enable-iconv
--enable-gnutls --enable-libxml2 --enable-gmp --enable-bzlib --enable-lzma
--enable-zlib --enable-libcurl --enable-libsrt --enable-libssh
--enable-libzmq --enable-avisynth --enable-sdl2 --enable-vapoursynth
--enable-libwebp --enable-libx264 --enable-libx265 --enable-libxvid
--enable-libaom --enable-libopenjpeg --enable-libvpx
--enable-mediafoundation --enable-libass --enable-libfreetype
--enable-libfribidi --enable-libharfbuzz --enable-libvidstab
--enable-libvmaf --enable-libzimg --enable-amf --enable-cuda-llvm
--enable-cuvid --enable-dxva2 --enable-d3d11va --enable-d3d12va
--enable-ffnvcodec --enable-libvpl --enable-nvdec --enable-nvenc
--enable-vaapi --enable-openal --enable-libgme --enable-libopenmpt
--enable-libopencore-amrwb --enable-libmp3lame --enable-libtheora
--enable-libvo-amrwbenc --enable-libgsm --enable-libopencore-amrnb
--enable-libopus --enable-libspeex --enable-libvorbis
--enable-librubberband
```

The authoritative configuration is also printed by the bundled executable:

```powershell
ffmpeg.exe -buildconf
```
