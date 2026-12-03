# TanStack Query Tells Its Subscribers of a Cache Change Only after the Promises That Follow It

**Source: Verified** (@tanstack/query-core 5.105.0 / 2026-12-03)

One item of [knowledge.md](../knowledge.md).

## Fact

`setQueryData` changes the cache at once, but a subscriber wrapped by `notifyManager.batchCalls`, as `useQuery` subscribes, is called from a `setTimeout` of 0 ms.
The continuation of a promise that was waiting for the function that called `setQueryData` runs first.
This holds with the default scheduler, which `notifyManager.setScheduler` can replace.

## Basis

In Node.js, a file with the following content printed `continuation notified:new` on 2026-12-03 when run as `node <file> <path>`, where `<path>` is `ui-web/node_modules/@tanstack/query-core/build/modern/index.js` as an absolute path.

```js
const { QueryClient, QueryObserver, notifyManager } = await import(process.argv[2]);
const client = new QueryClient(); const order = [];
client.setQueryData(["list"], "old");
const observer = new QueryObserver(client, { queryKey: ["list"], enabled: false });
observer.subscribe(notifyManager.batchCalls(() => order.push(`notified:${observer.getCurrentResult().data}`)));
await new Promise((r) => setTimeout(r, 10));
const save = async () => { await null; client.setQueryData(["list"], "new"); };
await save();
order.push("continuation");
await new Promise((r) => setTimeout(r, 10));
console.log(order.join(" "));
```

`useBaseQuery.js` of @tanstack/react-query 5.105.0 subscribes with `observer.subscribe(notifyManager.batchCalls(onStoreChange))`; it was read, not run.

## Implication

A screen that drops its own copy of a value right after the function that put the new value in the cache can be drawn once with the old value.
The Shelf screen does so when it saves a draft ([Client Design §3.6](../design/client.md#36-shelves-and-search)), which is [a known defect](../issues/saving-a-shelf-lists-its-old-conditions-once.md).
