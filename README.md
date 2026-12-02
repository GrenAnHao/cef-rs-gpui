# cef-rs-gpui

A **Windows x64** [CEF](https://bitbucket.org/chromiumembedded/cef) (Chromium Embedded Framework) component and [GPUI](https://gpui.rs/) adapter. It embeds **CEF `156.0.31`** in a GPUI app, with two rendering backends:

- **Offscreen (OSR, default):** D3D11 shared-texture, zero-copy presentation into GPUI, so GPUI can composite overlays, rounded clips, and menus over the page.
- **Native child HWND (opt-in):** CEF Alloy `SetAsChild`, for a plain native page region when you do not need GPUI to draw on top of the web view.

This is currently a Windows x64 MSVC host only. Cross-platform support is planned after the Windows build is stable. It is not a cross-platform webview today, and it does not replace [wry](https://github.com/tauri-apps/wry) or system WebView2.

| Item | Value |
| --- | --- |
| Platform | Windows x64 MSVC (`x86_64-pc-windows-msvc`) only for now. Cross-platform work starts after this is stable. |
| CEF | `156.0.31+ge603d97+chromium-156.0.8078.100` |
| Rust bindings | [`cef-rs`](https://github.com/tauri-apps/cef-rs/tree/7b6bf84e76e919790bd61df077e29dc4132eb5e2) `156.7.0+156.0.31` (pinned to commit `7b6bf84e76e919790bd61df077e29dc4132eb5e2`) |
| GPUI | `gpui-pre` / `gpui-pre-platform` `0.3.12`, `gpui-component` `0.9.1`, plus local patches under `patches/gpui-pre*` |
| Behavioral reference | CefSharp `156.0.15` |
| Repo source license | [MIT](LICENSE) |

The repository root is a pure virtual Cargo workspace (no root `[package]`; its `default-members` are the five framework-agnostic `crates/cef-rs-*` crates with zero GPUI dependencies). The libraries you depend on are `crates/cef-rs-component` (the UI-agnostic facade re-exporting `cef-rs-core`, `cef-rs-runtime`, and `cef-rs-ui`, all `0.1.0`) and the GPUI adapter `adapters/gpui` (`cef-rs-gpui`, `0.1.0`). The GPUI desktop demos live in `examples/gpui-demo` (`cef-rs-gpui-examples`, `0.2.0`). None of these crates are published on crates.io (`publish = false`).

> **Limitations (read this first)**
>
> - **Windows x64 only for now.** Cross-platform support will be started after the Windows host is stable. `cef-rs-core` can run its pure-`std` unit tests on Linux and macOS, and the default framework-agnostic crates pass `cargo check --locked` there with Windows x64-only runtime modules `cfg`-gated out by design; that is not a Linux/macOS CEF backend.
> - The zero-copy OSR path **requires the bundled local patches** to `gpui-pre` `0.3.12` (`patches/gpui-pre` and `patches/gpui-pre-windows`, applied via `[patch.crates-io]` in the workspace `Cargo.toml`).
> - The first build exports the Windows x64 CEF `156.0.31` runtime into `.cef/156.0.31_windows_x86_64`. Reserve **several GB** of disk, and have Git, CMake, and a native Ninja binary available.
> - Default is **`no_sandbox=1`**, matching CefSharp's common development default. Use it only with built-in or otherwise **trusted** content. Do not treat this as a hardened browser for arbitrary untrusted pages unless you enable the Chromium sandbox and tighten `TrustedContentPolicy` and helper-process distribution.
> - **Not on crates.io.** Depend on this repo by git or path, and keep the `gpui-pre` patches.
> - This project is an open-source component and desktop examples. It is **not** claimed to be production-ready.
> - There is **no Rune adapter yet.** The current UI host is GPUI only (a future Rune adapter is planned as `cef-rs-rune`, not yet created).

## Status and next step

The supported UI host today is [GPUI](https://gpui.rs/) (`adapters/gpui`, package `cef-rs-gpui`). The **next step** is to integrate the framework-agnostic CEF component (`crates/cef-rs-component`) into [Rune](https://github.com/anomalyco/rune) (`anomalyco/rune`) via a future `cef-rs-rune` adapter. That work has **not landed**. This repository does not yet include an `adapters/rune` directory, Rune backend, example, or documented integration path. Do not expect `cargo` to build a Rune host from this tree.

### Downloads (prebuilt Windows x64)

[Release v0.2.0](https://github.com/GrenAnHao/cef-rs-gpui/releases/tag/v0.2.0) is published. These archives are **Windows x64 only**.

The tag-push path of [`.github/workflows/release.yml`](.github/workflows/release.yml) packages `gpui-cef-example` and `gpui-cef-component-demo` with [`scripts/package-component.ps1`](scripts/package-component.ps1). Each zip contains that script's output for one host: the host executable, the CEF subprocess helper executable, the CEF runtime files the script copies, and `component-runtime.json`. Note that the published `v0.2.0` zips below were built before the crate rename and still contain `rust-cef-helper.exe`, whereas current source and `scripts/package-component.ps1` build and package `cef-rs-helper.exe`. The same workflow publishes a `.sha256` file for each zip and [`SHA256SUMS.txt`](https://github.com/GrenAnHao/cef-rs-gpui/releases/download/v0.2.0/SHA256SUMS.txt).

- [`cef-rs-gpui-example-win-x64-0.2.0.zip`](https://github.com/GrenAnHao/cef-rs-gpui/releases/download/v0.2.0/cef-rs-gpui-example-win-x64-0.2.0.zip) — `gpui-cef-example` ([`.sha256`](https://github.com/GrenAnHao/cef-rs-gpui/releases/download/v0.2.0/cef-rs-gpui-example-win-x64-0.2.0.zip.sha256))
- [`cef-rs-gpui-component-demo-win-x64-0.2.0.zip`](https://github.com/GrenAnHao/cef-rs-gpui/releases/download/v0.2.0/cef-rs-gpui-component-demo-win-x64-0.2.0.zip) — `gpui-cef-component-demo` ([`.sha256`](https://github.com/GrenAnHao/cef-rs-gpui/releases/download/v0.2.0/cef-rs-gpui-component-demo-win-x64-0.2.0.zip.sha256))

Verify a download against its `.sha256` file or `SHA256SUMS.txt`. The zips include CEF/Chromium binaries, so the note in [License](#license) still applies if you redistribute them.

---

## Why this exists

On Windows, the usual way to put a web page in a GPUI window is a **child HWND** (wry / WebView2). That is simple, but the page lives in a separate Win32 airspace:

- GPUI cannot draw menus, tooltips, or other overlays on top of the page.
- Rounded corners and clips often do not apply to the native child view.
- The page is not a normal GPUI scene element.

This repo's **default** backend uses CEF **offscreen rendering** (`CefRenderHandler::on_accelerated_paint`). CEF shares a D3D11 texture; the host opens it with `ID3D11Device1::OpenSharedResource1`, synchronizes with `IDXGIKeyedMutex`, and — through the local `gpui-pre` patches — binds an `ID3D11ShaderResourceView` into GPUI's `DirectXRenderer`. The documented path does not do a CPU pixel readback or a `RenderImage` re-upload. A software `OnPaint` path remains as an explicit fallback (`BackendRequirement::SoftwareRequired`).

The **native child HWND** backend is still available when you want Chromium to present into its own window and you do not need GPUI to composite over the page.

---

## Rendering backends

| | `Offscreen` (default: D3D11 zero-copy, or software) | `NativeChildHwnd` (opt-in Alloy `SetAsChild`) |
| --- | --- | --- |
| GPUI overlays, rounded clips, popups, custom menus | Supported: the page is composed in the GPUI scene | Limited by Win32 **airspace**; you cannot draw GPUI elements on top of the page |
| Presentation | `OnAcceleratedPaint` → D3D11 SRV into GPUI, or `OnPaint` CPU fallback | Chromium presents to a native child HWND swap chain |
| Context menu / DevTools | CEF native context menu by default; optional Win32 `#32768` / GPUI menu bridge (`--context-menu true`) and managed offline DevTools | Native child-window context menu plus managed lifecycle |
| IME, cursor, drag-and-drop | IMM32 plus a temporary system caret; `OnCursorChange` including custom bitmap cursors; optional async OLE outbound drag and `IDropTarget` inbound | Handled by the native child window |
| Typical use | A GPUI desktop shell that mixes native UI with an embedded page | A bare page region when overlays are not required |

### When to use which

- Prefer **Offscreen** if your window has GPUI chrome over or around the page (tabs, find bar, dialogs, rounded clips, popovers). That is the default, and it is the reason this project exists.
- Prefer **NativeChildHwnd** if the web view is a full, unmodified page region and you are fine with airspace (no GPUI drawing on top of it).
- Use the software OSR fallback only when you cannot use D3D11 shared textures (compatibility or testing). For everyday use, `scripts/run-example.ps1` and `scripts/run-bing.ps1` default to D3D11 OSR (`scripts/run.ps1` defaults to `Software`; pass `-Backend D3d11` to enable D3D11).

---

## How it compares

Facts below were checked from public READMEs, docs, or release notes on **2026-11-30**. This is not a benchmark, and it is not a claim that this repo should replace the others.

| | **cef-rs-gpui** (this repo) | **[gpui-webview](https://github.com/longbridge/gpui-kit)** (wry) | **[longbridge/wef](https://github.com/longbridge/wef)** | **[bokuweb/gpui-cef](https://github.com/bokuweb/gpui-cef)** |
| --- | --- | --- | --- | --- |
| Platforms | Windows x64 browser host only today. Cross-platform planned after the Windows host is stable | macOS, Windows, and Linux on X11/XWayland. Wayland is not supported; apps are started on X11 (XWayland under a Wayland session) | README: Windows, macOS, and Linux | macOS and Windows, with **different engines** per OS |
| Engine | CEF `156.0.31` / cef-rs `156.7.0` | System webview via wry: WKWebView on macOS, **WebView2** on Windows, WebKitGTK on Linux | CEF3 with offscreen rendering | **macOS:** Chromium CEF **151**, offscreen, drawn as a GPUI element. **Windows:** WebView2 via wry, as a native child window |
| Windows compositing | Default OSR: the page can be layered and clipped like other GPUI content. Opt-in `NativeChildHwnd`: airspace applies | Child WebView2. gpui-kit PR [#3395](https://github.com/longbridge/gpui-kit/pull/3395) and the [v0.8.0](https://github.com/longbridge/gpui-kit/releases/tag/v0.8.0) notes state that GPUI overlays above the page are **not yet supported on Windows** (the WebView covers overlays). Overlays are documented as supported on macOS and Linux when `gpui-fast` is enabled | Built as an offscreen CEF WebView to address GPUI render-level issues | On Windows the child window is **always in front of GPUI drawing**. The project states that WebView2 exposes no public off-screen API, so those limitations remain on Windows |
| Distribution | GitHub source; workspace crates have `publish = false`; not on crates.io; local `gpui-pre` patches are required for zero-copy OSR | Shipped as the `gpui-webview` crate in the gpui-kit ecosystem | On crates.io (documented as `wef = "0.6.0"` when checked). Comes with `cargo-wef` | Public GitHub repo (Apache-2.0) |
| Authors' own caveats | Windows x64 only for now (cross-platform after the Windows host is stable); multi-GB CEF runtime; default `no_sandbox=1`; not claimed production-ready | Overlay and clip behavior is not the same on every OS, especially Windows | Upstream warning: experimental, "still not good enough"; they cite app size (**CEF framework increased size by about 1GB**) and development experience. The Longbridge desktop app **still uses Wry** | Same API on both OS, but compositing behavior is not the same |

Related reading on the airspace / child-view problem: [zed-industries/zed#21208](https://github.com/zed-industries/zed/issues/21208) and the earlier GPUI webview experiments around [zed#13730](https://github.com/zed-industries/zed/pull/13730).

---

## Screenshots and demo GIF

<!-- TODO(author): Record a 15–30 second GIF of gpui-cef-example on the default D3D11 OSR backend, showing GPUI UI (tabs, find bar, a menu or rounded overlay) composited over the page. Suggested path once the file exists: docs/images/osr-overlay.gif. Do not commit a placeholder or generated fake image. -->

<!-- TODO(author): Add a still screenshot of the same UI on --host-mode native-hwnd / -NativeHwnd, showing the airspace contrast (GPUI cannot draw over the page). Suggested path: docs/images/native-hwnd-airspace.png. -->

<!-- TODO(author): After the files above exist, replace this section with Markdown images
     pointing at docs/images/osr-overlay.gif and docs/images/native-hwnd-airspace.png.
     Do not add those image tags until the files are real. -->

Screenshots and a short demo GIF are **not in the repository yet**. They should show the default OSR path with GPUI controls over the page, and a NativeChildHwnd comparison. Until those files exist, run the desktop example locally (next section) to see the UI.

---

## Quick start

### Prerequisites (Windows x64)

- **Rust** stable for `x86_64-pc-windows-msvc`. The documented baseline is Rust **`1.99.1`**.
- **Visual Studio 2022 Build Tools** with the **Desktop development with C++** workload and a Windows 10/11 SDK. The scripts load `vcvars64.bat` through `vswhere`.
- **CMake** and a **native Ninja** binary (`ninja --version` must print a version; do not use the `depot_tools` Python wrapper named `ninja`).
- **Git**. The first build fetches `cef-rs` and exports the Windows x64 CEF `156.0.31` runtime to `.cef/156.0.31_windows_x86_64` (several GB).
- **`fxc.exe`** is required only for **Release** builds. If the script cannot find it, set `$env:GPUI_FXC_PATH`.

Prefer **PowerShell 7** (`pwsh`) if Windows PowerShell 5.1 hits `AmsiScanBuffer` `0xc0000005`. Pass `--locked` on manual `cargo` commands so the four `Cargo.lock` files stay aligned with `patches/gpui-pre*`. On Chinese Windows (CP936), the scripts inject `/utf-8` so CEF headers do not trip `C4819`.

### 1. Full desktop example (`gpui-cef-example`)

From the repository root in PowerShell 5.1 or 7+:

```powershell
# Default: D3D11 zero-copy OSR + Threaded + CEF native context menu
# (add -BuildOnly to package without launching)
.\scripts\run-example.ps1

# Release build (better for interactive use)
.\scripts\run-example.ps1 -Release

# Native Win32 child HWND, or software OSR
.\scripts\run-example.ps1 -NativeHwnd
.\scripts\run-example.ps1 -Backend Software

# GPUI context-menu bridge, or a start URL
.\scripts\run-example.ps1 -ContextMenu -Url https://cn.bing.com

# Automated 3-tab smoke (GPU transforms, JS eval, ResponseFilter, BenchmarkSuite, cross-origin POST)
.\scripts\run-example.ps1 -Release -SmokeSeconds 8
```

`run-example.ps1` builds `gpui-cef-example` (from `examples/gpui-demo`) and `cef-rs-helper`, stages a bundle, and launches it. After a staged Release build you can also start the unpacked exe (it looks for the CEF runtime and `cef-rs-helper.exe` next to itself):

```powershell
.\scripts\run-example.ps1 -Release -StagingRoot .\dist -BuildOnly
.\dist\cef-example-release\gpui-cef-example.exe
```

Full flags, shortcuts (`Ctrl+F` / `F3` / `Ctrl+U` / `Esc`), and Windows build FAQ: [docs/desktop-example.md](docs/desktop-example.md).

### 2. Online browsing example (`examples/gpui-demo/examples/bing_cn.rs`)

```powershell
# Default D3D11 zero-copy OSR, loads https://cn.bing.com/
.\scripts\run-bing.ps1

.\scripts\run-bing.ps1 -NativeHwnd
.\scripts\run-bing.ps1 -Url https://example.com
.\scripts\run-bing.ps1 -SelfTestOsr
.\scripts\run-bing.ps1 -SelfTestOsrDnd
```

### 3. Component demo host (`gpui-cef-component-demo`)

This is the default binary (`default-run`) of `examples/gpui-demo` (`cef-rs-gpui-examples`).

```powershell
.\scripts\run.ps1
.\scripts\run.ps1 -Mode Threaded -Backend D3d11 -SmokeSeconds 2
```

To stage an offline bundle under `.\dist`:

```powershell
$bundle = .\scripts\build.ps1 -StagingRoot .\dist
```

Packaging layout, helper process, and `component-runtime.json`: [docs/component-deployment.md](docs/component-deployment.md).

### Tests (optional)

```powershell
# Pure contract layer (Windows / Linux / macOS)
cargo test --locked -p cef-rs-core

# Framework-agnostic default workspace members (zero GPUI deps; compiles on Windows / Linux / macOS,
# with Windows x64-only runtime re-exports gated behind `cfg(all(target_os = "windows", target_arch = "x86_64"))`)
cargo check --locked

# GPUI adapter view, ZoomGate, IME, and input tests
cargo test --locked -p cef-rs-gpui --lib

# Scripted format and core checks (does not build the GUI)
.\scripts\check.ps1
```

Integration and release-level scripts are documented in [docs/validation.md](docs/validation.md) and [docs/desktop-example.md](docs/desktop-example.md).

---

## Repository layout and further docs

```text
  examples/gpui-demo        GPUI host apps (cef-rs-gpui-examples):
                            src/cef_example/   examples/bing_cn.rs   src/component_demo/
                                   │
  adapters/gpui             cef-rs-gpui — GPUI views: CefBrowser / NativeCefBrowser / events / IME / OLE
                                   └── patches/gpui-pre, patches/gpui-pre-windows
  crates/cef-rs-component   Framework-agnostic facade re-exporting core / runtime / ui (zero GPUI deps)
  crates/cef-rs-ui          UI-toolkit-agnostic surface, input, and menu ports
  crates/cef-rs-runtime     CEF 156.0.31 host, D3D11/CPU capture, handlers, popups
                                   └── crates/cef-rs-helper (separate CEF subprocess cef-rs-helper.exe, no GPUI)
  crates/cef-rs-core        Pure std contracts (no CEF)
```

The `--features legacy-demo` binary (`gpui-cef-poc`, `examples/gpui-demo/src/main.rs`, built via `-p cef-rs-gpui-examples --no-default-features --features legacy-demo --bin gpui-cef-poc`) is **deprecated** and maintenance-only. New hosts should use `adapters/gpui` (`cef-rs-gpui`) with `examples/gpui-demo/src/cef_example` or `examples/gpui-demo/src/component_demo` (or `crates/cef-rs-component` for framework-agnostic integration).

| Doc | What it covers |
| --- | --- |
| [SDK guide](docs/sdk-guide.md) | Integrating into an external GPUI host: backends, thread modes, startup/shutdown, JS bridge, screenshots, Find / View Source |
| [API index](docs/api/README.md) | Rust API reference, with CefSharp `156.0.15` / CEF `156.0.31` notes |
| [Desktop example](docs/desktop-example.md) | `gpui-cef-example`, `bing_cn`, and `component-demo` flags, shortcuts, and Windows FAQ |
| [Architecture](docs/architecture.md) | Crate layering, D3D11 texture pool, NativeChildHwnd, policy boundaries |
| [Component view](docs/component-view.md) | Deeper `CefBrowser` / `NativeCefBrowser` contracts |
| [Deployment](docs/component-deployment.md) | `cef-rs-helper`, CEF runtime layout, `component-runtime.json` |
| [Project structure](docs/project-structure.md) | Directories and the deprecated `legacy-demo` |
| [Validation](docs/validation.md) | Test evidence and known limitations |
| [Changes](docs/changes.md) | Unreleased restructure and `v0.2.0` / `v0.1.0` notes |

CI lives in [`.github/workflows/ci.yml`](.github/workflows/ci.yml). A Release workflow exists at [`.github/workflows/release.yml`](.github/workflows/release.yml) (tag- or dispatch-driven packaging and SHA-256 archives). [v0.2.0](https://github.com/GrenAnHao/cef-rs-gpui/releases/tag/v0.2.0) was published via the tag-push path of that workflow.

---

## License

Source code in this repository is released under the [MIT License](LICENSE).

That MIT license covers **this project's source**, not the Chromium Embedded Framework runtime you download, export, or ship beside the binaries. CEF and Chromium have their **own licenses and attribution requirements**. If you redistribute a build that includes CEF binaries, include the CEF/Chromium license texts and credits (the CEF distribution's `LICENSE.txt` and the equivalent of Chromium `about:credits`). Do not assume MIT alone is enough for a packaged app.

Upstream references: [tauri-apps/cef-rs](https://github.com/tauri-apps/cef-rs/tree/7b6bf84e76e919790bd61df077e29dc4132eb5e2) (pinned commit), [CEF General Usage](https://bitbucket.org/chromiumembedded/cef/wiki/GeneralUsage), [CefSharp](https://github.com/cefsharp/CefSharp).
