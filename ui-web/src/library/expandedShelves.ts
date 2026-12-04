/// The Shelves whose tree or months are expanded, saved per device.
const KEY = "pxna.expandedShelves";

export function readExpandedShelves(): Set<string> {
    try {
        const value: unknown = JSON.parse(localStorage.getItem(KEY) ?? "[]");
        return new Set(Array.isArray(value) ? value.filter((id): id is string => typeof id === "string") : []);
    } catch {
        return new Set();
    }
}

export function writeExpandedShelves(ids: Iterable<string>): void {
    try {
        localStorage.setItem(KEY, JSON.stringify([...ids]));
    } catch {
        // A browser that refuses storage keeps the state only for this screen.
    }
}
