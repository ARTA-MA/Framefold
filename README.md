# Framefold 1.0

A local video and folder compressor for Windows. Drop files or folders into the dashboard, choose Fast or Max compression, then select **Compress all**. Framefold uses your installed FFmpeg and tests encoders on your machine before using them.

![Framefold dashboard](docs/dashboard.png)

## Run on Windows

[Download Framefold for Windows x64](https://github.com/ARTA-MA/Framefold/releases/download/v1/Framefold.exe) · [Windows x86](https://github.com/ARTA-MA/Framefold/releases/download/v1/Framefold-x86.exe)

Choose the executable for your Windows architecture. The x64 build is the usual choice for Intel and AMD desktops, including a PC with an RTX 5060 Ti. An x86 executable is provided for 32-bit Windows. The build workflow also supports native Windows ARM64.

Install a current FFmpeg build with both **ffmpeg.exe** and **ffprobe.exe**. Put both beside Framefold or add their bin directory to PATH. The interface uses the Microsoft Edge WebView2 Evergreen Runtime. Windows 11 normally includes it. On a PC missing the runtime, install it and reopen Framefold.

[FFmpeg downloads](https://ffmpeg.org/download.html) · [Microsoft WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)

## Files and folders

| Input or choice | Result |
| --- | --- |
| Individual file | Writes a smaller MKV beside the original. An optional output directory is available in **GPU & settings**. |
| **Create a new folder** | Creates a sibling named `Folder compressed`, mirrors video subfolders, and leaves the source tree in place. Already-compact videos are copied in their original format. Other files are skipped. |
| **Replace originals in place** | Fully decodes the new video and audio after verifying tracks, bit depth, chapter count and duration. A smaller verified MKV replaces the original. Cancelled, failed or larger encodes leave the original in place. Sources with cover art or unsupported auxiliary streams are excluded from replacement. |

For example, `Trip/Day 1/clip.mov` becomes `Trip compressed/Day 1/clip.mkv`. Names never contain the mode. Existing files and sibling folders use the next free numbered name, such as `clip (2).mkv`. An in-place MKV replacement reuses the original MKV path. Folder scanning skips symbolic links and directory junctions.

## Encoding

| Hardware | Fast | Max compression |
| --- | --- | --- |
| NVIDIA NVENC | P1, single pass | P7, full-resolution multipass, lookahead and spatial AQ |
| Intel Quick Sync | Very fast preset | Very slow preset |
| AMD AMF | Speed preset | Quality preset |
| CPU | First choice is x264 veryfast | First choice is x265 slow |

GPU detection tries AV1, HEVC and H.264 candidates available in the FFmpeg build. Driver initialization and the input bit depth are checked at runtime. If a GPU fails to encode the real input, Framefold tries the next candidate, including software. Ten-bit sources request ten-bit output. Audio is copied, supported subtitle and attachment tracks are retained, and common text subtitle formats are converted for MKV.

Both modes use lossy video compression. The slow preset favors size at a comparable target within each encoder. Actual size and speed depend on the source. Batches run sequentially. **Pause after file** lets the current encode finish. **Cancel** stops the active encode and leaves pending jobs queued.

The bottom-left **GPU usage** graph shows the last 60 samples on a fixed 0–100% scale. Framefold reads the Windows GPU Engine performance counters once per second, adds each process’s share of an engine, and displays the busiest engine across all adapters. It measures activity from all applications, including while Framefold is idle. **N/A** indicates unavailable counter data and leaves a gap in the trace.

The queue scrolls independently of **Compress all**, **Pause** and **Cancel**. On narrow windows the sidebar folds into an icon rail. Each active file shows encoding speed and an estimated time remaining when FFmpeg supplies them. The interface stores up to 100 recent results locally in the WebView2 profile. **History → Clear history** clears that list.

## Build from source

Install Rust 1.90 or newer, Visual Studio C++ Build Tools and the Windows SDK. In a Windows developer terminal, run:

```powershell
cargo build --locked --release --bin framefold
.\target\release\framefold.exe
```

The MSVC build statically links the Microsoft WebView2 loader. For GNU cross-builds the optional portable launcher embeds the desktop executable and architecture-matched Microsoft loader DLL. It extracts the two into a fresh temporary directory for the lifetime of the app. No Python or Node runtime is needed to run the executable.

```bash
# After installing the matching MinGW toolchain and Rust target
bash scripts/package-gnu.sh x86_64-pc-windows-gnu
```

## Tests

```sh
cargo test --locked --bin framefold
# Include the real-media integration test on a machine with FFmpeg and FFprobe.
cargo test --locked --bin framefold -- --include-ignored
```

The media integration test generates fixtures in a temporary directory. It covers software encoding, folder publication, already-compact videos, both replacement paths, Unicode paths, 10-bit output, and preservation of originals on failure and cancellation. To test the interface separately, install Python Playwright and its Chromium browser, then run `python scripts/check_ui.py`. The interface test supplies a local IPC stand-in so it can check dialog and queue behavior without access to personal media.

## Design and credits

The Windows interface pairs Lora display text with Poppins controls. Pill-shaped controls use a remapped backdrop at the curved rim, pointer-responsive highlights, and short press transitions. Reduced-motion and reduced-transparency preferences are supported. The local HTML, CSS, JavaScript and fonts ship inside the executable.

[Apple material guidance](https://developer.apple.com/design/human-interface-guidelines/materials) · [Anthropic typography reference](https://github.com/anthropics/skills/blob/main/skills/brand-guidelines/SKILL.md) · [Third-party notices](assets/notices.txt)
