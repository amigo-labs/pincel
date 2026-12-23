---
status: todo
created: 2026-12-23
size: L
mode: both
design: [pincel.md §3.2, pincel.md §7.1, pincel.md §9.2, pincel.md §15 (2026-12-23 private layers)]
depends_on: [ai-chat-panel, mcp-live-desktop]
---

# Private layers

## Context

With "Agent may see the image" on, the chat agent sees the composite of the visible layers, can read any single layer pixel by pixel (hidden ones too) and can show hidden layers. A user who cuts a child's face onto its own layer and hides it therefore protects nothing. The owner wants layers the agent can never see.

A **private** layer is one the user marked private, or one inside a private group (at any depth). An **agent** is anything that calls Pincel's tools: the Assistant chat with any model, local ones included, an external MCP client on the desktop app, and the headless `pincel-mcp` server.

## Scope

### In scope

- A "Private" switch per layer or group in both editors' Layers panel, saved with the document
- Keeping a private layer's pixels, name and generation info out of everything an agent's tool call returns or writes as an export
- Refusing agent calls that would change a private layer or bake it into another one

### Out of scope

- Setting or clearing the mark by an agent — because the mark protects the user from the agent
- Taking back what a provider received before the layer was marked — because Pincel cannot reach it
- Pixels of the same subject on other layers, and pixels the user copies out of a private layer — because Pincel cannot recognize content; the user marks those layers too
- Files on disk (the project file itself, exports the user makes) — because an agent with its own file access reads them without Pincel
- The user's own editing, exports and Generate panel — because the mark concerns agents only

## Acceptance criteria

- [ ] AC-01 (event): When the user switches "Private" on or off for the active layer or group in the Layers panel of either mode, then the mark changes as one undo step and every private layer's row shows a private icon.
- [ ] AC-02 (state): While a layer is inside a private group, it is private; its own switch shows on and is disabled.
- [ ] AC-03 (event): When a document with private layers is saved as `.ora` or `.aseprite` and opened again, or is recovered from an autosave, then the same layers are private; a layer's user-data note in the `.aseprite` file is unchanged after reopening.
- [ ] AC-04 (event): When the user duplicates a private layer, or merges or flattens layers of which one is private, then the resulting layer is private; one Undo restores the marks from before.
- [ ] AC-05 (state): While a document has private layers, every agent tool that returns or exports the composed image (`doc.preview`, `doc.read_pixels`, `export.*`) leaves them out, whatever their visibility, and its result says how many layers were left out as `private_layers_omitted`.
- [ ] AC-06 (error): If an agent call names a private layer as `layer` or `parent`, or names no layer and the active layer it would act on is private, then the call fails with an error saying the layer is private, and the document is unchanged.
- [ ] AC-07 (always): Tools that sample the composed image (`select.wand`, `draw.fill`, `draw.clone` with `sample: "all_layers"`) sample it without the private layers.
- [ ] AC-08 (always): The layer lists agents receive, including the Assistant's editor context, report a private layer with `private: true` and the name "Private layer", never its own name.
- [ ] AC-09 (error): If an agent call would merge, flatten, remove, duplicate, flip, rotate or move the content of a set of layers that includes a private one, then it fails as in AC-06.
- [ ] AC-10 (error): If an agent calls `doc.undo`, `doc.redo`, `image.auto_crop`, or `doc.save` to a flat image format while the document has a private layer, then the call fails with an error naming the private layer as the reason, because an earlier state may show the pixels, the crop would depend on them, and the flat file would contain them.
- [ ] AC-11 (event): When an agent changes the whole canvas (`canvas.resize`, `image.scale`, `image.flip`, `image.rotate`, `image.crop_to_selection`) or another layer, then private layers keep their mark, name and visibility and take part in canvas changes like every layer; undoing the step restores the document exactly.
- [ ] AC-12 (error): If an agent calls `gen.image` while the active layer is private, then the call fails as in AC-06 and nothing is sent to the image generation server.
- [ ] AC-13 (error): If an agent reads or paints a tile of a tileset that a private tilemap layer uses, then the call fails as in AC-06.
- [ ] AC-14 (always): Every agent tool has an explicit rule for private layers; a tool without one is refused on a document with a private layer.

## Technical notes

- `pincel-agent` enforces the rules in one place, `call()`, which the chat, live MCP and the headless server all pass (`private.rs`).
- `.ora`: attribute `pincel:private="true"` on `<layer>` / `<stack>`. `.aseprite`: a last line `Pincel: private` in the layer's user-data text, added on writing and removed on reading, so Aseprite keeps it when it saves the file.
- `layer.add` / `layer.move` may name a private layer as `target` with `place` above or below when the new place is not itself inside a private group: ordering reveals nothing.

## Edge cases

| Scenario | Expected behavior |
| -------- | ----------------- |
| Private layer hidden by the user | Same protection; the agent cannot show it |
| The only layer is private | Preview shows a transparent canvas; edits without another layer fail; `layer.add` works |
| `layer.add` while the active layer is inside a private group (Image mode adds beside it) | Refused; with an explicit `target` outside the group it works |
| Private layer unmarked by the user during a chat | The agent sees it from the next call on |
| `.aseprite` layer note so long that the marker no longer fits the format's 65535 bytes | Saving fails with the format's length error rather than dropping the mark |
| `.ora` / `.aseprite` from an older Pincel version | No private layers |
| `.ora` edited in another program that drops unknown attributes | The mark is lost; the user marks the layer again |

## Assumptions

| Assumption | Reason | Risk |
| ---------- | ------ | ---- |
| The mark also applies to local models | The owner asked for layers the agent may *never* see | A local-model user must unmark to let it help |
| The switch appears in the desktop app, and in the browser only for a layer that is already private | Only the desktop app has agents | none |
| The mark is an undo step like visibility and lock | Every layer property is one | Undoing far enough removes the mark; the row icon shows it |

## Open questions

## Evidence

| AC    | Test | Status | Commit |
| ----- | ---- | ------ | ------ |
| AC-01 |      | open   |        |
| AC-02 |      | open   |        |
| AC-03 |      | open   |        |
| AC-04 |      | open   |        |
| AC-05 |      | open   |        |
| AC-06 |      | open   |        |
| AC-07 |      | open   |        |
| AC-08 |      | open   |        |
| AC-09 |      | open   |        |
| AC-10 |      | open   |        |
| AC-11 |      | open   |        |
| AC-12 |      | open   |        |
| AC-13 |      | open   |        |
| AC-14 |      | open   |        |

## Decisions

- 2026-12-23: An explicit mark instead of protecting hidden layers, because users also hide layers they want the agent to work with, and a private layer should stay visible to the user (owner: "private or masked layers the agent may never see").
- 2026-12-23: Clarification pass done by the author without a separate reader: the owner asked for spec and implementation in one go.
