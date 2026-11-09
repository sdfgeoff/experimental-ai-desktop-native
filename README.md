# Field native

An experimental AI-controlled desktop canvas in a native Rust window. QuickJS runs the agent's JavaScript; `wgpu` executes its WGSL shaders. The native host draws the prompt bar with egui. There is no browser, DOM, JavaScript web server, or Canvas2D.

This is an independent repository beside `experimental-ai-dekstop`. The browser project is unchanged.

## Run

```sh
./run
```

The first build downloads Rust dependencies. The pinned toolchain is Rust 1.94.1. Linux needs X11 or Wayland and a working Vulkan graphics driver. This machine has the required libraries and an NVIDIA Vulkan adapter.

The canvas starts with spinning dots. Codex starts lazily when you submit a message or the renderer explicitly emits an action. It uses the installed `codex app-server` and your existing Codex login. Set `CODEX_BIN` to select another executable. Node is not part of Field; an installed Codex launcher may independently use Node.

The built executable is `target/debug/field-native`. The font, JavaScript API, and default renderer are embedded in it. Its only optional argument is a config-file path:

```sh
./run /path/to/config.json
```

With no argument, Field reads `~/.config/field/config.json`. If the selected config file does not exist, it creates the parent directories and writes a default configuration. The default workspace is `~/.local/share/field`; it is also created when needed. Both the application and Codex enter this workspace, and script/asset paths and `.local` session files use it.

A configuration can contain:

```json
{
  "workspace": "~/.local/share/field"
}
```

The generated file stores the resolved absolute default path. You can change it to any workspace, including this repository to continue using its existing renderers and saved session. Existing files are not moved. `~` expands to your home directory. Relative workspace paths are resolved against the config file's directory; a relative config argument is resolved from the directory where you launched Field.

Field respects `XDG_CONFIG_HOME` and `XDG_DATA_HOME`: their absolute values replace `~/.config` and `~/.local/share`. Unset, empty, or relative values use the standard [XDG defaults](https://specifications.freedesktop.org/basedir/latest/). A config without a `workspace` setting uses the data-directory default. Malformed configs and invalid workspace settings report an error without overwriting the file. No other application command-line switches are supported.

## Use

1. Enter submits; Shift+Enter inserts a newline. During a turn, Submit becomes Steer and sends your followup to the active turn. Stop interrupts it, including when submitted during turn startup.
2. `/new` creates a fresh Codex conversation and keeps the canvas. `/reset` also restores the spinning dots.
3. `/sdf` installs the SDF text/button demo. Clicking its button updates local state and explicitly notifies Codex. Clicking elsewhere stays local.
4. `/inspect` opens the source editor and runtime logs. Save and reload writes the displayed file, then tries a replacement renderer. The filename field also allows saving to a new path. `/resume` restarts frames after a runtime error.
5. `/load examples/sdf.js` loads JavaScript from disk. `/capture` writes the canvas to `.local/canvas.png`; it does not send it to Codex. `/help` lists commands.

The last successful renderer is saved as a source snapshot and original filename in `.local/renderer.json`, then restored on launch. Edits on disk are only executed by an explicit reload. Existing `.local/renderer.js` snapshots from older versions are loaded when no new session file exists. Built-in dots/SDF scripts are materialized under `.local/builtin/` when selected. `api.save()` saves JSON in `.local/state.json`. Conversation history is managed by Codex; reopening Field starts a fresh agent conversation. Remove `.local/renderer.json`, any legacy `.local/renderer.js`, and `.local/state.json` to discard the saved canvas and state; authored script files remain on disk.

## Desktop views

`/load renderers/desktop.js` opens the light desktop shell with a local clock, rounded view panels, and Back/Forward navigation. Photos, Quadruped CAD, Jetting, and Files are registered in `renderers/views.json`. Prepare their local data with `python scripts/index_photos.py` and `python scripts/prepare_robot.py`. View resources and selections stay alive while navigating; history and its cursor are saved with `api.save`. Alt+Left and Alt+Right navigate history. New views register in the same catalog and open through `api.desktop.open(id)`.

The Files view starts at Field's project tree. Select a file, click the text to place the caret, and type. Ctrl+S saves, Ctrl+F finds, Ctrl+Z undoes, and Ctrl+Y redoes. Shift+arrows or dragging select text. The path field opens a folder on Enter; Ctrl+A clears that field for replacement. Open buffers and recovery drafts persist under `.local/editor-session.json`; originals change only through Save. A disk-change check prevents silently overwriting external edits. Clipboard integration is not exposed by the current native input API. The desktop shell submits GPU frames only when its content, navigation, size, or minute clock changes; Field's native repaint loop is separate.

Run `cargo run --locked --example render -- tests/desktop-smoke.js .local/desktop-test.png` to verify navigation, forward-history branching, state preservation, input coordinates, and the clock without changing saved history.

## File-based workflow

1. Edit a normal project file, for example `renderers/desktop.js`, using the agent's shell/editor tools.
2. Call `install_renderer({"path":"renderers/desktop.js"})`. The host reads that exact file once, tests setup and the first frame, then saves and activates those bytes. Installation accepts a path, rather than inline code.
3. Call `read_console` to check errors. Filenames and source line numbers appear in stack traces, including later frame/input callbacks. `get_runtime` reports `sourcePath` and the installed `source` snapshot, which can differ from a file currently being edited.
4. To run an update in the current renderer without resetting its GPU resources, call `evaluate_js({"path":"scripts/update-data.js"})`. Use `return` to return a tool result. For small inspections, `evaluate_js({"code":"return api.state"})` remains available. Supply exactly one of `path` or `code`.

Paths can be absolute or relative to the workspace, including spaces. Asset paths in `api.files` also remain relative to the workspace. Files are not watched: a partially edited or broken file does not replace the running renderer, and restart restores the last successful snapshot. File-based evaluation changes the current runtime directly; its side effects are not rolled back if the script fails.

[`examples/inspect-state.js`](examples/inspect-state.js) is a small file-based evaluation example. JavaScript module imports are not implemented; each script has its own async function scope and can share data or helpers through `api`.

## JavaScript contract

Read [`js/api.js`](js/api.js): comments live inside the functions, so `api.help('gpu.submit')`, `api.help('files')`, and `api.gpu.submit.toString()` expose the same documentation from within the runtime. Standing agent instructions point to that source rather than embedding the whole API.

A renderer is a JavaScript script, executed inside an async function with global `api`. Register closures with `api.onFrame` and `api.onEvent`; use `api.state` for data that later tool evaluations should inspect. Top-level declarations are private to that installation. There is no module loader, timer API, `requestAnimationFrame`, browser `fetch`, or DOM. Native file/network operations are synchronous on the JS worker. Promise jobs that can resolve immediately are supported; unresolved promises fail rather than hanging forever.

```js
api.onEvent(event => {
  if (event.type === 'pointerdown' && insideMyButton(event)) {
    api.emit('button', { id: 'open-file' });
  }
});
```

The virtual console records `console.log/info/debug/warn/error`, script exceptions (including available stack traces), GPU validation errors, and setup/evaluation/frame/input failures. The model has a `read_console` tool, and scripts can call `api.readConsole({after_id:0,limit:100})`. Entries have monotonic IDs, timestamps, levels, and messages. Reads do not drain history; pass the returned `next_id` as `after_id` to continue. It retains the most recent 256 entries across renderer replacements, with messages capped at 8192 characters and explicit truncation flags. History is in memory for this application run. The inspector shows logs and runtime failures too.

The agent is instructed to check the console after renderer changes and fix new errors before finishing. Script/GPU errors and `console.error()` prompt an idle agent to check the console. While the agent is starting or working, errors stay in the console without steering it or queuing another turn. There is no message deduplication. A failing frame/input callback is still paused by the existing recovery mechanism.

Raw pointer, wheel, keyboard, text, and resize events go to the local handler. Input wakes Codex through `api.emit()`; host error notices can also wake an idle agent. Explicit notifications arriving during a turn are batched for the next turn; prompt-bar followups steer immediately. Coordinates and frame dimensions are physical canvas pixels; time and delta are seconds. Keyboard `key` and `code` use egui names, not DOM key names. There is one frame handler and one event handler per installation.

[`examples/dots.js`](examples/dots.js) shows shader rendering and uniform uploads. [`examples/sdf.js`](examples/sdf.js) shows GPU text, local hit testing, state, and explicit action emission.

## GPU and disk access

`api.gpu` is a deliberately small WebGPU-style wrapper, **not the browser WebGPU API**. Resources are numeric handles. Handle `0` denotes the current canvas texture view and survives resizing. Commands are batched JavaScript descriptors submitted to a native encoder.

1. Supports WGSL render and compute pipelines; vertex/index/uniform/storage buffers; bind groups derived from automatic pipeline layouts; samplers and 2D textures; indexed/instanced drawing; depth testing; scissor rectangles; compute dispatch; buffer copies and readback.
2. Render passes have one color attachment. Textures have one mip, one layer, and one sample. The source documents supported texture/vertex formats and descriptor fields. Explicit pipeline layouts, storage-texture bind groups, dynamic offsets, mipmaps, multiple render targets, WebGL/GLSL, and the complete WebGPU compatibility surface are not implemented.
3. Uploads accept `ArrayBuffer` or typed arrays directly. `api.files.read(path)` reads binary files; `api.files.image(path)` decodes PNG/JPEG/WebP into RGBA pixels. Codex can use shell/Python to prepare data on disk, then upload it without an HTTP asset server. `api.files` also reads text/JSON, lists directories, and writes files. `api.fetch(url)` performs a native HTTP GET with a 20-second timeout and 128 MiB response limit.
4. `api.font` includes a bundled 1024×1024 R8 SDF atlas, glyph metrics, and pixels; the atlas is also readable as `api.files.read('@font/atlas')`. The font is Liberation Sans, under the [included SIL Open Font License](assets/FONT-LICENSE). Canvas text is rendered by the agent's shaders; egui separately renders the fixed host controls.

Codex threads use `danger-full-access` and `approvalPolicy: never`, as requested. Native file reads/writes use ordinary process permissions, with no workspace jail. This is an application under your existing window manager, not a compositor or a getty session.

## Implementing tools

Model tools live in [`src/tools/`](src/tools/), with one file per tool. Each file defines its parameter type, a context object holding the capabilities it needs, a typed result, and `impl Tool<Parameters> for Context`:

```rust
trait Tool<I: DeserializeOwned + JsonSchema> {
    const NAME: &'static str;
    const DESCRIPTION: &'static str;
    type Output: Serialize;
    fn execute(&mut self, params: I) -> Result<Self::Output>;
}
```

1. Derive `Deserialize` and `schemars::JsonSchema` on parameters. Use field documentation for schema descriptions and `#[serde(deny_unknown_fields)]` for object inputs. Semantic value types, such as the console page size, enforce bounds during deserialization and expose the same bounds in their schema.
2. The context object owns its configured handles; there is no global context argument. Worker-local mutable state uses shared `Rc<RefCell<_>>` handles where needed. Generic input parameters allow a context type to implement several tools with different inputs, names, and outputs.
3. Add the context/input pair to the `tool_set!` list in [`src/tools/mod.rs`](src/tools/mod.rs), then construct that context in the runtime worker. This list produces model definitions, allowed names, and executable registrations. Schemars generates input schemas using the deserialization contract.
4. A small erased adapter handles JSON deserialization/serialization at the registry boundary. Tool implementations receive typed inputs, and each associated output must implement `Serialize`. Only genuinely dynamic JavaScript values and raw events remain JSON values.

The model interface keeps the same five tool names. `evaluate_js` uses a typed untagged enum so both the generated schema and deserializer require exactly one of `path` or `code`. Host-only input, capture, resume, and shutdown use a separate Rust command enum and are never advertised as model tools.

Contract tests validate representative inputs against both the generated JSON Schema and the actual deserializer. Registry tests also exercise multiple tool implementations sharing one context and confirm that the same configured context can serve repeated calls.

## Runtime layout and recovery

```text
native window + egui prompt ──channels── Codex actor ──stdio JSONL── codex app-server
          │                                  │
          └────────channels───────── QuickJS worker
                                            │
                                      native GPU registry
                                            │
                                     wgpu offscreen texture
                                            │
                              egui samples the texture directly
```

The UI and agent connection remain responsive while JavaScript runs. A candidate renderer gets a fresh JS context, GPU registry, and canvas. Setup and its first frame must succeed before it replaces the active renderer. Filesystem/network side effects are ordinary native operations and are not rolled back if candidate setup fails.

QuickJS has a 256 MiB JS heap limit, 1 MiB stack limit, five-second setup/evaluation budget, and 200 ms frame budget. A failing frame pauses rendering; a failing input handler pauses local callbacks. Both leave the prompt available; `/resume` enables both again. These are recovery mechanisms for script errors, not a security sandbox. Native I/O may take longer than the JS deadline; a hung graphics driver or hostile GPU workload is outside the JS interrupt mechanism.

## Checks

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
cargo run --locked --example render -- examples/sdf.js .local/sdf.png 2
cargo test --locked codex_smoke -- --ignored --test-threads=1
```

Tests require a GPU adapter. They check explicit file reload, filename/line reporting, saved-source recovery, file evaluation, compute readback, binary files and uploads, font rendering, explicit action emission, JavaScript interruption, failed-install recovery, Enter/Shift+Enter behavior, startup steering, deferred interface actions, stale responses, and startup cancellation. GPU tests serialize adapter creation/teardown to avoid driver lifecycle races in parallel tests.

The `render` Cargo example is a developer utility that executes the same QuickJS/GPU path without opening a window; its arguments are script path, output PNG, and optional frame count. These are not Field application flags. The ignored `codex_smoke` test uses the actual local Codex service in an isolated workspace: it installs the dots example by path, runs the inspection example by path, evaluates the native API, checks virtual console access, and verifies a followup submitted during startup. It uses the normal account/model. Run it explicitly with one test thread; no screenshot is supplied to the agent.

Editor checks: `node tests/editor-model.cjs` and `cargo run --locked --example render -- tests/editor-smoke.js .local/editor-test.png`. The integration check uses a dedicated scratch file and isolates draft recovery from the user's session.
