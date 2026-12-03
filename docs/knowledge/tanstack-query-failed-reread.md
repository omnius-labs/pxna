# TanStack Query Keeps the Success Status of a Query Whose Reread Fails until Its Retries End

**Source: Verified** (@tanstack/query-core 5.105.0 / 2026-12-03)

One item of [knowledge.md](../knowledge.md).

## Fact

When a query that has data is read again and the read fails, `status` stays `success` and `data` stays the old data while retries remain, and `failureReason` holds the error from the first failure on.
When the retries end, `status` becomes `error`, and the old data stays.
With two retries and the default delays of 1 and 2 seconds, that is about 3 seconds after the first failure, plus the time the reads take.

## Basis

In Node.js, a file with the following content was run on 2026-12-03 as `node <file> <path>`, where `<path>` is `ui-web/node_modules/@tanstack/query-core/build/modern/index.js` as an absolute path.

```js
const { QueryClient, QueryObserver } = await import(process.argv[2]);
const client = new QueryClient(); let fail = false;
const observer = new QueryObserver(client, { queryKey: ["folder"], queryFn: async () => { if (fail) throw new Error("gone"); return "data"; }, retry: (count) => count < 2 });
observer.subscribe(() => {});
await new Promise((r) => setTimeout(r, 50));
fail = true; void observer.refetch(); const start = Date.now();
for (const at of [500, 1500, 2500, 3300]) {
    await new Promise((r) => setTimeout(r, start + at - Date.now()));
    const s = observer.getCurrentResult();
    console.log(at, s.status, s.data, s.failureCount, s.failureReason?.message ?? null);
}
process.exit(0);
```

| Time since the reread began | `status` | `data` | `failureCount` | `failureReason` |
| --- | --- | --- | --- | --- |
| 500 ms | `success` | `data` | 1 | `gone` |
| 1500 ms | `success` | `data` | 2 | `gone` |
| 2500 ms | `success` | `data` | 2 | `gone` |
| 3300 ms | `error` | `data` | 3 | `gone` |

## Implication

`isSuccess` alone does not say that the target still exists.
A Shelf's open node also looks at `failureReason` to decide whether Entries can be put in it ([Client Design §3.6](../design/client.md#36-shelves-and-search)).
Folder view and the tree's menu do not ([Client Design §3.7](../design/client.md#37-entry-operations)), which is [a known defect](../issues/new-folder-stays-enabled-for-a-gone-folder.md).
