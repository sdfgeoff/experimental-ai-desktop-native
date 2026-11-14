# Field native

An experimental AI-controlled desktop canvas in a native Rust window. QuickJS runs the agent's JavaScript; `wgpu` executes its WGSL shaders. A small winit/wgpu host draws the prompt, replies, and source inspector with banded event-flux text. Field has no egui/eframe dependency. There is no browser, DOM, JavaScript web server, or Canvas2D.

This is an independent repository beside `experimental-ai-dekstop`. The browser project is unchanged.

## Run

```sh
./tools/prepare-speech-model
./run
```

The first build downloads Rust dependencies. The pinned toolchain is Rust 1.94.1. Linux needs X11 or Wayland and a working Vulkan graphics driver. This machine has the required libraries and an NVIDIA Vulkan adapter.

The canvas starts with spinning dots. Codex starts lazily when you submit a message or the renderer explicitly emits an action. It uses the installed `codex app-server` and your existing Codex login. Set `CODEX_BIN` to select another executable. Node is not part of Field; an installed Codex launcher may independently use Node.

The development launcher builds `target/release/field-native`. The font, JavaScript API, default renderer, and speech model are embedded in it. Its only optional argument is a config-file path:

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

The generated file stores the resolved absolute default path. You can change it to any directory for your desktop files and state. `~` expands to your home directory. Relative workspace paths are resolved against the config file's directory; a relative config argument is resolved from the directory where you launched Field.

Field respects `XDG_CONFIG_HOME` and `XDG_DATA_HOME`: their absolute values replace `~/.config` and `~/.local/share`. Unset, empty, or relative values use the standard [XDG defaults](https://specifications.freedesktop.org/basedir/latest/). A config without a `workspace` setting uses the data-directory default. Malformed configs and invalid workspace settings report an error without overwriting the file. No other application command-line switches are supported.

## Use

1. The **Fast tickbox** beside the prompt toggles Codex fast mode for new turns, including canvas actions. It starts off each time Field opens and remains selected across `/new`, `/reset`, and reconnects. Changes during a running turn apply to the next turn; steering keeps the active turn’s speed. This sends `serviceTier: "fast"` (or `"default"` when off) to the installed Codex app-server.
2. Enter submits; Shift+Enter inserts a newline. Hold **Ctrl+Space** in the prompt for push-to-talk, or click **Record** / **End** to toggle recording. Partial speech appears above the prompt; finished phrases insert at the current selection without submitting. Recording stops on focus loss or Escape, and is limited to two minutes per session. Wait for finishing before submitting. During a turn, Submit becomes Steer and sends your followup to the active turn. Stop interrupts it, including when submitted during turn startup.
3. `/new` creates a fresh Codex conversation and keeps the canvas. `/reset` also restores the spinning dots.
4. `/text` installs the default event-flux text/button demo. `/sdf` retains the legacy comparison demo. Clicking its button updates local state and explicitly notifies Codex. Clicking elsewhere stays local.
5. `/inspect` opens the source editor and runtime logs. Save and reload writes the displayed file, then tries a replacement renderer. The filename field also allows saving to a new path. `/resume` restarts frames after a runtime error.
6. `/load .local/field/examples/text.js` loads JavaScript from disk. `/capture` writes the canvas to `.local/canvas.png`; it does not send it to Codex. `/help` lists commands.

The last successful renderer is saved as a source snapshot and original filename in `.local/renderer.json`, then restored on launch. Edits on disk are only executed by an explicit reload. Existing `.local/renderer.js` snapshots from older versions are loaded when no new session file exists. Built-in dots/text/SDF scripts are materialized under `.local/builtin/` when selected. `api.save()` saves JSON in `.local/state.json`. Conversation history is managed by Codex; reopening Field starts a fresh agent conversation. Remove `.local/renderer.json`, any legacy `.local/renderer.js`, and `.local/state.json` to discard the saved canvas and state; authored script files remain on disk.

## Workspace content

Desktop views, personal scripts, cached assets, and saved sessions belong in the configured workspace, outside this source repository. Prior experimental views and run artifacts have been removed. A fresh workspace starts with the built-in dots renderer.

The executable embeds the GPU API implementation/documentation, bundled examples, and font. Startup refreshes its own support files under `.local/field/` in the workspace. The agent reads those files or uses `api.help()`; it does not need this repository. Keep authored views elsewhere in the workspace, since host-owned support files may be refreshed when the application updates.

To install a binary that runs independently of the checkout:

```sh
./tools/prepare-speech-model
cargo build --release --locked --bin field-native
install -Dm755 target/release/field-native ~/.local/bin/field-native
```

Run `~/.local/bin/field-native` with its optional config path. The `./run` script remains a development build launcher.

## File-based workflow

1. Edit a normal project file, for example `renderers/desktop.js`, using the agent's shell/editor tools.
2. Call `install_renderer({"path":"renderers/desktop.js"})`. The host reads that exact file once, tests setup and the first frame, then saves and activates those bytes. Installation accepts a path, rather than inline code.
3. Call `read_console` to check errors. Filenames and source line numbers appear in stack traces, including later frame/input callbacks. `get_runtime` reports `sourcePath` and the installed `source` snapshot, which can differ from a file currently being edited.
4. To run an update in the current renderer without resetting its GPU resources, call `evaluate_js({"path":"scripts/update-data.js"})`. Use `return` to return a tool result. For small inspections, `evaluate_js({"code":"return api.state"})` remains available. Supply exactly one of `path` or `code`.

Paths can be absolute or relative to the workspace, including spaces. Asset paths in `api.files` also remain relative to the workspace. Files are not watched: a partially edited or broken file does not replace the running renderer, and restart restores the last successful snapshot. File-based evaluation changes the current runtime directly; its side effects are not rolled back if the script fails.

[`examples/inspect-state.js`](examples/inspect-state.js) is a small file-based evaluation example. JavaScript module imports are not implemented; each script has its own async function scope and can share data or helpers through `api`.

## JavaScript contract

Read [`js/api.js`](js/api.js): comments live inside the functions, so `api.help('gpu.submit')`, `api.help('files')`, and `api.gpu.submit.toString()` expose the same documentation from within the runtime. The built executable materializes this source as `.local/field/api.js` in the workspace; agent instructions point there rather than to the checkout.

A renderer is a JavaScript script, executed inside an async function with global `api`. Register closures with `api.onFrame` and `api.onEvent`; use `api.state` for data that later tool evaluations should inspect. Top-level declarations are private to that installation. There is no module loader, timer API, `requestAnimationFrame`, browser `fetch`, or DOM. Native file/network operations are synchronous on the JS worker. Promise jobs that can resolve immediately are supported; unresolved promises fail rather than hanging forever.

```js
api.onEvent(event => {
  if (event.type === 'pointerdown' && insideMyButton(event)) {
    api.emit('button', { id: 'open-file' });
  }
});
```

The virtual console records `console.log/info/debug/warn/error`, script exceptions (including available stack traces), GPU validation errors, and setup/evaluation/frame/input failures. The model has a `read_console` tool, and scripts can call `api.readConsole({after_id:0,limit:100})`. Entries have monotonic IDs, timestamps, levels, and messages. Reads do not drain history; pass the returned `next_id` as `after_id` to continue. It retains the most recent 256 entries across renderer replacements, with messages capped at 8192 characters and explicit truncation flags. History is in memory for this application run. The inspector shows logs and runtime failures too.

GPU uploads and command submissions do not wait for validation results. Immediately available validation errors still throw; pending checks are polled without waiting between script callbacks, including while rendering is paused. Deferred failures reach the virtual console with the originating GPU operation and renderer filename, and pause invalid rendering through the normal recovery path. Successful pending checks leave animation and input running. GPU readback (`readBuffer` and canvas capture) still waits explicitly for the requested pixels or bytes.

The agent is instructed to check the console after renderer changes and fix new errors before finishing. Script/GPU errors and `console.error()` prompt an idle agent to check the console. While the agent is starting or working, errors stay in the console without steering it or queuing another turn. There is no message deduplication. A failing frame/input callback is still paused by the existing recovery mechanism.

Raw pointer, wheel, keyboard, text, and resize events go to the local handler. Input wakes Codex through `api.emit()`; host error notices can also wake an idle agent. Explicit notifications arriving during a turn are batched for the next turn; prompt-bar followups steer immediately. Coordinates and frame dimensions are physical canvas pixels; time and delta are seconds. Keyboard `key` uses the logical character or winit named key; `code` reports the physical winit key. There is one frame handler and one event handler per installation.

Desktop animation is paced by the window's display surface using FIFO VSync. After acquiring a surface image, the host requests one renderer frame and waits for its GPU submission before compositing and presenting it. There is no fixed desktop frame-rate timer; occluded or zero-size windows stop requesting frames, while the renderer worker continues accepting input and tools. Headless runtime clients retain a timer because they have no presentation surface. Each future display surface can supply its own frame requests; multi-surface rendering is not implemented yet.

[`examples/dots.js`](examples/dots.js) shows shader rendering and uniform uploads. [`examples/text.js`](examples/text.js) shows the default GPU text renderer, local hit testing, state, and explicit action emission. [`examples/sdf.js`](examples/sdf.js) is the legacy SDF comparison.

## GPU and disk access

`api.gpu` is a deliberately small WebGPU-style wrapper, **not the browser WebGPU API**. Resources are numeric handles. Handle `0` denotes the current canvas texture view and survives resizing. Commands are batched JavaScript descriptors submitted to a native encoder.

1. Supports WGSL render and compute pipelines; vertex/index/uniform/storage buffers; bind groups derived from automatic pipeline layouts; samplers and 2D textures; indexed/instanced drawing; depth testing; scissor rectangles; compute dispatch; buffer copies and readback.
2. Render passes have one color attachment. Textures have one mip, one layer, and one sample. The source documents supported texture/vertex formats and descriptor fields. Explicit pipeline layouts, storage-texture bind groups, dynamic offsets, mipmaps, multiple render targets, WebGL/GLSL, and the complete WebGPU compatibility surface are not implemented.
3. Uploads accept `ArrayBuffer` or typed arrays directly. `api.files.read(path)` reads binary files; `api.files.image(path)` decodes PNG/JPEG/WebP into RGBA pixels. Codex can use shell/Python to prepare data on disk, then upload it without an HTTP asset server. `api.files` also reads text/JSON, lists directories, and writes files. `api.fetch(url)` performs a native HTTP GET with a 20-second timeout and 128 MiB response limit.
4. `api.text.createRenderer()` is the default text interface: original Liberation Sans outlines, closed-form event-flux pixel area, and 16 conservative horizontal bands covering each whole pixel footprint. It bundles 204 characters; unsupported characters use `?`. `begin(width,height)` starts a batch, `draw(text,x,baseline,size,color)` appends text, and `render()` submits it. `measure()` and `box()` support layouts; `commands()` and the exposed GPU handles support custom passes. An optional `{gpu}` facade supports window render targets and upload scheduling. The same renderer draws the native host controls. The font is under the [SIL Open Font License](assets/FONT-LICENSE).
5. `api.font` and `@font/atlas` retain the legacy 1024×1024 R8 SDF atlas for existing scripts and explicit comparisons. `@font/curves` and `@font/bands` expose the embedded default outline data; normal text needs no filesystem assets or atlas setup. `.local/field/text.js` and `.local/field/text.wgsl` expose the default implementation. Event flux integrates signed winding rather than arbitrary overlapping-contour unions; font hinting and LCD subpixel filtering are not applied.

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
winit window + event-flux host ──channels── Codex actor ──stdio JSONL── codex app-server
          │                                  │
          └──── supervisor / IPC ─── renderer subprocess
                                            │
                                  QuickJS + native GPU registry
                                            │
                                    completed RGBA frames
                                            │
                              host GPU texture + native compositor
```

Agent-authored JavaScript and its GPU driver calls run in a supervised child process of the same executable. There is no separately installed helper or dependency on a source checkout. A renderer `SIGSEGV`, abort, or unexpected exit leaves the native window and last received canvas intact. Native frame requests have a bounded wait, and frames are not queued behind pending tools.

The supervisor records the exit status, active tool/script request, and last shader/pipeline operation in `.local/crashes/renderer-*.json`, including WGSL source. It records the error in the virtual console and returns it to any active tool call. The normal console-error notification prompts an idle agent to inspect the report and repair the script. `read_console` and `get_runtime` remain available when the child is stopped; `get_runtime` includes `workerPid` while running. A new `install_renderer` starts a fresh child using a safe default rather than replaying the crashed renderer automatically. Console history survives the restart.

Completed frames currently cross the process boundary through CPU readback and upload to the host texture; this costs bandwidth on large/high-DPI canvases. Surface VSync still drives animation. The fixed native host's trusted GPU code remains in the window process. Low-level `Engine` callers and the developer `render` utility run in-process; the interactive application's agent renderer always uses the supervisor.

The UI and agent connection remain responsive while JavaScript runs. A candidate renderer gets a fresh JS context, GPU registry, and canvas. Setup and its first frame must succeed before it replaces the active renderer. Filesystem/network side effects are ordinary native operations and are not rolled back if candidate setup fails.

QuickJS has a 256 MiB JS heap limit, 1 MiB stack limit, five-second setup/evaluation budget, and 200 ms frame budget. A failing frame pauses rendering; a failing input handler pauses local callbacks. Both leave the prompt available; `/resume` enables both again. These are recovery mechanisms for script errors, not a security sandbox. Native I/O may take longer than the JS deadline. The supervisor terminates renderer operations that exceed 60 seconds; native driver failures do not rely on JavaScript interruption.

## Checks

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
cargo run --locked --example render -- examples/text.js .local/text.png 2
cargo test --locked codex_smoke -- --ignored --test-threads=1
```

Before running checks in a fresh checkout, run `./tools/prepare-speech-model`. For the recorded speech fixture check, set `FIELD_SPEECH_TEST_AUDIO` to a local WAV recording of the JFK “ask not” passage.

The native host supports UTF-8 caret navigation, selection, Ctrl+A/C/X/V clipboard shortcuts, Shift+Enter newlines, Ctrl+Space push-to-talk, Enter submit/steer, IME commits, mouse-wheel scrolling, and F1 source inspection. Canvas input keeps physical-pixel coordinates and pointer capture during drags. The inspector replaces the canvas while open and provides an editable path/source, Reload, and runtime logs.

Tests require a GPU adapter. They check explicit file reload, filename/line reporting, saved-source recovery, file evaluation, compute readback, binary files and uploads, font rendering, explicit action emission, JavaScript interruption, failed-install recovery, Enter/Shift+Enter behavior, startup steering, deferred interface actions, stale responses, and startup cancellation. GPU tests serialize adapter creation/teardown to avoid driver lifecycle races in parallel tests.

The `render` Cargo example is a developer utility that executes the same QuickJS/GPU path without opening a window; its arguments are script path, output PNG, and optional frame count. These are not Field application flags. The ignored `codex_smoke` test uses the actual local Codex service in an isolated workspace: it installs the dots example by path, runs the inspection example by path, evaluates the native API, checks virtual console access, and verifies a followup submitted during startup. It uses the normal account/model. Run it explicitly with one test thread; no screenshot is supplied to the agent.

## Offline speech input

1. Run `./tools/prepare-speech-model` once before building from a fresh checkout. This downloads and verifies the pinned Fermion Research Phonon-2 archive (SHA-256 `98125795b6dda72f5c6eee9ba33d19815df65dcb18b50a357bf9f73c9935309e`) into `.local/models`. The model is deliberately excluded from Git.
2. Normal builds embed the complete compressed model with `include_bytes!`. The installed `field-native` executable needs no model files or model download, including on first use. No speech server or Python is required. The archive adds about 156 MiB to the binary; CPU inference expands weights to f32 and uses several GiB of RAM, loaded lazily on first speech.
3. Speech uses the vendored Apache-2.0 `phonon-rs` 0.1.3 Candle implementation with Rust FFT, resampling, and `ruzstd` decompression. Microphone capture uses cpal and the OS audio service (PulseAudio/PipeWire on Linux). These normal OS dependencies still apply; this is a single application executable, not a fully static libc/audio stack.
4. Streaming is phrase-based repeated decoding, not a causal encoder stream: partial hypotheses replace one another, silence finalizes a phrase, and a 30-second cap bounds each phrase. Audio stays local. Capture and inference run on separate workers so model loading and decoding do not freeze the UI. Short noise-only input is discarded.
5. Model weights: Fermion Research, Phonon-2, derived from NVIDIA Parakeet TDT 0.6B v3, CC-BY-4.0. Attribution and licence are in `assets/phonon-2` and included in the executable (view with `/speech-info`). Model source: https://huggingface.co/FermionResearch/Phonon-2/tree/3e6ab3a81d73b4d424ff34cc72535deb606378ef. Rust runtime source and local changes: `vendor/phonon/README.md`.
