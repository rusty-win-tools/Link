<p align="center"><img src="docs/images/banner.svg" width="100%" alt="Rusty Link: Connect documents, web pages and notes"></p>
<h1 align="center"><img src="docs/images/icon.svg" width="40" height="40" align="middle" alt=""> Rusty Link</h1>
<p align="center">
  <a href="https://github.com/rusty-win-tools/Link/actions/workflows/windows.yml"><img src="https://github.com/rusty-win-tools/Link/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows CI and release"></a>
  <a href="https://github.com/rusty-win-tools/Link/actions/workflows/security.yml"><img src="https://github.com/rusty-win-tools/Link/actions/workflows/security.yml/badge.svg?branch=main" alt="Repository security"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>
<p align="center"><a href="#windows-downloads">Install</a> &middot; <a href="#build-a-collection">Build a collection</a> &middot; <a href="#data-and-privacy">Privacy</a> &middot; <a href="#build-and-test">Build</a> &middot; <a href="https://github.com/rusty-win-tools/Link/blob/main/docs/images/icon.ico?raw=true">Windows icon</a></p>

Link is a personal knowledge graph for Windows. Connect notes, local files, folders, PDF pages, URLs and email references without copying the source material into a database.

## Windows downloads

Choose the download that matches **Settings > System > About > System type**. No GitHub account is required.

| Your PC | Installer | Portable |
| --- | --- | --- |
| Intel or AMD (x64) | [Install x64](https://github.com/rusty-win-tools/Link/releases/latest/download/Link-windows-x64.msi) | [x64 ZIP](https://github.com/rusty-win-tools/Link/releases/latest/download/Link-windows-x64.zip) |
| Windows on Arm (ARM64) | [Install ARM64](https://github.com/rusty-win-tools/Link/releases/latest/download/Link-windows-arm64.msi) | [ARM64 ZIP](https://github.com/rusty-win-tools/Link/releases/latest/download/Link-windows-arm64.zip) |

- **Installer:** Close the app before updating. Run the MSI, then open **Rusty Link** from Start. It installs for your account only. Uninstall in **Settings > Apps** without removing your data or portable copies.
- **Portable:** Extract the **entire ZIP** into a new folder and run `Link.exe`. Keep `rusty-link-engine.exe`, the runtime, resources and subfolders together.

Both formats contain the WinUI 3 app, its local Rust engine, .NET and the Windows App SDK.
`Link.exe` alone is not a portable copy. To check the download in PowerShell, run
`Get-FileHash .\Link-windows-x64.msi -Algorithm SHA256`, replacing the filename with your MSI or ZIP.
Compare the hash with the entry in [SHA256SUMS.txt](https://github.com/rusty-win-tools/Link/releases/latest/download/SHA256SUMS.txt) from the same release.

## App updates

**App updates > Check for updates** compares this copy with the latest stable release on GitHub.
Turn on **Check automatically** for daily checks while the app is open and an in-app notice for each new version.
Checks are optional and off by default. They request only this app's public release address, never upload
your files or install anything. Check preferences and results are saved locally.

## Worksets and offline guide

Open **Worksets** from the sidebar or press **Ctrl+Alt+J**. Search page names,
saved worksets and the built-in guide. Press Enter to open the first matching page.
Choose **Build**, add pages in the order you use them, rearrange the steps and
save a named workset. Reopen it under **Saved** and choose a step to go there.
Press **Ctrl+Alt+J** again to pick up at the next step. A step changes the view;
it never automatically runs a command. Up to 24 worksets are stored locally in
`worksets.txt` alongside appearance settings.

## Build a collection

1. Start in **Personal**, or open **Collections** to create and switch to a separate library of nodes. Links never cross collections.
2. Choose **New node**. Pick a kind, add the reference, enter notes and comma-separated tags, and save. The title can come from the first line, file name or host. Give similar items distinct titles; each has a stable `#ID`.
3. Alternatively, use **Add files**, **Folder** or drop up to 50 files and folders. Link checks the paths, then shows one draft at a time. Review the kind and title, save, skip or cancel the remaining queue. PDFs start as page 1; choose **File** instead to reference an entire document. A bad path rejects a batch before any draft is saved.
4. Select a node and choose **New linked node** to create a second item and its incoming link in one save. For existing items, use **New link**, choose the source and target, and type a relationship or use a suggestion. A source that *Cites* a target appears in the target's **Backlinks**. Multiple link types and opposite directions are allowed; self-links and duplicate directed relationships aren't.
5. In **Library**, click an outgoing or incoming node to visit it. Use **Edit** next to a connection to change its type, endpoints or direction, or to remove the link. Editing a node preserves its connections. Removing a node also removes its attached links; confirmations never delete the referenced files.

## Explore

- **Library** searches titles, notes, tags, kinds, addresses, paths, IDs and incident link types. Search terms are case-insensitive substrings; all terms must match. Filter by resource kind, link type or the results of **Check files**. Click a tag to run a search.
- **Map** shows the focused node's one-step neighborhood: incoming links on the left, outgoing links on the right. Select a neighbor to refocus or the center for details. Use the searchable node picker, relationship filter, **Back** and page controls. The map displays up to five links on each side per page, not an unbounded whole-library layout.
- **Links** searches both endpoint titles, IDs and relationship types. Filter by type or by the current node. Select a row to edit. The endpoint pickers show 100 matches at a time; type to narrow them.
- **Collections** creates, renames, switches and removes independent graphs. Keep at least one. Removing a collection permanently discards its notes and links.

**Shortcuts:** Ctrl+N new node, Ctrl+O choose files, Ctrl+K new link, Ctrl+M map, Ctrl+F filter Library or Links, Alt+Left go back, Ctrl+S save an editor, Esc cancel, Ctrl+B toggle sidebar.

## Reopen and repair

**Every external open has a preview and requires Open once.** Link rechecks the target at that point. It doesn't run user commands, follow links inside notes, install handlers or change default apps. Open only trusted documents and sites; Windows associations and the receiving applications determine what happens next.

| Kind | Behavior |
| --- | --- |
| Note | Read or edit plain text inside Link; copy the note on request. |
| File | Open a supported document using its registered Windows app, or open its containing folder. Other file types are reference-only with a folder action. |
| Folder | Open a local directory. No recursive indexing. |
| PDF page | Send an encoded `file:` URL with `#page=N` as one argument to a standard Microsoft Edge installation, or Chrome if Edge isn't found. The preview shows the executable. **Open whole PDF** uses the default PDF app without a page. |
| Web link | Open a full `http://` or `https://` URL in the default browser. Credentials, other schemes and raw spaces are rejected. |
| Email | Use an HTTPS webmail permalink to revisit a message, or a single address such as `name@example.org` to start a new draft in the default mail app. Plain `mailto:` addresses are supported without headers, query strings or multiple recipients. Link doesn't read mailboxes or send mail. |

Browser discovery for PDF pages checks standard Program Files, Program Files (x86) and Local AppData installs. Link doesn't parse or validate the page count. Browser settings, download policies or external PDF viewers may ignore page anchors. Email permalinks can require sign-in in your browser. No account integration is built in.

Direct file opening is limited to `txt`, `md`, `log`, `pdf`, `docx`, `xlsx`, `pptx`, `odt`, `ods`, `odp`, `png`, `jpg`, `jpeg`, `gif`, `bmp`, `tif`, `tiff`, `webp`, `wav`, `mp3`, `m4a`, `flac`, `mp4`, `mkv`, `webm` and `mov`. An extension isn't a guarantee of safety. Executables, scripts, shortcuts and arbitrary protocols are not direct open targets. Local actions require normal absolute drive paths; they reject network and device paths, traversal, alternate streams and reparse points, including junctions and many cloud placeholders. Use a local copy.

Use **Check files** on the active collection to test path availability and file/folder kind, without reading document contents. **Needs attention** shows missing, inaccessible or unsupported paths at the last check. Manually entered paths may be stored before files exist. Select **Relink** and choose the replacement. By default only that node changes. The optional group action updates other references to the same file, including PDF pages, or remaps paths at and below a moved folder. It matches complete path segments case-insensitively within this collection, not file identity. It verifies the chosen replacement, not each descendant. Run **Check files** again afterward. Titles, notes, IDs, page numbers and links are preserved.

## Data and privacy

The versioned, **unencrypted** `%LOCALAPPDATA%\Rusty\Link.WinUI\library.json` stores all collections, notes, tags, paths and URLs. Appearance and a session lock are kept alongside. There's no server, telemetry, cloud sync, content extraction, clipboard monitoring or automatic URL fetching. Opening an item may send its address to another app or website. Don't store secrets in URLs or notes. Only one session runs at a time.

Save changes explicitly. Back up the JSON file with Link closed, especially before removing data. Writes use a pending file and rename. Invalid or incompatible data blocks editing rather than overwriting it. Restore a backup, or move the damaged file aside and restart. Limits: 16 MiB total JSON, 100 collections, 5,000 nodes and 20,000 links per collection, 64 KiB of note text per node.

## WinUI 3 and local builds

The Windows downloads use WinUI 3 and a local Rust engine. Settings and
Worksets live in `%LOCALAPPDATA%\Rusty\Link.WinUI`, separate from the classic app.

For a framework-dependent build, use the .NET 10 SDK, Windows App Runtime 2, stable Rust
for MSVC, Visual C++ tools and the Windows SDK:

```powershell
dotnet build .\winui\RustyLink.csproj -c Release -r win-x64 -p:Platform=x64
cargo test --locked --release --manifest-path .\winui\engine\Cargo.toml
```

Open `Link.exe` in the build output. Keep `rusty-link-engine.exe` and
the other output files beside it. Press **Ctrl+Alt+J** for Worksets and help.

For a self-contained build, run `.\release.ps1` from the repository root.
It checks the Rust engine, publishes the WinUI project and verifies the ZIP
under `dist`. The root Cargo project also contains the classic interface.
GitHub Actions builds x64 and ARM64, checks the installers against the ZIPs,
and publishes both formats and checksums only for the PR merge at the tip of `main`.

## Build and test

On Windows use stable Rust, MSVC and the Windows SDK including the resource compiler. The UI source is vendored under `ui`. No extra service is required.

```powershell
cargo test --locked
.\release.ps1
```

Use `-Architecture x64` or `-Architecture arm64` with the matching Rust target and MSVC libraries installed. Tests use synthetic graphs and isolated local fixtures; they don't open viewers, browsers or mail clients.

### Build the Windows installer

From the repository root in PowerShell 7.3 or later, with the .NET 10 SDK:

```powershell
.\release.ps1 -Architecture x64
.\installer\build.ps1 -Architecture x64
```

Use `arm64` in both commands for Windows on Arm. The installer script restores WiX 5.0.2
in a temporary folder and checks every installed file against the ZIP before writing
the MSI to `dist`.
