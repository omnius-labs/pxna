import type { ShelfList } from "./shelves";

/// The `localStorage` key that keeps the Shelf last opened, as JSON with its `id`.
/// The Shelf node open in it joins the value when Shelf nodes exist.
export const LAST_SHELF_KEY = "pxna.lastShelf";

/// The id of the Shelf last opened on this device, or `undefined` when none is saved or the saved value is not of this shape.
export function lastShelfId(): string | undefined {
    try {
        const stored = window.localStorage.getItem(LAST_SHELF_KEY);
        if (stored === null) return undefined;
        const value: unknown = JSON.parse(stored);
        if (typeof value !== "object" || value === null) return undefined;
        const { id } = value as { id?: unknown };
        return typeof id === "string" && id !== "" ? id : undefined;
    } catch {
        return undefined;
    }
}

/// Remembers the Shelf that was opened. It is not remembered when saving fails, which does not hinder browsing.
export function rememberShelf(id: string): void {
    try {
        window.localStorage.setItem(LAST_SHELF_KEY, JSON.stringify({ id }));
    } catch {
        // Without saving, the choice holds only while this page is open.
    }
}

/// The Shelf the Shelf tab opens: the one last opened if it still exists, else the default Shelf, else the first Shelf.
/// `undefined` when there is no Shelf.
export function shelfToOpen(list: ShelfList, last: string | undefined = lastShelfId()): string | undefined {
    const exists = (id: string | undefined): id is string =>
        id !== undefined && list.shelves.some((shelf) => shelf.id === id);
    if (exists(last)) return last;
    if (exists(list.defaultShelfId)) return list.defaultShelfId;
    return list.shelves[0]?.id;
}
