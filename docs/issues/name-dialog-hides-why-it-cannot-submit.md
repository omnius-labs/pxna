# The Name Dialog Does Not Say Why It Cannot Send, and Reports Rejections in a Toast

**Severity: Low**

Investigated 2026-12-06 / Target commit `83aad5d`

One item of [issues.md](../issues.md).

## Symptom

When a name typed in the dialog for a new folder or a rename contains `/`, or is `.` or `..`, the send button is disabled with nothing saying why.
When the daemon rejects the name, for example because an Entry of the same name exists, the reason appears in a toast away from the field, and the toast closes after four seconds.

## Location

- [NameDialog.tsx#L44](../../ui-web/src/components/NameDialog.tsx#L44): only whether `validateName` returns a reason is used.
- [NameDialog.tsx#L117](../../ui-web/src/components/NameDialog.tsx#L117): the send button is disabled by it.
- [NameDialog.tsx#L60](../../ui-web/src/components/NameDialog.tsx#L60): a rejection becomes a toast.
- [entryActions.ts#L20](../../ui-web/src/library/entryActions.ts#L20): `validateName` returns `empty`, `slash`, or `dot`.

## Cause

The reason that `validateName` returns is not read, and the messages of the dialog have no text for the three reasons.

## Impact

The owner has to guess why a name is refused, and a rejection by the daemon can close before it is read.
The input stays in the dialog, so nothing is lost.
[Web UI Design §5](../design/web-ui.md#5-errors-and-notifications) and the name dialog of [Client Design §3.7](../design/client.md#37-entry-operations) are not met.
The toast lifetime is [error-toasts-close-by-themselves](./error-toasts-close-by-themselves.md); this item moves the dialog's rejection out of toasts.

## Remedy

Show the reason for `slash` and `dot`, and the daemon's rejection, below the field, connected with `aria-describedby`. An empty name and a name unchanged in a rename need no reason ([Web UI Design §5](../design/web-ui.md#5-errors-and-notifications)).
A component test that types `/` and expects the reason, and one that answers `409` and expects the message below the field, keep it fixed.
