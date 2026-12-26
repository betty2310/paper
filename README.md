# Paper

A native, local first desktop app for managing scientific papers, for macOS on Apple Silicon, Windows, and Linux. A Rust engine (`crates/paper-engine`) stores the library, and a GPUI app (`crates/paper-app`) draws the UI on the GPU. Enter a DOI, get the metadata and the open access PDF, organize papers into collections, read and highlight PDFs in the built in reader, write notes, and copy citations.

Version 0.13.0 is the first release of the Rust app. It replaces the Swift app of 0.12.0 and older, and keeps its library, settings, and bundle ID.

## Run from source

You need Rust (`rustup`). On Linux, also install the GPUI system libraries (see [`gpui-app.yml`](.github/workflows/gpui-app.yml)). The reader needs PDFium, a shared library beside the app:

```sh
packaging/fetch-pdfium.sh macos /tmp/pdfium   # or linux, windows
PAPER_PDFIUM_DIR=/tmp/pdfium cargo run --release -p paper-app
```

Without PDFium, the library works and reader tabs say that PDFium is missing. `PAPER_PDFIUM_DIR=/tmp/pdfium cargo test --workspace` runs all tests.

## Connect Claude, Codex, or another AI agent

`paper-mcp` is an MCP server that lets AI agents read your Paper library. An agent can search the library, read a paper's PDF text page by page, list your highlights, notes, and text boxes, and cite papers with your citation keys. While Paper runs, the agent also knows which paper is open in the reader, so you can ask "summarize the paper I'm reading". The server only reads. It never changes the library, and it also works when Paper is closed.

The server is inside the app at `/Applications/Paper.app/Contents/MacOS/paper-mcp`. The agent starts it by itself; you do not run it. For a development build, `cargo build --release -p paper-mcp` makes `target/release/paper-mcp`; use that path in the steps below.

### Claude Code

1. Add the server once for all your projects:

   ```sh
   claude mcp add --scope user paper -- /Applications/Paper.app/Contents/MacOS/paper-mcp
   ```

2. Check it: `claude mcp list` shows `paper: … ✔ Connected`. Inside Claude Code, `/mcp` shows the server and its 8 tools.
3. The first time Claude calls a Paper tool, it asks for permission. All the tools only read, so "Yes, and don't ask again" is safe.

To share it with a project instead, put this in `.mcp.json` at the project root:

```json
{ "mcpServers": { "paper": { "command": "/Applications/Paper.app/Contents/MacOS/paper-mcp" } } }
```

### Codex (CLI, IDE extension, and desktop app)

1. Add the server:

   ```sh
   codex mcp add paper -- /Applications/Paper.app/Contents/MacOS/paper-mcp
   ```

   Or add it to `~/.codex/config.toml` yourself:

   ```toml
   [mcp_servers.paper]
   command = "/Applications/Paper.app/Contents/MacOS/paper-mcp"
   ```

2. Check it: `codex mcp list` shows `paper`. Inside Codex, `/mcp` shows its tools. The CLI, the IDE extension, and the desktop app share this setting.

### Claude Desktop

1. Open Claude › Settings › Developer › Edit Config. This opens `~/Library/Application Support/Claude/claude_desktop_config.json`.
2. Add Paper under `mcpServers`:

   ```json
   {
     "mcpServers": {
       "paper": { "command": "/Applications/Paper.app/Contents/MacOS/paper-mcp" }
     }
   }
   ```

3. Quit Claude Desktop and open it again. Paper's tools are listed under the tools button in the message box.

### Other agents

Any MCP client that starts local servers over stdio works the same way: the command is the path to `paper-mcp`, with no arguments.

### What to ask

- "Summarize the paper I'm reading." The agent calls `current_paper`, then `read_paper`.
- "What did I highlight in this paper, and why might it matter?"
- "Find my papers on diffusion models and give me BibTeX for them."
- "Compare the paper I'm reading with vaswani2017attention."

| Tool | What it returns |
|---|---|
| `current_paper` | The paper in front in Paper's reader, the page you are on, and the other open tabs |
| `read_paper` | PDF text with `[page N]` markers, about 30,000 characters per call; the agent calls again to read on |
| `get_annotations` | Your highlights, notes, and text boxes, in page order |
| `search_papers` | Papers by words, collection, tag, or smart list |
| `get_paper` | One paper's metadata, abstract, tags, collections, and note |
| `list_collections`, `list_tags` | The collection tree and the tags, with paper counts |
| `get_citations` | BibTeX or APA |

A paper can be named by its id, citation key, DOI, or arXiv ID.

### Which library it reads

By default the server reads the library Paper opened last, and follows you when you switch libraries. To pick another one, add `--library <folder>` after the command, or set `PAPER_LIBRARY`:

```sh
claude mcp add --scope user paper -- /Applications/Paper.app/Contents/MacOS/paper-mcp --library ~/Documents/Paper
```

If the agent says it cannot open the library, open it in Paper once: the server does not upgrade a library written by an older version of Paper. `paper-mcp --help` prints these options.

## Releases

Paper ships as the Rust GPUI app (`crates/paper-app`) from version 0.13.0. Set the version in the root `Cargo.toml`, then push a matching tag such as `v0.13.0`. [`.github/workflows/release.yml`](.github/workflows/release.yml) calls [`gpui-app.yml`](.github/workflows/gpui-app.yml) in release mode, which builds and tests the app on macOS, Windows, and Linux. On macOS, [`packaging/macos/package.sh`](packaging/macos/package.sh) signs `Paper.app` with the release certificate and writes the Sparkle zip and `appcast.xml`. The release has these files:

- `paper-<version>-macos-arm64.dmg`, for people to download. Paper 0.14.0 was the last release for Intel Macs; later releases run only on Apple Silicon.
- `Paper-<version>.zip` and `appcast.xml`, for Sparkle.
- `paper-<version>-windows-x86_64.zip`.
- `paper-<version>-linux-x86_64.tar.gz`.
- `SHA256SUMS.txt` and `latest.json`, for the Rust app's update.

The Swift app (0.12.0 and older) checks `releases/latest/download/appcast.xml` once a day, and Paper › Check for Updates… checks at once. Sparkle installs the new app over the Swift app only when the zip's EdDSA signature matches the public key in the running app, and when the new app still has that key. So `package.sh` writes `SUPublicEDKey` into the Rust app. The appcast item requires Apple Silicon (`sparkle:hardwareRequirements`), so on an Intel Mac the Swift app does not offer the update. The Rust app has the Swift app's bundle ID, so it keeps its library, settings, and privacy grants.

The Rust app (0.15.0 and later) updates itself, as Eldir does. Five seconds after it starts, and then once a day, it reads `releases/latest/download/latest.json`, which the release job writes with the version, the release page, and the link and SHA-256 of each package. When the version is newer, a button at the end of the tab bar names it. **Install Update** downloads the package of the system, checks the SHA-256, and puts the new version in place of the running one ([`crates/paper-app/src/update/install.rs`](crates/paper-app/src/update/install.rs)). The button then changes to **Restart to Update**, which quits and opens the new version once the old one has ended. Paper › Check for Updates… checks at once, and Settings › General turns the daily check off.

| System | What the update changes | It cannot update when |
|---|---|---|
| macOS (Apple Silicon) | It takes the Sparkle zip, the same signed `Paper.app` that Sparkle installs, unpacks it with `ditto` next to the running app, checks the signature with `codesign --verify --deep --strict`, and swaps the two bundles. `paper-mcp` and PDFium are in the bundle. The download gets no quarantine flag, so the new version opens with no warning. | The app runs from the disk image, or from a folder that macOS moved it to because it was never moved out of Downloads ("App Translocation"). macOS App Management can also refuse; the error says where to allow it. |
| Windows | It unpacks the zip, renames the running `paper.exe` away and puts the new one in its place (`self-replace`), and does the same for the loaded `pdfium.dll`. The old DLL goes at the next update. A file from the download has no Mark of the Web, so SmartScreen does not ask again. | The folder of `paper.exe` does not let the user write, such as `C:\Program Files`. |
| Linux | It unpacks the tar.gz and puts each file at the same place under the folder above `bin/`, such as `~/.local`: `bin/paper`, `lib/paper/libpdfium.so`, the menu entry, the icon, and the licenses. | That folder does not let the user write, such as `/usr/local`. |

An Intel Mac has no package in `latest.json`, so it gets the release page. When an update fails, the button shows the reason and offers the release page. The SHA-256 only shows that the download is complete and the same as the one that the release job built. Each version reads `latest.json`, so keep its keys and add new ones only. To test an install without a release, serve a `latest.json` and a package with a higher version, and start the app with `PAPER_UPDATE_URL` set to the link of that `latest.json`.

The Rust app sends no crash reports.

There is no Apple Developer ID yet. The app is signed with a self-signed certificate (or ad hoc if none is set up) and is not notarized.

One-time setup, on your Mac:

```sh
# Sparkle update keys, with the tools of the Sparkle 2.10.1 release.
# The keys exist already; do this only for a new key pair.
mkdir -p /tmp/sparkle
curl -sSfL https://github.com/sparkle-project/Sparkle/releases/download/2.10.1/Sparkle-2.10.1.tar.xz | tar -xJ -C /tmp/sparkle
bin=/tmp/sparkle/bin
$bin/generate_keys                         # stores the key in your login keychain
$bin/generate_keys -p | gh variable set SPARKLE_PUBLIC_KEY
$bin/generate_keys -x /tmp/sparkle-key && gh secret set SPARKLE_PRIVATE_KEY < /tmp/sparkle-key && rm /tmp/sparkle-key

# Self-signed code signing certificate, so every release has the same identity.
scripts/create-signing-cert.sh '<password>'
base64 -i signing/paper-signing.p12 | gh secret set MACOS_CERT_P12
gh secret set MACOS_CERT_PASSWORD --body '<password>'
security add-trusted-cert -r trustRoot -p codeSign -k ~/Library/Keychains/login.keychain-db signing/paper-signing.cer
```

Keep the Sparkle key and `signing/` safe. If you lose the Sparkle key, installed copies cannot verify new updates.

The first install needs one manual step because the app is not notarized. Drag Paper from the dmg into `/Applications`, then run `xattr -dr com.apple.quarantine /Applications/Paper.app` (or right-click › Open). An update through Sparkle or the in-app update needs no extra step.

## Documents

- [Product requirements](docs/PRD.md): what the MVP does and does not do, and the performance targets.
- [Technology decisions](docs/TECH_STACK.md): the chosen crates and the alternatives that were rejected.
- [Architecture](docs/ARCHITECTURE.md): repository layout, the engine API, database schema, threading, the PDFium reader, and the GPUI app structure.
- [UI design](docs/UI.md): layout, typography, colors, states, shortcuts, with mockups in `docs/design/`.
- [Roadmap](docs/ROADMAP.md): spikes first, then five milestones.
- Research notes: [GPUI](docs/research/gpui.md), [Rust engine with native UI shells](docs/research/native-ui-rust-core.md), [PDF engines](docs/research/pdf-engines.md), [DOI and PDF sources](docs/research/doi-and-pdf-sources.md).
