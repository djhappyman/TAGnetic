# External agents

TAGnetic exposes music-management operations to MCP clients through the same
native service used by its desktop. An agent has its own granted scope and
shares the desktop’s actual Staged area. A connector process never opens a
second library or journal.

## Connect a local client

1. Open your music folders, then choose **Connect agent** in Agent Connections
   settings or use the plus in the header’s **Agents** popover.
2. Copy the generated MCP configuration into your client’s MCP settings. The
   configuration contains the installed executable, its arguments and the
   pairing file’s path. It does not contain the credential itself.
3. Start or reload your MCP client and keep TAGnetic open. Ask your agent to
   list the open folders. The pairing row shows Connected after the client
   initializes its MCP connection.

Each client can have its own pairing and display name. The **Agents** popover
shows live sessions and their current work. When the client provides it, the
model appears beside the name. A client can report it in MCP request metadata
under `io.tagnetic/model` or set `TAGNETIC_MCP_MODEL` in its connector environment.
Pausing an agent prevents further edits and leaves reads available. Disconnecting
an agent leaves its earlier edits visible in Staged.

Use **Refresh tools** on a connected agent’s row to reload its tool catalogue.
Restart an already paired open-folder connector once in the MCP client to pick
up this control. **Copy setup** copies the saved configuration and shows its
confirmation under that agent.

When upgrading from a version that paired to a single folder, use **Connect
agent** to create an open-folder pairing and replace the client’s old MCP
configuration with the new one.

Example Codex configuration (substitute the absolute installed paths):

```toml
[mcp_servers.tagnetic]
command = "/absolute/path/to/tagrex"
args = ["--mcp-stdio", "--mcp-profile", "/absolute/app-data/profile", "--mcp-credential", "/private/path/codex.credential"]
```

Example OpenCode V2 project configuration, `opencode.jsonc`:

```json
{
  "$schema": "https://opencode.ai/config.json",
  "mcp": {
    "servers": {
      "tagnetic": {
        "type": "local",
        "command": ["/absolute/path/to/tagrex", "--mcp-stdio", "--mcp-profile", "/absolute/app-data/profile", "--mcp-credential", "/private/path/opencode.credential"],
        "disabled": false,
        "codemode": false,
        "protocol": "auto"
      }
    }
  }
}
```

The command is an argument array, not shell text. Paths containing spaces stay
single arguments. On Windows use the installed `.exe` and JSON-escaped
backslashes; on macOS use the executable inside the application bundle. For an
AppImage, use its stable installed AppImage path, not a temporary mount path.
The profile is the directory selected by the desktop's application-data path,
not a music folder and not the connector's working directory.

Instead of the two path flags, the connector also accepts
`TAGNETIC_MCP_PROFILE` and `TAGNETIC_MCP_CREDENTIAL_FILE`. These variables hold
paths, never credential values. Explicit flags take precedence.

## Open folders and shared staging

Call `workspace.open_folders` with `{"action":"list"}` to discover the user’s
open Local and SSH folders across tabs, including appended folders. Ask for
the selected folder’s actions and argument schemas with
`{"action":"tools","folder":"FOLDER_ID"}`. SSH folders report the capabilities
of their installed helper. A closed folder ID expires.

Pass the folder ID and native tool arguments together. For example, this
projects a saved title into the same Staged view you use in the desktop.

```json
{
  "action": "stage_tags",
  "folder": "FOLDER_ID",
  "request": {
    "paths": ["/music/album/track.flac"],
    "values": {"title": "Corrected title"}
  }
}
```

Read saved values with `read` and staged differences with `staging`.
Agents prepare changes to tags, cover art, filenames and tag blocks. The
person reviews and applies them in TAGnetic. Later edits to the same field
replace earlier staged values. Closing that folder warns about pending edits
and active agent work, then discards changes that originated there if confirmed.
A temporary SSH interruption preserves the workspace and its stage.

An SSH selection can include tracks from a separately approved workspace
inside the open folder. Keep those tracks in one ordered request for
operations such as numbering and release imports. The proposed edits appear
together in the connection's Staged view for review and Apply.

### Upscale an embedded JPEG

1. In the folder, call `embedded_artwork` with
   `{"paths":["/music/album/track.flac"]}` to get the cover’s asset handle.
2. Call `resize_artwork` for that folder with the returned `asset`,
   `"width":1200, "height":1200, "format":"jpeg", "allow_upscale":true`.
   The default fit mode preserves the proportions. Re-encoding images with
   ancillary metadata requires explicit permission via `"discard_metadata":true`.
3. Pass the resulting asset to `stage_artwork` with the target `paths`,
   `"mode":"replace_front", "keep_dimensions":true`. This proposes the new
   embedded JPEG at the size prepared in step 2. The tracks and any loose
   cover files remain untouched until the person applies the embedded edit.

Use `load_artwork` for an image file in the same open folder or `upload_artwork`
for supplied image data. For a cover obtained through the global
`artwork.fetch` tool, use global `artwork.resize` to prepare it. The desktop
can transfer that prepared asset to the SSH folder when staging the embed.

### Current capability boundaries

Use the folder catalogue as the list of supported actions. Scoped previews
cover tag editing and transformations, renames and moves within folder
authority, import, tag encoding and blocks, duplicate and BPM analysis, and
artwork. To import a provider release, pass its `release` handle to
`stage_import` with the target paths or selection. Supply `track_indices`
in file order to change the mapping. This works in Local and SSH folders.
Use typed `import` values when supplying release data directly.

Audio rendering from Split, Join, Convert and restoration, plus playlist and
CSV export and loose-image output, have separate publication workflows in the
desktop. They currently have no publication step in shared MCP staging.

## Typed intents and composition

Each preview receives a top-level `selection` handle or `paths` array. An edit
is `{ "path": "/approved/track.mp3", "field": "title", "value": "Title" }`;
`value: null` removes that field. For one value across a selection, use
`values: { "artist": "Artist" }`. A nested `{path, values}` is not an edit.
Keep the explicit selection when composing an existing `draft`:

```json
{
  "paths": ["/approved/track.mp3"],
  "draft": "draft_handle_from_previous_preview",
  "edits": [
    {"path": "/approved/track.mp3", "field": "title", "value": "Corrected title"}
  ]
}
```

Explicit later desired values replace earlier intent, including when the later
value equals the saved value and therefore needs no disk change. A preview's
`files` count means files with proposed changes; a zero-change preview does not
mean that no files were evaluated. Staging never changes saved metadata.

A featuring-credit replacement can use:

```json
{
  "kind": "replace",
  "from": "Feat.",
  "to": "feat.",
  "regex": false,
  "case_sensitive": false,
  "whole_word": false
}
```

The native whole-word option uses word boundaries; punctuation such as the
period in `Feat.` makes that option inappropriate for this literal cleanup.
Review the staged rule results before applying, and preserve meaningful line breaks when
tidying whitespace.

Artwork previews include old/new roles and counts. The default `native` mode
retains the desktop's existing policy, including unrelated back/Other images.
Choose `replace_front` to preserve non-front roles, `append` to add an image,
or explicitly choose `replace_all` after inspecting the collection when the
whole collection should be replaced. A sole image tagged Other is not silently
treated as a front cover. Use owned artwork handles and inspect the resulting
diff; image bytes are fetched separately rather than embedded in every preview.

## Diagnose a connection

- **Unavailable:** open the intended desktop profile and enable external agents.
  Check that client and desktop use the same profile path.
- **Authentication refused:** pair that client, select the matching credential
  file, and check whether it expired or was revoked.
- **Not private:** the credential or connection files are readable by another
  local identity, are symlinks, or have an unexpected owner. Re-export the
  credential to a private location. Unix files require owner-only permissions;
  Windows uses a protected owner/LocalSystem DACL.
- **Busy:** bounded native work slots are occupied. Poll the operation you
  already started before submitting more work.
- **Response too large:** ask for a smaller projected page or binary chunk.

The connector writes only MCP JSON-RPC messages to stdout. Diagnostics go to
stderr and do not contain credentials or request bodies. It never exposes the
development webview/JavaScript bridge as a production tool.

See [transport design](transport.md) for framing, ownership and compatibility.
The [checkpoint validation](validation.md) records exercised workflows and the
remaining platform-testing boundaries.

Client configuration references: [Codex MCP](https://developers.openai.com/codex/mcp),
[OpenCode MCP](https://opencode.ai/docs/mcp-servers/).

## Native field recipes

`draft.transform` accepts the backend `format`, `remove_fields` and `keep_fields`
rule kinds in addition to ordinary text transformations. These read the current
shared working values and stage their results for review.

See [Native field recipes](../guide/field-recipes.md) for the JSON contract,
artwork policy, custom-field names and limits. These operations edit text tags;
use the existing rename tools for paths and filenames.
