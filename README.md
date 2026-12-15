# watch-short-videos

![watch-short-videos banner with the subtitle Short videos, timestamped in Codex](<https://ghrb.waren.build/render/banner?header=watch-short-videos&subheader=Short+videos%2C+timestamped+in+Codex&bg=101E35-244872&color=F6FAFF&subheadercolor=C5DCFF&headerfont=Inter&subheaderfont=Inter&stats=false>)
<!-- Created with GitHub Repo Banner by Waren Gonzaga: https://ghrb.waren.build -->

A local Codex plugin and Rust CLI for summarizing short videos. It scans media locally, samples timestamped frames, collects available captions, and can transcribe speech locally with Whisper. The Python CLI remains available as a reference and rollback path.

## ✨ Features

- Extracts timestamped frames from accessible YouTube Shorts, TikToks, Instagram Reels, and Facebook Reels.
- Prefers creator WebVTT captions, then automatic captions, then optional local Whisper transcription.
- Supports combined, transcript-only, visual-only, and scan-only analysis.
- Keeps downloaded media, frames, and JSON manifests on your machine.

## 🚀 Getting Started

Install a stable Rust toolchain with Cargo, [yt-dlp](https://github.com/yt-dlp/yt-dlp#installation), and [FFmpeg](https://ffmpeg.org/download.html), including `ffprobe`. Make sure `cargo`, `yt-dlp`, `ffmpeg`, and `ffprobe` are on your PATH. Some YouTube videos also need a [JavaScript runtime supported by yt-dlp](https://github.com/yt-dlp/yt-dlp/wiki/EJS). For the Python reference CLI, install Python 3.10+. For local speech-to-text, also install [OpenAI Whisper](https://github.com/openai/whisper) and its `whisper` command; it runs locally and downloads its multilingual `base` model on first use.

Register the marketplace and install the plugin in Codex:

```sh
codex plugin marketplace add wgtechlabs/watch-short-videos
codex plugin add watch-short-videos@wgtechlabs-video-tools
```

## 📖 Usage

Start a new Codex chat and replace `<URL>` with a video you’re authorized to access:

> Use Watch Short Videos to summarize `<URL>`. Include timestamps for what you see and what the captions say.

Codex reads the sampled frames and attributes caption text separately. Uniform sampling can miss quick events. The plugin can use available captions or optional local Whisper transcription. It does not use browser cookies.

### Use the CLI directly

From a clone of this repository, run:

```sh
cargo run --quiet --bin watch-short-videos -- extract "https://www.youtube.com/shorts/VIDEO_ID"
cargo run --quiet --bin watch-short-videos -- extract "VIDEO_URL" --mode full --output ./video-cache
cargo run --quiet --bin watch-short-videos -- extract "VIDEO_URL" --analysis scan
```

The Rust CLI prints the path to a JSON manifest. It keeps media, frames and manifests in `.watch-short-videos-cache/` by default. For the Python reference, use `python3 -m engine.cli extract "VIDEO_URL"` or `python3 -m engine.cli extract "VIDEO_URL" --mode full --output ./video-cache`.

### Scan before choosing an analysis

`--analysis scan` reports duration, audio/video stream presence, caption-track availability advertised by yt-dlp, and ranked timestamp candidates. It samples four 64×36 grayscale frames; larger adjacent differences become visual candidates, and low-motion clips get a representative sample. Small differences are marked weak. Audio candidates use caption cue times when available; otherwise the scanner reports up to three spaced peaks from bounded local 2-second RMS analysis. RMS means audible activity only, not verified speech or importance. Pixel changes do not establish semantic relevance, and screen text is not assessed.

Scan writes no image frames, includes no caption text or transcript, and never invokes Whisper. Use candidate reasons to choose explicit `transcript`, `visual`, or `combined` analysis. Keep `combined` when both modalities matter or evidence is uncertain. `--timestamps SEC,SEC,...` with `visual` or `combined` extracts only selected visual moments (up to eight). Frame-count reductions are a proxy; token savings have not been measured. Caption availability reflects downloader metadata and does not guarantee that a track can later be downloaded.

### Rollback to Python

The Python implementation remains in `engine/cli.py` with caption parsing in `engine/captions.py`. Run it with `python3 -m engine.cli extract "VIDEO_URL"`. To restore the Python plugin entry point, restore `engine/cli.py` and `skills/watch-short-videos/SKILL.md` from `tmp/cloud-python-reference-20261215` (commit `f55d16613cab709aa4e73012b3a6bd8a38311438`). That reference is preserved in the private transfer bundle alongside this feature branch. The Python CLI remains directly runnable at any time.

## ⚙️ Configuration

- `--mode fast` samples up to 8 frames; `--mode full` samples up to 24.
- `--analysis combined` is the default and returns frames and speech data. `transcript` skips frames; `visual` skips captions and transcription.
- `--output` sets the cache directory. Delete that directory to remove downloaded media, frames, and manifests.
- Caption selection tries up to three tracks per source, preferring the media language, original tracks, English, then other available tracks. Missing captions can fall back to local Whisper when installed.

## 📚 Documentation

- [Codex skill instructions](skills/watch-short-videos/SKILL.md) tell the agent to scan first, then request only the needed analysis.
- [Clean README specification](https://github.com/wgtechlabs/clean-readme/blob/main/SPECIFICATION.md) defines this README’s structure.

## 🛠️ Development

From the repository root, with FFmpeg and ffprobe on PATH:

```sh
cargo fmt --all -- --check
cargo test
cargo build --release
python3 -m unittest discover -s tests -v
```

The Rust and Python suites use local fixtures and do not contact video services. GitHub Actions runs both suites on Linux and macOS.

### Releases

The **Release** workflow runs automatically on pushes to `main`. It uses Clean Commit messages to calculate the version, updates the manifests and changelog, and publishes the GitHub release.

### Recover a release after its tag was pushed

If the workflow pushed a tag but failed to create the release, verify the tag points to the intended commit and no GitHub release exists for it. Substitute that existing tag for `v0.2.0`:

```sh
gh release create v0.2.0 --repo wgtechlabs/watch-short-videos --verify-tag --generate-notes
```

The [GitHub CLI](https://cli.github.com/manual/gh_release_create) verifies the remote tag and generates release notes without creating or moving the tag.

## 🤝 Contributing

Branch from `dev` and open your pull request against `dev`. Follow [Clean Commit](https://github.com/wgtechlabs/clean-commit) and include the checks you ran.

## 🐛 Issues & Support

Search or open an issue on [GitHub](https://github.com/wgtechlabs/watch-short-videos/issues). Include the platform, your yt-dlp version, and the error message. Share a sample link only if it’s public and you’re authorized to share it.

Availability varies by link and downloader version. In the v0.2 smoke check, one public sample per supported platform produced eight frames. The YouTube sample also returned creator captions.

## 📄 License

Licensed under the [MIT License](LICENSE).

## 👥 Authors & Contributors

Maintained by [WG Technology Labs](https://github.com/wgtechlabs). See the [contributors](https://github.com/wgtechlabs/watch-short-videos/graphs/contributors).
