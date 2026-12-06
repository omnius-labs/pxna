# Error Toasts Close by Themselves After Four Seconds

**Severity: Medium**

Investigated 2026-12-06 / Target commit `83aad5d`

One item of [issues.md](../issues.md).

## Symptom

A toast that reports an error, such as a failed paste, deletion, drop, rename, or saving of preferences, closes after four seconds and has no close button.
For a paste that finished before the response and for a request rejected outright, nothing else keeps the reason.

## Location

- [main.tsx#L43](../../ui-web/src/main.tsx#L43) and [Viewer.tsx#L686](../../ui-web/src/components/Viewer.tsx#L686): the `Toaster`s, with no `duration` or close button.
- [TransferProvider.tsx#L121](../../ui-web/src/components/TransferProvider.tsx#L121), [TransferProvider.tsx#L126](../../ui-web/src/components/TransferProvider.tsx#L126), [DeleteDialog.tsx#L60](../../ui-web/src/components/DeleteDialog.tsx#L60), and [dnd.ts#L173](../../ui-web/src/library/dnd.ts#L173): examples of error toasts.
- [entryActions.ts#L163](../../ui-web/src/library/entryActions.ts#L163): only a running Operation is handed to the activity panel.

## Cause

Neither the `Toaster`s nor the calls set `duration`, so sonner's lifetime of 4000 ms applies to errors as to successes (https://github.com/emilkowalski/sonner/blob/v2.0.8/src/index.tsx#L31).

## Impact

The owner can miss why an operation failed and has to try again to see it.
A paste still running when the response arrives is not affected, since the activity panel keeps its failures.
[Web UI Design §5](../design/web-ui.md#5-errors-and-notifications) is not met.

## Remedy

Keep error toasts until the owner closes them and give them a close button, leaving successes on the default lifetime ([Web UI Design §5](../design/web-ui.md#5-errors-and-notifications)).
Setting this once, for example in a helper that every error toast goes through, keeps new call sites from returning to the default.
