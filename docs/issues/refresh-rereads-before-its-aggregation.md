# "Refresh Now" Rereads the Timeline Before the Aggregation It Starts Has Finished

**Severity: Low**

Investigated 2026-11-29 / Target commit `ce71945`

One item of [issues.md](../issues.md).

## Symptom

In the timeline Layout of a Shelf, the owner adds files to a Library and presses "今すぐ更新" (Refresh now) once.
The per-month counts in the left area grow when the aggregation ends, but the grid still lacks the added files.
They appear only when "今すぐ更新" is pressed again, or when a month is chosen again.

## Location

- [ShelfPage.tsx#L850](../../ui-web/src/pages/ShelfPage.tsx#L850): `refresh` awaits `startTimelineScan` and then `refreshTimeline` at once.
- [ShelfPage.tsx#L818](../../ui-web/src/pages/ShelfPage.tsx#L818): when the aggregation ends, only the per-month counts are read again.
- [timeline.ts#L551](../../ui-web/src/library/timeline.ts#L551): `startTimelineScan` returns the Operations that follow the aggregation, which nobody reads.

## Cause

`POST /timeline/scans` answers `202` as soon as aggregation starts ([openapi.yaml#L462](../../daemon/openapi.yaml#L462)), so the reread that follows it reads the timeline index before the aggregation has added the new files.
After the aggregation ends, the screen rereads the months but not the range already read, as [Client Design §3.10](../design/client.md#310-timeline-layout) has it for aggregation the owner did not ask for.

## Impact

It shows whenever files were added after the last aggregation, which is the usual reason to press the button.
Nothing is lost: a second press, or choosing a month again, shows the added files.
The timeline screen that the timeline Layout of a Shelf replaced had the same order of calls.

## Remedy

After pressing "今すぐ更新", follow the Operations that `startTimelineScan` returns, and reread the range once more when all of them have ended.
The automatic reread stays limited to the press, so aggregation that runs by itself still does not insert Entries into the loaded grid.
A test of the Shelf screen that ends the aggregation after the press and expects a second reread keeps it fixed.
