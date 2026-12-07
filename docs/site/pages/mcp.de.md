`pincel-mcp` ist ein Server für das [Model Context Protocol](https://modelcontextprotocol.io) ohne Oberfläche. Claude Code, Claude Desktop oder jeder andere MCP-Client kann darüber Dokumente anlegen, zeichnen, als Vorschau ansehen und exportieren: Pixel-Dokumente (`.aseprite`, PNG, Sprite-Sheets) und Bild-Dokumente (PNG, JPEG, JPEG XL, WebP, BMP, GIF, TIFF, TGA, DDS, ICO, OpenRaster `.ora`; Photoshop-`.psd` zum Öffnen).

Dokumente leben im Arbeitsspeicher. Dateien werden nur in dem Arbeitsordner gelesen und geschrieben, den du angibst.

## Installieren

Lade `pincel-mcp-windows-x64.exe`, `pincel-mcp-macos-universal` oder `pincel-mcp-linux-x64` aus dem [neuesten Release](https://github.com/amigo-labs/pincel/releases/latest). Benenne die Datei in `pincel-mcp` um (`pincel-mcp.exe` unter Windows), mache sie ausführbar (`chmod +x pincel-mcp`) und lege sie in deinen `PATH`.

Oder baue es aus einem Checkout des Repositorys:

```bash
cargo install --path crates/pincel-mcp
```

## Anmelden

Bei Claude Code, mit dem aktuellen Projekt als Arbeitsordner:

```bash
claude mcp add pincel -- pincel-mcp --workspace .
```

| Option | Bedeutung |
|--------|-----------|
| `--workspace <dir>` | Der Ordner, in dem Dateien gelesen und geschrieben werden dürfen. Standard: der aktuelle Ordner. |
| `--read-only` | Kein Speichern und kein Export (`doc.save`, `export.*`). |

## Was der Agent bekommt

- **Werkzeuge** nach dem Muster `bereich.verb`, zum Beispiel `doc.new`, `draw.pixels`, `doc.preview`, `export.png`. `tools/list` beschreibt jedes einzelne.
- **Ressourcen:** `pincel://guide` (Anleitung zu den Werkzeugen, für das Modell geschrieben), `pincel://effects` (Parameter der Effekte und Korrekturen) und die eingebauten Paletten unter `pincel://palettes/{id}`.

## Live in der Desktop-App

Die Desktop-App hat dieselben Werkzeuge eingebaut. Ansicht ▸ **KI-Agenten…** schaltet einen lokalen MCP-Endpunkt ein (HTTP auf 127.0.0.1, mit Token) und zeigt den Befehl für deinen Client, zum Beispiel `claude mcp add --transport http pincel http://127.0.0.1:<port>/mcp --header "Authorization: Bearer <token>"`. Der Agent bearbeitet dann die offenen Dokumente live auf dem Bildschirm, jede Änderung ein Rückgängig-Schritt; Öffnen, Speichern und Exportieren von Dateien laufen immer über Pincels eigene Dialoge, und die Statusleiste zeigt, wenn ein Agent verbunden ist.
