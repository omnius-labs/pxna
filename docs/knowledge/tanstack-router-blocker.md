# TanStack Router Registers a Blocker Again When Its Functions Change, and Only the Browser History Asks Before Unloading

**Source: Verified** (@tanstack/react-router 1.170.46, @tanstack/history 1.162.5 / 2026-11-29)

One item of [knowledge.md](../knowledge.md).

## Fact

`useBlocker` registers its blocker with the history in an effect that depends on `shouldBlockFn` and `enableBeforeUnload`, so a function made anew on each render removes and registers the blocker on each render.
With `withResolver: true`, the hook keeps a navigation waiting in a promise that only `proceed` or `reset` settles, and reports it by setting its state to `blocked`.
`enableBeforeUnload` takes effect only through the `beforeunload` listener that `createBrowserHistory` adds to the window; `createMemoryHistory` adds none, so under a memory history the option asks nothing.

## Basis

`node_modules/@tanstack/react-router/dist/esm/useBlocker.js` registers through `history.block({ blockerFn, enableBeforeUnload })` in a `useEffect` whose dependencies are `shouldBlockFn`, `enableBeforeUnload`, `disabled`, `withResolver`, `history`, and `router`.
In `node_modules/@tanstack/history/dist/esm/index.js`, only `createBrowserHistory` calls `win.addEventListener("beforeunload", …)`; `createMemoryHistory` has no such call.
On 2026-11-29, a test of the web client that rendered the Shelf screen under `createMemoryHistory` and dispatched a cancelable `beforeunload` on the window saw `defaultPrevented` stay false with `enableBeforeUnload` returning true.

## Implication

The Shelf screen gives `useBlocker` functions that keep their identity and read the draft through a ref, and registers its own `beforeunload` listener while a saved Shelf has unsaved changes, so reloading and closing ask in the browser and in its tests ([Client Design §6.1](../design/client.md#61-current-code)).
