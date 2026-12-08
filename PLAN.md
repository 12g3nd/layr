# Layr — Local-first image editor

**Architecture review · 8 December 2026.** Build a browser editor that can open a local image, edit it in layers, recover the editable project after a reload, and export a full-resolution image offline. Trunk builds a Cargo workspace to WebAssembly. Leptos renders the UI in Rust. A shared Rust crate defines the document model and typed commands used by the UI and engine worker. Phase 2 uses Rust for layer composition and WebGL2 for canvas rendering. The planned GPU pipeline adds per-layer textures and adjustment shaders. The only feature that needs an external service is finding or downloading new Iconify artwork.

## What the reference editor does

Layr's visual references are the supplied Pixlr Express HTML saves. The file ending in `online.htm` shows the landing screen, and `online2.htm` shows the editor with Layers expanded. The desktop layout uses a 240 px landing sidebar and 150 px banner, then a 60 px editor rail, 110 px expanded layer strip and 50 px footer. Layr pairs a faceted gold crown with a Fahkwang SemiBold wordmark. The interface uses DM Sans. The fonts, artwork and tool glyphs ship locally.

REA connected to the existing Chrome debugging server on IPv6 loopback at `http://[::1]:9222` and inspected the open Pixlr Express tab. Its canvas status read **741 × 418 px at 100%**. The viewport showed a left icon rail, a collapsed Layers button at upper right, a floating sparkle button, and zoom, Undo, Redo, Close and Save along the bottom. The open document was inspected passively. The editing observations below come from disposable documents in isolated REA Chrome sessions at 1280 × 720 on the same public editor. [Pixlr Express](https://pixlr.com/express/)

| Workflow inspected | Observed behavior | Decision for the remake |
| --- | --- | --- |
| Start and resume | Home offers Open image and Create new, describes file drop and Ctrl+V, and shows Temporary projects after returning from an edit. Create new has size presets, a name, width, height and background controls. | Make Open, Create and Paste the primary actions. Show locally saved projects with thumbnail, name, dimensions and last edit. |
| Navigate and crop | A narrow left tool rail opens a settings panel beside the checkerboard canvas. Layers expands on the right. The bottom bar holds zoom, Undo, Redo, Close and Save. Zoom In changed 55% to 60%. Crop exposed dimensions, aspect, rotate/flip, Cancel and Apply. | Keep Home at the top of the rail and Close and Save in the footer. Save downloads a PNG in Phase 1. Show local project save status in document information. Keep the pointer's image position fixed while zooming. |
| Select layers and tools | Add Layer offered Empty, Image, Frame, Text and Shape. Adding Empty produced a second thumbnail. Adjust showed an image-layer requirement on an empty layer. After a brush dab on a blank canvas, Adjust exposed Vibrance, Saturation, Temperature, Tint and Hue. | Show the selected layer and its type. Offer a new paint layer when needed. Keep settings, Apply and Cancel next to the preview. |
| Find elements | The Element drawer combined Add Media, search, suggested terms and thumbnail collections. Some thumbnails carried crowns. | Use that drawer for two sources, **Browse** and **My Elements**. Both insert ordinary, editable layers. |
| Finish an edit | Starting from 1920 × 1080, setting crop width to 1280, applying, using Undo and Redo, then opening Save produced a 1280 × 1080 preview. Save offered a format chooser and PNG transparency. | Show dimensions, transparency or quality as appropriate, and a local download action. The inspection stopped at the dialog. Phase 1 verifies a basic PNG download. Phase 4 verifies the full export workflow. |

Selected REA capture IDs (distinctive prefixes) are `ev_2718d9954760` for the original tab's page inspection and `ev_5a65a91317a7` for its viewport. Scratch-session captures include `ev_828a96e41046` for Home, `ev_18585550e5cd` for Crop, `ev_0ac46b6fb510` for Add Layer, `ev_44eb2f19eba3` for Draw → Adjust, `ev_2b3e41913da4` for Element and `ev_3960b794f022` for Crop → Save. Paste, advanced brush results and Pixlr's internal implementation were outside these interaction checks.

**Product exclusions.** Omit all AI tools and entry points, including Generative Assistant, AI Image Generator, AI cutout and floating sparkle buttons. Also omit login and account menus, pricing, subscribe buttons, Pro assets, entitlement checks and paywalls. These exclusions apply to menus, shortcuts, dialogs and network services throughout all four phases.

## Architecture

| Owner | Responsibilities and boundary |
| --- | --- |
| Leptos CSR in Rust/WASM on the main thread | Landing screen, tool settings, accessible controls, project and layer lists, pointer capture, canvas overlays and viewport position. Send typed commands and batched pointer samples. Subscribe to small revision-tagged summaries for layers, selection, history and save state. The UI and worker import the same Rust protocol types. Pixels stay outside reactive state. |
| Rust/WASM document engine | A dedicated Web Worker loads the Trunk-built Rust/WASM worker once. Generated bindings bootstrap the runtime. Application logic lives in Rust. Rust owns document dimensions and crop, layer IDs and stacking order, affine transforms, effects, source assets, raster tiles, masks and history. Validate edits here, including lock rules. A commit returns the new revision, changed metadata and dirty tile regions. |
| WebGL2 renderer | Prefer WebGL2 on an OffscreenCanvas in the engine worker. Cache textures by layer, tile and revision. Use framebuffer passes for filters, masks and blend modes. Pan and zoom change the view transform. Slider drags update shader uniforms. If worker WebGL2 is unavailable, use main-thread WebGL2 and transfer changed patches from the worker. A lost context rebuilds from the Rust model. |
| Browser storage and file I/O | IndexedDB stores versioned project manifests, tiles, asset blobs, thumbnails and My Elements. Autosave a committed revision atomically with its new records. An interrupted write leaves the previous revision recoverable. Show Saving, Saved locally or Save failed with retry. Use a base-revision check to prevent two tabs silently overwriting each other. |

**One edit from pointer to disk.** Convert input from CSS pixels through the inverse viewport and layer transforms. Batch samples per frame. Rust stages a brush stroke against touched tiles, the renderer uploads the dirty rectangles, and pointer-up commits one undo entry and schedules autosave. Escape discards staged changes. A slider uses the same preview/commit boundary and stores its parameters. Undo restores the previous values or tile patches and redraws the affected area.

**Pixel and memory contract.** Start with sparse 256 × 256 RGBA8 sRGB raster tiles and single-channel coverage masks. Keep straight alpha in storage, premultiply for sampling and compositing, and define blend-space conversions once for preview and export. Retain original text and sanitized SVG with their transforms. Rasterize these at the requested scale. Use the same bundled fonts and text layout for preview and export. Track dirty bounds through the layer stack, expand them by the filter radius, and sample neighboring tiles at boundaries. Bound the GPU texture cache and undo bytes independently. Drop reconstructible textures first and prune the oldest undo checkpoint only after retaining a valid baseline.

**Offline contract.** In Phase 4, after the first successful production load, a versioned service-worker cache serves the matching shell, WASM module, shaders, fonts and codecs. Local open, paste, edits, temporary-project recovery, My Elements and export work with the network disconnected. Documents, pixels, filenames and imported artwork stay on-device. If storage fills, retain the open document and last successful save, report the failed revision and allow a retry. If WebGL2 is unavailable on both paths, explain the requirement before opening an editing session and keep the project list accessible. [Trunk](https://github.com/trunk-rs/trunk) · [Leptos](https://book.leptos.dev/) · [WebGL guidance](https://developer.mozilla.org/en-US/docs/Web/API/WebGL_API/WebGL_best_practices)

## Free Elements

- **Browse.** Search Iconify with a debounced query such as `/search?query=cat&prefixes=fluent-emoji-flat,noto,openmoji&limit=48`. Offer named collection filters for Microsoft Fluent Emoji (Flat), Google Noto Emoji and OpenMoji. Load visible thumbnails on demand and preserve their native colors. Cancel superseded requests. Distinguish no matches, loading, rate limiting and offline results. [Search API](https://iconify.design/docs/api/search.html) · [Iconify queries and SVG retrieval](https://iconify.design/docs/api/queries.html)
- **Insert.** Click to place at the viewport center or drag to a canvas position. Fetch the SVG by collection and icon name, restrict it to supported vector content, and reject scripts, event attributes and external references. Preserve the viewBox, paths and colors. Commit one transformed element layer. Store the sanitized bytes, intrinsic size, source ID, author, license and notices with the project so it can reopen and export offline.
- **My Elements.** Drop local SVG, PNG, JPEG or WebP files onto the library, or use its file picker. Validate content and dimensions, generate thumbnails, and index names and tags in IndexedDB. Deduplicate by content hash. Search and place saved items offline. Removing an item from the library releases the library reference. A project that uses it retains its own reference. Keep disposable search results under a separate cache budget.
- **Credits.** Carry notices and modification information into a local credits view with a downloadable credits file. Preserve the Fluent Emoji MIT notice, applicable Noto asset notices (including flag-specific exceptions), and OpenMoji credit, license link and ShareAlike terms for shared adaptations. Offer catalogue items whose distribution terms and attribution can be identified. [Fluent Emoji license](https://github.com/microsoft/fluentui-emoji/blob/main/LICENSE) · [Noto artwork licenses](https://github.com/googlefonts/noto-emoji#license) · [OpenMoji collection](https://icon-sets.iconify.design/openmoji/) · [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/)

## Phased build and acceptance

### Phase 1 — Workspace, landing screen and viewport

1. Set up a Cargo workspace, a Leptos client, a shared Rust engine crate and a Trunk-built worker. Verify that development and release builds draw an image through WebGL2 on an OffscreenCanvas in the worker. Keep pixel storage and command execution on the worker boundary from the first imported image.
2. Implement Open and file drop, Create with validated dimensions and transparent or solid background, and Paste from a clipboard image. Support the native paste event when clipboard-read permission is unavailable. Save and reopen a single-layer project from a Temporary projects card.
3. Build the tool rail, contextual inspector, canvas, collapsible layer strip and bottom status bar. Add fit, 100%, cursor-anchored wheel zoom and Space-drag pan. Account for device-pixel ratio, panel resizing and a narrow viewport. Give icon controls accessible names and keyboard focus. Use neutral chrome so the image and selection remain legible.

4. Add a basic **Download PNG** button. Export the original document dimensions and alpha independently of viewport position. Format and quality controls arrive in Phase 4.

**Exit check.** In Firefox, open a test image, create a transparent canvas, and paste a clipboard image. Reload with the dev server available and reopen a project with matching dimensions and pixels. Download and decode the PNG and verify its size and transparency. Verify cursor anchoring and screen-to-image coordinates at two pixel densities, keyboard access, and a recoverable error for unsupported input.

### Phase 2 — Layers and history

1. Put add, select, lock/unlock, visibility, opacity, blend mode and reorder behind Rust commands with stable IDs. Support pointer reordering and keyboard move up/down. Start with Normal, Multiply, Screen and Overlay. Reflect the selected row and thumbnail in the canvas.
2. Journal metadata changes with before/after values and raster changes with reversible tile patches. Coalesce each stroke, slider drag and reorder into one transaction. Undo followed by a new edit drops the redo branch. Persist the current document revision and define the undo budget in bytes. Initial scope keeps the undo stack within the open session.

**Exit check.** Stack overlapping colored layers. Reorder, hide, change opacity and blend, then verify reference pixels. Lock a layer and attempt a paint or transform command at the engine boundary. Undo and redo the sequence, create a new branch, then reopen the saved stack. Simulate an interrupted save and verify the last complete revision opens.

### Phase 3 — Core tools and Elements

| Tool | First complete workflow |
| --- | --- |
| Arrange and Crop | Select by thumbnail or canvas, move, scale and rotate using handles or numeric fields. Crop with free or fixed aspect, exact dimensions and Apply/Cancel. Store the crop rectangle in document coordinates so undo restores the full image. |
| Adjust and Filter | Preview exposure, contrast, saturation and temperature through shader uniforms. Preview grayscale and separable blur through the same render pipeline. Compare with the original, reset, apply once or cancel. Store committed parameters in layer order. |
| Draw and Text | Paint and erase with size, color and opacity. Keep a gesture in one history entry. Create editable text with content, bundled font, size, alignment, fill and transform. Reopen text for editing after a project reload. |
| Free Elements | Ship Browse and My Elements as specified above, including online search, local drop, click/drag insertion, attribution, and offline recovery of inserted assets. |

**Exit check.** On a local photo, position a layer and crop the document. Preview and cancel an adjustment, apply a filter, paint across a tile edge, add text and place one Iconify sticker. Import and place a local SVG. Remove its library entry, take the already-loaded app offline, reopen the project and verify both placements, original text and all layer properties. Exercise live Iconify separately from mocked rate-limit, stale-response and offline cases.

### Phase 4 — Masking, retouch, liquify and export

1. **Cutout/Masking.** Paint keep/remove coverage or start from a geometric selection. Provide feather, invert and reset. Keep mask edits independent of source pixels and undoable by stroke.
2. **Retouch and Liquify.** Provide a source-sampled clone brush and deterministic local healing. Implement push, expand, pinch and restore with a bounded displacement field. Preview the deformation on the GPU and commit its reversible state to Rust. Sample across tile edges and respect masks, locks and transparent boundaries.
3. **Export.** Freeze one committed revision. Render its crop, transforms, masks, text, elements and effects at output resolution through the same compositor, independent of viewport zoom. Encode PNG with alpha, JPEG with quality and a visible matte choice, and WebP with quality and alpha. Run encoding off the UI thread. Use a verified native encoder where available, with bundled worker/WASM codecs for unsupported formats and strip encoding beyond canvas limits. Verify actual MIME and file signature before download. Offer filename, dimensions, preview, progress and cancel. [Canvas encoding behavior](https://developer.mozilla.org/en-US/docs/Web/API/OffscreenCanvas/convertToBlob)

4. **Offline app cache.** Cache the shell, worker, WASM, shaders, fonts and codecs with a versioned production service worker. Keep it disabled during development. Verify offline cold reload and updates between releases.

**Exit check.** Mask a feathered edge, retouch a patterned area and liquify across a tile boundary. Undo each operation. Offline, export all three formats with the canvas zoomed out, decode the actual downloaded files and check dimensions, alpha/matte, orientation and edge continuity. Compare PNG to a composited reference and lossy output with a documented tolerance. Cancel an export and confirm the editable revision survives.

## Performance criteria for review

Proposed targets below are budgets for the remake. Record the reference laptop, GPU, browser build, viewport, device-pixel ratio and fixture before treating them as release gates. Measure release builds on hardware WebGL2.

| Scenario | Initial target |
| --- | --- |
| 4096 × 3072 document, eight visible layers, warm textures, 60 Hz display | p95 frame time ≤20 ms while panning or zooming. Record missed frames and peak texture bytes. |
| Adjustment slider over the same document | p95 input-to-visible preview ≤50 ms. A drag creates one undo entry and performs zero full-document GPU readbacks. |
| Full-resolution local export of the same fixed 12.6 MP fixture | Initial budgets of 3 s for JPEG/WebP and 5 s for PNG at recorded encoder settings. Report cold and warm times, peak memory and time to cancel. |
| Recovery and fidelity | Force WebGL context loss, restore, and compare the composite. Exercise a reduced texture-size limit to force tiled export. Check soft masks, blur boundaries, translucent text and vector edges against small reference images. |

## Running Layr locally

Run from the project directory in PowerShell. This uses the installed Trunk executable and the wasm-bindgen CLI cached by the first successful build.

```powershell
$bindgenDir = Join-Path $env:LOCALAPPDATA 'trunkrs\trunk\cache\wasm-bindgen-0.2.130'
$env:Path = "$bindgenDir;$env:Path"
trunk serve --offline --locked --dist target/dev-dist
```

The configured development address is `http://127.0.0.1:8080`. An offline build requires the Rust WASM target, the locked crates and Trunk's build tools. A Windows MSVC toolchain needs the x64 C++ linker and Windows SDK for host-side procedural macros. Trunk needs the wasm-bindgen CLI version selected by `Cargo.lock`. On a connected machine, the first `trunk build` can download available build tools. The development origin registers no service worker.

Build the static release with `trunk build --release --locked --offline`. Cargo applies thin LTO and size optimization. The release uses the cached wasm-bindgen tool and explicitly disables the optional Binaryen pass. The production hook inventories Trunk's staged assets and writes the scoped, integrity-checked offline cache. Install a new release by uploading the complete contents of `dist/` to the same HTTPS directory. An installed update takes over after the tabs using the old release close.

On Windows, keep the folder together and double-click `dist/Open Layr.exe`. It opens `http://127.0.0.1:8090/` and serves only the packaged files. Close its console to stop serving. Development, the local release and each hosted origin have their own browser project storage. After a successful first online load and cache installation, an offline visit can reopen projects and use embedded artwork and fonts. New Iconify searches require a connection.

Phase 1 stored a single RGBA image in the worker. Phase 2 opens those projects as a background layer and writes a layered checkpoint on the first edit. Open accepts PNG, JPEG and WebP up to 8192 pixels per edge and 16,777,216 pixels in total. PNG export preserves the document dimensions and alpha at every viewport zoom.

### Phase 1 verification · 8 December 2026

- Firefox 161 loaded the Leptos shell and reported **Worker WebGL2** for an imported image. Trunk served both WASM modules as `application/wasm`. The development origin had zero service worker registrations.
- A visible Firefox window showed the centered 320 × 180 document at 100%. At device-pixel ratio 1.5, a worker framebuffer check measured its width growing from 480 to 600 pixels at 125% zoom. A 100 × 40 CSS-pixel drag moved the image by 150 × 60 device pixels. Arrow keys moved the viewport by 24 CSS pixels per step. The instrumented background tab used a timer to deliver frames while Firefox suspended its animation callbacks.
- After a page reload, the imported project reopened from Temporary projects. At 125% zoom, Firefox downloaded its original 3 × 2 PNG. An independent decoder checked all 24 RGBA channel values, including the original RGB behind a fully transparent pixel.
- At a 390 CSS-pixel viewport width, the landing screen and editor fit without horizontal scrolling. Create canvas produced a 5 × 4 transparent document. All 20 pixels in the downloaded PNG decoded to transparent black.
- Firefox handled image drop and paste through synthetic drag and clipboard events. Unsupported and damaged files showed distinct errors, and a valid drop opened afterward. The system clipboard permission prompt remains untested.
- All three Rust workspace tests passed, covering PNG fidelity, allocation limits and cursor anchoring at two pixel densities. Formatting and WASM Clippy passed with warnings treated as errors. A separate Firefox worker fixture also checked shader pixels across alpha, orientation, pan and zoom.
- Firefox opened the bundled 960 × 600 sample with Worker WebGL2 in the Rust release build. The Phase 1 smoke build skipped Trunk's Binaryen post-processing stage because `wasm-opt` was absent from the offline tool cache.
- The separate headless Firefox launch reached WebDriver BiDi, but the Windows sandbox blocked its content process before navigation. Browser results above come from interactive Firefox.

### Phase 2 implementation and verification · 8 December 2026

- The Layers strip supports empty, solid-color and imported image layers. Select a thumbnail to edit visibility, lock, opacity or blend. Reorder with drag, move buttons or Alt+Arrow. Undo and redo operate within the current editing session. The Rust engine caps combined undo and redo history at 192 MiB and records raster changes in reversible 256 × 256 tile patches.
- Rust blends the stack in the worker. WebGL2 displays the resulting texture and handles pan and zoom. Layer blending still runs on the CPU. The full-resolution PNG uses the committed composite. Opacity previews use a scratch composite, coalesce pending slider input and commit one history entry on release.
- IndexedDB atomically saves the current layer stack, project metadata and thumbnail. A revision check prevents a stale tab from overwriting newer edits. Original local imports remain available on reopen, and a failed save offers Retry.
- Interactive Firefox checks compared decoded PNG pixels for Normal, Multiply, Screen and Overlay, then checked opacity, visibility and stacking order. Undo restored the prior opacity, redo reapplied it, and a new edit after undo discarded the redo branch. Importing an image layer and immediately closing the editor preserved all three layers on reopen.
- A project created with the Phase 1 build reopened and saved its first layered revision. Aborting a later IndexedDB transaction left the previous revision readable in a second tab. Retry saved the pending edit, and a stale write from the second tab was rejected. Firefox also exercised the worker WebGL2 path and the main-thread WebGL2 fallback.
- All 12 workspace tests passed, including reference pixels for translucent blends, layer-history eviction, locked raster edits across tile boundaries and checkpoint restoration. Formatting and strict WASM Clippy checks passed.

### Phase 3 implementation · 8 December 2026

- **Arrange and Crop.** The left rail opens a settings panel beside the canvas. Arrange uses alpha-aware picking, corner handles for scaling, a rotation handle, and numeric position, size and rotation. Crop stores its rectangle in original document coordinates, along with flips and quarter-turns. Reopening Crop shows the original extent so the frame can grow again. Apply updates the document dimensions and PNG output. Cancel discards the draft.
- **Adjust and Filter.** Exposure, contrast, saturation, temperature, grayscale and blur belong to individual layers. The worker prepares the selected layer and surrounding stack for WebGL2. Slider changes update shader uniforms. Blur uses horizontal and vertical passes. Compare shows the committed layer, Reset restores the current tool's defaults, and Apply records a single edit. Rust computes committed pixels from the same parameters for PNG and checkpoint recovery.
- **Draw and Text.** Brush and eraser accept document-space pointer samples and journal one raster change per completed gesture. Text layers retain their content, typeface, size, alignment, color and transform, together with a rendered copy. The text panel can reopen either bundled face, DM Sans or Fahkwang, for editing. The selected layer can be positioned with Arrange.
- **Elements.** Browse sends searches to the Iconify API for Fluent Emoji Flat, Noto Emoji and OpenMoji. Placement embeds the artwork and its origin and license in the project. My Elements keeps local imports in a separate IndexedDB library. Project credits can be downloaded. Project recovery reads embedded artwork independently of the library and catalogue.

#### Phase 3 exit checks

- All 22 workspace tests passed, including an independently constructed Phase 2 checkpoint, transformed hit testing, tile-boundary stroke undo, editable content recovery, mocked Iconify results and SVG sanitization.
- Interactive Firefox opened a 320 × 128 local image. A brush stroke across x = 256 painted the expected RGBA value. One undo restored the original image, redo reapplied the stroke, and erasing produced alpha zero. A crop with a flip and quarter-turn exported at 100 × 280 with the painted pixel in its predicted position. Expanding the crop recovered the full image.
- Firefox exercised canvas move, scale and rotation handles and the numeric transform fields. A two-line Fahkwang text layer reopened with its alignment, font size and rotated placement. Editing its content changed the exported PNG.
- Six WebGL2 previews on a translucent middle layer matched independent reference pixels and the committed PNG. A radius-one blur spread a white impulse across nine texels at intensity 28 using separate horizontal and vertical passes. Firefox also exercised Compare, Apply and Cancel on the main-thread WebGL2 fallback.
- A mocked Iconify search exercised empty results, a delayed stale response, a 429 response, retry, and a connection failure. Clicking an OpenMoji result and dragging a local SVG placed both at the expected canvas coordinates. After removing the library copy and blocking Iconify, the project reopened with editable text, both placements and downloadable credits. Its 320 × 240 PNG was byte-identical. The project owner subsequently confirmed live Iconify search in their browser.
- The worker loader, generated bindings and worker WASM share a build fingerprint. Firefox revisited a previously used Phase 2 origin and successfully created a text layer with the new worker. At 390 × 650, Filter keeps its controls and both actions visible while leaving the canvas available. Keyboard checks covered opening Arrange, toggling Grayscale, and returning focus to the canvas with Escape.
- The offline locked Trunk development build, workspace formatting check and strict WASM Clippy check passed. Text and SVG layers retain rendered copies for compositing. Arbitrary-scale rerasterization from their editable originals belongs to the Phase 4 export pipeline.

### Phase 4 implementation and verification · 8 December 2026

- **Cutout and Retouch.** The contextual Cutout panel offers Keep, Remove, Rectangle, Ellipse, feather, invert and reset. Coverage is stored separately from source pixels in sparse tiles. Clone and Heal sample the selected raster layer as it existed at pointer-down. Use Set source or Alt-click to choose the donor. Each completed gesture makes one undo entry. A 4096 × 3072 engine fixture needed 128 KiB to store a mask crossing two tiles.
- **Liquify.** Push, Expand, Pinch and Restore edit a per-layer displacement grid with at most 257 × 257 nodes and a maximum displacement of 256 native pixels. WebGL2 samples the draft grid while dragging. The Rust engine commits the same field for undo, project recovery and export. Samples falling outside the layer are transparent.
- **Save.** The dialog previews the encoded output and offers filename, dimensions and cancellation. A dedicated export worker encodes PNG with alpha, JPEG with a selected matte and quality, or WebP with alpha and quality. Native-size raster exports reuse the committed composite. For text and SVG layers the worker uses the bundled typeface or embedded SVG and rasterizes the visible artwork at output scale in overlapping tiles. Firefox supplies the SVG decoder through an asynchronous image element and transfers the bitmap to the worker. A bundled Rust WebP encoder covers unavailable native encoders, preserving alpha and varying RGB precision with quality.
- **Editing checks.** Interactive Firefox exercised mask shapes, brush strokes and undo. A feathered edge produced alpha values of 255, 217, 115, 13 and 0. Clone copied the expected donor across the 256-pixel boundary. Healing changed the patterned destination, and undo restored it exactly. All four liquify modes ran with a feathered mask, layer effects and a Screen overlay. The worker WebGL2 preview matched the committed render within two channel levels. Each undo restored the previous framebuffer byte-for-byte. The main-thread WebGL2 fallback also passed.
- **Export checks.** At 25% zoom, Firefox reopened an IndexedDB fixture and exported the 64 × 32 project at 512 × 256. Independently colored cached copies exposed any accidental reuse. Output pixels came from the original text and SVG. Both WebP qualities preserved all 276 partially transparent pixels. JPEG quality 96 reproduced the chosen matte within one channel level. Canceling a 3072 × 2048 export at 7% allowed the unchanged project to export again.
- **Cache lifecycle.** Under a subdirectory, Firefox rejected an update with a corrupted asset and kept the previous shell available. It installed the corrected update alongside the old release, then activated it after the old tab closed. Only the new version's cache remained. A development-response fixture removed the old registration and cache. The actual development server returned its development header and Firefox reported zero service worker registrations on port 8080.
- **Cold offline release.** After caching the 21 production assets, the test stopped the static server and opened a new Firefox tab. Both WASM modules, fonts and embedded shaders loaded. The project reopened from IndexedDB. At 25% zoom, Firefox downloaded 320 × 32 PNG, JPEG and WebP files. FFmpeg decoded the three files from disk. PNG matched all 40,960 input channels. At quality 95, the sampled JPEG and WebP colors differed from reference by at most 1 and 6 levels respectively, against a tolerance of 12. Transparent pixels retained zero alpha in PNG and WebP and became the selected green matte in JPEG. This test also verified that cached worker responses preserve the export-mode query string.
- **Build gates.** All 36 workspace tests, formatting and strict all-target WASM Clippy passed. The locked offline release build reproduced all 21 tested asset hashes. The Windows launcher served its HTML and WASM on loopback with the expected content types. Browser checks used interactive Firefox 161 on Windows. A separate headless Firefox content process could not start in the OS sandbox.

#### Full-resolution export timing

Firefox 161 ran a 4096 × 3072 single-photo fixture at 18% zoom on an Intel Arc A750, with a 1229 × 685 CSS-pixel viewport and device-pixel ratio 1.5. The test tab was in the background of a shared Firefox profile. Times run from choosing the format to a downloadable file.

| Format | First export | Repeat export |
| --- | ---: | ---: |
| PNG | 3.22 s | 22.49 s |
| JPEG, quality 90 | 3.27 s | 7.16 s |
| WebP, quality 90 | 4.95 s | 23.04 s |

The two files for each format had identical SHA-256 digests. All six decoded at source dimensions. A queued UI task ran within 1 ms during each job, and cancel dismissed an active export in 2 ms. The variation in these background-tab timings leaves the proposed foreground export budgets unverified. Firefox did not expose per-tab peak memory for this run.
