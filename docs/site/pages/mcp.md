`pincel-mcp` is a headless [Model Context Protocol](https://modelcontextprotocol.io) server. Claude Code, Claude Desktop or any other MCP client can create, draw, preview and export documents through it: Pixel documents (`.aseprite`, PNG, sprite sheets) and Image documents (PNG, JPEG, JPEG XL, WebP, BMP, GIF, TIFF, TGA, DDS, ICO, OpenRaster `.ora`; Photoshop `.psd` to open).

Documents live in memory. Files are read and written only inside the workspace folder you name.

## Install

Download `pincel-mcp-windows-x64.exe`, `pincel-mcp-macos-universal` or `pincel-mcp-linux-x64` from the [latest release](https://github.com/amigo-labs/pincel/releases/latest). Rename it to `pincel-mcp` (`pincel-mcp.exe` on Windows), make it executable (`chmod +x pincel-mcp`) and put it on your `PATH`.

Or build it from a checkout of the repository:

```bash
cargo install --path crates/pincel-mcp
```

## Register it

With Claude Code, using the current project as the workspace:

```bash
claude mcp add pincel -- pincel-mcp --workspace .
```

| Option | Meaning |
|--------|---------|
| `--workspace <dir>` | The folder files may be read from and written to. Default: the current folder. |
| `--read-only` | No saving and no exports (`doc.save`, `export.*`). |

## What the agent gets

- **Tools** named `area.verb`, for example `doc.new`, `draw.pixels`, `doc.preview`, `export.png`. `tools/list` describes each one.
- **Resources:** `pincel://guide` (how to use the tools, written for the model), `pincel://effects` (effect and adjustment parameters) and the built-in palettes at `pincel://palettes/{id}`.

## Live in the desktop app

The desktop app has the same tools built in. View ▸ **AI Agents…** turns on a local MCP endpoint (HTTP on 127.0.0.1, with a token) and shows the command for your client, for example `claude mcp add --transport http pincel http://127.0.0.1:<port>/mcp --header "Authorization: Bearer <token>"`. The agent then edits the open documents live on screen, each change one undo step; opening, saving and exporting files always go through Pincel's own dialogs, and the status bar shows when an agent is connected.
