# JBG Launcher

A modified build of [LarpMoreBetter](https://github.com/larp-more-better/larp-more-better) (LMB) v0.8.1, a Windows x64 compatibility runtime for Xbox Series (GDK) titles, with a redesigned launcher, a setup program and engine changes ported from other GPL projects.

**[Download JBG Launcher v0.8.1 for Windows x64](https://github.com/jbgwarrior/jbg-launcher/releases/download/v0.8.1/JBG-Launcher-v0.8.1.zip)** (201 MB) | [Release notes](https://github.com/jbgwarrior/jbg-launcher/releases/tag/v0.8.1)

> **No game files or copyrighted game assets are included.** You must supply your own legally owned Xbox Series (GDK) title folder.

This is an unofficial project. It is not affiliated with or endorsed by LMB, vodka or any game publisher.

## Install

1. Download [`JBG-Launcher-v0.8.1.zip`](https://github.com/jbgwarrior/jbg-launcher/releases/download/v0.8.1/JBG-Launcher-v0.8.1.zip) and check its SHA-256 against the release notes.
2. Extract it into a fresh folder.
3. Run `jbg-setup.exe` to install, or run `larp-launcher.exe` directly.
4. Select your game folder and press **Play**. **F10** opens the settings in the game.

The programs are not code-signed, so Windows may show an "unknown publisher" warning.

Needs Windows 10 or 11 x64 and an x86-64-v3 CPU. NVIDIA driver 621.01 or newer is recommended on NVIDIA cards.

## What differs from LMB v0.8.1

- Redesigned launcher with selectable looks, and a video memory estimate for your settings.
- `jbg-setup.exe`, a setup and uninstall program.
- Its own shader cache folder. If an LMB cache exists, you are asked whether to copy it or start a new one; the LMB folder is not changed.
- Engine changes ported from vodka, Vertex and Pina Colada. [CREDITS.md](CREDITS.md) lists each one with its source.

The launcher's update check still points to the LMB project, so it may offer LMB releases.

## Source layout

| Path | Contents |
|---|---|
| `apps/`, `crates/`, `shaders/` | Game engine (`bin/larp.exe`) |
| `launcher/` | Launcher (`larp-launcher.exe`) and setup program (`jbg-setup.exe`) |
| `docs/` | Documentation inherited from LMB, including its [original README](docs/upstream-readme.md) |

## Build

You need Rust (the version is pinned in `rust-toolchain.toml`), the Visual Studio C++ build tools and the Windows SDK. The engine also needs the DirectX shader compiler; point `DXC` at `dxc.exe`.

```powershell
# Launcher and setup
cd launcher
cargo build --release --locked -p larp-launcher -p jbg-setup

# Engine, from the repository root
cargo build --profile dist --locked --target x86_64-pc-windows-msvc -p larp
```

The released engine is also profile-guided and built with `-Ctarget-cpu=x86-64-v3`. The profile is not included, so your build will not be byte-identical.

## License and credits

[GPL-3.0-or-later](LICENSE). Built on the work of LMB, `larp-frontier` by CuddlyBlanket, vodka and many contributors: see [CREDITS.md](CREDITS.md) and [THIRD-PARTY.txt](packaging/frontier-launcher/THIRD-PARTY.txt).
