# A Radix Context Menu Returns the Focus to What Had It When the Menu Opened

**Source: Literature only** (source of @radix-ui/react-focus-scope 1.3.1, @radix-ui/react-menu 2.2.1, and @radix-ui/react-context-menu 2.4.1 / 2026-12-03)

One item of [knowledge.md](../knowledge.md).

## Fact

The content of a context menu is in a focus scope, which keeps the element that had the focus when the content was mounted.
When the content is unmounted, the scope focuses that element from a `setTimeout` of 0 ms, so it takes the focus from an element that was focused before then.
It does not when the `onCloseAutoFocus` given to the content calls `preventDefault()`.

## Basis

The published sources were read on 2026-12-03; nothing was run.

- https://unpkg.com/@radix-ui/react-focus-scope@1.3.1/dist/index.mjs : the effect of `FocusScope` keeps `previouslyFocusedElement`, and its cleanup dispatches the unmount event and calls `focus(previouslyFocusedElement ?? ownerDocument.body, …)` unless the event is prevented.
- https://unpkg.com/@radix-ui/react-menu@2.2.1/dist/index.mjs : the content passes `onCloseAutoFocus` to the scope as `onUnmountAutoFocus`.
- https://unpkg.com/@radix-ui/react-context-menu@2.4.1/dist/index.mjs : the content calls the given `onCloseAutoFocus` first.

## Implication

A menu item that moves the focus elsewhere has to call `preventDefault()` in `onCloseAutoFocus`, as new folder and rename in the tree's menu do ([Client Design §3.7](../design/client.md#37-entry-operations)).
"このフォルダ内を検索" (Search in this folder) ([Client Design §3.6](../design/client.md#36-shelves-and-search)) does not, which is the likely cause of [a known defect](../issues/tree-search-does-not-focus-the-field.md).
