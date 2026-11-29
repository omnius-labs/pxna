import { EMPTY_UNSAVED_SHELF, type UnsavedShelfLocation, unsavedShelfHref } from "../location";

/// The Unsaved Shelf last used, kept only while the tab is open, which the entrances of search open again.
let lastUnsavedShelf: UnsavedShelfLocation | undefined;
const lastListeners = new Set<() => void>();

/// Remembers an Unsaved Shelf without the Entry open in the viewer.
export function rememberUnsavedShelf(location: UnsavedShelfLocation) {
    const { view: _view, ...conditions } = location;
    lastUnsavedShelf = conditions;
    for (const listener of lastListeners) listener();
}

/// Calls `listener` whenever the Unsaved Shelf last used changes, so a link to the search entrance can follow it.
export function subscribeLastUnsavedShelf(listener: () => void): () => void {
    lastListeners.add(listener);
    return () => {
        lastListeners.delete(listener);
    };
}

/// Forgets the remembered Unsaved Shelf, as a new tab has none. Tests use it to start from there.
export function forgetUnsavedShelf() {
    lastUnsavedShelf = undefined;
    for (const listener of lastListeners) listener();
}

/// The Unsaved Shelf last used, or `undefined` before one is opened.
export function lastUnsavedShelfLocation(): UnsavedShelfLocation | undefined {
    return lastUnsavedShelf;
}

/// The URL that opens search: the Unsaved Shelf last used, or one over every Library with no conditions.
export function searchEntranceHref(): string {
    return unsavedShelfHref(lastUnsavedShelf ?? EMPTY_UNSAVED_SHELF);
}

/// The display values of Unsaved Shelves other than the Layout, which is in the URL. They are kept only while the tab is open.
export interface UnsavedShelfDisplay {
    tileSize?: number;
    thumbnailShape?: "crop" | "fit";
    sort?: { key: "name" | "kind" | "size" | "modified_at"; order: "asc" | "desc" };
}

let unsavedDisplay: UnsavedShelfDisplay = {};
const displayListeners = new Set<() => void>();

export function unsavedShelfDisplay(): UnsavedShelfDisplay {
    return unsavedDisplay;
}

export function updateUnsavedShelfDisplay(patch: UnsavedShelfDisplay) {
    unsavedDisplay = { ...unsavedDisplay, ...patch };
    for (const listener of displayListeners) listener();
}

export function subscribeUnsavedShelfDisplay(listener: () => void): () => void {
    displayListeners.add(listener);
    return () => {
        displayListeners.delete(listener);
    };
}
