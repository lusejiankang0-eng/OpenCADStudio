# Android mobile pipe takeoff — v1

This branch keeps the upstream CAD command/ribbon system and adds a first
offline quantity-takeoff command for selected drawing content.

## Current use

1. Open a DWG/DXF and select one or more block references or pipe objects.
2. Tap **算量** on the Android quick bar, or enter `TAKEOFF` / `QTO`.
3. Read the command-line report.

The report recursively walks nested block references and MINSERT arrays. It
measures LINE, ARC, LWPOLYLINE, 2D/3D polylines and SPLINE centreline geometry.
Nested block references are listed by block name and quantity as fitting/block
candidates.

## DN identification order

- Entity layer name (for example `PIPE-DN25`).
- The nearest containing block name and its attribute tags/values.
- A nearby TEXT/MTEXT DN label when one unique label is nearest.

A segment whose DN cannot be resolved is reported under **未识别管径**.
Conflicting labels are reported separately under **管径标记冲突**. The command
does not infer a pipe diameter from visual appearance or silently discard an
unclassified length.

## Units

Lengths are converted to metres only when the DWG `INSUNITS` value declares a
known drawing unit. Unitless/unknown drawings remain in drawing units; v1 does
not silently assume that a unitless drawing is in metres.

## v1 boundaries

- The result is a command-line summary; a dedicated mobile takeoff panel and
  CSV/XLSX export are follow-up work.
- Block names are listed as fitting/block candidates. Project-specific fitting
  classification (elbow, tee, reducer, valve, sprinkler head, etc.) still needs
  a configurable name/tag mapping.
- The result totals centreline geometry. It does not subtract fitting insertion
  lengths, add connection allowances, or infer hidden pipe runs.
- DN classification based on nearby text is a fallback; unclassified and
  ambiguous lengths remain visible for review.

All takeoff parsing and calculation is performed locally against the open
drawing. No drawing is uploaded or converted in a cloud service.
