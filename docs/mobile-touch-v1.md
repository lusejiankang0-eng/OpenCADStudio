# CAD Master Mobile Touch V1

Status: V1 runtime baseline plus first Android mobile action strip; crosshair magnifier and complete mobile chrome remain pending.

This document defines the first mobile-touch increment on the `cadmaster-mobile-v1` branch. The goal is to adapt the existing OpenCADStudio interaction model for phone use without removing or weakening desktop functionality.

## Non-negotiable compatibility

- Keep the complete upstream command set, ribbon/tools, layers, blocks, object snaps, measurement commands, file workflows, and drawing/editing behavior.
- Keep mouse, keyboard, trackpad, and desktop multi-viewport behavior intact.
- Do not replace the CAD command or measurement engines with a parallel mobile-only implementation.
- Touch input may change how a point is acquired and presented; the existing command receives the same CAD-world point and continues to own validation, snapping, precision, prompts, and results.
- Keep drawing files local. Do not introduce cloud conversion or upload as part of touch support.

## Existing implementation verified in source

- `crates/ocs_ui/src/input/touch.rs` currently treats one finger as the window cursor/left-button path. Two fingers pan and pinch-zoom; three fingers orbit. A second finger emits `TouchAction::Cancel` to clear the first finger's pending left-selection gesture.
- `src/app/update/viewport/input.rs::on_touch` consumes those multi-touch actions and routes them to the existing pan, zoom, orbit, context-menu, zoom-extents, and isometric-view operations.
- Measurement is already implemented by the native commands `DIST`, `MEASURERADIUS`, `MEASUREANGLE`, `AREA`, and `MEASUREGEOM`; `src/app/measurement.rs` owns transient readouts.
- `docs/measurement-tools.md` confirms that measurement points use the normal viewport picker and existing object snaps, and measurement labels are non-interactive overlays.
- Android is hosted by `android/src/lib.rs` and `OcsActivity`; the activity currently supplies the system document picker and link intents. The CAD view itself is rendered by the Rust/iced application.

## V1 interaction design

### Navigation

- Preserve one-finger cursor movement and ordinary click semantics when no CAD command is waiting for a point.
- Preserve two-finger pan and pinch zoom, including the current zoom-about-pinch-centre behavior.
- Preserve three-finger orbit and the existing multi-finger tap/swipe shortcuts.
- On every transition from one finger to two or more, cancel any pending single-finger press exactly once. On gesture end, do not leave a mouse button or selection drag stuck.
- Do not reinterpret a two-finger navigation gesture as a measurement point.

### Precision point acquisition during point-picking commands

- Detect point-picking state from the active native command/input contract, not by matching command-name strings such as `DIST`.
- In this state, show a touch crosshair above the fingertip and a local magnified preview. The preview is visual only and must not create a second picker or change the CAD coordinate.
- Continue to use the existing snapper and command picker. Show the actual acquired snap type (endpoint, midpoint, center, intersection, etc.) only when the existing snapper reports it.
- Keep the finger offset and crosshair anchored consistently through viewport layout changes, pan, and zoom.
- Provide a clear way to cancel/finish using the existing Esc/Enter command semantics. Do not consume keyboard input or break external keyboards.
- Outside point-picking commands, retain the upstream pointer behavior.

### Mobile presentation

- Prefer a large drawing canvas with compact top quick actions and a reachable bottom action strip.
- Reuse existing commands and ribbon actions; mobile shortcuts are additional entry points, not replacements.
- Keep advanced and less-frequent tools reachable through the original full tool/ribbon surfaces. No upstream feature may be removed merely to simplify the phone layout.
- Respect portrait and landscape orientation, system bars, soft keyboard resizing, and safe touch targets.

## Implementation sequence

1. Trace the full event path from iced touch events and window pointer events through viewport messages, active-command point picking, snapping, and measurement overlays.
2. Add a small input-mode contract that identifies when the active command is waiting for a point. Avoid a second command registry or command-name allowlist.
3. Add the visual touch crosshair/magnifier as a non-interactive overlay, positioned from the same viewport-local pointer coordinate used by the existing picker.
4. Add targeted tests for command-mode transitions, one-to-two-finger cancellation, no duplicate point submission, snap indicator consistency, and gesture cleanup.
5. Add a compact mobile quick-action surface while retaining access to the complete upstream ribbon/tool system. The first Android-only bottom strip now exposes Open, DIST, MEASURERADIUS, MEASUREANGLE, and AREA through the existing file/command dispatch paths; it does not replace the ribbon.
6. Run focused Rust tests and formatting checks before any Android APK build. Run the existing workspace/CI checks when the focused changes are stable.

## Acceptance checks

- Desktop mouse and keyboard: existing point commands, measurement commands, selection, pan, zoom, and ribbon behavior remain unchanged.
- Phone, idle canvas: one-finger movement/click and two-finger pan/pinch work; three-finger gestures remain available.
- Phone, active `DIST`: the finger does not obscure the point; crosshair and magnifier follow the same location; existing object snaps determine the submitted point; each tap submits exactly one point.
- Phone, active `MEASUREANGLE` and `AREA`: multi-step point selection works without duplicate or lost points.
- During measurement, a second finger switches to navigation only after cancelling the pending single-finger press; no stuck left-button state remains.
- Measurement readout, command-line output, precision, and drawing/document dirty state remain governed by the upstream measurement implementation.
- Repeat the same two underground-garage DWG regression drawings used by CAD Master. Confirm display, text, colors, sprinkler pipes, pan, and zoom before calling the mobile build usable.

## Current milestone record

- [x] Fork exists under `lusejiankang0-eng/OpenCADStudio`.
- [x] Dedicated branch `cadmaster-mobile-v1` created from `main`.
- [x] GitHub connector now has repository access and write permission.
- [x] Existing touch, viewport, Android host, and measurement paths inspected.
- [x] Runtime single-finger touch press/move/release path updated; desktop and multi-touch paths retained.
- [x] First Android-only bottom quick-action strip added; the original ribbon remains available.
- [ ] Focused tests for the new Android presentation and gesture transitions added and passed.
- [ ] Latest Android build completed and artifact verified.
- [ ] Phone verification completed with both regression DWGs.

The bottom action strip is an initial visible mobile change, not the finished phone UI. It does not yet provide the planned top quick toolbar, collapsible tool surfaces, touch magnifier, or snap-type indicator.
